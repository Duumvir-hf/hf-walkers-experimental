//! The battle side: the player's walker walks left and right on the terrain.
//!
//! # Where the hook sits
//!
//! `!FrameFunc` runs `SomethingPreTask` (`0x140286e40`), then `SomethingPhysicTask`
//! (`0x140286380`), then `SomethingInputTask` (`0x14018dbf0`). The physics step is *before* the input
//! task, so the hook sits inside the physics task right after its "physics enabled" test, where the
//! frame's `b2World_Step` has not run yet: the ship is moved before the solver sees it, so the legs
//! and the terrain resolve in the same frame.
//!
//! The stolen instructions are the caller's two register spills, not the RIP-relative profiler load
//! before them: a RIP-relative instruction replayed from the trampoline page reads a wild address
//! (0.9.0 crashed the first battle at `ntdll` on exactly that).
//!
//! The player's profile is fetched with `Get_Profile_` (`0x140292a90`), the same call
//! `SomethingInputTask` uses to find the player's ships. Its profile link list (at `+0x48`, node at
//! `+8`, count `+0xa8`, at most four) names every player-controlled creature.
//!
//! The hook only reads the two lateral movement keys and moves the ship; the game's own input
//! handling is untouched, so the ship's normal controls keep working.
//!
//! # How the walker moves
//!
//! The move is a teleport of the ship's physics bodies, not a force: `safeSetBodyPosition`
//! (`0x1400521f0`, the same primitive as the ground spawn) writes both the body fields and the b2
//! transform, so the joint solver has nothing to fix on the next step. Only parts with their own b2
//! body are moved (the frame, legs, guns, engines); a mounted part follows its master by itself.
//!
//! `y` is re-derived every frame from the heightmap under the new `x`, measuring the ship's lowest
//! world point the way the spawn does, so a slope is followed exactly and the hull's roll is left to
//! the legs' own contact with the terrain. Velocities are never written: the ship gains no momentum.
//!
//! Movement is gated on the gear aggregate `creature + 0xb48 == 3` (deployed). A walker whose gear is
//! deploying, retracting or folded stays put, and only the player's own ship (`+0xbd4 == 0`) walks.

use std::{
    collections::HashMap,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::Mutex,
};

use patchy::{ReturnType, Trampoline};

use crate::{battle, mem, patches, snapshot};

/// Inside `SomethingPhysicTask`, right after its "physics enabled" test and its RIP-relative profiler
/// load, and before the body loops and `b2World_Step`.
pub(crate) const SITE: usize = 0x1_4028_639b;
/// `MOV [RAX+0x10], RBX` + `MOV [RAX+0x18], RBP` - the caller's register spills. Both are
/// position-independent, so they replay verbatim from the trampoline page.
pub(crate) const STOLEN: [u8; 8] = [0x48, 0x89, 0x58, 0x10, 0x48, 0x89, 0x68, 0x18];
pub(crate) const CONTINUATION: usize = 0x1_4028_63a3;

/// `Get_Profile_()` -> the active `Profile *`.
const GET_PROFILE: usize = 0x1_4029_2a90;

/// `Profile`: `Link[4]` at `+0x48` (stride `0x18`, the linked node at `+8`) and the player count at
/// `+0xa8`. Same layout `Player_SendThrustCommands` itself walks.
const PROFILE_LINKS: usize = 0x48;
const PROFILE_PLAYERS: usize = 0xa8;
const LINK_STRIDE: usize = 0x18;
const LINK_NODE: usize = 8;
const MAX_PLAYERS: usize = 4;

/// `Creature`: `ai_flag` (byte, `0` = the player flies it), the landing-gear aggregate, and the
/// bounding-box centre the camera and the AI read.
const CREATURE_AI: usize = 0xbd4;
const CREATURE_GEAR: usize = 0xb48;
const GEAR_DEPLOYED: i32 = 3;

/// `time_related_global_`, the frame step in seconds (0 while paused).
const FRAME_DT: usize = 0x1_403c_126c;
/// The longest step one frame may move the ship, so a hitch cannot teleport it across the level.
const MAX_DT: f32 = 0.1;

/// `IS_IN_ARCADE_BATTLE`, the stock byte every battle-only function tests.
const IN_ARCADE_BATTLE: usize = 0x1_47fc_6fb7;

/// The last verbose line per ship, so a walking ship does not flood the log.
static LAST_LOG: Mutex<Option<HashMap<usize, f64>>> = Mutex::new(None);

/// What one frame moved.
struct Step {
    from_x: f32,
    to_x: f32,
    dy: f32,
    bodies: usize,
}

/// The mid-function trampoline: run the hook, replay the register spills and resume.
pub(crate) fn trampoline() -> Trampoline {
    let mut trampoline = Trampoline::new();

    trampoline.preserved_call(walk_frame as *const (), &[], &[], ReturnType::None);
    trampoline.bytes(&STOLEN);
    trampoline.relative_jump(CONTINUATION);

    trampoline
}

/// Hook at [`SITE`]: walk every deployed player walker by this frame's step.
unsafe extern "C" fn walk_frame() {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let Some(config) = snapshot() else {
            return;
        };
        if !config.battle_walk || config.battle_speed <= 0.0 {
            return;
        }
        if !in_battle() {
            return;
        }

        let direction = crate::keys::walk_direction();
        if direction == 0 {
            return;
        }

        let Some(dt) = clamped_dt(raw_dt()) else {
            return;
        };
        let dx = step_x(direction, config.battle_speed, dt);

        let profile = active_profile();
        if profile == 0 {
            return;
        }

        for slot in 0..player_count(profile) {
            let Some(creature) = player_creature(profile, slot) else {
                continue;
            };
            if !player_controlled(creature) || !deployed(creature) {
                continue;
            }
            if patches::ship_is_walker(config, creature) != Some(true) {
                continue;
            }

            if let Some(step) = step(creature, dx, config.spawn_clearance) {
                if config.verbose_logging {
                    log_step(creature, &step);
                }
            }
        }
    }));
}

/// True while the game is in a real battle, where the ground and the bodies exist.
fn in_battle() -> bool {
    mem::readable(IN_ARCADE_BATTLE, 1) &&
        // SAFETY: the byte was just proved readable.
        unsafe { mem::read::<u8>(IN_ARCADE_BATTLE) } != 0
}

/// The frame step in seconds, or `0` when the game is paused.
fn raw_dt() -> f32 {
    if !mem::readable(FRAME_DT, 4) {
        return 0.0;
    }

    // SAFETY: the field was just proved readable.
    unsafe { mem::read_f32(FRAME_DT) }
}

/// The frame step a move may use: positive, finite and no longer than [`MAX_DT`].
fn clamped_dt(raw: f32) -> Option<f32> {
    (raw.is_finite() && raw > 0.0).then(|| raw.min(MAX_DT))
}

/// The x step for one frame: `direction` is `-1`, `0` or `+1`.
fn step_x(direction: i32, speed: f32, dt: f32) -> f32 {
    direction as f32 * speed * dt
}

/// The active profile, which owns the player's ship links; `0` when it is not up yet.
fn active_profile() -> usize {
    type GetProfile = unsafe extern "C" fn() -> usize;

    // SAFETY: the address is the game's own `Get_Profile_`, a getter of a live global.
    let get: GetProfile = unsafe { std::mem::transmute(GET_PROFILE) };
    // SAFETY: no arguments, no outputs; the game calls the same function every frame.
    unsafe { get() }
}

/// How many player slots the profile currently holds (`Player_SendThrustCommands`' own count).
fn player_count(profile: usize) -> usize {
    if !mem::readable(profile + PROFILE_PLAYERS, 4) {
        return 0;
    }

    // SAFETY: the count field was just proved readable.
    let count = unsafe { mem::read::<i32>(profile + PROFILE_PLAYERS) };
    (count.max(0) as usize).min(MAX_PLAYERS)
}

/// The creature linked to one of the profile's player slots.
fn player_creature(profile: usize, slot: usize) -> Option<usize> {
    let address = profile + PROFILE_LINKS + slot * LINK_STRIDE + LINK_NODE;
    if !mem::readable(address, 8) {
        return None;
    }

    // SAFETY: the link field was just proved readable.
    let creature = unsafe { mem::read::<usize>(address) };
    (creature != 0).then_some(creature)
}

/// True when the player flies this creature (`ai_flag == 0`), not an AI-driven player-side ally.
fn player_controlled(creature: usize) -> bool {
    mem::readable(creature + CREATURE_AI, 1) &&
        // SAFETY: the flag was just proved readable.
        unsafe { mem::read::<u8>(creature + CREATURE_AI) } == 0
}

/// True when the landing gear has finished deploying.
fn deployed(creature: usize) -> bool {
    mem::readable(creature + CREATURE_GEAR, 4) &&
        // SAFETY: the aggregate was just proved readable.
        unsafe { mem::read::<i32>(creature + CREATURE_GEAR) } == GEAR_DEPLOYED
}

/// Moves the whole ship by `dx` and re-derives `y` from the heightmap under the new x.
fn step(creature: usize, dx: f32, clearance: f32) -> Option<Step> {
    let hull = battle::root_position(creature)?;
    let to_x = hull.x + dx;
    let surface = battle::ground_at(to_x)?;
    let lowest = battle::lowest_point(creature)?;

    // y grows downwards, so the lowest world point must end up `clearance` above the surface.
    let dy = (surface - clearance) - lowest;
    if !to_x.is_finite() || !dy.is_finite() {
        return None;
    }

    let bodies = battle::shift_creature(creature, dx, dy);

    Some(Step {
        from_x: hull.x,
        to_x,
        dy,
        bodies,
    })
}

/// One line per ship per second (verbose only), so a ship that will not walk says why.
fn log_step(creature: usize, step: &Step) {
    let Some(now) = mem::game_clock() else {
        return;
    };

    let mut guard = LAST_LOG.lock().unwrap_or_else(|error| error.into_inner());
    let cache = guard.get_or_insert_with(HashMap::new);
    if let Some(last) = cache.get(&creature) {
        if now - last < 1.0 {
            return;
        }
    }
    if cache.len() > 1024 {
        cache.clear();
    }
    cache.insert(creature, now);
    drop(guard);

    log::info!(
        "hf_walkers: walker {creature:#x} walks x {:.1} -> {:.1} (dy {:.1}), {} body/bodies",
        step.from_x,
        step.to_x,
        step.dy,
        step.bodies
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hook_is_the_physics_task_and_steals_only_position_independent_bytes() {
        assert_eq!(SITE, 0x14028639b);
        assert_eq!(CONTINUATION, SITE + STOLEN.len());
        // MOV [RAX+0x10],RBX + MOV [RAX+0x18],RBP; neither uses RIP-relative addressing.
        assert_eq!(STOLEN, [0x48, 0x89, 0x58, 0x10, 0x48, 0x89, 0x68, 0x18]);
        // The ModRM byte of each mov must not be a RIP-relative form (mod 00, rm 101).
        for modrm in [STOLEN[2], STOLEN[6]] {
            assert_ne!(
                modrm & 0xc7,
                0x05,
                "a RIP-relative steal reads a wild address"
            );
        }
        assert_eq!(STOLEN[3], 0x10, "RAX + 0x10");
        assert_eq!(STOLEN[7], 0x18, "RAX + 0x18");
    }

    #[test]
    fn the_trampoline_replays_the_stolen_load_and_resumes() {
        let base = 0x1_5000_0000_usize;
        let code = trampoline().build(base).unwrap();

        // This site is mid-function with RSP 0 mod 16, so the callback needs no padding.
        assert_eq!(code[0], 0x50, "the preserved call saves RAX first");

        let hook = walk_frame as *const () as usize;
        assert!(code.windows(8).any(|window| window == hook.to_le_bytes()));

        let tail = code.len() - 5;
        assert_eq!(&code[tail - STOLEN.len()..tail], &STOLEN);
        assert_eq!(code[tail], 0xe9);

        let displacement = i32::from_le_bytes(code[tail + 1..].try_into().unwrap()) as isize;
        assert_eq!(
            (base + tail + 5).wrapping_add_signed(displacement),
            CONTINUATION
        );
    }

    #[test]
    fn the_walk_gates_are_the_documented_fields() {
        assert_eq!(GET_PROFILE, 0x140292a90);
        assert_eq!(FRAME_DT, 0x1403c126c);
        assert_eq!(IN_ARCADE_BATTLE, 0x147fc6fb7);
        assert_eq!(PROFILE_LINKS, 0x48);
        assert_eq!(PROFILE_PLAYERS, 0xa8);
        assert_eq!(LINK_STRIDE, 0x18);
        assert_eq!(LINK_NODE, 8);
        assert_eq!(CREATURE_AI, 0xbd4);
        assert_eq!(CREATURE_GEAR, 0xb48);
        assert_eq!(GEAR_DEPLOYED, 3);
    }

    #[test]
    fn a_frame_step_is_positive_and_bounded() {
        assert_eq!(clamped_dt(0.0), None, "paused frames do not walk");
        assert_eq!(clamped_dt(-0.5), None);
        assert_eq!(clamped_dt(f32::NAN), None);
        assert_eq!(clamped_dt(f32::INFINITY), None);

        let sixty = clamped_dt(1.0 / 60.0).unwrap();
        assert!((sixty - 1.0 / 60.0).abs() < 1e-6);
        assert_eq!(clamped_dt(5.0), Some(MAX_DT), "a hitch cannot teleport");
    }

    #[test]
    fn the_step_follows_the_speed_and_the_direction() {
        let dx = step_x(1, 60.0, 1.0 / 60.0);
        assert!((dx - 1.0).abs() < 1e-6);
        let dx = step_x(-1, 60.0, 1.0 / 60.0);
        assert!((dx + 1.0).abs() < 1e-6);
        assert_eq!(step_x(0, 60.0, 1.0 / 60.0), 0.0);
        assert_eq!(step_x(1, 0.0, 1.0 / 60.0), 0.0);
    }
}
