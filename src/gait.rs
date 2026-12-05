//! Phase 4, first code: the single-leg lift probe.
//!
//! The probe answers the three questions a gait depends on before any gait clock exists: does the
//! hip motor really lift the leg, do the stiff struts fight it, and how much foot clearance does a
//! given hip angle buy (see `docs/PHASE4-GAIT.md`, staged plan item 3).
//!
//! # What it does
//!
//! Once per physics frame, for the player's own spawned walker, it drives **one** hip revolute
//! with `Joint_SetMotor` toward the folded limit (the direction the vanilla gear state machine
//! retracts the leg with) and length-servos that leg's two struts with `Link_UpdateDistance` every
//! frame.
//! It then samples the hip and knee angles, the foot and hull world heights and the terrain under
//! the foot, and logs one line per `log_interval`.
//! Nothing else is written: the hull is never moved and no force is applied anywhere but the one
//! motor.
//!
//! # Where the hook sits
//!
//! `SomethingPhysicTask` (`0x140286380`) runs before `SomethingInputTask` and `SomethingGameTask`,
//! and `b2World_Step` happens inside it.
//! The hook is the eight-byte pair of argument saves right before the world is stepped, so a motor
//! written there is solved in the same frame.
//!
//! ```text
//! 140286394   mov rcx,[0x143a33c20]        <- RIP-relative, must not be stolen
//! 14028639b   48 89 58 10                 MOV [RAX+0x10],RBX   <- stolen
//! 14028639f   48 89 68 18                 MOV [RAX+0x18],RBP   <- stolen
//! 1402863a3   ...                         <- continuation
//! ```
//!
//! `RSP` is `0 mod 16` there (the function entry is `8 mod 16`, then `SUB RSP,0x68`), which is what
//! `patchy`'s preserved call assumes, so the trampoline adds no padding.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Mutex;

use patchy::{ReturnType, Trampoline};

use crate::{battle, config, mem, patches, snapshot};

/// `MOV [RAX+0x10],RBX` + `MOV [RAX+0x18],RBP` inside `SomethingPhysicTask`.
pub(crate) const SITE: usize = 0x1_4028_639b;
pub(crate) const STOLEN: [u8; 8] = [0x48, 0x89, 0x58, 0x10, 0x48, 0x89, 0x68, 0x18];
pub(crate) const CONTINUATION: usize = 0x1_4028_63a3;

/// `b2RevoluteJoint_GetJointAngle(b2Joint *) -> float`.
const JOINT_ANGLE: usize = 0x1_4031_c200;
/// `Joint_SetMotor(Joint *, float speed, float torque)`.
const SET_MOTOR: usize = 0x1_4019_49d0;
/// `Link_UpdateDistance(Link *)`: recompute and store the strut length.
const UPDATE_LENGTH: usize = 0x1_4019_2f50;
/// `Landscape_GroundHeightAt(Vec2 *out, Vec2 *at, int *segment)`.
const GROUND_HEIGHT_AT: usize = 0x1_402e_e0c0;
/// `Frame_GetOrientedSize(Body *, Vec2 *out)`.
const ORIENTED_SIZE: usize = 0x1_4004_5700;

/// `Joint` fields (the `Link` base plus the joint half).
const JOINT_LINK_A: usize = 0x70;
const JOINT_LINK_B: usize = 0x88;
const JOINT_STATE: usize = 0x48;
const JOINT_B2: usize = 0xc8;
const JOINT_TYPE: usize = 0xd0;
const JOINT_LENGTH: usize = 0xd8;
const JOINT_LENGTH_MAX: usize = 0xdc;
const JOINT_ANGLE_MIN: usize = 0xfc;
const JOINT_ANGLE_MAX: usize = 0x100;
const JOINT_CW: usize = 0x110;
const JOINT_SIZE: usize = 0x118;
const JOINT_TYPE_STRUT: i32 = 0;
const JOINT_TYPE_REVOLUTE: i32 = 1;
/// `b2DistanceJoint::m_frequencyHz`.
const B2_JOINT_FREQUENCY: usize = 0x80;

/// `Body` fields the probe reads.
const BODY_JOINTS: usize = 0x230;
const BODY_LOGIC: usize = 0x3c4;
/// The player's own ship (`Profile_IsPlayerShip` tests exactly this byte).
const BODY_PLAYER: usize = 0xbd4;
/// The creature's gear aggregate: `3` = deployed.
const CREATURE_GEAR: usize = 0xb48;
const GEAR_DEPLOYED: i32 = 3;
/// The vanilla landing-gear logic id.
const LEG_LOGIC: i32 = 400;

/// The `Joint` chain and bodies of one leg assembly, as the probe needs them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Assembly {
    thigh: usize,
    calf: usize,
    hip: usize,
    hip_strut: usize,
    knee: usize,
    knee_strut: usize,
}

/// One sample of the leg's pose, for the log line.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Sample {
    hip: f32,
    knee: f32,
    foot: f32,
    ground: f32,
    clearance: f32,
    hull: f32,
    hip_length: f32,
    strut_hz: f32,
}

/// Where a run is in its settle, up, hold, down cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// The ship has just spawned and the joints are still settling onto their limits; the motor is
    /// off and the start angle is taken when this ends.
    Settle,
    /// The hip is being driven toward the lifted angle.
    Lift,
    /// The motor is off and the leg is held at the top.
    Hold,
    /// The hip is driven back to where it started.
    Lower,
}

impl Phase {
    fn name(self) -> &'static str {
        match self {
            Self::Settle => "settling",
            Self::Lift => "lifting",
            Self::Hold => "holding",
            Self::Lower => "lowering",
        }
    }
}

/// What ended a run, for the summary line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    /// Up to the target and back to the start.
    RoundTrip,
    /// The lift did not reach the target before its stall guard.
    LiftTimeout,
    /// The leg came down but stopped at a joint limit instead of the start angle.
    LimitStop,
    /// The lowering did not get back before its stall guard.
    LowerTimeout,
}

impl Outcome {
    fn text(self) -> &'static str {
        match self {
            Self::RoundTrip => "up and back down",
            Self::LiftTimeout => "did not reach the top",
            Self::LimitStop => "came down onto a joint limit",
            Self::LowerTimeout => "did not come all the way down",
        }
    }
}

/// How long after a spawn the start angle is taken, so the joints have settled onto their limits.
const SETTLE_SECONDS: f32 = 0.5;
/// A stroke counts as stalled when the joint moves slower than this fraction of the commanded
/// motor speed for [`STALL_SECONDS`].
///
/// It is a fraction, not an absolute rate, because the probe's stroke speed is whatever
/// `lift_degrees / seconds` makes it: a slow stroke moves a tiny angle per frame, and an absolute
/// threshold would call it stuck.
const STALL_SPEED_FRACTION: f32 = 0.1;
const STALL_SECONDS: f32 = 0.4;
/// How close to the target (and to the start) a stroke counts as arrived, in radians.
///
/// A motor reaches its target asymptotically; the probe also has to accept a leg that ends a
/// millimetre short of where it began.
const REACH_RADIANS: f32 = 0.02;

/// The live probe: one leg, one run, one log line per interval.
#[derive(Clone, Copy, Debug)]
struct Probe {
    creature: usize,
    assembly: Assembly,
    start_angle: f32,
    travelled: f32,
    direction: f32,
    target: f32,
    /// Motor speed that makes the stroke take `seconds`.
    speed: f32,
    phase: Phase,
    phase_elapsed: f32,
    elapsed: f32,
    last_log: f32,
    last_angle: f32,
    stalled: f32,
    max_clearance: f32,
    hull_start: f32,
    strut_hz: f32,
    finished: bool,
}

/// The current run. `None` means "no walker has been seen yet, or the run ended".
static RUN: Mutex<Option<Probe>> = Mutex::new(None);
/// The last game-clock reading, so the probe can integrate its own frame time.
static CLOCK: Mutex<Option<f64>> = Mutex::new(None);
/// One line per distinct setup problem, so a broken setup does not flood the log at 60 Hz.
static LAST_COMPLAINT: Mutex<Option<&'static str>> = Mutex::new(None);

/// A pair of world coordinates, as the game passes them around.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Vec2 {
    x: f32,
    y: f32,
}

/// The trampoline: run the frame hook, replay the stolen saves, resume.
pub(crate) fn trampoline() -> Trampoline {
    let mut trampoline = Trampoline::new();
    trampoline.preserved_call(physics_frame as *const (), &[], &[], ReturnType::None);
    trampoline.bytes(&STOLEN);
    trampoline.relative_jump(CONTINUATION);
    trampoline
}

/// The per-physics-frame hook.
unsafe extern "C" fn physics_frame() {
    let _ = catch_unwind(AssertUnwindSafe(tick));
}

/// One physics frame: advance a running probe, or arm one on the player's walker.
fn tick() {
    let Some(config) = snapshot() else {
        return;
    };
    if !config.lift_probe.enabled {
        return;
    }

    let dt = frame_delta();
    let mut run = RUN.lock().unwrap_or_else(|error| error.into_inner());

    match run.as_mut() {
        Some(probe) => {
            // The ship has to still be the player's standing walker; anything else (battle over,
            // gear up, a new ship) ends the run without touching a stale joint.
            if last_player_walker() != Some(probe.creature) {
                if !probe.finished {
                    log::info!(
                        "hf_walkers: lift probe stopped: {:#x} is no longer the player's standing \
                         walker",
                        probe.creature
                    );
                }
                *run = None;
            } else if !probe.finished {
                advance(probe, &config.lift_probe, dt);
            }
        }
        None => {
            if let Some(probe) = arm(&config) {
                *run = Some(probe);
            }
        }
    }
}

/// Seconds since the previous physics frame, clamped so a hitch cannot swing the leg in one step.
fn frame_delta() -> f32 {
    let Some(now) = mem::game_clock() else {
        return 0.0;
    };

    let mut clock = CLOCK.lock().unwrap_or_else(|error| error.into_inner());
    let dt = match *clock {
        Some(previous) if now >= previous => (now - previous) as f32,
        _ => 0.0,
    };
    *clock = Some(now);

    dt.clamp(0.0, 0.1)
}

/// The player's most recently spawned walker, if one is standing in a battle right now.
fn last_player_walker() -> Option<usize> {
    battle::settled_walkers()
        .into_iter()
        .rev()
        .find(|&creature| readable_creature(creature) && player_walker(creature))
}

/// Starts the probe on one leg of the player's walker.
fn arm(config: &'static config::Config) -> Option<Probe> {
    let creature = last_player_walker()?;
    let wanted = config.lift_probe.leg as usize;

    let assemblies = assemblies(creature);
    if assemblies.is_empty() {
        complaint("the player's walker has no leg assembly the probe can drive");
        return None;
    }
    let Some(assembly) = assemblies.get(wanted).copied() else {
        complaint("lift_probe.leg names a leg the player's walker does not have");
        return None;
    };

    let angle = joint_angle(assembly.hip);
    let direction = motor_direction(assembly.hip);
    let hull = battle::creature_world_point(creature).map_or(f32::NAN, |point| point.y);
    let oid = mem::oid(assembly.thigh).unwrap_or("?");
    let cw = byte_field(assembly.hip + JOINT_CW);
    let lower = mem_or_zero(assembly.hip + JOINT_ANGLE_MIN);
    let upper = mem_or_zero(assembly.hip + JOINT_ANGLE_MAX);
    let strut = mem_or_zero(assembly.hip + JOINT_LENGTH);
    let strut_max = mem_or_zero(assembly.hip + JOINT_LENGTH_MAX);
    let strut_hz = strut_frequency(assembly.hip_strut);
    let torque = leg_torque(assembly.thigh);
    let count = assemblies.len();
    let target = config.lift_probe.lift_degrees.abs().to_radians();
    let speed = target / config.lift_probe.seconds;

    log::info!(
        "hf_walkers: lift probe on leg {wanted} of {count}, {oid} [{:#x}]: hip {:#x}, start \
         {angle:.3} rad ({start_deg:.1} deg), limits [{lower:.3}, {upper:.3}], cw {cw:.0}, \
         direction {direction:+.0}, {lift:.1} deg up in {seconds:.1} s ({speed:.3} rad/s), hold \
         {hold:.1} s, then back down, torque {torque:.0} x {scale:.1}, hip strut {strut:.1} (max \
         {strut_max:.1}) at {strut_hz:.2} Hz (probe {probe_hz:.2} Hz), hull y {hull:.1}",
        assembly.thigh,
        assembly.hip,
        start_deg = angle.to_degrees(),
        lift = config.lift_probe.lift_degrees,
        seconds = config.lift_probe.seconds,
        hold = config.lift_probe.hold_seconds,
        scale = config.lift_probe.torque_scale,
        probe_hz = config.lift_probe.strut_hz,
    );

    Some(Probe {
        creature,
        assembly,
        start_angle: angle,
        travelled: 0.0,
        direction,
        target,
        speed,
        phase: Phase::Settle,
        phase_elapsed: 0.0,
        elapsed: 0.0,
        last_log: 0.0,
        last_angle: angle,
        stalled: 0.0,
        max_clearance: f32::NEG_INFINITY,
        hull_start: hull,
        strut_hz,
        finished: false,
    })
}

/// Advances the probe by one physics frame: strut servo, phase, motor, sample, log.
fn advance(probe: &mut Probe, settings: &config::LiftProbe, dt: f32) {
    let assembly = probe.assembly;

    // The struts are stiff springs that hold the deployed pose. Vanilla softens a moving leg's
    // strut to 1 Hz, and the probe does the same, then length-servos it to the current anchor
    // distance so it follows the lift instead of dragging the hull with it.
    if settings.strut_hz > 0.0 {
        set_strut_frequency(assembly.hip_strut, settings.strut_hz);
    }
    servo(assembly.hip_strut);
    servo(assembly.knee_strut);

    let angle = joint_angle(assembly.hip);
    // A leg that stops moving is at a limit or blocked: end the stroke instead of waiting for the
    // guard. The comparison is a rate against the commanded speed, so a deliberately slow stroke is
    // not mistaken for a stall.
    let moved = (angle - probe.last_angle).abs();
    probe.last_angle = angle;
    let rate = if dt > 0.0 { moved / dt } else { f32::INFINITY };
    if probe.phase != Phase::Settle && rate < probe.speed * STALL_SPEED_FRACTION {
        probe.stalled += dt;
    } else {
        probe.stalled = 0.0;
    }

    probe.phase_elapsed += dt;
    probe.elapsed += dt;
    let torque = leg_torque(assembly.thigh) * settings.torque_scale;
    // A stroke is given twice its nominal time (plus a margin) before it counts as stuck; the
    // nominal time is what a healthy motor needs, so a stall still ends on its own.
    let guard = settings.seconds * 2.0 + 0.5;

    probe.travelled = if probe.phase == Phase::Settle {
        0.0
    } else {
        (angle - probe.start_angle) * probe.direction
    };

    match probe.phase {
        Phase::Settle => {
            set_motor(assembly.hip, 0.0, 0.0);
            if probe.phase_elapsed >= SETTLE_SECONDS {
                probe.start_angle = angle;
                probe.travelled = 0.0;
                probe.phase = Phase::Lift;
                probe.phase_elapsed = 0.0;
                probe.stalled = 0.0;
                log::info!(
                    "hf_walkers: lift probe settled: start angle {angle:.3} rad ({:.1} deg)",
                    angle.to_degrees()
                );
            }
        }
        Phase::Lift => {
            if probe.travelled >= probe.target - REACH_RADIANS {
                set_motor(assembly.hip, 0.0, 0.0);
                probe.phase = Phase::Hold;
                probe.phase_elapsed = 0.0;
                probe.stalled = 0.0;
            } else if probe.phase_elapsed >= guard || probe.stalled >= STALL_SECONDS {
                finish(probe, &sample(probe), Outcome::LiftTimeout);
                return;
            } else {
                set_motor(assembly.hip, probe.direction * probe.speed, torque);
            }
        }
        Phase::Hold => {
            set_motor(assembly.hip, 0.0, 0.0);
            if probe.phase_elapsed >= settings.hold_seconds {
                probe.phase = Phase::Lower;
                probe.phase_elapsed = 0.0;
                probe.stalled = 0.0;
            }
        }
        Phase::Lower => {
            if probe.travelled <= REACH_RADIANS {
                probe.travelled = 0.0;
                finish(probe, &sample(probe), Outcome::RoundTrip);
                return;
            }
            if probe.stalled >= STALL_SECONDS {
                finish(probe, &sample(probe), Outcome::LimitStop);
                return;
            }
            if probe.phase_elapsed >= guard {
                finish(probe, &sample(probe), Outcome::LowerTimeout);
                return;
            }
            set_motor(assembly.hip, -probe.direction * probe.speed, torque);
        }
    }

    let sample = sample(probe);
    probe.max_clearance = probe.max_clearance.max(sample.clearance);

    if probe.elapsed >= probe.last_log + settings.log_interval {
        log_sample(probe, &sample);
        probe.last_log = probe.elapsed;
    }
}

/// The probe's final state: motor off, strut restored and one summary line.
fn finish(probe: &mut Probe, sample: &Sample, outcome: Outcome) {
    set_motor(probe.assembly.hip, 0.0, 0.0);
    // Give the strut back the stiffness the vanilla deployed pose had.
    if probe.strut_hz > 0.0 {
        set_strut_frequency(probe.assembly.hip_strut, probe.strut_hz);
    }
    probe.finished = true;

    log::info!(
        "hf_walkers: lift probe done after {elapsed:.2} s ({outcome}): hip {hip:.3} rad \
         ({degrees:.1} deg), travelled {travelled:.1} of {target:.1} deg, max foot clearance \
         {clearance:.2}, hull {hull_start:.1} -> {hull_end:.1}, hip strut {strut:.2} at {strut_hz:.2} Hz",
        elapsed = probe.elapsed,
        outcome = outcome.text(),
        hip = sample.hip,
        degrees = sample.hip.to_degrees(),
        travelled = probe.travelled.to_degrees(),
        target = probe.target.to_degrees(),
        clearance = probe.max_clearance,
        hull_start = probe.hull_start,
        hull_end = sample.hull,
        strut = sample.hip_length,
        strut_hz = sample.strut_hz,
    );
}

/// Reads the leg's pose and the terrain under the foot.
fn sample(probe: &Probe) -> Sample {
    let assembly = probe.assembly;
    let foot = battle::world_point(assembly.calf);
    let hull = battle::creature_world_point(probe.creature);

    let foot_y = foot.map_or(f32::NAN, |point| {
        let mut size = Vec2::default();
        // SAFETY: the part belongs to the creature being probed and is live.
        unsafe { oriented_size(assembly.calf, &mut size) };
        let half = if size.y.is_finite() && size.y > 0.0 {
            size.y * 0.5
        } else {
            0.0
        };
        point.y + half
    });

    let ground = ground_under(foot.map_or(f32::NAN, |point| point.x));

    Sample {
        hip: joint_angle(assembly.hip),
        knee: joint_angle(assembly.knee),
        foot: foot_y,
        ground,
        clearance: ground - foot_y,
        hull: hull.map_or(f32::NAN, |point| point.y),
        hip_length: mem_or_zero(assembly.hip_strut + JOINT_LENGTH),
        strut_hz: strut_frequency(assembly.hip_strut),
    }
}

/// One diagnostic line while the probe runs.
fn log_sample(probe: &Probe, sample: &Sample) {
    let motor = match probe.phase {
        Phase::Lift => probe.direction * probe.speed,
        Phase::Lower => -probe.direction * probe.speed,
        Phase::Settle | Phase::Hold => 0.0,
    };

    log::info!(
        "hf_walkers: lift probe {elapsed:.2} s {phase}: hip {hip:.3} rad ({hip_deg:.1} deg, moved \
         {moved:.1} of {target:.1}), knee {knee:.3} rad ({knee_deg:.1} deg), foot {foot:.1}, ground \
         {ground:.1}, clearance {clearance:.1}, hull {hull:.1}, strut {strut:.1} at {strut_hz:.2} Hz, \
         motor {motor:.3}",
        elapsed = probe.elapsed,
        phase = probe.phase.name(),
        hip = sample.hip,
        hip_deg = sample.hip.to_degrees(),
        moved = probe.travelled.to_degrees(),
        target = probe.target.to_degrees(),
        knee = sample.knee,
        knee_deg = sample.knee.to_degrees(),
        foot = sample.foot,
        ground = sample.ground,
        clearance = sample.clearance,
        hull = sample.hull,
        strut = sample.hip_length,
        strut_hz = sample.strut_hz,
        motor = motor,
    );
}

/// The creature is a walker that the player controls.
fn player_walker(creature: usize) -> bool {
    // SAFETY: the caller proved the header readable.
    let (player, gear) = unsafe {
        (
            mem::read::<u8>(creature + BODY_PLAYER),
            mem::read::<i32>(creature + CREATURE_GEAR),
        )
    };

    player == 0 && gear == GEAR_DEPLOYED
}

fn readable_creature(creature: usize) -> bool {
    // Past `+0xbd4` (the player byte) and `+0xb48` (the gear), so both reads below are inside the
    // range this check proves.
    creature != 0 && mem::readable(creature, BODY_PLAYER + 4)
}

/// The motor direction that lifts the leg: the retract direction.
///
/// Vanilla retracts toward the lower limit when `m_cw` is clear and toward the upper one when it is
/// set, so the deployed pose (the opposite limit) is driven back with the other sign.
fn lift_direction(cw: i32) -> f32 {
    if cw == 0 {
        -1.0
    } else {
        1.0
    }
}

/// [`lift_direction`] for a live joint.
fn motor_direction(joint: usize) -> f32 {
    lift_direction(i32::from(byte_field(joint + JOINT_CW)))
}

/// `m_mdl_leg_force` of a leg part (the gear state machine's motor torque).
fn leg_torque(part: usize) -> f32 {
    patches::stats_of_part(part).map_or(0.0, |stats| {
        // SAFETY: `stats_of_part` proved the record readable.
        unsafe { mem::read_f32(stats + patches::STATS_LEG_FORCE) }
    })
}

/// Every leg assembly on the creature: a thigh, its calf, and the two joints of each.
///
/// A knee is a revolute whose B side is a leg part and whose A side is also a leg part, so the
/// thigh is the knee's A side and the calf its B side; the hip is the thigh's own revolute.
fn assemblies(creature: usize) -> Vec<Assembly> {
    let mut legs: Vec<usize> = Vec::new();
    patches::walk_parts(creature, &mut |part| {
        if is_leg(part) {
            legs.push(part);
        }
    });

    let mut found = Vec::new();
    for calf in &legs {
        let Some(knee) = find_joint(*calf, JOINT_TYPE_REVOLUTE) else {
            continue;
        };
        let thigh = link_a(knee);
        if thigh == 0 || !is_leg(thigh) {
            continue;
        }
        let Some(hip) = find_joint(thigh, JOINT_TYPE_REVOLUTE) else {
            continue;
        };
        if link_a(hip) != 0 && is_leg(link_a(hip)) {
            // The thigh's own revolute points at another leg: this is not a hip.
            continue;
        }

        found.push(Assembly {
            thigh,
            calf: *calf,
            hip,
            hip_strut: find_joint(thigh, JOINT_TYPE_STRUT).unwrap_or(0),
            knee,
            knee_strut: find_joint(*calf, JOINT_TYPE_STRUT).unwrap_or(0),
        });
    }

    found
}

/// True when the body is a landing-gear part.
fn is_leg(part: usize) -> bool {
    mem::readable(part + BODY_LOGIC, 4)
        // SAFETY: the field was just proved readable.
        && unsafe { mem::read::<i32>(part + BODY_LOGIC) } == LEG_LOGIC
}

/// The joint's A-side node.
fn link_a(joint: usize) -> usize {
    if !mem::readable(joint + JOINT_LINK_A, 8) {
        return 0;
    }

    // SAFETY: the field was just proved readable.
    unsafe { mem::read::<usize>(joint + JOINT_LINK_A) }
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
                    mem::read::<usize>(joint + JOINT_LINK_B),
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

/// `Joint_SetMotor`.
fn set_motor(joint: usize, speed: f32, torque: f32) {
    if joint == 0 {
        return;
    }

    // SAFETY: the joint was found in the probed creature's own joint list.
    let set: unsafe extern "C" fn(usize, f32, f32) = unsafe { std::mem::transmute(SET_MOTOR) };
    // SAFETY: the caller passes a live joint of the probed creature.
    unsafe { set(joint, speed, torque) };
}

/// `Link_UpdateDistance`: rewrite the strut's length from the current anchor distance.
fn servo(joint: usize) {
    if joint == 0 {
        return;
    }

    // SAFETY: the joint was found in the probed creature's own joint list.
    let update: unsafe extern "C" fn(usize) = unsafe { std::mem::transmute(UPDATE_LENGTH) };
    // SAFETY: the caller passes a live joint of the probed creature.
    unsafe { update(joint) };
}

/// The strut's b2 distance joint, when it exists.
fn strut_b2(joint: usize) -> Option<usize> {
    if joint == 0 || !mem::readable(joint + JOINT_B2, 8) {
        return None;
    }

    // SAFETY: the field was just proved readable.
    let b2 = unsafe { mem::read::<usize>(joint + JOINT_B2) };
    (b2 != 0 && mem::readable(b2 + B2_JOINT_FREQUENCY, 4)).then_some(b2)
}

/// The strut's current spring frequency, or `0` when it cannot be read.
fn strut_frequency(joint: usize) -> f32 {
    strut_b2(joint).map_or(0.0, |b2| {
        // SAFETY: `strut_b2` proved the field readable.
        unsafe { mem::read_f32(b2 + B2_JOINT_FREQUENCY) }
    })
}

/// Writes the strut's b2 spring frequency, which is what vanilla's state machine softens while a
/// leg is moving (1 Hz) and restores on arrival.
fn set_strut_frequency(joint: usize, hertz: f32) {
    let Some(b2) = strut_b2(joint) else {
        return;
    };

    // SAFETY: `strut_b2` proved the field writable as part of a live joint.
    unsafe { mem::write_f32(b2 + B2_JOINT_FREQUENCY, hertz) };
}

/// The relative joint angle of a revolute, or `NaN` when its b2 joint is not there yet.
fn joint_angle(joint: usize) -> f32 {
    if !mem::readable(joint + JOINT_B2, 8) {
        return f32::NAN;
    }

    // SAFETY: the field was just proved readable.
    let b2 = unsafe { mem::read::<usize>(joint + JOINT_B2) };
    if b2 == 0 || !mem::readable(b2, 0x10) {
        return f32::NAN;
    }

    // SAFETY: the game's own angle getter and a live b2 joint.
    let angle: unsafe extern "C" fn(usize) -> f32 = unsafe { std::mem::transmute(JOINT_ANGLE) };
    // SAFETY: the b2 joint was just proved readable.
    unsafe { angle(b2) }
}

/// The heightmap sample under `x`, or `NaN` when the terrain cannot be read.
fn ground_under(x: f32) -> f32 {
    if !x.is_finite() {
        return f32::NAN;
    }

    let at = Vec2 { x, y: 0.0 };
    let mut out = Vec2::default();
    let mut segment = 0_i32;
    // SAFETY: both out-parameters are ours; the game reads only the x of `at`.
    let sample: unsafe extern "C" fn(*mut Vec2, *const Vec2, *mut i32) =
        unsafe { std::mem::transmute(GROUND_HEIGHT_AT) };
    // SAFETY: the caller passes live stack values.
    unsafe { sample(&mut out, &at, &mut segment) };

    out.y
}

/// `Frame_GetOrientedSize`.
unsafe fn oriented_size(body: usize, out: &mut Vec2) {
    // SAFETY: the address is the game's own function with the documented signature.
    let size: unsafe extern "C" fn(usize, *mut Vec2) =
        unsafe { std::mem::transmute(ORIENTED_SIZE) };
    // SAFETY: the caller passes a live body and its own output slot.
    unsafe { size(body, out) };
}

/// A `u8` field, or `0` when it cannot be read.
///
/// `m_cw` is a **byte** (`ShipLink_SnapBodyToAnchor` reads `char [joint+0x110]`), so the probe reads
/// one byte: a four-byte read would pick up the neighbouring flags and flip the motor direction.
fn byte_field(address: usize) -> u8 {
    if mem::readable(address, 1) {
        // SAFETY: the byte was just proved readable.
        unsafe { mem::read::<u8>(address) }
    } else {
        0
    }
}

/// One `f32` field, or `0.0` when it cannot be read (logging only).
fn mem_or_zero(address: usize) -> f32 {
    if mem::readable(address, 4) {
        // SAFETY: the field was just proved readable.
        unsafe { mem::read_f32(address) }
    } else {
        0.0
    }
}

/// Logs a setup problem once per distinct message.
fn complaint(message: &'static str) {
    let mut last = LAST_COMPLAINT
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if last.as_deref() != Some(message) {
        log::warn!("hf_walkers: lift probe: {message}");
        *last = Some(message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_continuation_follows_the_stolen_saves() {
        assert_eq!(CONTINUATION, SITE + STOLEN.len());
        // MOV [RAX+0x10],RBX ; MOV [RAX+0x18],RBP
        assert_eq!(STOLEN, [0x48, 0x89, 0x58, 0x10, 0x48, 0x89, 0x68, 0x18]);
    }

    #[test]
    fn the_trampoline_calls_the_hook_then_replays_and_resumes() {
        let base = 0x1_5000_0000_usize;
        let code = trampoline().build(base).unwrap();

        let hook = physics_frame as *const () as usize;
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
    fn the_game_functions_are_the_documented_addresses() {
        assert_eq!(JOINT_ANGLE, 0x14031c200);
        assert_eq!(SET_MOTOR, 0x1401949d0);
        assert_eq!(UPDATE_LENGTH, 0x140192f50);
        assert_eq!(GROUND_HEIGHT_AT, 0x1402ee0c0);
        assert_eq!(ORIENTED_SIZE, 0x140045700);
    }

    #[test]
    fn the_joint_fields_are_the_link_layout() {
        // `Link_UpdateDistance` reads the anchors at +0x70/+0x88, the length at +0xd8 and clamps it
        // to [+0xe0, +0xdc]; `Joint_SetMotor` reads the b2 joint at +0xc8 and the kind at +0xd0.
        assert_eq!(JOINT_LINK_A, 0x70);
        assert_eq!(JOINT_LINK_B, 0x88);
        assert!(JOINT_LENGTH < JOINT_LENGTH_MAX);
        assert_eq!(JOINT_LENGTH_MAX, 0xdc);
        assert_eq!(JOINT_B2, 0xc8);
        assert_eq!(JOINT_TYPE, 0xd0);
        assert_eq!(JOINT_CW, 0x110);
        assert_eq!(JOINT_SIZE, 0x118);
        assert_eq!(BODY_JOINTS + 8, 0x238);
    }

    #[test]
    fn the_lift_direction_is_the_retract_one() {
        // Vanilla retract with cw clear is the negative motor speed, with cw set the positive one.
        assert_eq!(lift_direction(0), -1.0);
        assert_eq!(lift_direction(1), 1.0);
    }

    #[test]
    fn a_probe_runs_settle_lift_hold_lower() {
        assert_eq!(Phase::Settle.name(), "settling");
        assert_eq!(Phase::Lift.name(), "lifting");
        assert_eq!(Phase::Hold.name(), "holding");
        assert_eq!(Phase::Lower.name(), "lowering");
        assert_eq!(Outcome::RoundTrip.text(), "up and back down");
        assert!(SETTLE_SECONDS > 0.0);
    }

    #[test]
    fn the_reach_tolerance_is_about_one_degree() {
        // The motor approaches its target asymptotically; a stroke that ends a degree short has
        // arrived.
        let degrees = REACH_RADIANS.to_degrees();
        assert!((0.5..=1.5).contains(&degrees), "{degrees} deg");
        // The stall test compares a rate against the commanded speed, so it cannot fire on arrival.
        assert!((0.0..1.0).contains(&STALL_SPEED_FRACTION));
        assert!(STALL_SECONDS > 0.0);
    }

    #[test]
    fn a_probe_travels_its_target_in_the_lifted_direction() {
        let start = -1.5708_f32;
        let target = 25.0_f32.to_radians();
        let direction = lift_direction(0);

        // The hip moving down (a negative angle) is a lift with direction -1.
        let current = start + direction * 0.2;
        let travelled = (current - start) * direction;
        assert!(travelled > 0.0 && travelled < target);

        let done = start + direction * target;
        assert!(((done - start) * direction - target).abs() < 1e-6);
    }
}
