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
use config::Mode;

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
/// `Joint.shiftB` (the B-side pin, in the B body's own frame) and `Joint.shiftA`.
const JOINT_SHIFT_B: usize = 0xec;
const JOINT_SHIFT_A: usize = 0xe4;
/// `b2DistanceJoint::m_frequencyHz`.
const B2_JOINT_FREQUENCY: usize = 0x80;
/// `b2Body::sweep.a`, which is what `b2RevoluteJoint_GetJointAngle` reads.
const B2_BODY_ANGLE: usize = 0x38;
/// `b2Body::m_linearVelocity` (x, y) and `m_angularVelocity` (`box2d-struct-layouts.md`).
const B2_LINEAR_VELOCITY: usize = 0x40;
const B2_ANGULAR_VELOCITY: usize = 0x48;
/// `Body` local→world point transform: vtable slot `+0xe8` (`Body::get_world_pos`), the same one
/// the placement code reads the hull centre through. It accumulates the master chain itself.
const LOCAL_TO_WORLD_SLOT: usize = 0xe8;
/// The joint servo: motor speed = error x gain, capped, with a small deadband.
const SERVO_GAIN: f32 = 8.0;
const SERVO_MAX_SPEED: f32 = 3.0;
const SERVO_DEADBAND: f32 = 0.01;
/// The most a single [`pin_foot`] may move a foot in one frame, in game units.
///
/// The pin is a teleport: several units in one frame is a velocity impulse, and it is what can throw a
/// ship into the air when a plant ends up far from its foot. A foot one or two units off is reeled in
/// over a few frames instead.
///
/// It is also the mod's **blackout** lever. The game's G-force overlay is fed the hull's displacement
/// per frame over the frame length, once per frame, and its gain saturates at `speed² >= 16000`
/// (`800000` divisor, `0.02` per frame at the vanilla 50), i.e. **126 units per second**, while the
/// vanilla decay is 0.5/s, so anything above ~89 u/s accumulates. At 100 fps the old `1.0` was exactly
/// 100 u/s - above that threshold - so a pin that had to pull a drifting foot home every frame could
/// darken the screen by itself (2026-12-09, `walkersmall2biglegs2`). Half a unit per frame is 50 u/s at
/// 100 fps and still fourteen times the fastest gait.
const PIN_MAX_STEP: f32 = 0.5;

/// `Body` fields the probe reads.
const BODY_JOINTS: usize = 0x230;
const BODY_LOGIC: usize = 0x3c4;
/// The body's own b2 body (`Body+0x178`).
const BODY_B2: usize = 0x178;
/// `b2Body+0x04`: the flag word (`0x02` = awake) - `hf_notes/docs/findings/physics/box2d-struct-layouts.md`.
const B2_FLAGS: usize = 0x04;
const B2_FLAG_AWAKE: u32 = 0x02;
/// `b2Body+0xAC`: the sleep timer box2d counts up toward `autoSleep`.
const B2_SLEEP_TIME: usize = 0xac;
/// The part's mesh bounding box: centre (`+0x210/+0x214`) and width/height (`+0x218/+0x21c`), in
/// part-local coordinates (`Body_ComputeMeshBounds 0x140054720`).
const BODY_MESH_CENTRE: usize = 0x210;
const BODY_MESH_SIZE: usize = 0x218;
/// The player's own ship (`Profile_IsPlayerShip` tests exactly this byte).
const BODY_PLAYER: usize = 0xbd4;
/// The creature's gear aggregate: `3` = deployed.
const CREATURE_GEAR: usize = 0xb48;
const GEAR_DEPLOYED: i32 = 3;
/// The vanilla landing-gear logic id.
const LEG_LOGIC: i32 = 400;

/// The `Joint` chain and bodies of one leg assembly, as the probe needs them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Assembly {
    pub(crate) thigh: usize,
    pub(crate) calf: usize,
    pub(crate) hip: usize,
    pub(crate) hip_strut: usize,
    pub(crate) knee: usize,
    pub(crate) knee_strut: usize,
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

/// The two-link model of one leg, measured once from the live pose.
///
/// The pins come from the joints' own shifts (thigh-local, the same values `ShipLink_SnapBodyToAnchor`
/// moves the bodies onto), so the model follows the hull exactly; the foot point is the **distal edge
/// of the calf's own bounding box**, a fixed point in the calf frame, so it is the same point at every
/// calf angle (the earlier "lowest point" model drifted with the pose).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ik {
    /// The hip pin in the thigh's own frame (`Joint.shiftB` of the hip).
    pub(crate) hip_shift: Vec2,
    /// Hip pin to knee pin, constant.
    pub(crate) l1: f32,
    /// Knee pin to the foot point, constant.
    pub(crate) l2: f32,
    /// The knee-pin direction relative to the thigh's angle, constant.
    pub(crate) theta0: f32,
    /// The foot-point direction relative to the calf's angle, constant.
    pub(crate) phi0: f32,
    /// The foot point in the calf's own frame (the middle of its distal edge).
    pub(crate) foot_shift: Vec2,
    /// Where the foot point was when the lift started.
    pub(crate) start: Vec2,
    /// Where the foot point should be right now.
    pub(crate) target: Vec2,
}

/// One frame of the leg's IK geometry.
#[derive(Clone, Copy, Debug)]
pub(crate) struct IkPose {
    pub(crate) hip: Vec2,
    pub(crate) a1: f32,
    pub(crate) a2: f32,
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
    mode: Mode,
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
    knee_strut_hz: f32,
    ik: Option<Ik>,
    foot_now: Vec2,
    lift: f32,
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
pub(crate) struct Vec2 {
    pub(crate) x: f32,
    pub(crate) y: f32,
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

/// One physics frame: run the trot, or advance a running probe (the two never run together).
fn tick() {
    let Some(config) = snapshot() else {
        return;
    };

    let dt = frame_delta();

    if config.gait.enabled {
        crate::walk::tick(config, dt);
        return;
    }
    if !config.lift_probe.enabled {
        return;
    }
    if config.lift_probe.mode == Mode::Sweep {
        crate::sweep::tick(config, dt);
        return;
    }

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
pub(crate) fn frame_delta() -> f32 {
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
pub(crate) fn last_player_walker() -> Option<usize> {
    battle::settled_walkers()
        .into_iter()
        .rev()
        .find(|&creature| readable_creature(creature) && player_walker(creature))
}

/// Starts the probe on one leg of the player's walker.
fn arm(config: &'static config::Config) -> Option<Probe> {
    let creature = last_player_walker()?;

    // Never drive a pre-battle ship: the squad card and the parachute drop put it far above the
    // terrain, and the joints it shows are replaced when the battle really spawns it.
    if config.lift_probe.wait_for_ground && !crate::walk::on_ground(creature) {
        return None;
    }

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
    let knee_strut_hz = strut_frequency(assembly.knee_strut);
    let torque = leg_torque(assembly.thigh);
    let count = assemblies.len();
    let target = config.lift_probe.lift_degrees.abs().to_radians();
    let speed = target / config.lift_probe.seconds;

    // The IK model is only meaningful once the leg exists; a leg whose pins cannot be read falls
    // back to the hip stroke, which needs no geometry at all.
    let ik = match config.lift_probe.mode {
        Mode::Hip | Mode::Sweep => None,
        Mode::Ik => match ik_model(assembly) {
            Some(model) => Some(model),
            None => {
                complaint("lift_probe.mode is \"ik\" but the leg's pins could not be read; using the hip stroke");
                None
            }
        },
    };
    let mode = if ik.is_some() { Mode::Ik } else { Mode::Hip };

    log::info!(
        "hf_walkers: lift probe ({mode:?}) on leg {wanted} of {count}, {oid} [{:#x}]: hip {:#x}, \
         start {angle:.3} rad ({start_deg:.1} deg), limits [{lower:.3}, {upper:.3}], cw {cw:.0}, \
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
        mode,
        lift: config.lift_probe.foot_lift,
        ik,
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
        knee_strut_hz,
        foot_now: Vec2 { x: 0.0, y: 0.0 },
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
        set_strut_frequency(assembly.knee_strut, settings.strut_hz);
    }
    servo(assembly.hip_strut);
    servo(assembly.knee_strut);

    if probe.mode == Mode::Ik {
        advance_ik(probe, settings, dt);
        return;
    }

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
    if probe.knee_strut_hz > 0.0 {
        set_strut_frequency(probe.assembly.knee_strut, probe.knee_strut_hz);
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
pub(crate) fn leg_torque(part: usize) -> f32 {
    patches::stats_of_part(part).map_or(0.0, |stats| {
        // SAFETY: `stats_of_part` proved the record readable.
        unsafe { mem::read_f32(stats + patches::STATS_LEG_FORCE) }
    })
}

/// Every leg assembly on the creature: a thigh, its calf, and the two joints of each.
///
/// A knee is a revolute whose B side is a leg part and whose A side is also a leg part, so the
/// thigh is the knee's A side and the calf its B side; the hip is the thigh's own revolute.
pub(crate) fn assemblies(creature: usize) -> Vec<Assembly> {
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

/// True when `joint` is still one of the creature's live hip, knee or strut links.
///
/// The gait and the probes hold joint pointers across frames; a re-spawned ship has new joints, so
/// a stale one must never be written again.
pub(crate) fn owns_joint(creature: usize, joint: usize) -> bool {
    joint != 0
        && assemblies(creature).iter().any(|assembly| {
            assembly.hip == joint
                || assembly.knee == joint
                || assembly.hip_strut == joint
                || assembly.knee_strut == joint
        })
}

/// True when the whole assembly is still one of the creature's live legs.
pub(crate) fn owns_assembly(creature: usize, assembly: Assembly) -> bool {
    assemblies(creature).iter().any(|live| {
        live.thigh == assembly.thigh
            && live.calf == assembly.calf
            && live.hip == assembly.hip
            && live.knee == assembly.knee
            && live.hip_strut == assembly.hip_strut
            && live.knee_strut == assembly.knee_strut
    })
}

/// Advances the probe by one physics frame in IK mode: the foot point follows a straight lift and
/// back, the two joints are solved to it, and the stopwatch drives the phases.
fn advance_ik(probe: &mut Probe, settings: &config::LiftProbe, dt: f32) {
    let assembly = probe.assembly;
    let Some(mut ik) = probe.ik else {
        return;
    };

    probe.phase_elapsed += dt;
    probe.elapsed += dt;

    // Settle: motors off, then the model is taken again from the settled pose.
    if probe.phase == Phase::Settle {
        set_motor(assembly.hip, 0.0, 0.0);
        set_motor(assembly.knee, 0.0, 0.0);
        if probe.phase_elapsed >= SETTLE_SECONDS {
            if let Some(model) = ik_model(assembly) {
                ik = model;
            }
            probe.ik = Some(ik);
            probe.phase = Phase::Lift;
            probe.phase_elapsed = 0.0;
            log::info!(
                "hf_walkers: lift probe settled: foot ({:.1}, {:.1}), thigh {:.1} + calf {:.1} units",
                ik.start.x,
                ik.start.y,
                ik.l1,
                ik.l2
            );
        }

        let settled = sample(probe);
        probe.foot_now = ik.start;
        if probe.elapsed >= probe.last_log + settings.log_interval {
            log_ik_sample(probe, &settled);
            probe.last_log = probe.elapsed;
        }
        return;
    }

    let stroke = settings.seconds.max(1e-3);
    let guard = settings.seconds * 2.0 + 0.5;
    let progress = (probe.phase_elapsed / stroke).clamp(0.0, 1.0);
    let lifted = Vec2 {
        x: ik.start.x,
        y: ik.start.y - probe.lift,
    };
    let target = foot_target(ik.start, lifted, probe.phase, progress);

    let Some(pose) = ik_pose(assembly, ik) else {
        finish(probe, &sample(probe), Outcome::LiftTimeout);
        return;
    };

    match solve_ik(pose.hip, target, ik.l1, ik.l2, ik.theta0, ik.phi0, pose.a1) {
        Some((a1, a2)) => {
            // The revolute joint angles are the world-angle deltas (the parent's angle and the
            // joint's reference cancel in the difference).
            let thigh = wrap_angle(a1 - pose.a1);
            let calf = wrap_angle(a2 - pose.a2);
            let torque = leg_torque(assembly.thigh) * settings.torque_scale;
            servo_joint(assembly.hip, thigh, torque, SERVO_GAIN, SERVO_MAX_SPEED);
            servo_joint(
                assembly.knee,
                calf - thigh,
                torque,
                SERVO_GAIN,
                SERVO_MAX_SPEED,
            );

            // The point the solver is putting on the target, for the log line.
            let knee = offset(pose.hip, polar(ik.l1, a1 + ik.theta0));
            probe.foot_now = offset(knee, polar(ik.l2, a2 + ik.phi0));
        }
        None => {
            // The target is on the hip itself (degenerate); do not spin the motors.
            set_motor(assembly.hip, 0.0, 0.0);
            set_motor(assembly.knee, 0.0, 0.0);
            probe.foot_now = ik.start;
        }
    }

    ik.target = target;
    probe.ik = Some(ik);

    let current = sample(probe);
    probe.max_clearance = probe.max_clearance.max(current.clearance);
    if probe.elapsed >= probe.last_log + settings.log_interval {
        log_ik_sample(probe, &current);
        probe.last_log = probe.elapsed;
    }

    match probe.phase {
        Phase::Lift if progress >= 1.0 => {
            probe.phase = Phase::Hold;
            probe.phase_elapsed = 0.0;
        }
        Phase::Hold if probe.phase_elapsed >= settings.hold_seconds => {
            probe.phase = Phase::Lower;
            probe.phase_elapsed = 0.0;
        }
        Phase::Lower if progress >= 1.0 => {
            set_motor(assembly.hip, 0.0, 0.0);
            set_motor(assembly.knee, 0.0, 0.0);
            finish(probe, &current, Outcome::RoundTrip);
            return;
        }
        _ => {}
    }

    if probe.phase_elapsed >= guard {
        finish(probe, &current, Outcome::LowerTimeout);
    }
}

/// One line per interval in IK mode.
fn log_ik_sample(probe: &Probe, sample: &Sample) {
    let target = probe.ik.map_or(
        Vec2 {
            x: f32::NAN,
            y: f32::NAN,
        },
        |ik| ik.target,
    );
    let error = distance(probe.foot_now, target);

    log::info!(
        "hf_walkers: lift probe {elapsed:.2} s {phase}: foot ({fx:.1}, {fy:.1}) target \
         ({tx:.1}, {ty:.1}) err {error:.2}, hip {hip:.3} rad ({hip_deg:.1} deg), knee {knee:.3} \
         rad ({knee_deg:.1} deg), clearance {clearance:.1}, hull {hull:.1}, strut {strut:.1} at \
         {strut_hz:.2} Hz",
        elapsed = probe.elapsed,
        phase = probe.phase.name(),
        fx = probe.foot_now.x,
        fy = probe.foot_now.y,
        tx = target.x,
        ty = target.y,
        hip = sample.hip,
        hip_deg = sample.hip.to_degrees(),
        knee = sample.knee,
        knee_deg = sample.knee.to_degrees(),
        clearance = sample.clearance,
        hull = sample.hull,
        strut = sample.hip_length,
        strut_hz = sample.strut_hz,
    );
}

/// Measures the leg's two-link model from the live pose.
pub(crate) fn ik_model(assembly: Assembly) -> Option<Ik> {
    let hip_shift = joint_shift(assembly.hip, JOINT_SHIFT_B)?;
    let knee_shift = joint_shift(assembly.knee, JOINT_SHIFT_A)?;
    let hip = local_to_world(assembly.thigh, hip_shift)?;
    let knee = local_to_world(assembly.thigh, knee_shift)?;
    let l1 = distance(hip, knee);
    if !(l1 > 0.5) {
        return None;
    }

    let a1 = body_angle(assembly.thigh)?;
    let a2 = body_angle(assembly.calf)?;
    let foot_shift = calf_tip(assembly.calf, assembly.knee)?;
    let foot = local_to_world(assembly.calf, foot_shift)?;
    let l2 = distance(knee, foot);
    if !(l2 > 0.5) {
        return None;
    }

    Some(Ik {
        hip_shift,
        l1,
        l2,
        theta0: wrap_angle(angle_between(hip, knee) - a1),
        phi0: wrap_angle(angle_between(knee, foot) - a2),
        foot_shift,
        start: foot,
        target: foot,
    })
}

/// The calf-local point at the middle of its **distal edge**: the two corners of the part's own
/// bounding box farthest from the knee pin, averaged.
///
/// The game's own `Frame_GetOrientedSize` only swaps W/H near 90 degrees, so it is not the lowest
/// point at any other calf angle; this point is fixed in the calf frame instead, which is what the
/// two-link model needs.
fn calf_tip(calf: usize, knee_joint: usize) -> Option<Vec2> {
    let pin = joint_shift(knee_joint, JOINT_SHIFT_B)?;
    let (centre, width, height) = mesh_box(calf)?;

    let half = Vec2 {
        x: width * 0.5,
        y: height * 0.5,
    };
    let corners = [
        offset(
            centre,
            Vec2 {
                x: -half.x,
                y: -half.y,
            },
        ),
        offset(
            centre,
            Vec2 {
                x: half.x,
                y: -half.y,
            },
        ),
        offset(
            centre,
            Vec2 {
                x: half.x,
                y: half.y,
            },
        ),
        offset(
            centre,
            Vec2 {
                x: -half.x,
                y: half.y,
            },
        ),
    ];

    // The two corners farthest from the knee pin (the distal edge), averaged.
    let mut first = corners[0];
    let mut second = corners[1];
    let mut first_d = distance(pin, corners[0]);
    let mut second_d = distance(pin, corners[1]);
    if second_d > first_d {
        std::mem::swap(&mut first, &mut second);
        std::mem::swap(&mut first_d, &mut second_d);
    }
    for corner in &corners[2..] {
        let d = distance(pin, *corner);
        if d > first_d {
            second = first;
            second_d = first_d;
            first = *corner;
            first_d = d;
        } else if d > second_d {
            second = *corner;
            second_d = d;
        }
    }

    Some(Vec2 {
        x: (first.x + second.x) * 0.5,
        y: (first.y + second.y) * 0.5,
    })
}

/// The part's mesh bounding box: centre and full width/height, in part-local coordinates.
fn mesh_box(part: usize) -> Option<(Vec2, f32, f32)> {
    if part == 0 || !mem::readable(part + BODY_MESH_CENTRE, 0x10) {
        return None;
    }

    // SAFETY: the four floats were just proved readable.
    let (centre, width, height) = unsafe {
        (
            Vec2 {
                x: mem::read_f32(part + BODY_MESH_CENTRE),
                y: mem::read_f32(part + BODY_MESH_CENTRE + 4),
            },
            mem::read_f32(part + BODY_MESH_SIZE),
            mem::read_f32(part + BODY_MESH_SIZE + 4),
        )
    };
    let usable = centre.x.is_finite()
        && centre.y.is_finite()
        && width.is_finite()
        && height.is_finite()
        && width > 0.1
        && height > 0.1;
    usable.then_some((centre, width, height))
}

/// The leg's live geometry: the two pins, the foot point and the two body angles.
pub(crate) fn ik_pose(assembly: Assembly, ik: Ik) -> Option<IkPose> {
    let hip = local_to_world(assembly.thigh, ik.hip_shift)?;
    let a1 = body_angle(assembly.thigh)?;
    let a2 = body_angle(assembly.calf)?;

    Some(IkPose { hip, a1, a2 })
}

/// The hip pin in world space (the point each leg swings around).
pub(crate) fn hip_point(assembly: Assembly) -> Option<Vec2> {
    let shift = joint_shift(assembly.hip, JOINT_SHIFT_B)?;
    local_to_world(assembly.thigh, shift)
}

/// The foot point a solved pose puts on the ground.
///
/// `theta0` is the knee pin's direction relative to the thigh's angle and `phi0` the foot point's
/// direction relative to the calf's, both measured once at arming.
pub(crate) fn foot_at(ik: Ik, hip: Vec2, a1: f32, a2: f32) -> Vec2 {
    let knee = offset(hip, polar(ik.l1, a1 + ik.theta0));
    offset(knee, polar(ik.l2, a2 + ik.phi0))
}

/// The most of `l1 + l2` the IK will aim at: the knee stays about 28 degrees off straight, so a freed
/// joint cannot be driven past straight (which inverts the knee).
const KNEE_EXTEND: f32 = 0.97;

/// Solves the two-link leg for a foot target.
///
/// `theta0` is the knee pin's direction relative to the thigh's angle and `phi0` the foot point's
/// direction relative to the calf's, both measured once; `a1_now` picks the IK branch that is
/// closest to the current pose, so the knee never flips sides mid-stroke.
pub(crate) fn solve_ik(
    hip: Vec2,
    target: Vec2,
    l1: f32,
    l2: f32,
    theta0: f32,
    phi0: f32,
    a1_now: f32,
) -> Option<(f32, f32)> {
    let dx = target.x - hip.x;
    let dy = target.y - hip.y;
    let raw = (dx * dx + dy * dy).sqrt();
    if !raw.is_finite() || raw < 1e-4 {
        return None;
    }

    // Keep the target off the two singularities (fully folded / fully stretched). The stretched end
    // is the dangerous one: at `d = l1 + l2` the calf's direction is ill-conditioned, so the solver
    // returns a knee angle that is straight or past straight, and a freed joint then follows it —
    // 2026-12-08: the height/pitch hold pushed the legs to full extension and they "broke" (the knee
    // inverting). `KNEE_EXTEND` keeps the knee at ~28 degrees off straight at worst, which is still the
    // "nearly straight" look a long leading plant wants.
    let shortest = (l1 - l2).abs() + 1e-3;
    let longest = (KNEE_EXTEND * (l1 + l2)).max(shortest + 1e-3);
    let d = raw.clamp(shortest, longest);
    let reach = Vec2 {
        x: hip.x + dx / raw * d,
        y: hip.y + dy / raw * d,
    };

    let cos_alpha = ((l1 * l1 + d * d - l2 * l2) / (2.0 * l1 * d)).clamp(-1.0, 1.0);
    let alpha = cos_alpha.acos();
    let line = dy.atan2(dx);

    let first = wrap_angle(line + alpha - theta0);
    let second = wrap_angle(line - alpha - theta0);
    let a1 = if wrap_angle(first - a1_now).abs() <= wrap_angle(second - a1_now).abs() {
        first
    } else {
        second
    };

    let knee = offset(hip, polar(l1, a1 + theta0));
    let a2 = wrap_angle((reach.y - knee.y).atan2(reach.x - knee.x) - phi0);

    Some((a1, a2))
}

/// The world point of a joint's pin, in one of its bodies' frames.
fn joint_shift(joint: usize, offset: usize) -> Option<Vec2> {
    if joint == 0 || !mem::readable(joint + offset, 8) {
        return None;
    }

    // SAFETY: the field range was just proved readable.
    let point = unsafe {
        Vec2 {
            x: mem::read_f32(joint + offset),
            y: mem::read_f32(joint + offset + 4),
        }
    };
    point.x.is_finite().then_some(point)
}

/// A `Body`'s local→world point transform (vtable slot 3), the one the leg snap uses.
pub(crate) fn local_to_world(part: usize, point: Vec2) -> Option<Vec2> {
    if !mem::readable(part, 8) {
        return None;
    }

    // SAFETY: the object header was just proved readable.
    let vtable = unsafe { mem::read::<usize>(part) };
    if !crate::in_image(vtable) || !mem::readable(vtable + LOCAL_TO_WORLD_SLOT, 8) {
        return None;
    }

    // SAFETY: the vtable slot was just proved readable.
    let function = unsafe { mem::read::<usize>(vtable + LOCAL_TO_WORLD_SLOT) };
    if !crate::in_image(function) {
        return None;
    }

    // SAFETY: the slot is the game's own point transform and the part is live.
    let transform: unsafe extern "C" fn(usize, *mut Vec2) =
        unsafe { std::mem::transmute(function) };
    let mut out = point;
    // SAFETY: the caller passes a live part and its own point.
    unsafe { transform(part, &mut out) };

    (out.x.is_finite() && out.y.is_finite()).then_some(out)
}

/// The body's own b2 angle (`b2Body::sweep.a`).
pub(crate) fn body_angle(part: usize) -> Option<f32> {
    if !mem::readable(part + BODY_B2, 8) {
        return None;
    }

    // SAFETY: the field was just proved readable.
    let b2 = unsafe { mem::read::<usize>(part + BODY_B2) };
    if b2 == 0 || !mem::readable(b2 + B2_BODY_ANGLE, 4) {
        return None;
    }

    // SAFETY: the b2 body was just proved readable.
    let angle = unsafe { mem::read_f32(b2 + B2_BODY_ANGLE) };
    angle.is_finite().then_some(angle)
}

/// Teleports a part so its foot point (the calf-local `shift`) sits exactly on `plant`.
///
/// This is the hard half of the grip: zeroing the velocity only damps the creep, while moving the
/// body back every frame pins the foot to the ground the way a temporary joint would, without
/// creating a joint for the game to tear down. The reaction goes through the leg's own joints, so
/// the hull is what has to move.
pub(crate) fn pin_foot(part: usize, shift: Vec2, plant: Vec2) -> bool {
    let Some(world) = battle::world_point(part) else {
        return false;
    };
    let Some(foot) = local_to_world(part, shift) else {
        return false;
    };
    let (dx, dy) = (plant.x - foot.x, plant.y - foot.y);
    if !dx.is_finite() || !dy.is_finite() {
        return false;
    }

    // Bound the correction: a teleport of several units in one frame is a velocity impulse the hull
    // cannot absorb, and it is what throws a ship into the air when a plant ends up far from its foot
    // (2026-12-08). A foot a couple of units off is reeled in over a few frames instead.
    let length = (dx * dx + dy * dy).sqrt();
    let (dx, dy) = if length > PIN_MAX_STEP {
        (dx / length * PIN_MAX_STEP, dy / length * PIN_MAX_STEP)
    } else {
        (dx, dy)
    };

    // SAFETY: the part belongs to the probed creature and has its own b2 body.
    unsafe { battle::move_body(part, world.x + dx, world.y + dy) };
    true
}

/// Keeps a part's b2 body awake.
///
/// A settled rig falls asleep under box2d's `autoSleep` (0.5 s under the thresholds), and **nothing this
/// stage does wakes it**: `Joint_SetMotor` does not, and neither does reading a joint. box2d's `Solve`
/// skips an island whose bodies are asleep and `Advance` does not integrate a sleeping body, so a trot
/// that has stood still stops answering its own servo - the hull froze mid-pose for the rest of the
/// battle in the 2026-12-09 12:05 log (identical `a1`/`j1` to three decimals for eight seconds with the
/// servo still asking for 1.3 degrees).
///
/// b2's own `SetAwake` also walks every contact and joint of the body; setting the `awake` flag and
/// clearing the sleep timer is what a mod can do from outside. box2d rewrites the island bit every step
/// and rewrites the timer from the body's motion, which is why this is not a `SetAwake` replacement for
/// a body that must start *moving* - it is one that keeps an existing island being solved.
pub(crate) fn wake_body(part: usize) {
    // SAFETY: the caller passes a part of the armed creature whose b2 body it already used this frame,
    // so no `VirtualQuery` is spent here (a guard per body per frame was the overlay's lag).
    unsafe {
        let b2 = mem::read::<usize>(part + BODY_B2);
        if b2 == 0 {
            return;
        }

        let flags = mem::read::<u32>(b2 + B2_FLAGS);
        if flags & B2_FLAG_AWAKE == 0 {
            mem::write_u32(b2 + B2_FLAGS, flags | B2_FLAG_AWAKE);
        }

        mem::write_f32(b2 + B2_SLEEP_TIME, 0.0);
    }
}

/// Zeroes a part's b2 velocity, so a planted foot stays where it is planted.
///
/// The physics hook runs before `b2World_Step`, so this drops the velocity the previous step left
/// on the body; the joints still solve, which lets the hull move over a foot that no longer creeps
/// with it. That is how a stance leg gets traction instead of sliding.
pub(crate) fn hold_body(part: usize) -> bool {
    if !mem::readable(part + BODY_B2, 8) {
        return false;
    }

    // SAFETY: the field was just proved readable.
    let b2 = unsafe { mem::read::<usize>(part + BODY_B2) };
    if b2 == 0 || !mem::readable(b2 + B2_LINEAR_VELOCITY, 12) {
        return false;
    }

    // SAFETY: the velocity fields were just proved readable, and the body is live.
    unsafe {
        mem::write_f32(b2 + B2_LINEAR_VELOCITY, 0.0);
        mem::write_f32(b2 + B2_LINEAR_VELOCITY + 4, 0.0);
        mem::write_f32(b2 + B2_ANGULAR_VELOCITY, 0.0);
    }
    true
}

/// The part's b2 linear velocity `(vx, vy)`, or `None` when it has no body yet.
pub(crate) fn body_velocity(part: usize) -> Option<Vec2> {
    if !mem::readable(part + BODY_B2, 8) {
        return None;
    }

    // SAFETY: the field was just proved readable.
    let b2 = unsafe { mem::read::<usize>(part + BODY_B2) };
    if b2 == 0 || !mem::readable(b2 + B2_LINEAR_VELOCITY, 8) {
        return None;
    }

    // SAFETY: the velocity fields were just proved readable.
    let velocity = unsafe {
        Vec2 {
            x: mem::read_f32(b2 + B2_LINEAR_VELOCITY),
            y: mem::read_f32(b2 + B2_LINEAR_VELOCITY + 4),
        }
    };
    velocity.x.is_finite().then_some(velocity)
}

/// The part's b2 angular velocity, in radians per second, or `None` when it has no body yet.
///
/// It is the derivative of the angle [`body_angle`] returns (both read `b2Body::sweep.a` and its
/// velocity), so a hold that opposes it opposes the way the body is actually turning, with the same
/// sign as the angle it corrects.
pub(crate) fn body_angular_velocity(part: usize) -> Option<f32> {
    if !mem::readable(part + BODY_B2, 8) {
        return None;
    }

    // SAFETY: the field was just proved readable.
    let b2 = unsafe { mem::read::<usize>(part + BODY_B2) };
    if b2 == 0 || !mem::readable(b2 + B2_ANGULAR_VELOCITY, 4) {
        return None;
    }

    // SAFETY: the velocity field was just proved readable, and the body is live.
    let omega = unsafe { mem::read_f32(b2 + B2_ANGULAR_VELOCITY) };
    omega.is_finite().then_some(omega)
}

/// The world position of a point fixed in a part's own frame (the calf's foot tip).
pub(crate) fn foot_world(part: usize, shift: Vec2) -> Option<Vec2> {
    local_to_world(part, shift)
}

/// Where the foot point should be in a given phase of the cycle.
///
/// The lift goes `start -> lifted`, the hold stays at `lifted`, and the lowering goes
/// `lifted -> start`; the two ends have to meet the hold, or the target jumps at the transition.
fn foot_target(start: Vec2, lifted: Vec2, phase: Phase, progress: f32) -> Vec2 {
    match phase {
        Phase::Hold => lifted,
        Phase::Lower => lerp(lifted, start, progress),
        _ => lerp(start, lifted, progress),
    }
}

/// Drives one revolute at a commanded speed (the trot's PD output), clamped to `max_speed`.
///
/// A rate inside the deadband **brakes** the joint instead of letting it coast: `set_motor(0, torque)`
/// asks for zero relative speed and the motor holds whatever it needs up to `torque`, so the loaded
/// hull cannot creep through the leg while the servo thinks it has arrived (2026-12-08: an idle hull
/// drifted 5-14 units with the foot targets still exactly on their plants, because a coasting joint in
/// the deadband is free).
pub(crate) fn drive_joint(joint: usize, rate: f32, torque: f32, max_speed: f32) {
    if !rate.is_finite() || rate.abs() < SERVO_DEADBAND {
        set_motor(joint, 0.0, torque);
        return;
    }

    set_motor(joint, rate.clamp(-max_speed, max_speed), torque);
}

/// Drives one revolute toward an angle error.
pub(crate) fn servo_joint(joint: usize, error: f32, torque: f32, gain: f32, max_speed: f32) {
    if error.abs() <= SERVO_DEADBAND {
        // Brake, never coast (see `drive_joint`).
        set_motor(joint, 0.0, torque);
        return;
    }

    let speed = (error * gain).clamp(-max_speed, max_speed);
    set_motor(joint, speed, torque);
}

/// `from + (len cos angle, len sin angle)`.
pub(crate) fn polar(len: f32, angle: f32) -> Vec2 {
    Vec2 {
        x: len * angle.cos(),
        y: len * angle.sin(),
    }
}

pub(crate) fn offset(point: Vec2, delta: Vec2) -> Vec2 {
    Vec2 {
        x: point.x + delta.x,
        y: point.y + delta.y,
    }
}

pub(crate) fn lerp(from: Vec2, to: Vec2, t: f32) -> Vec2 {
    Vec2 {
        x: from.x + (to.x - from.x) * t,
        y: from.y + (to.y - from.y) * t,
    }
}

pub(crate) fn distance(a: Vec2, b: Vec2) -> f32 {
    ((b.x - a.x) * (b.x - a.x) + (b.y - a.y) * (b.y - a.y)).sqrt()
}

pub(crate) fn angle_between(from: Vec2, to: Vec2) -> f32 {
    (to.y - from.y).atan2(to.x - from.x)
}

/// Wraps an angle into `[-pi, pi)`.
pub(crate) fn wrap_angle(angle: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    (angle + PI).rem_euclid(TAU) - PI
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
pub(crate) fn set_motor(joint: usize, speed: f32, torque: f32) {
    if joint == 0 {
        return;
    }

    // SAFETY: the joint was found in the probed creature's own joint list.
    let set: unsafe extern "C" fn(usize, f32, f32) = unsafe { std::mem::transmute(SET_MOTOR) };
    // SAFETY: the caller passes a live joint of the probed creature.
    unsafe { set(joint, speed, torque) };
}

/// `Link_UpdateDistance`: rewrite the strut's length from the current anchor distance.
pub(crate) fn servo(joint: usize) {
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
pub(crate) fn strut_frequency(joint: usize) -> f32 {
    strut_b2(joint).map_or(0.0, |b2| {
        // SAFETY: `strut_b2` proved the field readable.
        unsafe { mem::read_f32(b2 + B2_JOINT_FREQUENCY) }
    })
}

/// Writes the strut's b2 spring frequency, which is what vanilla's state machine softens while a
/// leg is moving (1 Hz) and restores on arrival.
pub(crate) fn set_strut_frequency(joint: usize, hertz: f32) {
    let Some(b2) = strut_b2(joint) else {
        return;
    };

    // SAFETY: `strut_b2` proved the field writable as part of a live joint.
    unsafe { mem::write_f32(b2 + B2_JOINT_FREQUENCY, hertz) };
}

/// The relative joint angle of a revolute, or `NaN` when its b2 joint is not there yet.
pub(crate) fn joint_angle(joint: usize) -> f32 {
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

/// The walkable ground under `x`, or `NaN` when no ground can be read.
///
/// The real surface is the ground bricks' own top faces ([`crate::terrain::surface_at`], chosen against
/// the polyline so a foreign body is never preferred): their height varies per brick and sits
/// 13.7..18.7 units above the generator's polyline, which is why the `ground_height_offset` average
/// left feet floating or sunk. The polyline is the fallback for a point with no brick nearby (the map,
/// the squad card, a gap between bricks).
pub(crate) fn ground_under(x: f32) -> f32 {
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

    let offset = crate::snapshot().map_or(0.0, |config| config.ground_height_offset);
    let prior = out.y - offset;

    crate::terrain::surface_at(x, prior).unwrap_or(prior)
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
    fn the_b2_velocity_fields_are_the_documented_offsets() {
        // `hf_notes/docs/findings/physics/box2d-struct-layouts.md`: linear velocity at +0x40,
        // angular velocity at +0x48, both `[V]`; the angle above them at +0x38.
        assert_eq!(B2_LINEAR_VELOCITY, 0x40);
        assert_eq!(B2_ANGULAR_VELOCITY, 0x48);
        assert_eq!(B2_ANGULAR_VELOCITY - B2_LINEAR_VELOCITY, 8);
        assert!(B2_BODY_ANGLE < B2_LINEAR_VELOCITY);
        assert_eq!(BODY_B2, 0x178, "Body + 0x178 is the b2 body");
    }

    #[test]
    fn the_lift_direction_is_the_retract_one() {
        // Vanilla retract with cw clear is the negative motor speed, with cw set the positive one.
        assert_eq!(lift_direction(0), -1.0);
        assert_eq!(lift_direction(1), 1.0);
    }

    #[test]
    fn the_foot_target_does_not_jump_between_phases() {
        let start = Vec2 { x: 0.0, y: 10.0 };
        let lifted = Vec2 { x: 0.0, y: -2.0 };

        assert_eq!(foot_target(start, lifted, Phase::Lift, 0.0), start);
        assert_eq!(foot_target(start, lifted, Phase::Lift, 1.0), lifted);
        assert_eq!(foot_target(start, lifted, Phase::Hold, 0.0), lifted);
        assert_eq!(foot_target(start, lifted, Phase::Lower, 0.0), lifted);
        assert_eq!(foot_target(start, lifted, Phase::Lower, 1.0), start);

        // Nothing in between snaps: every step is small.
        let halfway = foot_target(start, lifted, Phase::Lift, 0.5);
        assert!((halfway.y - 4.0).abs() < 1e-5, "{halfway:?}");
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
    fn the_ik_puts_the_foot_on_its_target() {
        // A synthetic leg: the hip at the origin, a 10-unit thigh and a 10-unit calf, both pins
        // straight along the body's own angle.
        let hip = Vec2 { x: 0.0, y: 0.0 };
        let (l1, l2) = (10.0_f32, 10.0_f32);
        let target = Vec2 { x: 12.0, y: 6.0 };

        let (a1, a2) = solve_ik(hip, target, l1, l2, 0.0, 0.0, 0.3).expect("reachable");

        let knee = offset(hip, polar(l1, a1));
        let foot = offset(knee, polar(l2, a2));
        assert!(distance(foot, target) < 1e-3, "{foot:?} vs {target:?}");
    }

    #[test]
    fn the_ik_keeps_the_knee_on_the_side_the_pose_is_on() {
        let hip = Vec2 { x: 0.0, y: 0.0 };
        let target = Vec2 { x: 12.0, y: 6.0 };

        // Two valid branches; the one nearest the current thigh angle wins.
        let (low, _) = solve_ik(hip, target, 10.0, 10.0, 0.0, 0.0, -0.5).unwrap();
        let (high, _) = solve_ik(hip, target, 10.0, 10.0, 0.0, 0.0, 1.5).unwrap();

        assert!((low - high).abs() > 0.1, "the branches differ");
        assert!((low + 0.5).abs() < (low - 1.5).abs());
        assert!((high - 1.5).abs() < (high + 0.5).abs());
    }

    #[test]
    fn an_unreachable_target_stops_short_of_a_straight_knee() {
        let hip = Vec2 { x: 0.0, y: 0.0 };
        let far = Vec2 { x: 100.0, y: 0.0 };
        let (a1, a2) = solve_ik(hip, far, 10.0, 10.0, 0.0, 0.0, 0.0).unwrap();

        let knee = offset(hip, polar(10.0, a1));
        let foot = offset(knee, polar(10.0, a2));
        let reach = distance(foot, hip);
        // Never a straight (or past-straight) knee: the solver would be at its singularity there and a
        // freed joint inverts.
        assert!(reach <= KNEE_EXTEND * 20.0 + 1e-3, "{reach}");
        assert!(
            reach > 0.95 * 20.0,
            "still near the leg's own length, {reach}"
        );
        assert!(foot.x > 0.0 && foot.y.abs() < 0.1, "{foot:?}");

        // The knee's interior angle is well off 180 degrees.
        let interior = (a2 - a1).abs();
        assert!(interior > 0.2, "knee {interior} rad off straight");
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
