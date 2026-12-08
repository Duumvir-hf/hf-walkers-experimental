//! The battle side: a walker spawns on the ground, with its landing gear already deployed.
//!
//! # Where the hook sits
//!
//! Every battle spawner places a ship and then calls `ShipLink_SnapAllBodies` (`0x1401bccb0`,
//! `BattleSpawner_SpawnShips`, `Battle_DeployFromReserve`, `deployFromReserve`,
//! `Battle_SpawnQueuedShipForSlot`, `Reserve_SpawnShipsOnGround` and `SCR_COMBAT_SpawnPlayerShip`).
//! That function folds every leg into the **retracted** pose and ends by storing the gear state
//! `1` into the creature's aggregate at `+0xb48`:
//!
//! ```text
//! 1401bcded  41 c7 86 48 0b 00 00 01 00 00 00   MOV dword [R14+0xb48], 1   <- patched
//! 1401bcdf8                                      the epilogue
//! ```
//!
//! Hooking that store means the ship has already been placed (its bodies exist, the fold ran) and
//! nothing repositions it afterwards. A walker is then re-snapped into the opposite pose and put
//! down on the terrain, and the hook returns `3` (deployed) instead of `1` for the store.
//!
//! # How the deployed pose is made
//!
//! The pose code itself is the game's own: `ShipLink_SnapBodyToAnchor` (`0x1401bcab0`) sets a leg
//! to `frame angle + limit + reference` and moves its body so the joint pins coincide, then
//! recurses down the leg chain. It picks the limit from the joint's `m_cw` byte (`+0x110`), which
//! is exactly the difference between the retracted and the deployed pose, so the deploy flips
//! `m_cw` on the leg joints, runs the snap, and flips it back.
//!
//! The state machine's own arrival step is reproduced on top of that: `logicState = 3` on every leg
//! part and the deployed strut frequency `clamp(mass / (leg force * 1000), 3.0, 10.0)` Hz.
//!
//! # Which spawns are touched
//!
//! Only the battle spawners' return addresses (see [`BATTLE_SPAWNERS`]). The level loader
//! (`SomethingWithLevelSerias`) calls the same function for the ships it sets up, and those must
//! keep vanilla behaviour.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Mutex;

use patchy::{ReturnType, Trampoline};

use crate::{mem, patches, snapshot};

/// The walkers a battle spawner has settled, oldest first.
///
/// The phase-4 lift probe drives the newest one that the player controls; a new battle spawns a new
/// creature, so the list is what tells a live run from a stale one.
static SETTLED: Mutex<Vec<usize>> = Mutex::new(Vec::new());
/// How many spawns are remembered; a battle spawns a handful of ships, a session several battles.
const SETTLED_MAX: usize = 32;

/// The creatures this hook has put on the ground, oldest first.
pub(crate) fn settled_walkers() -> Vec<usize> {
    SETTLED
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

/// Remembers a settled walker for the battle-side probes.
fn remember(creature: usize) {
    let mut settled = SETTLED.lock().unwrap_or_else(|error| error.into_inner());
    if settled.last() == Some(&creature) || settled.contains(&creature) {
        return;
    }
    if settled.len() >= SETTLED_MAX {
        settled.remove(0);
    }
    settled.push(creature);
}

/// `MOV dword [R14 + 0xb48], 1` at the end of `ShipLink_SnapAllBodies`.
pub(crate) const SITE: usize = 0x1_401b_cded;
pub(crate) const STOLEN: [u8; 11] = [
    0x41, 0xc7, 0x86, 0x48, 0x0b, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
];
pub(crate) const CONTINUATION: usize = 0x1_401b_cdf8;

/// The gear states `ShipLink_SnapAllBodies` can store: vanilla's folded one, and the deployed one
/// the state machine writes when a leg reaches its deployed limit.
const GEAR_RETRACTED: i32 = 1;
const GEAR_DEPLOYED: i32 = 3;

/// `MOV RDX, [RSP+0x38]` - the replaced store sits at `entry_rsp - 0x38`, so the caller's return
/// address is one fixed offset above the trampoline's own stack pointer.
const LOAD_CALLER: [u8; 5] = [0x48, 0x8b, 0x54, 0x24, 0x38];
/// `MOV RCX, R14` - the creature is in `R14` at the store.
const MOV_RCX_R14: [u8; 3] = [0x4c, 0x89, 0xf1];
/// `MOV dword [R14+0xb48], EAX` - the gear state the hook decided on.
const STORE_GEAR: [u8; 7] = [0x41, 0x89, 0x86, 0x48, 0x0b, 0x00, 0x00];

/// `ShipLink_SnapBodyToAnchor(Joint *, float weight)`.
const SNAP_BODY_TO_ANCHOR: usize = 0x1_401b_cab0;
/// `safeSetBodyPosition(Body *, float x, float y)`.
const SET_BODY_POSITION: usize = 0x1_4005_21f0;
/// `Node_GetRootPart(Node *) -> Body *`, the creature's frame part.
const GET_ROOT_PART: usize = 0x1_4004_8fc0;
/// `Landscape_GroundHeightAt(Vec2 *out, Vec2 *at, int *segment)` - only the x of `at` is read.
const GROUND_HEIGHT_AT: usize = 0x1_402e_e0c0;
/// `Frame_GetOrientedSize(Body *, Vec2 *out)`: the size pair at `Body + 0x218`, swapped when the
/// body is rotated near ninety degrees.
const ORIENTED_SIZE: usize = 0x1_4004_5700;
/// The b2 body's own position (`b2Body + 0x2c`, scaled by the 0.05 physics factor).
const B2_BODY_Y: usize = 0x30;
const B2_SCALE: f32 = 0.05;

/// `Body` fields the deploy and the placement read.
const BODY_OWNER: usize = 0xb8;
const BODY_X: usize = 0x128;
const BODY_Y: usize = 0x12c;
const BODY_B2: usize = 0x178;
const BODY_LOGIC: usize = 0x3c4;
const BODY_LOGIC_STATE: usize = 0x3cc;
/// The body's own joint list (`DLL<Joint>`: sentinel, `next` at `+0`, joint at `+0x10`).
const BODY_JOINTS: usize = 0x230;
const JOINT_STATE: usize = 0x48;
const JOINT_LINK_B_NODE: usize = 0x88;
const JOINT_B2: usize = 0xc8;
const JOINT_TYPE: usize = 0xd0;
/// `Joint.angleEnable`: whether the revolute enforces `angleMin`/`angleMax`.
///
/// `Joint_CreateB2Joint` copies it into the b2 def's `enableLimit`.
const JOINT_ANGLE_ENABLE: usize = 0xf4;
/// `Joint.angleMin`/`angleMax`, the revolute's own limit pair.
const JOINT_ANGLE_MIN: usize = 0xfc;
const JOINT_ANGLE_MAX: usize = 0x100;
/// `b2RevoluteJoint::m_enableLimit`, the live copy the solver tests.
const B2_ENABLE_LIMIT: usize = 0xac;
/// `b2RevoluteJoint::m_lowerAngle`/`m_upperAngle`.
const B2_LOWER_ANGLE: usize = 0xb4;
const B2_UPPER_ANGLE: usize = 0xb8;
const JOINT_CW: usize = 0x110;
const JOINT_SIZE: usize = 0x118;
/// `b2DistanceJoint::m_frequencyHz`.
const B2_JOINT_FREQUENCY: usize = 0x80;
/// `Body::get_world_pos` is vtable slot `+0xe8`; the body's own centre sits here.
const WORLD_POS_SLOT: usize = 0xe8;
const BODY_CENTRE: usize = 0x210;
const JOINT_TYPE_STRUT: i32 = 0;
const JOINT_TYPE_REVOLUTE: i32 = 1;
/// The vanilla landing-gear logic id; `ShipLink_SnapBodyToAnchor` itself only acts on it.
const LEG_LOGIC: i32 = 400;

/// The hull centre the rest of the game reads (`hf_custom-hud` uses the same pair for altitude);
/// only its y is moved here.
const HULL_Y: usize = 0x1844;

/// The b2 world's own body array and count (`hf_hitscan`, `hf_wrap`).
const BODY_ARRAY: usize = 0x1_43a_33c90;
const BODY_COUNT: usize = 0x1_43a_51150;
const BODY_SLOTS_MAX: i32 = 20_000;

/// The deployed strut stiffness the leg state machine writes on arrival: `3.0 .. 10.0` Hz.
const STRUT_HZ_MIN: f32 = 3.0;
const STRUT_HZ_MAX: f32 = 10.0;

/// Return addresses (`call + 5`) of `ShipLink_SnapAllBodies` calls made by the battle spawners.
///
/// Every other caller - above all `SomethingWithLevelSerias`, which sets ships up outside a battle
/// - is left alone.
const BATTLE_SPAWNERS: [usize; 6] = [
    0x1_402c_9f12, // SCR_COMBAT_SpawnPlayerShip
    0x1_402d_21f5, // BattleSpawner_SpawnShips
    0x1_402d_2bde, // Battle_DeployFromReserve
    0x1_402d_305c, // Reserve_SpawnShipsOnGround
    0x1_402d_6fc8, // deployFromReserve
    0x1_402d_725e, // Battle_SpawnQueuedShipForSlot
];

/// A pair of world coordinates, as the game passes them around.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(crate) struct Vec2 {
    pub(crate) x: f32,
    pub(crate) y: f32,
}

/// `ShipLink_SnapBodyToAnchor(Joint *, float)`.
type SnapBodyToAnchor = unsafe extern "C" fn(usize, f32);
/// `safeSetBodyPosition(Body *, float, float)`.
type SetBodyPosition = unsafe extern "C" fn(usize, f32, f32);
/// `Frame_GetOrientedSize(Body *, Vec2 *out)`.
type OrientedSize = unsafe extern "C" fn(usize, *mut Vec2);
/// `Node_GetRootPart(Node *) -> Body *`.
type RootPart = unsafe extern "C" fn(usize) -> usize;
/// `Body::get_world_pos`, vtable slot `+0xe8`.
type WorldPoint = unsafe extern "C" fn(usize, *mut Vec2);

/// `ShipLink_SnapBodyToAnchor`, the game's own leg pose snap.
///
/// # Safety
/// `joint` must be a live joint of a creature being spawned.
unsafe fn snap_to_anchor(joint: usize, weight: f32) {
    // SAFETY: the address is the game's own function with the documented signature.
    let snap: SnapBodyToAnchor = unsafe { std::mem::transmute(SNAP_BODY_TO_ANCHOR) };
    // SAFETY: the caller passes a live joint.
    unsafe { snap(joint, weight) };
}

/// `safeSetBodyPosition`, which writes the body position and moves its b2 body.
///
/// # Safety
/// `body` must be a live body with its own b2 body.
unsafe fn set_body_position(body: usize, x: f32, y: f32) {
    // SAFETY: the address is the game's own function with the documented signature.
    let set: SetBodyPosition = unsafe { std::mem::transmute(SET_BODY_POSITION) };
    // SAFETY: the caller passes a live body.
    unsafe { set(body, x, y) };
}

/// Moves a live part's physics body, keeping the game's own transform bookkeeping.
///
/// # Safety
/// `body` must be a live body with its own b2 body.
pub(crate) unsafe fn move_body(body: usize, x: f32, y: f32) {
    unsafe { set_body_position(body, x, y) };
}

/// `Frame_GetOrientedSize`, the body's size pair with the ninety-degree swap applied.
///
/// # Safety
/// `body` must be a live body and `out` valid for one `Vec2`.
unsafe fn oriented_size(body: usize, out: &mut Vec2) {
    // SAFETY: the address is the game's own function with the documented signature.
    let size: OrientedSize = unsafe { std::mem::transmute(ORIENTED_SIZE) };
    // SAFETY: the caller passes a live body and its own output slot.
    unsafe { size(body, out) };
}

/// `Node_GetRootPart`, the creature's frame part.
///
/// # Safety
/// `creature` must be a live creature.
pub(crate) unsafe fn root_part(creature: usize) -> usize {
    // SAFETY: the address is the game's own function with the documented signature.
    let get: RootPart = unsafe { std::mem::transmute(GET_ROOT_PART) };
    // SAFETY: the caller passes a live creature.
    unsafe { get(creature) }
}

/// The tail trampoline: read the caller, settle the walker, then store the gear state it returns.
pub(crate) fn trampoline() -> Trampoline {
    let mut trampoline = Trampoline::new();

    // Read the return address before the bridge moves `RSP`.
    trampoline.bytes(&LOAD_CALLER);
    trampoline.preserved_call(
        settle_walker as *const (),
        &MOV_RCX_R14,
        &[],
        ReturnType::Rax,
    );
    trampoline.bytes(&STORE_GEAR);
    trampoline.relative_jump(CONTINUATION);

    trampoline
}

/// Hook at [`SITE`]: a walker that a battle spawner just placed is put on the ground and gets its
/// legs deployed; the return value is the gear state the replaced store should write.
unsafe extern "C" fn settle_walker(creature: *mut u8, caller: usize) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(config) = snapshot() else {
            return GEAR_RETRACTED;
        };
        if !config.deploy_gear_on_spawn || !battle_spawner(caller) {
            return GEAR_RETRACTED;
        }

        let creature = creature as usize;
        if creature == 0 || !mem::readable(creature, patches::CREATURE_PARTS_END + 8) {
            return GEAR_RETRACTED;
        }
        if patches::ship_is_walker(config, creature) != Some(true) {
            if config.verbose_logging {
                log::info!(
                    "hf_walkers: battle spawn {creature:#x} from {caller:#x}: not a walker, \
                     left vanilla"
                );
            }
            return GEAR_RETRACTED;
        }

        let legs = deploy_legs(creature);
        if config.verbose_logging {
            probe_spawn(creature, "before the move");
        }

        let placement = place_on_ground(creature, config.spawn_clearance);
        if config.verbose_logging {
            probe_spawn(creature, "after the move");
        }

        if config.verbose_logging {
            log_settled(creature, legs, placement.as_ref(), caller);
        }

        if legs == 0 {
            return GEAR_RETRACTED;
        }

        remember(creature);
        GEAR_DEPLOYED
    }))
    .unwrap_or(GEAR_RETRACTED)
}

/// True when the replaced store's caller is one of the battle spawners.
fn battle_spawner(caller: usize) -> bool {
    BATTLE_SPAWNERS.contains(&caller)
}

/// Snaps every leg part of `creature` into its **deployed** pose and marks it deployed.
///
/// Returns how many leg parts were found.
fn deploy_legs(creature: usize) -> usize {
    // SAFETY: the caller proved the creature readable; the mass field belongs to the same object.
    let mass = unsafe { mem::read_f32(creature + patches::CREATURE_MASS) };

    let mut parts: Vec<usize> = Vec::new();
    let mut joints: Vec<usize> = Vec::new();
    patches::walk_parts(creature, &mut |part| {
        if !leg_part(part) {
            return;
        }
        let Some(joint) = revolute_joint(part) else {
            return;
        };

        parts.push(part);
        joints.push(joint);
    });

    if joints.is_empty() {
        return 0;
    }

    // The snap picks the folded limit unless `m_cw` is set, so flipping it selects the opposite
    // (deployed) one. Every joint is flipped before the first snap, because the snap recurses down
    // the chain.
    for joint in &joints {
        flip_cw(*joint);
    }

    for joint in &joints {
        // SAFETY: the joint was found in this creature's own joint lists.
        unsafe { snap_to_anchor(*joint, 1.0) };
    }

    for joint in &joints {
        flip_cw(*joint);
    }

    // A walker's gait needs the whole circle; the design's limits are only the deploy/retract ends.
    // The limit *values* stay (the gear snap above used them), only the enable flag is cleared, in
    // the game joint and in the live b2 revolute the solver reads.
    if free_leg_limits() {
        for joint in &joints {
            free_angle_limit(*joint);
        }
    }

    // The snap writes the retracted state and the retracted strut stiffness; both are put back to
    // what the vanilla deploy state machine writes when it reaches a limit.
    for part in &parts {
        // SAFETY: the part was found in this creature's own part list.
        unsafe { mem::write_u32(*part + BODY_LOGIC_STATE, GEAR_DEPLOYED as u32) };
        set_deployed_strut(*part, mass);
    }

    parts.len()
}

/// True when the body is a landing-gear part.
fn leg_part(part: usize) -> bool {
    mem::readable(part + BODY_LOGIC_STATE, 4)
        // SAFETY: the range was just proved readable.
        && unsafe { mem::read::<i32>(part + BODY_LOGIC) } == LEG_LOGIC
}

/// The revolute joint that turns `part`: its B side is the part itself.
fn revolute_joint(part: usize) -> Option<usize> {
    find_joint(part, JOINT_TYPE_REVOLUTE)
}

/// The strut (a b2 distance joint in game terms) that holds `part`.
fn strut_joint(part: usize) -> Option<usize> {
    find_joint(part, JOINT_TYPE_STRUT)
}

/// Finds the first active joint of `kind` whose B side is `part`.
fn find_joint(part: usize, kind: i32) -> Option<usize> {
    if !mem::readable(part + BODY_JOINTS, 8) {
        return None;
    }

    // SAFETY: the list head was just proved readable.
    let head = unsafe { mem::read::<usize>(part + BODY_JOINTS) };
    if head == 0 || !mem::readable(head, 0x18) {
        return None;
    }

    // SAFETY: the sentinel node is readable.
    let mut node = unsafe { mem::read::<usize>(head) };
    for _ in 0..64 {
        if node == 0 || node == head || !mem::readable(node, 0x18) {
            return None;
        }

        // SAFETY: the node was just proved readable.
        let joint = unsafe { mem::read::<usize>(node + 0x10) };
        if joint != 0 && mem::readable(joint, JOINT_SIZE) {
            // SAFETY: the joint record was just proved readable.
            let (joint_kind, state, side) = unsafe {
                (
                    mem::read::<i32>(joint + JOINT_TYPE),
                    mem::read::<i32>(joint + JOINT_STATE),
                    mem::read::<usize>(joint + JOINT_LINK_B_NODE),
                )
            };
            if joint_kind == kind && state != 0 && side == part {
                return Some(joint);
            }
        }

        // SAFETY: the node was just proved readable.
        node = unsafe { mem::read::<usize>(node) };
    }

    None
}

/// Flips a joint's `m_cw` byte, which selects the other angular limit.
fn flip_cw(joint: usize) {
    if !mem::readable(joint + JOINT_CW, 1) {
        return;
    }

    // SAFETY: the byte was just proved readable and belongs to the joint.
    let cw = unsafe { mem::read::<u8>(joint + JOINT_CW) };
    // SAFETY: the same live byte.
    unsafe { mem::write_u8(joint + JOINT_CW, cw ^ 1) };
}

/// True when the config asks for the walker leg limits to be cleared (`free_leg_limits`).
fn free_leg_limits() -> bool {
    crate::snapshot().is_some_and(|config| config.free_leg_limits)
}

/// Clears a revolute's angular limit in the game joint and in the live b2 joint.
///
/// `Joint.angleEnable` (+0xf4) is what `Joint_CreateB2Joint` copies into the b2 def, and the live
/// `b2RevoluteJoint.m_enableLimit` (+0xac) is what the solver tests. The min/max values are left as
/// the design wrote them, because the vanilla gear snap chose its deployed pose from them.
fn free_angle_limit(joint: usize) {
    set_angle_limit(joint, false);
}

/// Turns a revolute's angular limit on or off in the game joint and in the live b2 joint.
///
/// Clearing it is what lets the gait swing past the design's deploy ends; turning it back on restores
/// the design's support pose, which is what an idle leg stands on. A leg whose pose is outside the
/// limits after they were cleared is pushed back onto them by the solver, which is the deployed pose
/// the gear snap itself chose.
pub(crate) fn set_angle_limit(joint: usize, enabled: bool) {
    if !mem::readable(joint + JOINT_ANGLE_ENABLE, 8) {
        return;
    }

    let on = u8::from(enabled);

    // SAFETY: the byte was just proved readable and belongs to the live joint.
    unsafe { mem::write_u8(joint + JOINT_ANGLE_ENABLE, on) };

    // SAFETY: the b2 pointer sits in the same readable range.
    let b2 = unsafe { mem::read::<usize>(joint + JOINT_B2) };
    if b2 == 0 || !mem::readable(b2 + B2_ENABLE_LIMIT, 1) {
        return;
    }

    // SAFETY: the live b2 revolute was just proved readable.
    unsafe { mem::write_u8(b2 + B2_ENABLE_LIMIT, on) };
}

/// Sets a revolute's angular limit to `[min, max]` and turns it on, in the game joint and in the live
/// b2 joint.
///
/// This is the knee's safety: the gait needs the design's deploy/retract limits out of the way, but a
/// knee that unfolds past straight inverts (2026-12-08: the front calves reached 43 degrees past
/// straight while the hull was held and the leg snapped), so it is given a wide range that stops just
/// short of the straight pose instead of no range at all.
pub(crate) fn limit_joint(joint: usize, min: f32, max: f32) {
    if !min.is_finite() || !max.is_finite() || !mem::readable(joint, JOINT_CW + 8) {
        return;
    }

    // SAFETY: the joint was just proved readable, and these are its own limit fields.
    unsafe {
        mem::write_f32(joint + JOINT_ANGLE_MIN, min);
        mem::write_f32(joint + JOINT_ANGLE_MAX, max);
        mem::write_u8(joint + JOINT_ANGLE_ENABLE, 1);
    }

    // SAFETY: the b2 pointer sits in the same readable range.
    let b2 = unsafe { mem::read::<usize>(joint + JOINT_B2) };
    if b2 == 0 || !mem::readable(b2 + B2_ENABLE_LIMIT, 1) {
        return;
    }

    // SAFETY: the live b2 revolute was just proved readable; `m_lowerAngle`/`m_upperAngle` are what
    // its solver reads, so writing them is enough (no re-create needed).
    unsafe {
        mem::write_f32(b2 + B2_LOWER_ANGLE, min);
        mem::write_f32(b2 + B2_UPPER_ANGLE, max);
        mem::write_u8(b2 + B2_ENABLE_LIMIT, 1);
    }
}

/// Writes the strut stiffness the deployed pose uses, so the leg holds the hull the way a leg that
/// swung down on its own motor would.
fn set_deployed_strut(part: usize, mass: f32) {
    let Some(strut) = strut_joint(part) else {
        return;
    };
    let Some(stats) = patches::stats_of_part(part) else {
        return;
    };

    // SAFETY: both records were proved readable and belong to the game's live objects.
    let force = unsafe { mem::read_f32(stats + patches::STATS_LEG_FORCE) };
    if !(force > 0.0) || !(mass > 0.0) {
        return;
    }

    let frequency = (mass / (force * 1000.0)).clamp(STRUT_HZ_MIN, STRUT_HZ_MAX);

    // SAFETY: the strut was found in this part's own joint list.
    let b2 = unsafe { mem::read::<usize>(strut + JOINT_B2) };
    if b2 == 0 || !mem::readable(b2 + B2_JOINT_FREQUENCY, 4) {
        return;
    }

    // SAFETY: the b2 joint record was just proved readable.
    unsafe { mem::write_f32(b2 + B2_JOINT_FREQUENCY, frequency) };
}

/// Where the ship was put, for the log line.
struct Placement {
    surface: f32,
    lowest: f32,
    delta: f32,
    bodies: usize,
}

/// Puts the creature's lowest body `clearance` units above the terrain under its hull.
///
/// Only the heightmap is sampled: level bodies (towers, rock walls) are phase 1.5.
fn place_on_ground(creature: usize, clearance: f32) -> Option<Placement> {
    // The creature's own `+0x128` is not its world position; the frame part carries it.
    // SAFETY: the caller proved the creature readable and it is mid-spawn.
    let frame = unsafe { root_part(creature) };
    if frame == 0 || !mem::readable(frame + BODY_X, 8) {
        return None;
    }

    // SAFETY: the frame position was just proved readable.
    let hull = unsafe {
        Vec2 {
            x: mem::read_f32(frame + BODY_X),
            y: mem::read_f32(frame + BODY_Y),
        }
    };

    // The real walkable surface is the ground bricks' top faces; the polyline only stands in for a
    // point with no brick nearby (`ground_under` picks whichever it can see).
    let surface_y = crate::gait::ground_under(hull.x);
    if !surface_y.is_finite() {
        return None;
    }

    let lowest = lowest_point(creature)?;
    let delta = (surface_y - clearance) - lowest;
    if !delta.is_finite() {
        return None;
    }

    let bodies = shift_creature(creature, delta);

    Some(Placement {
        surface: surface_y,
        lowest,
        delta,
        bodies,
    })
}

/// The world y of the creature's lowest point (y grows downwards, so this is a maximum).
///
/// `Body + 0x128/+0x12c` is **local to the master**, so a mounted part's own field says nothing
/// about where it is: the game composes world positions through the master chain in vtable slot
/// `+0xe8` (`Body::get_world_pos`), which is also what its own bounds pass uses.
fn lowest_point(creature: usize) -> Option<f32> {
    let mut lowest = f32::NEG_INFINITY;

    for part in parts_and_bodies(creature) {
        let Some(world) = world_point(part) else {
            continue;
        };

        // SAFETY: the part is one of the creature's own live parts.
        let mut size = Vec2::default();
        unsafe { oriented_size(part, &mut size) };

        // A body without a usable size still counts as its own centre.
        let half = if size.y.is_finite() && size.y > 0.0 {
            size.y * 0.5
        } else {
            0.0
        };
        lowest = lowest.max(world.y + half);
    }

    lowest.is_finite().then_some(lowest)
}

/// Moves the creature's physics bodies by `delta` in y.
///
/// Only parts with their own b2 body are moved: the frame (whose fixtures are the whole hull) and the
/// free bodies (legs, guns, engines). A mounted part owns no body and its `+0x128/+0x12c` is **local
/// to its master**, so it follows the frame by itself; writing its field would displace it twice.
pub(crate) fn shift_creature(creature: usize, delta: f32) -> usize {
    let mut moved = 0_usize;

    patches::walk_parts(creature, &mut |part| {
        if !mem::readable(part + BODY_B2, 8) {
            return;
        }

        // SAFETY: the header was just proved readable.
        let (b2, x, y) = unsafe {
            (
                mem::read::<usize>(part + BODY_B2),
                mem::read_f32(part + BODY_X),
                mem::read_f32(part + BODY_Y),
            )
        };
        if b2 == 0 {
            return;
        }

        // SAFETY: the part is one of the creature's own live parts with its own b2 body.
        unsafe { set_body_position(part, x, y + delta) };
        moved += 1;
    });

    if mem::readable(creature + HULL_Y, 4) {
        // SAFETY: the hull centre was just proved readable.
        let hull_y = unsafe { mem::read_f32(creature + HULL_Y) };
        // SAFETY: the same live field.
        unsafe { mem::write_f32(creature + HULL_Y, hull_y + delta) };
    }

    moved
}

/// The world point of a part's own centre, through the master chain.
pub(crate) fn world_point(part: usize) -> Option<Vec2> {
    if !mem::readable(part, 8) {
        return None;
    }

    // SAFETY: the object header was just proved readable.
    let vtable = unsafe { mem::read::<usize>(part) };
    if !crate::in_image(vtable) || !mem::readable(vtable + WORLD_POS_SLOT, 8) {
        return None;
    }

    // SAFETY: the vtable slot was just proved readable.
    let function = unsafe { mem::read::<usize>(vtable + WORLD_POS_SLOT) };
    if !crate::in_image(function) {
        return None;
    }

    // SAFETY: the slot is the game's own `Body::get_world_pos` and the part is live.
    let centre = unsafe {
        Vec2 {
            x: mem::read_f32(part + BODY_CENTRE),
            y: mem::read_f32(part + BODY_CENTRE + 4),
        }
    };

    let get: WorldPoint = unsafe { std::mem::transmute(function) };
    let mut point = centre;
    // SAFETY: the caller passes a live part and its own point.
    unsafe { get(part, &mut point) };

    point.x.is_finite().then_some(point)
}

/// The world point of the creature's hull (its frame part), or `None` when it cannot be read.
pub(crate) fn creature_world_point(creature: usize) -> Option<Vec2> {
    if !mem::readable(creature, patches::CREATURE_PARTS_END + 8) {
        return None;
    }

    // SAFETY: the creature header was just proved readable.
    let frame = unsafe { root_part(creature) };
    if frame == 0 {
        return None;
    }

    world_point(frame)
}

/// The creature's parts, plus any body still owned by it that the part list no longer holds.
fn parts_and_bodies(creature: usize) -> Vec<usize> {
    let mut parts: Vec<usize> = Vec::new();
    patches::walk_parts(creature, &mut |part| parts.push(part));

    for body in bodies_of(creature) {
        if !parts.contains(&body) {
            parts.push(body);
        }
    }

    parts
}

/// The creature's own bodies that have a b2 body (the frame plus engines, guns and legs).
/// Visits every live body in the game's body array.
pub(crate) fn for_each_body(mut visit: impl FnMut(usize)) {
    if !mem::readable(BODY_COUNT, 4) {
        return;
    }

    // SAFETY: the count global was just proved readable.
    let count = unsafe { mem::read::<i32>(BODY_COUNT) };
    if !(0..=BODY_SLOTS_MAX).contains(&count) {
        return;
    }

    for slot in 0..count as usize {
        let address = BODY_ARRAY + slot * 8;
        if !mem::readable(address, 8) {
            break;
        }

        // SAFETY: the array slot was just proved readable.
        let body = unsafe { mem::read::<usize>(address) };
        if body != 0 {
            visit(body);
        }
    }
}

fn bodies_of(creature: usize) -> Vec<usize> {
    let mut bodies = Vec::new();
    for_each_body(|body| {
        if !mem::readable(body + BODY_B2, 8) {
            return;
        }

        // SAFETY: the body header was just proved readable.
        let (owner, b2) = unsafe {
            (
                mem::read::<usize>(body + BODY_OWNER),
                mem::read::<usize>(body + BODY_B2),
            )
        };
        if owner == creature && b2 != 0 {
            bodies.push(body);
        }
    });
    bodies
}

/// Prints the heights that decide where the ship appears, before and after the move.
///
/// `Body + 0x12c` is world for a body with its own b2 body and **local to the master** for a mounted
/// part, so the three numbers per part (`y`, `b2`, `world`) are what separates "the ship moved" from
/// "one group moved".
fn probe_spawn(creature: usize, stage: &str) {
    // SAFETY: the caller proved the creature readable and it is mid-spawn.
    let frame = unsafe { root_part(creature) };
    let hull = if mem::readable(creature + HULL_Y, 4) {
        // SAFETY: the hull centre was just proved readable.
        unsafe { mem::read_f32(creature + HULL_Y) }
    } else {
        f32::NAN
    };

    let mut leg = 0_usize;
    let mut free = 0_usize;
    let mut mounted = 0_usize;
    patches::walk_parts(creature, &mut |part| {
        if part == frame {
            return;
        }
        let b2 = if mem::readable(part + BODY_B2, 8) {
            // SAFETY: the field was just proved readable.
            unsafe { mem::read::<usize>(part + BODY_B2) }
        } else {
            0
        };
        if leg == 0 && leg_part(part) {
            leg = part;
        } else if b2 != 0 && free == 0 {
            free = part;
        } else if b2 == 0 && mounted == 0 {
            mounted = part;
        }
    });

    log::info!(
        "hf_walkers: probe {stage}: hull {hull:.1}, frame [{}], leg [{}], free [{}], mounted [{}]",
        describe_part(frame),
        describe_part(leg),
        describe_part(free),
        describe_part(mounted)
    );
}

/// `y=<field> b2=<b2 body y> world=<composed y>` for one part.
fn describe_part(part: usize) -> String {
    if part == 0 || !mem::readable(part + BODY_Y, 4) {
        return "-".to_owned();
    }

    // SAFETY: the field was just proved readable.
    let field = unsafe { mem::read_f32(part + BODY_Y) };
    let world = world_point(part).map(|point| point.y);

    // SAFETY: the field was just proved readable.
    let b2 = unsafe { mem::read::<usize>(part + BODY_B2) };
    let physics = if b2 != 0 && mem::readable(b2 + B2_BODY_Y, 4) {
        // SAFETY: the b2 body record was just proved readable.
        Some(unsafe { mem::read_f32(b2 + B2_BODY_Y) } / B2_SCALE)
    } else {
        None
    };

    format!(
        "y {field:.1}, b2 {}, world {}",
        physics
            .map(|y| format!("{y:.1}"))
            .unwrap_or_else(|| "-".to_owned()),
        world
            .map(|y| format!("{y:.1}"))
            .unwrap_or_else(|| "-".to_owned())
    )
}

/// One verbose line per settled walker.
fn log_settled(creature: usize, legs: usize, placement: Option<&Placement>, caller: usize) {
    match placement {
        Some(placement) => log::info!(
            "hf_walkers: walker {creature:#x} spawned on the ground from {caller:#x}: \
             {legs} leg part(s) deployed, surface {:.1}, lowest {:.1} -> {:.1} \
             (moved {} body/bodies by {:.1})",
            placement.surface,
            placement.lowest,
            placement.lowest + placement.delta,
            placement.bodies,
            placement.delta
        ),
        None => log::warn!(
            "hf_walkers: walker {creature:#x} from {caller:#x}: {legs} leg part(s) deployed, \
             but the ground placement failed"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_continuation_follows_the_stolen_store() {
        assert_eq!(CONTINUATION, SITE + STOLEN.len());
        // MOV dword [R14+0xb48], 1
        assert_eq!(
            STOLEN,
            [0x41, 0xc7, 0x86, 0x48, 0x0b, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00]
        );
        assert_eq!(u32::from_le_bytes(STOLEN[3..7].try_into().unwrap()), 0xb48);
        assert_eq!(GEAR_RETRACTED, 1);
        assert_eq!(GEAR_DEPLOYED, 3);
    }

    #[test]
    fn the_trampoline_reads_the_caller_and_stores_the_gear_state() {
        let base = 0x1_5000_0000_usize;
        let code = trampoline().build(base).unwrap();

        assert_eq!(&code[0..5], &LOAD_CALLER, "the caller is read first");
        let hook = settle_walker as *const () as usize;
        assert!(code.windows(8).any(|window| window == hook.to_le_bytes()));
        assert!(code
            .windows(MOV_RCX_R14.len())
            .any(|window| window == MOV_RCX_R14));

        let tail = code.len() - 5;
        assert_eq!(&code[tail - STORE_GEAR.len()..tail], &STORE_GEAR);
        assert_eq!(code[tail], 0xe9);
        let displacement = i32::from_le_bytes(code[tail + 1..].try_into().unwrap()) as isize;
        assert_eq!(
            (base + tail + 5).wrapping_add_signed(displacement),
            CONTINUATION
        );
    }

    #[test]
    fn only_the_battle_spawners_are_settled() {
        for caller in BATTLE_SPAWNERS {
            assert!(battle_spawner(caller), "{caller:#x} is a battle spawner");
        }

        // `SomethingWithLevelSerias` sets ships up outside a battle and must keep vanilla behaviour.
        for caller in [0x1_402b_3e8d, 0x1_402b_e185, 0x1_402c_0757, 0x1_402c_23e7] {
            assert!(!battle_spawner(caller), "{caller:#x} must not be touched");
        }

        assert_eq!(BATTLE_SPAWNERS.len(), 6);
    }

    #[test]
    fn the_game_functions_are_the_documented_addresses() {
        // The `0x1_XXXX_XXXX` grouping must keep nine hex digits: `0x1_4048_fc0` is
        // `0x14048fc0`, not `0x140048fc0`, and a wrong entry point faults the game.
        assert_eq!(SNAP_BODY_TO_ANCHOR, 0x1401bcab0);
        assert_eq!(SET_BODY_POSITION, 0x1400521f0);
        assert_eq!(GET_ROOT_PART, 0x140048fc0);
        assert_eq!(GROUND_HEIGHT_AT, 0x1402ee0c0);
        assert_eq!(ORIENTED_SIZE, 0x140045700);
        assert_eq!(BODY_ARRAY, 0x143a33c90);
        assert_eq!(BODY_COUNT, 0x143a51150);
    }

    #[test]
    fn the_leg_logic_is_the_vanilla_one() {
        assert_eq!(LEG_LOGIC, 400);
        assert_eq!(JOINT_TYPE_REVOLUTE, 1);
        assert_eq!(JOINT_TYPE_STRUT, 0);
        assert_eq!(BODY_LOGIC + 8, BODY_LOGIC_STATE);
    }

    #[test]
    fn the_limit_fields_are_the_decompiled_ones() {
        // `Joint_CreateB2Joint` copies `Joint.angleEnable` (+0xf4) into the revolute def's
        // `enableLimit`, and `b2RevoluteJoint_Ctor` stores it at b2+0xac, where
        // `InitVelocityConstraints` tests it; min/max sit at +0xfc/+0x100.
        assert_eq!(JOINT_ANGLE_ENABLE, 0xf4);
        assert_eq!(B2_ENABLE_LIMIT, 0xac);
    }

    #[test]
    fn the_deployed_strut_stiffness_stays_in_the_state_machines_range() {
        // The shipped walker: mass 1.257e6, a 400-force leg part.
        let heavy = (1_257_000.0_f32 / (400.0 * 1000.0)).clamp(STRUT_HZ_MIN, STRUT_HZ_MAX);
        assert!((heavy - 3.1425).abs() < 0.001, "{heavy}");

        // A light hull with strong legs is capped at the stiff end.
        let light = (100_000.0_f32 / (3200.0 * 1000.0)).clamp(STRUT_HZ_MIN, STRUT_HZ_MAX);
        assert_eq!(light, STRUT_HZ_MIN);
        let strong = (90_000_000.0_f32 / (3200.0 * 1000.0)).clamp(STRUT_HZ_MIN, STRUT_HZ_MAX);
        assert_eq!(strong, STRUT_HZ_MAX);
    }

    #[test]
    fn a_world_pair_is_two_floats() {
        assert_eq!(std::mem::size_of::<Vec2>(), 8);
    }
}
