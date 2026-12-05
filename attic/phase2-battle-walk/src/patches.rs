//! The hooks: one inside `Creature_CalculateStats` (`0x14007fcf0`) for the walk itself, and two
//! inside `UpdateStrategicFleet` (`0x140111ff0`) that keep a walker fleet on the ground and moving.
//!
//! # Where the numbers come from
//!
//! The game rebuilds a ship's strategic-map figures every frame.
//! By the time it reaches `0x14008055c` it has finished the per-part loop, so the ship mass
//! (`+0x15b8`), the fuel need (`+0x1648`) and the two map-thrust banks (`+0x1674`, `+0x167c`) are
//! final, and it is about to derive:
//!
//! ```text
//! 0x140080443  XMM4 = mass (+0x15b8)
//! 0x1400804cb  XMM4 *= 9.82
//! 0x14008055c  XMM1 = +0x167c            <- the hook replaces this load
//! 0x140080564  XMM0 = +0x1674
//! 0x14008056f  XMM2 = XMM0 + XMM1
//! 0x140080573  XMM2 /= XMM4              map TWR -> +0x160c
//! 0x14008058f/0x140080592                 zeroed when either bank is below 1.0
//! 0x140080699  powf(TWR - 1, 0.5) x 50   map speed m/s -> +0x1614
//! ```
//!
//! So writing both banks at the hook makes the stock formula show exactly the wanted speed, and the
//! ship card, the fleet speed, the range arcs and the AI all stay on vanilla code.
//!
//! # The walker model
//!
//! See `legs.rs`: the ceiling comes from the slowest leg type, the capacity from
//! `m_mdl_leg_force` against the ship mass, and the two are combined into one speed.
//! The engine check is the part category bit `0x100`; a ship with any engine part is not a walker and
//! keeps vanilla behaviour.
//!
//! # The fleet side
//!
//! `m_altitude` (`+0x168`) is the fleet's map height, and it is the whole "flying" state: the
//! detection horizon, the fuel burn, the engine audio and the takeoff state all key off it.
//! A fleet that is at `0` is landed, so the mod only has to stop the fleet from being ordered up.
//! That happens at [`HOLD_SITE`], the frame's single read of `m_altitude_need`: one hook answers every
//! writer of a climb request (the map click handler, `Escadra_ApplyMapModeFields` and the fleet's own
//! route logic).
//! [`allow_ground_movement`] then lets the landed fleet keep walking, and [`keep_walker_moving`] puts
//! the walk speed back after the stock travel-speed store multiplied it by `altitude / 9000`.

use std::{
    collections::HashMap,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::Mutex,
};

use patchy::{Condition, ReturnType, Trampoline};

use crate::{
    config::LegRule,
    legs::{self, LegFacts, WalkerInputs},
    mem, snapshot,
};

/// `MOVSS XMM4, dword ptr [RSI + 0x15b8]` inside `Creature_CalculateStats`.
///
/// It sits just after the per-part loop (so mass, fuel need and the battle thrust sums are final)
/// and before the battle TWR is derived at `0x1400804d3` and the map TWR at `0x14008055c`.
pub(crate) const SITE: usize = 0x1_4008_0443;
pub(crate) const STOLEN: [u8; 8] = [0xf3, 0x0f, 0x10, 0xa6, 0xb8, 0x15, 0x00, 0x00];
pub(crate) const CONTINUATION: usize = 0x1_4008_044b;

/// `MOVSS XMM0, dword ptr [RSI + 0x368]` in `UpdateStrategicFleet` (`0x140111ff0`).
///
/// `+0x368` is `m_altitude_need`, the altitude a fleet has been told to fly at.
/// The load sits inside the frame's climb/land state machine: from here the function picks the
/// frame's vertical step, decides whether this is a takeoff or a landing, and finally stores
/// `m_altitude` (`+0x168`).
///
/// Clearing a walker fleet's need **before** the load is the single choke point for "a walker does
/// not fly", because every climb request arrives earlier in the frame:
///
/// ```text
/// !ClickFunc                     target = 9000 in six blocks            (0x14013261c .. 0x140133be5)
/// Escadra_ApplyMapModeFields     altitude = need = 9000                 (0x1400f938e/0x1400f9398)
/// UpdateStrategicFleet           route logic stores the cruise altitude  (0x140112d90)
/// ```
///
/// With the need at `0` the stock machine sees a fleet that is already where it wants to be, so it
/// takes no climb step and never enters the takeoff branch.
/// That matters beyond the altitude: the takeoff branch is also what plays the ignition, resets the
/// thrust slider and clears every missile's map state, none of which a walker should repeat on each
/// order.
pub(crate) const HOLD_SITE: usize = 0x1_4011_2dfe;
pub(crate) const HOLD_STOLEN: [u8; 8] = [0xf3, 0x0f, 0x10, 0x86, 0x68, 0x03, 0x00, 0x00];
pub(crate) const HOLD_CONTINUATION: usize = 0x1_4011_2e06;

/// `JZ 0x140113b10` in `UpdateStrategicFleet`: a fleet whose altitude is 0 skips the whole movement
/// block, so a permanently landed walker is also permanently parked.
///
/// The trampoline asks [`allow_ground_movement`] instead: walker fleets always take the movement
/// block, everything else keeps the stock altitude test.
pub(crate) const GATE_SITE: usize = 0x1_4011_353d;
pub(crate) const GATE_STOLEN: [u8; 6] = [0x0f, 0x84, 0xcd, 0x05, 0x00, 0x00];
/// The movement block just after the jump, and the landed branch the jump skips to.
pub(crate) const GATE_MOVEMENT: usize = 0x1_4011_3543;
pub(crate) const GATE_LANDED: usize = 0x1_4011_3b10;

/// `CVTSS2SD XMM0, XMM9` right after the travel-speed store in `Escadra_RecalculateAggregateStats`
/// (`0x14011b450`).
///
/// That function ends with two stores to the travel speed (`+0x158`):
///
/// ```text
/// 14011b8a7  MOVSS [RSI+0x158], XMM7   ... * m_velocity_coef (+0x464)
/// 14011b9c9  MOVSS [RSI+0x158], XMM0   * pow(clamp(altitude / 9000, 0, 1), 1/3)
/// 14011b9d1  XORPS XMM0, XMM0
/// 14011b9d4  CVTSS2SD XMM0, XMM9       5 bytes stolen <- patched
/// ```
///
/// The cube-root altitude factor is 0 for a fleet on the ground, so a grounded walker would have no
/// travel speed at all and would never move.
/// The hook runs after the last store and puts `slowest member speed x throttle` back, which drops
/// only the altitude term: the map speed lever (`m_velocity_coef`) keeps working.
pub(crate) const SPEED_SITE: usize = 0x1_4011_b9d4;
pub(crate) const SPEED_STOLEN: [u8; 5] = [0xf3, 0x41, 0x0f, 0x5a, 0xc1];
pub(crate) const SPEED_CONTINUATION: usize = 0x1_4011_b9d9;

/// `LEA RDX, [0x1403562a8]` at the fleet's ambient-loop call in `UpdateStrategicFleet`.///
/// Every fleet plays a looping `turbine_01` while it is on the map; the name is this literal, and the
/// call two instructions later is the only *fleet* one in the build (the other `turbine_01` xref is
/// `Sound_UpdateCombatRocketNoises`).
/// A walker fleet gets the configured `walk_sound` instead, so the walking loop is the game's own
/// record: same channel, same volume ramp (`ship+0x640`), same pitch (`ship+0x644`).
///
/// The replaced instruction is RIP-relative, so the trampoline cannot replay it: it always writes
/// `RDX` itself, which is also what the trap in the workspace notes demands of an argument store.
pub(crate) const AMBIENT_SITE: usize = 0x1_4011_4cf0;
pub(crate) const AMBIENT_STOLEN: [u8; 7] = [0x48, 0x8d, 0x15, 0xb1, 0x15, 0x24, 0x00];
pub(crate) const AMBIENT_CONTINUATION: usize = 0x1_4011_4cf7;
/// What that `LEA` points at: the `"turbine_01"` name.
pub(crate) const TURBINE_NAME: usize = 0x1_4035_62a8;

/// `LEA RAX,[R12+0x644]` + `MOVSS [RAX], XMM0` right before the ambient-loop call.
///
/// Those two instructions set the live pitch scale of the fleet's ambient loop (`map ship + 0x644`), and
/// the block recomputes it every frame as `clamp(some speed / 14000, 0.1, 1.0)`.
/// A fleet on the ground therefore plays its loop at 0.1, a ten times slowed sample that is barely
/// audible; a walker's walking loop gets the configured `walk_sound_pitch` instead.
///
/// Both instructions are register-relative, so they replay verbatim. Twelve bytes are stolen because
/// patchy needs at least five for a detour; the first attempt took only the four-byte store and was
/// silently refused ("patch requires at least 5 source bytes"), which is why the pitch never changed.
pub(crate) const PITCH_SITE: usize = 0x1_4011_4c9a;
pub(crate) const PITCH_STOLEN: [u8; 12] = [
    0x49, 0x8d, 0x84, 0x24, 0x44, 0x06, 0x00, 0x00, // LEA RAX, [R12+0x644]
    0xf3, 0x0f, 0x11, 0x00, // MOVSS [RAX], XMM0
];
pub(crate) const PITCH_CONTINUATION: usize = 0x1_4011_4ca6;

/// `MOVAPS XMM3, XMM14` + `MOV R8, R12` right before the loop's `playSFXSound_` call.
///
/// `XMM3` is the ambient loop's **base volume**, and `XMM14` was loaded from `[0x140354834]` (`40.0`) at
/// `0x140114aff`, so the vanilla value can be read from that constant instead of hard-coded.
/// The fade pointer (`map ship + 0x640`) is multiplied into it every frame by the sound layer, so the base
/// volume is the only level the mod can raise.
///
/// Seven bytes are stolen (patchy needs five) and both instructions are register-relative.
pub(crate) const VOLUME_SITE: usize = 0x1_4011_4ce9;
pub(crate) const VOLUME_STOLEN: [u8; 7] = [
    0x41, 0x0f, 0x28, 0xde, // MOVAPS XMM3, XMM14
    0x4d, 0x8b, 0xc4, // MOV R8, R12
];
pub(crate) const VOLUME_CONTINUATION: usize = 0x1_4011_4cf0;
/// `40.0`, the constant `XMM14` is loaded from for this call.
pub(crate) const AMBIENT_VOLUME: usize = 0x1_4035_4834;

/// `JBE 0x140112f28` in `UpdateStrategicFleet`: a fleet on the ground that needs no altitude change
/// leaves the whole fuel-burn block.
///
/// The state machine reaches this test with `m_altitude == 0`, so the burned-fuel rule for a landed
/// fleet is "only when it is climbing"; a walker's altitude need is cleared, so it never burns.
/// The trampoline keeps the stock condition (`XMM7`, the frame's vertical step, above zero) and sends
/// a **moving walker** to the flying burn path at [`FUEL_BURN`] instead.
///
/// ```text
/// 140112e6c  COMISS XMM7, XMM9         the vertical step against 0
/// 140112e70  0f 86 b2 00 00 00         JBE 0x140112f28   <- patched
/// 140112e76  UCOMISS XMM8, XMM9        frame dt; the burn at 0x140112efd multiplies it by +0x4b0
/// ```
pub(crate) const FUEL_SITE: usize = 0x1_4011_2e70;
pub(crate) const FUEL_STOLEN: [u8; 6] = [0x0f, 0x86, 0xb2, 0x00, 0x00, 0x00];
/// The stock "no burn" destination and the burn path a walker is sent to.
pub(crate) const FUEL_SKIP: usize = 0x1_4011_2f28;
pub(crate) const FUEL_BURN: usize = 0x1_4011_2e76;

/// `MOV RCX, RSI`. The fleet sits in `RSI` at the takeoff site and the ship in `RSI` at the stats site.
const MOV_RCX_RSI: [u8; 3] = [0x48, 0x8b, 0xce];

/// `MOV RCX, RSI` РІР‚вЂќ the ship is in `RSI` at the site, the hook wants it in `RCX`.
/// `SUB RSP, 8`, kept only to document why the trampolines do not use it.
#[cfg(test)]
const SUB_RSP_8: [u8; 4] = [0x48, 0x83, 0xec, 0x08];

/// `Stats *GetStats(int index)`.
const GET_STATS: usize = 0x1_4028_1e00;
/// The game's own `9.82`, used as the TWR divisor.
const GRAVITY: usize = 0x1_4035_480c;

/// `Body` stats index and health fields.
const PART_STATS_INDEX: usize = 0x188;
const PART_HEALTH: usize = 0x2c8;
const PART_HEALTH_MAX: usize = 0x2cc;
/// The ship's part list (`CVec<Link>`: begin, end, stride `0x18`, part at `+8`).
const CREATURE_PARTS_BEGIN: usize = 0x1330;
pub(crate) const CREATURE_PARTS_END: usize = 0x1338;
const PART_LINK_STRIDE: usize = 0x18;
const PART_IN_LINK: usize = 8;
const MAX_PARTS: usize = 4096;

/// `Stats` fields.
const STATS_CATEGORY: usize = 0xb0;
const STATS_FUEL_NEED: usize = 0xd0;
pub(crate) const STATS_LEG_FORCE: usize = 0x104;
/// `m_category` bits: engine and leg.
const CATEGORY_ENGINE: u32 = 0x100;
const CATEGORY_LEG: u32 = 0x2000;

/// Ship accumulators.
pub(crate) const CREATURE_MASS: usize = 0x15b8;
/// Battle thrust sums (they feed the battle TWR the game derives, and the squad-list filter).
const CREATURE_BATTLE_BANK_1: usize = 0x1664;
const CREATURE_BATTLE_BANK_2: usize = 0x1668;
const CREATURE_THRUST_BANK_1: usize = 0x1674;
const CREATURE_THRUST_BANK_1_CLEAN: usize = 0x1678;
const CREATURE_THRUST_BANK_2: usize = 0x167c;
const CREATURE_THRUST_BANK_2_CLEAN: usize = 0x1680;
const CREATURE_FUEL_NEED: usize = 0x1648;
const CREATURE_FUEL_NEED_PERK: usize = 0x1650;

/// The last verbose line per ship, so a walker does not flood the log.
static LAST_LOG: Mutex<Option<HashMap<usize, f32>>> = Mutex::new(None);

/// One leg found on the ship, before its dependency is resolved.
struct PendingLeg {
    oid: &'static str,
    declared_kmh: f32,
    declared_force: f32,
    fuel_need: f32,
    damage: f32,
    rule: &'static LegRule,
}

/// A mid-function trampoline: solve the walker, replay the load, resume.
pub(crate) fn stats_trampoline() -> Trampoline {
    let mut trampoline = Trampoline::new();
    trampoline.preserved_call(
        solve_walker as *const (),
        &MOV_RCX_RSI,
        &[],
        ReturnType::None,
    );
    trampoline.bytes(&STOLEN);
    trampoline.relative_jump(CONTINUATION);
    trampoline
}

/// Hook at [`SITE`]: replace a walker's map thrust with the walk it can actually manage.
unsafe extern "C" fn solve_walker(creature: *mut u8) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let Some(config) = snapshot() else {
            return;
        };

        let creature = creature as usize;
        if creature == 0 || !mem::readable(creature, CREATURE_PARTS_END + 8) {
            return;
        }

        let dependency_names = config.dependency_names();
        let mut present = vec![false; dependency_names.len()];
        let mut pending: Vec<PendingLeg> = Vec::new();
        let mut has_engine = false;

        walk_parts(creature, &mut |part| {
            let Some(stats) = stats_of_part(part) else {
                return;
            };

            // SAFETY: the Stats record is a live game object.
            let category = unsafe { mem::read::<u32>(stats + STATS_CATEGORY) };
            let oid = mem::oid(part);

            // A configured battle engine is an engine that must not make the ship a flyer.
            let battle_engine = oid.is_some_and(|oid| config.is_battle_engine(oid));
            if category & CATEGORY_ENGINE != 0 && !battle_engine {
                has_engine = true;
            }

            let Some(oid) = oid else {
                return;
            };

            for (index, name) in dependency_names.iter().enumerate() {
                if !present[index] && legs::matches(oid, name) {
                    present[index] = true;
                }
            }

            if battle_engine || category & CATEGORY_LEG == 0 {
                return;
            }
            let Some(rule) = lookup_leg(config, oid) else {
                return;
            };

            let declared_kmh = rule.top_speed_kmh;
            // SAFETY: the Stats record is a live game object.
            let declared_force = unsafe { mem::read_f32(stats + STATS_LEG_FORCE) };
            // SAFETY: the same Stats record.
            let fuel_need = unsafe { mem::read_f32(stats + STATS_FUEL_NEED) };

            pending.push(PendingLeg {
                oid,
                declared_kmh,
                declared_force,
                fuel_need,
                damage: damage_scale(part),
                rule,
            });
        });

        // A ship with an engine is not a walker; its legs stay landing gear.
        if has_engine || pending.is_empty() {
            return;
        }

        let counts = summarise(&pending);
        let facts: Vec<LegFacts> = pending
            .iter()
            .map(|leg| {
                let (dependency_present, top_speed, capacity, fuel) =
                    match leg.rule.dependency.as_ref() {
                        Some(dependency) => {
                            let index = dependency_names
                                .binary_search_by(|probe| probe.cmp(&dependency.part.as_str()));
                            let present = index.map(|index| present[index]).unwrap_or(false);
                            (
                                present,
                                dependency.top_speed_multiplier,
                                dependency.capacity_multiplier,
                                dependency.fuel_multiplier,
                            )
                        }
                        None => (true, 1.0, 1.0, 1.0),
                    };

                legs::leg_facts(
                    leg.declared_kmh,
                    leg.declared_force,
                    leg.fuel_need,
                    leg.damage,
                    dependency_present,
                    top_speed,
                    capacity,
                    fuel,
                )
            })
            .collect();

        // SAFETY: the Creature header is readable and the mass field is final at this point.
        let mass = unsafe { mem::read_f32(creature + CREATURE_MASS) };
        // SAFETY: the gravity constant is a read-only global.
        let gravity = unsafe { mem::read_f32(GRAVITY) };

        let inputs = WalkerInputs {
            legs: facts,
            mass,
            gravity,
            mass_per_leg_force: config.mass_per_leg_force,
            capacity_exponent: config.capacity_exponent,
        };
        let Some(output) = legs::solve(&inputs) else {
            return;
        };

        write_map_thrust(creature, output.bank_thrust);
        add_battle_thrust(creature, output.bank_thrust * 2.0);
        if output.fuel_extra != 0.0 {
            add_fuel_need(creature, output.fuel_extra);
        }

        if config.verbose_logging {
            // SAFETY: the Creature header is readable and the fuel need was just updated.
            let need = unsafe { mem::read_f64(creature + CREATURE_FUEL_NEED) } as f32;
            log_walker(creature, mass, need, &counts, &output);
        }
    }));
}

/// The fleet's ship list: `+0x100` points at the list sentinel, each node's data is at `+0x10`, and
/// the next node is the node's first pointer.
const FLEET_SHIPS: usize = 0x100;
const FLEET_NODE_DATA: usize = 0x10;
/// `m_altitude` and `m_altitude_need`, metres (`f32`).
const FLEET_ALTITUDE: usize = 0x168;
const FLEET_ALTITUDE_TARGET: usize = 0x368;
/// `m_velocity_coef` (the map throttle, written by the thrust slider) with the name the game gives it.
const FLEET_VELOCITY_COEF: usize = 0x464;
/// The fleet's map position, its route target, the travel speed and the slowest member's speed.
const FLEET_POSITION: usize = 0x150;
const FLEET_ROUTE_TARGET: usize = 0x2d0;
const FLEET_TRAVEL_SPEED: usize = 0x158;
const FLEET_MIN_MEMBER_SPEED: usize = 0x494;
/// The fleet's fuel (`Escadra_RecalculateAggregateStats` sums the ships' `m_tele_fuel_total` there) and
/// its two need aggregates, all `f64`: `+0x4a8` scales by the slowest member's speed, `+0x4b0` by the
/// 25 m/s floor, and the map burn is `dt * +0x4b0`.
const FLEET_FUEL: usize = 0x498;
const FLEET_NEED: usize = 0x4a8;
const FLEET_BURN_NEED: usize = 0x4b0;
/// `m_engines_on`, a byte.
const FLEET_ENGINES_ON: usize = 0x461;
/// The global holding the player's own fleet (`PLAYER_ESCADRA_`).
const PLAYER_FLEET: usize = 0x1_43a_13eb0;
/// `Creature *GetPropertyLinkedObject(Property *)`.
const GET_LINKED_OBJECT: usize = 0x1_4021_b070;

/// What a fleet is made of, which decides both altitude and movement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FleetKind {
    /// No walker at all: vanilla behaviour.
    NoWalker,
    /// Every ship is a walker: the fleet walks.
    AllWalkers,
    /// Walkers and flying ships together: the fleet is inert (user decision 2026-12-05).
    Mixed,
}

impl FleetKind {
    /// Any walker at all keeps the fleet on the ground, mixed included, so it cannot hover.
    pub(crate) fn grounds(self) -> bool {
        self != Self::NoWalker
    }

    /// Only a fleet that is walkers all the way down may leave the landed branch and walk.
    ///
    /// A mixed fleet keeps vanilla's landed behaviour, so it neither takes off nor walks and burns no
    /// fuel for the flying ships it carries.
    pub(crate) fn may_walk(self) -> bool {
        self == Self::AllWalkers
    }
}

/// Classifies a fleet by how many of its ships are walkers.
fn classify(ships: usize, walkers: usize) -> FleetKind {
    if walkers == 0 {
        FleetKind::NoWalker
    } else if walkers >= ships {
        FleetKind::AllWalkers
    } else {
        FleetKind::Mixed
    }
}

/// A fleet's classification, refreshed once per second instead of every frame.
static FLEET_CACHE: Mutex<Option<HashMap<usize, (f32, FleetKind)>>> = Mutex::new(None);

/// A mid-function trampoline: clear a walker's altitude need, replay the load, resume.
pub(crate) fn hold_trampoline() -> Trampoline {
    let mut trampoline = Trampoline::new();
    trampoline.preserved_call(
        hold_walker_grounded as *const (),
        &MOV_RCX_RSI,
        &[],
        ReturnType::None,
    );
    trampoline.bytes(&HOLD_STOLEN);
    trampoline.relative_jump(HOLD_CONTINUATION);
    trampoline
}

/// Hook at [`HOLD_SITE`]: a walker fleet never wants altitude.
///
/// The load is replayed after the hook, so it reads the `0` this writes.
unsafe extern "C" fn hold_walker_grounded(fleet: *mut u8) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let Some(config) = snapshot() else {
            return;
        };

        let fleet = fleet as usize;
        if fleet == 0
            || !mem::readable(
                fleet + FLEET_ALTITUDE,
                FLEET_VELOCITY_COEF + 4 - FLEET_ALTITUDE,
            )
        {
            return;
        }
        let kind = fleet_kind(config, fleet);
        if !kind.grounds() {
            return;
        }

        // SAFETY: both fields were just proved readable and belong to a live fleet.
        let (altitude, wanted) = unsafe {
            (
                mem::read_f32(fleet + FLEET_ALTITUDE),
                mem::read_f32(fleet + FLEET_ALTITUDE_TARGET),
            )
        };
        // SAFETY: the route target sits inside the block proved readable above.
        let target = unsafe {
            (
                mem::read_f32(fleet + FLEET_ROUTE_TARGET),
                mem::read_f32(fleet + FLEET_ROUTE_TARGET + 4),
            )
        };

        // An order is either a climb request while the fleet is on the ground (the frame vanilla would
        // take off) or a new map route. The takeoff branch is what starts a walk at full throttle and
        // plays the ignition, so a walker takes both parts from here instead.
        let climb_requested = wanted > 0.0 && altitude == 0.0;
        if climb_requested || route_changed(fleet, target) {
            if config.verbose_logging {
                log_order(
                    config,
                    fleet,
                    climb_requested,
                    wanted,
                    altitude,
                    target,
                    kind,
                );
            }

            // A mixed fleet may not move, so it must not acknowledge the order either.
            if !kind.may_walk() {
                return;
            }

            // Vanilla's own order block pushes the throttle to full *only when it sits at zero*
            // (`0x140132635`), so a lever the player has moved is left alone.
            // SAFETY: the fleet was just proved readable; `m_velocity_coef` is a live field.
            let throttle = unsafe { mem::read_f32(fleet + FLEET_VELOCITY_COEF) };
            if throttle == 0.0 {
                // SAFETY: the same live field.
                unsafe { mem::write_f32(fleet + FLEET_VELOCITY_COEF, 1.0) };
            }

            // SAFETY: the same live fleet.
            if fleet == player_fleet() {
                crate::sound::fleet_started(config, fleet);
            }
        }

        // SAFETY: the same live field; this is what the load below reads.
        unsafe { mem::write_f32(fleet + FLEET_ALTITUDE_TARGET, 0.0) };
    }));
}

/// The last route target seen per fleet, so a new order is recognised by its new destination.
static FLEET_TARGET: Mutex<Option<HashMap<usize, (f32, f32)>>> = Mutex::new(None);

/// The last time an order was logged per fleet, so a route that moves every frame cannot flood the log.
static ORDER_LOG: Mutex<Option<HashMap<usize, f32>>> = Mutex::new(None);

/// One "ordered" line per fleet per second.
fn log_order(
    _config: &'static crate::config::Config,
    fleet: usize,
    climb: bool,
    wanted: f32,
    altitude: f32,
    target: (f32, f32),
    kind: FleetKind,
) {
    let now = mem::clock();
    let mut guard = ORDER_LOG.lock().unwrap_or_else(|error| error.into_inner());
    let cache = guard.get_or_insert_with(HashMap::new);
    if let (Some(now), Some(last)) = (now, cache.get(&fleet)) {
        if now - last < 1.0 {
            return;
        }
    }
    if cache.len() > 1024 {
        cache.clear();
    }
    cache.insert(fleet, now.unwrap_or(0.0));
    drop(guard);

    log::info!(
        "hf_walkers: fleet {fleet:#x} ordered ({}): need {wanted:.1}, altitude {altitude:.1}, \
         target ({:.1}, {:.1}){}",
        if climb { "climb" } else { "route" },
        target.0,
        target.1,
        match kind {
            FleetKind::Mixed => " - mixed fleet, walkers plus flyers, so it will not move",
            _ => "",
        }
    );
}

/// True when `target` differs from the route that was already recorded for this fleet.
///
/// The first sight of a fleet is not an order: loading a save must not play a start sound or touch the
/// throttle.
fn route_changed(fleet: usize, target: (f32, f32)) -> bool {
    let mut guard = FLEET_TARGET
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let cache = guard.get_or_insert_with(HashMap::new);

    let previous = cache.get(&fleet).copied();
    if cache.len() > 1024 {
        cache.clear();
    }
    cache.insert(fleet, target);

    matches!(previous, Some(previous) if previous != target)
}

/// The player's own fleet, or `0` when the global is not up yet.
pub(crate) fn player_fleet() -> usize {
    if !mem::readable(PLAYER_FLEET, 8) {
        return 0;
    }

    // SAFETY: the global was just proved readable; it holds the fleet pointer.
    unsafe { mem::read::<usize>(PLAYER_FLEET) }
}

/// The fleet's map position (`+0x150`, a `Vec2`) and its throttle (`m_velocity_coef`, `+0x464`), or
/// `None` when the fleet cannot be read.
///
/// The shared motion tracker (`motion.rs`) compares the position from one frame to the next, which is
/// the only signal that really says "the fleet is walking": the travel speed (`+0x158`) stays at
/// `slowest member speed x throttle` even after the fleet has arrived and stopped, and the route
/// target can sit a waypoint ahead.
pub(crate) fn fleet_walk_state(fleet: usize) -> Option<((f32, f32), f32)> {
    if fleet == 0
        || !mem::readable(
            fleet + FLEET_POSITION,
            FLEET_VELOCITY_COEF + 4 - FLEET_POSITION,
        )
    {
        return None;
    }

    // SAFETY: the fields were just proved readable and belong to a live fleet.
    Some(unsafe {
        (
            (
                mem::read_f32(fleet + FLEET_POSITION),
                mem::read_f32(fleet + FLEET_POSITION + 4),
            ),
            mem::read_f32(fleet + FLEET_VELOCITY_COEF),
        )
    })
}

/// A trampoline around the ambient base volume: the two stock instructions run, then a walker fleet's
/// volume multiplier is applied.
pub(crate) fn volume_trampoline() -> Trampoline {
    let mut trampoline = Trampoline::new();
    trampoline.bytes(&VOLUME_STOLEN);
    trampoline.preserved_call(scale_walk_volume as *const (), &[], &[], ReturnType::Xmm0);
    // MOVAPS XMM3, XMM0 -- the base-volume argument of the loop's playSFXSound_ call.
    trampoline.bytes(&[0x0f, 0x28, 0xd8]);
    trampoline.relative_jump(VOLUME_CONTINUATION);
    trampoline
}

/// Hook at [`VOLUME_SITE`]: the base volume the ambient loop starts with.
///
/// Returns vanilla's own `40.0` for every fleet, times `walk_sound_volume` for an all-walker fleet.
unsafe extern "C" fn scale_walk_volume() -> f32 {
    catch_unwind(AssertUnwindSafe(|| {
        let vanilla = if mem::readable(AMBIENT_VOLUME, 4) {
            // SAFETY: the constant was just proved readable.
            unsafe { mem::read_f32(AMBIENT_VOLUME) }
        } else {
            40.0
        };
        let Some(config) = snapshot() else {
            return vanilla;
        };

        let fleet = player_fleet();
        if fleet == 0 || !fleet_kind(config, fleet).may_walk() {
            return vanilla;
        }

        vanilla * config.walk_sound_volume
    }))
    .unwrap_or(40.0)
}

/// A trampoline around the ambient pitch: replay the two stock instructions (which set `RAX` to the
/// pitch field and store the vanilla value), then let the hook overwrite it for a walker fleet.
pub(crate) fn pitch_trampoline() -> Trampoline {
    let mut trampoline = Trampoline::new();
    trampoline.bytes(&PITCH_STOLEN);
    trampoline.preserved_call(
        fix_walk_pitch as *const (),
        // MOV RCX, RAX -- after the replay RAX is the pitch field's address.
        &[0x48, 0x89, 0xc1],
        &[],
        ReturnType::None,
    );
    trampoline.relative_jump(PITCH_CONTINUATION);
    trampoline
}

/// Hook at [`PITCH_SITE`]: a walker's ambient loop plays at its configured pitch.
///
/// Only the player's own fleet reaches this block, and only an all-walker fleet is touched.
unsafe extern "C" fn fix_walk_pitch(target: *mut u8) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let Some(config) = snapshot() else {
            return;
        };

        let target = target as usize;
        if target == 0 || !mem::readable(target, 4) {
            return;
        }
        let fleet = player_fleet();
        if fleet == 0 || !fleet_kind(config, fleet).may_walk() {
            return;
        }

        // SAFETY: the field was just proved readable; it is the loop's live pitch scale.
        unsafe { mem::write_f32(target, config.walk_sound_pitch) };

        // This store is hit every frame, unlike the loop's volume call below it (that whole tail is
        // skipped while the volume is not being raised, `0x140114cae`), so it drives the walk cycle.
        crate::sound::cycle_tick(config, fleet);
    }));
}

/// A trampoline around the ambient-loop name: the hook picks the sample, then `RDX` is written and the
/// call it belongs to runs untouched.
pub(crate) fn ambient_trampoline() -> Trampoline {
    let mut trampoline = Trampoline::new();
    trampoline.preserved_call(
        crate::sound::ambient_name as *const (),
        &[],
        &[],
        ReturnType::Rax,
    );
    // MOV RDX, RAX -- the name argument of the call the replaced `LEA` belonged to.
    trampoline.bytes(&[0x48, 0x89, 0xc2]);
    trampoline.relative_jump(AMBIENT_CONTINUATION);
    trampoline
}

/// A mid-function trampoline: keep a walker fleet moving at its walk speed, then let the stock code
/// continue with the untouched registers.
pub(crate) fn speed_trampoline() -> Trampoline {
    let mut trampoline = Trampoline::new();
    trampoline.preserved_call(
        keep_walker_moving as *const (),
        &MOV_RCX_RSI,
        &[],
        ReturnType::None,
    );
    trampoline.bytes(&SPEED_STOLEN);
    trampoline.relative_jump(SPEED_CONTINUATION);
    trampoline
}

/// Hook at [`SPEED_SITE`]: a grounded walker fleet still travels at its walk speed.
///
/// The stock store multiplied the speed by the cube root of `altitude / 9000`, which is 0 on the
/// ground. The map throttle (`+0x464`) is kept, so the speed lever and the fuel burn stay vanilla.
unsafe extern "C" fn keep_walker_moving(fleet: *mut u8) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let Some(config) = snapshot() else {
            return;
        };

        let fleet = fleet as usize;
        if fleet == 0
            || !mem::readable(
                fleet + FLEET_TRAVEL_SPEED,
                FLEET_MIN_MEMBER_SPEED + 4 - FLEET_TRAVEL_SPEED,
            )
        {
            return;
        }
        if !fleet_kind(config, fleet).grounds() {
            return;
        }

        // SAFETY: the fields were just proved readable and belong to a live fleet.
        let (slowest, throttle) = unsafe {
            (
                mem::read_f32(fleet + FLEET_MIN_MEMBER_SPEED),
                mem::read_f32(fleet + FLEET_VELOCITY_COEF),
            )
        };

        // SAFETY: the same live fleet; this is the field the movement block reads.
        unsafe { mem::write_f32(fleet + FLEET_TRAVEL_SPEED, slowest * throttle) };
    }));
}

/// A trampoline around the landed fuel gate.
///
/// It reproduces the replaced jump first (`XMM9` is the block's zero constant, `XMM7` the vertical
/// step), so vanilla keeps "a grounded fleet burns only while it climbs"; a moving walker is then sent
/// down the flying burn path.
pub(crate) fn fuel_trampoline() -> Trampoline {
    let mut trampoline = Trampoline::new();
    let burn = trampoline.new_label();

    // COMISS XMM7, XMM9 -- the replaced JBE's own test, whose flags a call would destroy.
    trampoline.bytes(&[0x41, 0x0f, 0x2f, 0xf9]);
    trampoline.jump_if(Condition::Above, burn);
    trampoline.preserved_call(
        walker_burns_fuel as *const (),
        &MOV_RCX_RSI,
        &[],
        ReturnType::Rax,
    );
    // TEST AL, AL
    trampoline.bytes(&[0x84, 0xc0]);
    trampoline.jump_if(Condition::NotEqual, burn);
    trampoline.relative_jump(FUEL_SKIP);

    let _ = trampoline.bind(burn);
    trampoline.relative_jump(FUEL_BURN);
    trampoline
}

/// `true` when the fleet should take the fuel-burn path even though it is on the ground.
///
/// Only an all-walker fleet that is really moving does: a parked walker burns nothing, and a mixed
/// fleet cannot move at all.
unsafe extern "C" fn walker_burns_fuel(fleet: *mut u8) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(config) = snapshot() else {
            return false;
        };
        if !config.fuel_burn {
            return false;
        }

        let fleet = fleet as usize;
        if fleet == 0 || !mem::readable(fleet + FLEET_ALTITUDE, 4) {
            return false;
        }
        if !fleet_kind(config, fleet).may_walk() {
            return false;
        }

        crate::motion::moving(fleet)
    }))
    .unwrap_or(false)
}

/// A trampoline around the landed gate: walkers take the movement block, everything else the stock
/// altitude test.
pub(crate) fn gate_trampoline() -> Trampoline {
    let mut trampoline = Trampoline::new();
    let movement = trampoline.new_label();

    trampoline.preserved_call(
        allow_ground_movement as *const (),
        &MOV_RCX_RSI,
        &[],
        ReturnType::Rax,
    );
    // TEST AL, AL
    trampoline.bytes(&[0x84, 0xc0]);
    trampoline.jump_if(Condition::NotEqual, movement);
    trampoline.relative_jump(GATE_LANDED);

    let _ = trampoline.bind(movement);
    trampoline.relative_jump(GATE_MOVEMENT);
    trampoline
}

/// `true` when the fleet should run the movement block.
///
/// Only a fleet whose ships are all walkers does; a mixed fleet keeps vanilla's landed behaviour, and
/// every fleet without a walker keeps the stock `altitude != 0` test.
unsafe extern "C" fn allow_ground_movement(fleet: *mut u8) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(config) = snapshot() else {
            return false;
        };

        let fleet = fleet as usize;
        if fleet == 0 || !mem::readable(fleet + FLEET_ALTITUDE, 4) {
            return false;
        }

        let kind = fleet_kind(config, fleet);
        if kind.may_walk() {
            log_walk_state(config, fleet);
            return true;
        }
        if kind.grounds() {
            return false;
        }

        // SAFETY: the altitude field was just proved readable.
        unsafe { mem::read_f32(fleet + FLEET_ALTITUDE) > 0.0 }
    }))
    .unwrap_or(false)
}

/// Prints the fleet's movement inputs once a second (verbose only), so a fleet that will not move
/// says which of them is zero.
fn log_walk_state(config: &'static crate::config::Config, fleet: usize) {
    use std::sync::atomic::{AtomicU32, Ordering};

    static TICK: AtomicU32 = AtomicU32::new(0);
    if !config.verbose_logging || TICK.fetch_add(1, Ordering::Relaxed) % 60 != 0 {
        return;
    }

    if !mem::readable(fleet + FLEET_POSITION, FLEET_BURN_NEED + 8 - FLEET_POSITION) {
        return;
    }

    // SAFETY: the whole fleet block was just proved readable.
    let (position, target, speed, slowest, coef, altitude, need, engines, fuel, need_a, need_b) = unsafe {
        (
            (
                mem::read_f32(fleet + FLEET_POSITION),
                mem::read_f32(fleet + FLEET_POSITION + 4),
            ),
            (
                mem::read_f32(fleet + FLEET_ROUTE_TARGET),
                mem::read_f32(fleet + FLEET_ROUTE_TARGET + 4),
            ),
            mem::read_f32(fleet + FLEET_TRAVEL_SPEED),
            mem::read_f32(fleet + FLEET_MIN_MEMBER_SPEED),
            mem::read_f32(fleet + FLEET_VELOCITY_COEF),
            mem::read_f32(fleet + FLEET_ALTITUDE),
            mem::read_f32(fleet + FLEET_ALTITUDE_TARGET),
            mem::read::<u8>(fleet + FLEET_ENGINES_ON),
            mem::read_f64(fleet + FLEET_FUEL),
            mem::read_f64(fleet + FLEET_NEED),
            mem::read_f64(fleet + FLEET_BURN_NEED),
        )
    };

    log::info!(
        "hf_walkers: fleet {fleet:#x} move: alt {altitude:.1}, need {need:.1}, coef {coef:.2}, \
         speed {speed:.2} of {slowest:.2}, engines {engines}, pos ({:.1}, {:.1}) -> target ({:.1}, {:.1}), \
         fuel {fuel:.1}, need {need_a:.2} / burn {need_b:.2}",
        position.0,
        position.1,
        target.0,
        target.1
    );
}

/// What the fleet is made of, cached for a second.
pub(crate) fn fleet_kind(config: &'static crate::config::Config, fleet: usize) -> FleetKind {
    let clock = mem::clock();
    let mut guard = FLEET_CACHE
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let cache = guard.get_or_insert_with(HashMap::new);

    if let (Some(clock), Some((stamp, kind))) = (clock, cache.get(&fleet)) {
        if clock - stamp < 1.0 {
            return *kind;
        }
    }

    let mut ships = 0;
    let mut walkers = 0;
    fleet_ships(fleet, &mut |property| {
        let creature = linked_creature(property);
        if creature == 0 {
            return;
        }
        // A property that is not a ship at all (a pod, a missile) has no part list and is not counted.
        let Some(is_walker) = ship_is_walker(config, creature) else {
            return;
        };
        ships += 1;
        if is_walker {
            walkers += 1;
        }
    });

    let kind = classify(ships, walkers);

    if cache.len() > 1024 {
        cache.clear();
    }
    cache.insert(fleet, (clock.unwrap_or(0.0), kind));

    kind
}

/// The last classification of `fleet`, without recomputing anything.
///
/// Used by the map warning, which is handed arbitrary map objects and must not classify them: only
/// pointers the fleet hooks have already seen are ever present here.
pub(crate) fn cached_fleet_kind(fleet: usize) -> Option<FleetKind> {
    let guard = FLEET_CACHE
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    guard.as_ref()?.get(&fleet).map(|(_, kind)| *kind)
}

/// Visits every ship property in the fleet's ship list.
fn fleet_ships(fleet: usize, visit: &mut dyn FnMut(usize)) {
    if !mem::readable(fleet + FLEET_SHIPS, 8) {
        return;
    }

    // SAFETY: the list head was just proved readable.
    let sentinel = unsafe { mem::read::<usize>(fleet + FLEET_SHIPS) };
    if sentinel == 0 || !mem::readable(sentinel, 8) {
        return;
    }

    // SAFETY: the sentinel node is readable.
    let mut node = unsafe { mem::read::<usize>(sentinel) };
    for _ in 0..64 {
        if node == 0 || node == sentinel || !mem::readable(node, FLEET_NODE_DATA + 8) {
            return;
        }

        // SAFETY: the node was just proved readable.
        let property = unsafe { mem::read::<usize>(node + FLEET_NODE_DATA) };
        if property != 0 {
            visit(property);
        }

        // SAFETY: the node was just proved readable.
        node = unsafe { mem::read::<usize>(node) };
    }
}

/// The creature behind a ship property, or `0`.
fn linked_creature(property: usize) -> usize {
    let get_linked: unsafe extern "C" fn(usize) -> *mut u8 =
        // SAFETY: the address is the game's own `GetPropertyLinkedObject`.
        unsafe { std::mem::transmute(GET_LINKED_OBJECT) };
    // SAFETY: the caller passes a live property from the fleet's own list.
    unsafe { get_linked(property) as usize }
}

/// `Some(true)` when the ship is a walker, `Some(false)` for a flying ship, and `None` when the object
/// is not a ship at all (a pod or a missile has no part list).
///
/// A walker has at least one registered leg part and no engine part, unless the engine is one of the
/// configured `battle_engines`.
pub(crate) fn ship_is_walker(
    config: &'static crate::config::Config,
    creature: usize,
) -> Option<bool> {
    if !mem::readable(creature, CREATURE_PARTS_END + 8) {
        return None;
    }

    // SAFETY: the header was just proved readable.
    let (begin, end) = unsafe {
        (
            mem::read::<usize>(creature + CREATURE_PARTS_BEGIN),
            mem::read::<usize>(creature + CREATURE_PARTS_END),
        )
    };
    if begin == 0 || end <= begin || (end - begin) % PART_LINK_STRIDE != 0 {
        return None;
    }
    if (end - begin) / PART_LINK_STRIDE > MAX_PARTS {
        return None;
    }

    let mut has_engine = false;
    let mut legs = 0_u32;

    walk_parts(creature, &mut |part| {
        let Some(stats) = stats_of_part(part) else {
            return;
        };
        // SAFETY: the Stats record is a live game object.
        let category = unsafe { mem::read::<u32>(stats + STATS_CATEGORY) };
        let oid = mem::oid(part);
        if category & CATEGORY_ENGINE != 0 {
            if !oid.is_some_and(|oid| config.is_battle_engine(oid)) {
                has_engine = true;
            }
            return;
        }
        if category & CATEGORY_LEG == 0 {
            return;
        }
        if let Some(oid) = oid {
            if lookup_leg(config, oid).is_some() {
                legs += 1;
            }
        }
    });

    Some(!has_engine && legs > 0)
}

/// Counts the leg parts per part name, so a log line shows what the ship actually carries.
fn summarise(pending: &[PendingLeg]) -> Vec<(&'static str, u32)> {
    let mut counts: Vec<(&'static str, u32)> = Vec::new();
    for leg in pending {
        match counts.iter_mut().find(|(oid, _)| *oid == leg.oid) {
            Some((_, count)) => *count += 1,
            None => counts.push((leg.oid, 1)),
        }
    }

    counts
}

/// Walks the ship's part list.
pub(crate) fn walk_parts(creature: usize, visit: &mut dyn FnMut(usize)) {
    // SAFETY: the Creature header was proved readable by the caller.
    let (begin, end) = unsafe {
        (
            mem::read::<usize>(creature + CREATURE_PARTS_BEGIN),
            mem::read::<usize>(creature + CREATURE_PARTS_END),
        )
    };
    if begin == 0 || end <= begin || (end - begin) % PART_LINK_STRIDE != 0 {
        return;
    }
    if (end - begin) / PART_LINK_STRIDE > MAX_PARTS || !mem::readable(begin, end - begin) {
        return;
    }

    for entry in (begin..end).step_by(PART_LINK_STRIDE) {
        // SAFETY: the whole list was just proved readable and the stride is exact.
        let part = unsafe { mem::read::<usize>(entry + PART_IN_LINK) };
        if part != 0 {
            visit(part);
        }
    }
}

/// A part's `Stats` pointer, or `None` when the part is malformed.
pub(crate) fn stats_of_part(part: usize) -> Option<usize> {
    if !mem::readable(part + PART_STATS_INDEX, 4) {
        return None;
    }

    // SAFETY: the field was just proved readable.
    let index = unsafe { mem::read::<i32>(part + PART_STATS_INDEX) };
    let get_stats: unsafe extern "C" fn(i32) -> *mut u8 =
        // SAFETY: the address is the game's own `GetStats`.
        unsafe { std::mem::transmute(GET_STATS) };
    // SAFETY: the caller passes the index the game itself would pass.
    let stats = unsafe { get_stats(index) } as usize;

    (stats != 0 && mem::readable(stats + STATS_LEG_FORCE, 4)).then_some(stats)
}

/// Finds a leg rule by part name, direct lookup first and case-insensitive after.
fn lookup_leg(config: &'static crate::config::Config, oid: &str) -> Option<&'static LegRule> {
    config.legs.get(oid).or_else(|| {
        config
            .legs
            .iter()
            .find(|(name, _)| legs::matches(name, oid))
            .map(|(_, rule)| rule)
    })
}

/// The part's `0.5 + 0.5 * health / maxHealth` factor.
fn damage_scale(part: usize) -> f32 {
    if !mem::readable(part + PART_HEALTH_MAX, 4) {
        return 1.0;
    }

    // SAFETY: the two health fields were just proved readable.
    let (health, max_health) = unsafe {
        (
            mem::read_f32(part + PART_HEALTH),
            mem::read_f32(part + PART_HEALTH_MAX),
        )
    };

    legs::damage_scale(health, max_health)
}

/// Puts `thrust` into both map-thrust banks and their clean twins.
fn write_map_thrust(creature: usize, thrust: f32) {
    for offset in [
        CREATURE_THRUST_BANK_1,
        CREATURE_THRUST_BANK_1_CLEAN,
        CREATURE_THRUST_BANK_2,
        CREATURE_THRUST_BANK_2_CLEAN,
    ] {
        // SAFETY: the Creature header was proved readable; these are live fields.
        unsafe { mem::write_f32(creature + offset, thrust) };
    }
}

/// Adds `thrust` to both battle-thrust sums, so the game derives a battle TWR of its own.
///
/// A walker has no engines, and `Creature_HasTWRStat` (`0x140073450`) drops any ship whose battle TWR
/// is zero from the pre-combat squad list.
/// Nothing physical follows from the sums: in-battle force comes from `Engine_ApplyThrustForce`,
/// which needs an engine part.
fn add_battle_thrust(creature: usize, thrust: f32) {
    for offset in [CREATURE_BATTLE_BANK_1, CREATURE_BATTLE_BANK_2] {
        // SAFETY: the Creature header was proved readable; these are live accumulator fields.
        let current = unsafe { mem::read_f32(creature + offset) };
        // SAFETY: the same live field.
        unsafe { mem::write_f32(creature + offset, current + thrust) };
    }
}

/// Adds `extra` to the ship's fuel need, where the game adds `m_mdl_fuel_need`.
fn add_fuel_need(creature: usize, extra: f64) {
    for offset in [CREATURE_FUEL_NEED, CREATURE_FUEL_NEED_PERK] {
        // SAFETY: the Creature header was proved readable; these are live fields.
        let current = unsafe { mem::read_f64(creature + offset) };
        // SAFETY: the same live field.
        unsafe { mem::write_f64(creature + offset, current + extra) };
    }
}

/// One verbose line per walker, at most every two game seconds.
fn log_walker(
    creature: usize,
    mass: f32,
    fuel_need: f32,
    counts: &[(&'static str, u32)],
    output: &legs::WalkerOutput,
) {
    let clock = mem::clock();
    let mut guard = LAST_LOG.lock().unwrap_or_else(|error| error.into_inner());
    let cache = guard.get_or_insert_with(HashMap::new);

    if let (Some(clock), Some(last)) = (clock, cache.get(&creature)) {
        if clock - last < 2.0 {
            return;
        }
    }
    if cache.len() > 1024 {
        cache.clear();
    }
    cache.insert(creature, clock.unwrap_or(0.0));

    let legs: Vec<String> = counts
        .iter()
        .map(|(oid, count)| format!("{oid} x{count}"))
        .collect();

    log::info!(
        "hf_walkers: ship {creature:#x}: mass {mass:.0}, {} = {:.0} force vs {:.0} needed (x{:.2}), \
         top {:.0} km/h, walks at {:.1} km/h, fuel need {fuel_need:.2} (range ~{:.0} km){}",
        legs.join(" + "),
        output.force,
        output.needed,
        output.ratio,
        output.ceiling_kmh,
        output.speed_kmh,
        legs::range_km(fuel_need, output.speed_kmh),
        if output.fuel_extra != 0.0 {
            format!(", gyro penalty +{:.2}", output.fuel_extra)
        } else {
            String::new()
        }
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_continuation_follows_the_stolen_bytes() {
        assert_eq!(CONTINUATION, SITE + STOLEN.len());
        assert_eq!(STOLEN.len(), 8);
    }

    #[test]
    fn the_trampoline_moves_the_ship_and_replays_the_load() {
        let code = stats_trampoline().build(0x1_5000_0000).unwrap();

        assert!(
            !code.starts_with(&SUB_RSP_8),
            "this is a mid-function site, already 16-byte aligned"
        );

        let hook = solve_walker as *const () as usize;
        assert!(
            code.windows(8).any(|window| window == hook.to_le_bytes()),
            "the trampoline embeds solve_walker"
        );
        assert!(
            code.windows(MOV_RCX_RSI.len())
                .any(|window| window == MOV_RCX_RSI),
            "the trampoline moves the ship from RSI to RCX"
        );

        let tail = code.len() - (STOLEN.len() + 5);
        assert_eq!(&code[tail..tail + STOLEN.len()], &STOLEN);
        assert_eq!(code[tail + STOLEN.len()], 0xe9);

        let displacement = i32::from_le_bytes(code[code.len() - 4..].try_into().unwrap()) as isize;
        assert_eq!(
            (0x1_5000_0000usize + code.len()).wrapping_add_signed(displacement),
            CONTINUATION
        );
    }

    #[test]
    fn the_site_loads_the_ship_mass() {
        // MOVSS XMM4, [RSI + 0x15b8]
        assert_eq!(STOLEN[0..4], [0xf3, 0x0f, 0x10, 0xa6]);
        assert_eq!(u32::from_le_bytes(STOLEN[4..8].try_into().unwrap()), 0x15b8);
    }

    #[test]
    fn the_volume_hook_keeps_the_vanilla_level_for_everyone_else() {
        assert_eq!(VOLUME_CONTINUATION, VOLUME_SITE + VOLUME_STOLEN.len());
        assert!(VOLUME_STOLEN.len() >= 5, "a detour needs five bytes");
        // MOVAPS XMM3,XMM14 then MOV R8,R12.
        assert_eq!(&VOLUME_STOLEN[0..4], &[0x41, 0x0f, 0x28, 0xde]);
        assert_eq!(&VOLUME_STOLEN[4..7], &[0x4d, 0x8b, 0xc4]);

        let base = 0x1_5000_0000_usize;
        let code = volume_trampoline().build(base).unwrap();
        assert_eq!(&code[0..7], &VOLUME_STOLEN);
        let hook = scale_walk_volume as *const () as usize;
        assert!(code.windows(8).any(|window| window == hook.to_le_bytes()));
        // MOVAPS XMM3, XMM0 before the tail jump.
        let tail = code.len() - 5;
        assert_eq!(&code[tail - 3..tail], &[0x0f, 0x28, 0xd8], "volume in XMM3");
        assert_eq!(code[tail], 0xe9);
    }

    #[test]
    fn the_pitch_hook_replays_a_full_instruction_pair() {
        assert_eq!(PITCH_CONTINUATION, PITCH_SITE + PITCH_STOLEN.len());
        // Patchy refuses a detour shorter than five bytes: 4 was the bug that made this hook vanish.
        assert!(
            PITCH_STOLEN.len() >= 5,
            "a detour needs at least five stolen bytes"
        );
        // LEA RAX,[R12+0x644] then MOVSS [RAX],XMM0 -- both register-relative, so they replay.
        assert_eq!(&PITCH_STOLEN[0..4], &[0x49, 0x8d, 0x84, 0x24]);
        assert_eq!(
            u32::from_le_bytes(PITCH_STOLEN[4..8].try_into().unwrap()),
            0x644
        );
        assert_eq!(&PITCH_STOLEN[8..12], &[0xf3, 0x0f, 0x11, 0x00]);

        let base = 0x1_5000_0000_usize;
        let code = pitch_trampoline().build(base).unwrap();
        assert_eq!(
            &code[0..12],
            &PITCH_STOLEN,
            "the stock pair is replayed first"
        );
        let hook = fix_walk_pitch as *const () as usize;
        assert!(code.windows(8).any(|window| window == hook.to_le_bytes()));

        let tail = code.len() - 5;
        assert_eq!(code[tail], 0xe9);
        let displacement = i32::from_le_bytes(code[tail + 1..].try_into().unwrap()) as isize;
        assert_eq!(
            (base + tail + 5).wrapping_add_signed(displacement),
            PITCH_CONTINUATION
        );
    }

    #[test]
    fn the_ambient_site_loads_the_turbine_name() {
        // LEA RDX, [RIP+0x2415b1] -> the "turbine_01" literal.
        assert_eq!(AMBIENT_CONTINUATION, AMBIENT_SITE + AMBIENT_STOLEN.len());
        assert_eq!(AMBIENT_STOLEN[0..3], [0x48, 0x8d, 0x15]);
        let displacement = i32::from_le_bytes(AMBIENT_STOLEN[3..7].try_into().unwrap()) as isize;
        assert_eq!(
            AMBIENT_CONTINUATION.wrapping_add_signed(displacement),
            TURBINE_NAME
        );

        let base = 0x1_5000_0000_usize;
        let code = ambient_trampoline().build(base).unwrap();
        let hook = crate::sound::ambient_name as *const () as usize;
        assert!(code.windows(8).any(|window| window == hook.to_le_bytes()));

        // MOV RDX, RAX before the tail jump: the trampoline must always set the name argument.
        let tail = code.len() - 5;
        assert_eq!(&code[tail - 3..tail], &[0x48, 0x89, 0xc2]);
        assert_eq!(code[tail], 0xe9);
        let displacement = i32::from_le_bytes(code[tail + 1..].try_into().unwrap()) as isize;
        assert_eq!(
            (base + tail + 5).wrapping_add_signed(displacement),
            AMBIENT_CONTINUATION
        );
    }

    #[test]
    fn the_hold_hook_clears_the_altitude_need() {
        assert_eq!(HOLD_CONTINUATION, HOLD_SITE + HOLD_STOLEN.len());
        // MOVSS XMM0, [RSI + 0x368]
        assert_eq!(HOLD_STOLEN[0..3], [0xf3, 0x0f, 0x10]);
        assert_eq!(
            u32::from_le_bytes(HOLD_STOLEN[4..8].try_into().unwrap()),
            FLEET_ALTITUDE_TARGET as u32
        );
        assert_eq!(FLEET_ALTITUDE, 0x168);
        assert_eq!(FLEET_ALTITUDE_TARGET, 0x368);
        assert_eq!(FLEET_VELOCITY_COEF, 0x464);

        let code = hold_trampoline().build(0x1_5000_0000).unwrap();
        let hook = hold_walker_grounded as *const () as usize;
        assert!(code.windows(8).any(|window| window == hook.to_le_bytes()));
        assert!(code
            .windows(MOV_RCX_RSI.len())
            .any(|window| window == MOV_RCX_RSI));

        // The load is replayed *after* the hook, so it reads the cleared need.
        let hook_at = code
            .windows(8)
            .position(|window| window == hook.to_le_bytes())
            .expect("the trampoline embeds the hook");
        let tail = code.len() - 5 - HOLD_STOLEN.len();
        assert!(hook_at < tail);
        assert_eq!(&code[tail..tail + HOLD_STOLEN.len()], &HOLD_STOLEN);

        let displacement = i32::from_le_bytes(code[code.len() - 4..].try_into().unwrap()) as isize;
        assert_eq!(
            (0x1_5000_0000usize + code.len()).wrapping_add_signed(displacement),
            HOLD_CONTINUATION
        );
    }

    #[test]
    fn the_speed_hook_keeps_the_throttle() {
        assert_eq!(SPEED_CONTINUATION, SPEED_SITE + SPEED_STOLEN.len());
        // CVTSS2SD XMM0, XMM9 (f3, float to double -- the site's real encoding).
        assert_eq!(SPEED_STOLEN, [0xf3, 0x41, 0x0f, 0x5a, 0xc1]);
        // The stolen load is the very next instruction after the travel-speed store.
        assert_eq!(SPEED_SITE, 0x1_4011_b9d4);

        let code = speed_trampoline().build(0x1_5000_0000).unwrap();
        let hook = keep_walker_moving as *const () as usize;
        assert!(code.windows(8).any(|window| window == hook.to_le_bytes()));

        let tail = code.len() - (SPEED_STOLEN.len() + 5);
        assert_eq!(&code[tail..tail + SPEED_STOLEN.len()], &SPEED_STOLEN);
        assert_eq!(code[tail + SPEED_STOLEN.len()], 0xe9);
    }

    #[test]
    fn a_fleet_is_classified_by_its_walkers() {
        assert_eq!(
            classify(0, 0),
            FleetKind::NoWalker,
            "an empty fleet is plain"
        );
        assert_eq!(classify(3, 0), FleetKind::NoWalker);
        assert_eq!(classify(3, 3), FleetKind::AllWalkers);
        assert_eq!(
            classify(1, 1),
            FleetKind::AllWalkers,
            "a lone walker may walk"
        );
        assert_eq!(classify(3, 1), FleetKind::Mixed);
        assert_eq!(classify(3, 2), FleetKind::Mixed);

        // Grounding is for every fleet with a walker; walking is only for the all-walker ones.
        assert!(!FleetKind::NoWalker.grounds() && !FleetKind::NoWalker.may_walk());
        assert!(FleetKind::Mixed.grounds() && !FleetKind::Mixed.may_walk());
        assert!(FleetKind::AllWalkers.grounds() && FleetKind::AllWalkers.may_walk());
    }

    #[test]
    fn a_first_sight_of_a_fleet_is_not_an_order() {
        let fleet = 0x1234_5670usize;

        assert!(
            !route_changed(fleet, (1.0, 2.0)),
            "recording is not an order"
        );
        assert!(
            !route_changed(fleet, (1.0, 2.0)),
            "an unchanged route is quiet"
        );
        assert!(
            route_changed(fleet, (3.0, 4.0)),
            "a new destination is an order"
        );
        assert!(!route_changed(fleet, (3.0, 4.0)));
    }

    #[test]
    fn the_fuel_hook_keeps_the_stock_condition_and_adds_one_path() {
        // The burn path starts right after the replaced jump.
        assert_eq!(FUEL_BURN, FUEL_SITE + FUEL_STOLEN.len());
        // JBE rel32 0x140112f28
        assert_eq!(FUEL_STOLEN, [0x0f, 0x86, 0xb2, 0x00, 0x00, 0x00]);

        let base = 0x1_5000_0000_usize;
        let code = fuel_trampoline().build(base).unwrap();

        // COMISS XMM7, XMM9 first: the replaced test's flags, before any call can clobber them.
        assert_eq!(&code[0..4], &[0x41, 0x0f, 0x2f, 0xf9]);

        let hook = walker_burns_fuel as *const () as usize;
        assert!(code.windows(8).any(|window| window == hook.to_le_bytes()));
        assert!(code
            .windows(MOV_RCX_RSI.len())
            .any(|window| window == MOV_RCX_RSI));

        // Two 5-byte jumps at the end: the stock skip, then the burn path.
        let last = code.len() - 5;
        let skip_at = last - 5;
        assert_eq!(code[skip_at], 0xe9);
        assert_eq!(code[last], 0xe9);

        let skip = i32::from_le_bytes(code[skip_at + 1..skip_at + 5].try_into().unwrap());
        let burn = i32::from_le_bytes(code[last + 1..].try_into().unwrap());
        assert_eq!(
            (base + skip_at + 5).wrapping_add_signed(skip as isize),
            FUEL_SKIP
        );
        assert_eq!(
            (base + last + 5).wrapping_add_signed(burn as isize),
            FUEL_BURN
        );
    }

    #[test]
    fn the_gate_trampoline_has_both_destinations() {
        assert_eq!(GATE_STOLEN, [0x0f, 0x84, 0xcd, 0x05, 0x00, 0x00]);

        let base = 0x1_5000_0000_usize;
        let code = gate_trampoline().build(base).unwrap();
        let hook = allow_ground_movement as *const () as usize;
        assert!(code.windows(8).any(|window| window == hook.to_le_bytes()));

        // Two 5-byte jumps at the end: the landed branch, then the movement block.
        let last = code.len() - 5;
        let landed_at = code.len() - 10;
        assert_eq!(code[landed_at], 0xe9);
        assert_eq!(code[last], 0xe9);

        let landed = i32::from_le_bytes(code[landed_at + 1..landed_at + 5].try_into().unwrap());
        let movement = i32::from_le_bytes(code[last + 1..].try_into().unwrap());
        assert_eq!(
            (base + landed_at + 5).wrapping_add_signed(landed as isize),
            GATE_LANDED
        );
        assert_eq!(
            (base + last + 5).wrapping_add_signed(movement as isize),
            GATE_MOVEMENT
        );
    }

    #[test]
    fn the_fleet_ship_list_is_walked() {
        let mut buffer = vec![0_u8; 0x4000];
        let base = buffer.as_mut_ptr() as usize;

        let sentinel = base + 0x2000;
        let first = base + 0x2100;
        let second = base + 0x2200;
        let property_one = base + 0x3000;
        let property_two = base + 0x3100;

        // SAFETY: every address is inside `buffer`.
        unsafe {
            (buffer.as_mut_ptr() as *mut usize)
                .add(FLEET_SHIPS / 8)
                .write_unaligned(sentinel);

            (sentinel as *mut usize).write_unaligned(first);
            (first as *mut usize).write_unaligned(second);
            (first as *mut usize)
                .add(FLEET_NODE_DATA / 8)
                .write_unaligned(property_one);
            (second as *mut usize).write_unaligned(sentinel);
            (second as *mut usize)
                .add(FLEET_NODE_DATA / 8)
                .write_unaligned(property_two);
        }

        let mut seen = Vec::new();
        fleet_ships(base, &mut |property| seen.push(property));

        assert_eq!(seen, vec![property_one, property_two]);
    }

    #[test]
    fn the_category_bits_are_the_documented_ones() {
        assert_eq!(CATEGORY_ENGINE, 0x100);
        assert_eq!(CATEGORY_LEG, 0x2000);
    }
}
