//! Phase 4, second code: the near-pair trot.
//!
//! Two legs walk the hull: the one at the low x and the one at the high x of the ship, half a cycle
//! apart. Each leg alternates a **stance** (the foot point is pinned to a world point and the
//! servos carry the hull over it) with a **swing** (the foot point arcs to the next plant, half a
//! stride ahead of the hip and on the ground).
//!
//! The controller never writes a hull position, velocity or impulse: the hull moves only because the
//! planted feet push against the ground. That is the whole point of the stage.
//!
//! `A` and `D` (configurable) pick the direction and keep the gait running; releasing them finishes
//! the cycle and stands, because the cycle ends at the moment both legs are planted.
//!
//! Everything geometric is shared with the lift probe (`crate::gait`): the two-link model, the pin
//! transforms and the IK solver.

use std::f32::consts::{FRAC_PI_2, PI};
use std::sync::Mutex;

use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;

use crate::designation::{self, Corner, Segment};
use crate::gait::{self, Assembly, Ik, Vec2};
use crate::{config, mem};

/// How long after the spawn the model is taken, so the joints have settled onto their limits.
const SETTLE_SECONDS: f32 = 0.5;
/// The two legs of the trot are half a cycle apart.
const REAR_OFFSET: f32 = 0.5;
/// A plant is kept inside this fraction of the leg's full reach.
///
/// This is the hard limit the IK and the repairs may use; **plants** are planned to [`PLANT_MARGIN`]
/// instead, which leaves the couple the height/pitch holds ask for somewhere to go.
const REACH_MARGIN: f32 = 0.95;
/// The fraction of the leg a **plant** is placed inside, so a stance starts with room to extend.
///
/// A plant at `REACH_MARGIN` has nothing left: the holds need one end of the hull to lengthen its legs
/// (a wish below the plant) and the other to shorten, and at 0.95 both are at the cone and the reach
/// line already (2026-12-08, 03:17: `calf +61` clipped and `reach 0.98 -> 1.04` on the leading leg,
/// which then went `passive (plant out of reach)` and left the hull on three legs).
const PLANT_MARGIN: f32 = 0.90;
/// The most pitch a stance leg's hold may ask for, in radians (about 20 degrees).
///
/// It bounds the P and D terms together: at an 18-unit hip offset 20 degrees is already ~6 units of
/// wish, more than a leg has room for, and beyond it the hold would be answering a tip the gait
/// cannot catch anyway (the tip guard ends the run at 34 degrees). Without the bound the D term took
/// a 0.5 rad/s frame at 36.8 s in the 2026-12-08 02:43 log into `hold -10` on one leg and `+9.5` on
/// the other, a one-frame kick that lifted a planted foot at 2 u/s.
const HOLD_PITCH_LIMIT: f32 = 0.35;
/// The furthest a hold may throw a stance's foot wish away from its plant, as a fraction of the leg.
///
/// A hold is a **displacement** command: the pin turns the wish offset into hull motion, so an offset
/// of half a leg is the hull being told to move half a leg at that end. The pitch term scales with
/// `hip_x - hull_x`, and on a wide rig that lever is more than the leg is long (2026-12-09,
/// `walkersmall2biglegs2`: hips 107 units apart on 47.5-unit legs, so a 3-second-lookahead D term on a
/// 5 deg/s rock asked for **18 units** of offset, both ways, every half second - the legs shook the
/// hull into a g-force blackout while it stood still). 15 % of the leg is the most that reads as a
/// correction rather than a limb throw.
const HOLD_OFFSET_LIMIT: f32 = 0.15;
/// How long the two holds look back when they read a rate, in game seconds.
///
/// Both D terms read a rate the game reports per frame: the hull's rate of rise and its angular rate.
/// At 100 fps that reading is mostly the frame's own noise - the frame body's angular velocity flips
/// by a couple of hundredths of a radian per second every frame, and `pitch_rate_gain 3` on a 52-unit
/// hip lever turns that into a wish that swings from `-7.1` to `+7.1` (both `HOLD_OFFSET_LIMIT`)
/// **every frame**, above the foot one frame and below it the next. The user watched exactly that:
/// *"the white wish position squares are constantly switching, every frame, between being above or
/// below the foot"* (2026-12-09, and the 11:43 log: leg 0's wish `-> (1317.1, 183.0)` /
/// `-> (1317.1, 171.1)` on alternating lines, `hold -6.4` / `+7.1`). A first-order filter this long
/// passes a real step's rate (a second-scale motion) and kills the ~50 Hz noise; it is the difference
/// between a rate and its own quantisation.
const RATE_SMOOTHING_SECONDS: f32 = 0.1;
/// How far from singular the foot-hold Jacobian may get, as a determinant of the leg's two links.
///
/// `det = -l1 l2 sin(a2 + phi0 - a1 - theta0)`, i.e. it vanishes when the leg lies along one line. There
/// is then no joint rate that moves the foot along that line, so the hold asks for nothing that frame
/// rather than for a huge one.
const FOOT_HOLD_SINGULAR: f32 = 1e-3;
/// The fraction of a swing at which the foot reaches its plant; the rest is the settle that lets the
/// servo extend into it (see `drive`).
const SWING_ARRIVE: f32 = 0.8;

/// How far the knee may fold from its arming pose, in degrees.
const KNEE_FOLD: f32 = 140.0;
/// How far the knee may unfold from its arming pose, in degrees.
///
/// The deployed pose is the L (the calf is 90 degrees from the thigh), so straight is 90 degrees away
/// and this stops 15 short of it Р Р†Р вЂљРІР‚Сњ nearly straight, and still impossible to invert. The old movement
/// cone allowed `calf_out` 130, which is 40 degrees *past* straight; the knee inverts there and the leg
/// snaps. `battle::limit_joint` writes this into the **joint** as well, so the aim cone in the config
/// cannot loosen it: widening only `calf_out_degrees` past this value does nothing at all.
const KNEE_UNFOLD: f32 = 75.0;
/// Half the band a joint is locked into while the trot stands still, in radians (about 2.9 degrees).
///
/// The pose is held by the revolute limits themselves, not by a motor torque, so the hull cannot sink
/// under its own weight the way it does against a brake.
const IDLE_LOCK: f32 = 0.05;
/// A foot this far from its plant means the plants belong to another scene; stop instead of
/// dragging the hull across the map.
const STALE_PLANT: f32 = 200.0;
/// Stop walking when the hull has tipped this far (radians) from how it started.
const TIP_LIMIT: f32 = 0.6;
/// How many legs must have lost the ground under them before the trot stands down.
///
/// One is routine: a hull that is high, or on a step, has a single leg out of reach for part of a
/// stance and re-plants it (2026-12-08, the 04:48 walk: 15 such leg-frames in 34 s and no trouble).
/// Two is a hull its legs can no longer hold up: it is either already over, or about to rear, and the
/// leg repairs cannot help because no point on that ground is standable at all.
const GROUND_LOST_LEGS: usize = 2;
/// A hull or hip this far above the terrain is in the air, not standing on it.
const AIRBORNE_GAP: f32 = 100.0;
/// The leg reach the authored distances are scaled from (the default rig's `l1 + l2`).
const REFERENCE_REACH: f32 = 24.0;

/// How much bigger this leg is than the reference rig the config's distances are written for.
///
/// Every distance in the gait is a *length*, so a leg twice as long needs twice the swing clearance and
/// twice the contact band, or it walks in half-size clothing. 2026-12-08, the `walkersmall2biglegs` spawn:
/// `reach 47.5` (scale 1.98), and the 8-unit swing lift, the 2-unit grip band and the 3.5-unit plant snap
/// were all still sized for the 24-unit rig, so the feet dragged, the plants were taken near the hips and
/// the hull climbed out of its legs within six seconds. `stride`, `stance_pull` and `stance_lift` were
/// already scaled; these are the rest.
fn leg_scale(reach: f32) -> f32 {
    if reach > 1.0 {
        (reach / REFERENCE_REACH).clamp(0.5, 3.0)
    } else {
        1.0
    }
}

/// One leg of the trot.
#[derive(Clone, Copy, Debug)]
struct Leg {
    assembly: Assembly,
    ik: Ik,
    /// Where the foot point stands while this leg carries the hull.
    plant: Vec2,
    /// Where the swing started.
    from: Vec2,
    /// Where the swing is going.
    to: Vec2,
    /// Phase offset in the cycle.
    offset: f32,
    /// The editor designation's corner, when the leg has one.
    corner: Option<Corner>,
    /// The thigh's and calf's world angles at arming, the cone's zero.
    rest_a1: f32,
    rest_a2: f32,
    /// `+1` when a larger calf angle brings the foot toward the hip (the knee folds inwards),
    /// `-1` when it folds outwards.
    knee_in: f32,
    /// Last frame's stance flag, for the transitions.
    stance: bool,
    /// Previous frame's body angles, for the servo's damping term.
    last_a1: f32,
    last_a2: f32,
    /// Last frame's distance from the foot to its plant (gates the stance lift).
    gap: f32,
    /// The knee's revolute range for the gait (from the arming pose and the knee's inward direction),
    /// restored whenever the leg leaves the idle lock.
    limit_low: f32,
    limit_high: f32,
    /// Both joints are pinned by a narrow revolute limit around their standing angles (see `drive`).
    locked: bool,
    /// The stance stroke's slide so far this stance, in game units behind the plant.
    ///
    /// It advances at `stance_pull` per stance, and only while the cycle clock runs: a trot that is
    /// standing still must not drive the hull, and a stroke counted from the stance phase would
    /// apply most of itself in the first frame after arming mid-stance.
    slide: f32,
    /// A missed plant was already reported for this run.
    short_logged: bool,
    /// A plant that the hull stretched out of reach was re-planned (reported once per run).
    replant_logged: bool,
    /// The rest pose the wish is creeping toward, in joint angles, while the foot is in the air.
    rest_from: (f32, f32),
    /// The rest pose has started (its first frame takes the live pose as its starting point).
    rest_active: bool,
    /// The hip's motor torque as a fraction of the nominal one, released while the other end of the
    /// hull has no foot on the ground (see `support_release_seconds`).
    support: f32,
    /// This leg was carrying the hull on its last driven frame (a driven stance with the foot on the
    /// ground), and which end of the hull it stands on (`true` = the `+x` side of the hull).
    held: bool,
    /// The leg's foot was on the ground on the last driven frame: the pitch couple needs one of these at
    /// **each** end to be a couple at all (see `Balance::half_couple`).
    touching: bool,
    held_plus: bool,
}

/// The walker's current trot.
#[derive(Clone, Debug)]
struct Walk {
    creature: usize,
    legs: Vec<Leg>,
    /// Cycle position in `[0, 1)`.
    clock: f32,
    /// `+1` walks toward +x, `-1` toward -x.
    direction: f32,
    /// The world sign of the hull's front, from the designated front/back hips (`+1` = the front
    /// hips sit at higher x). Walking toward the front means `direction * forward > 0`.
    forward: f32,
    /// Keys released: finish the cycle, then stand.
    stopping: bool,
    /// Time since arming, before the models are taken.
    settle: f32,
    armed: bool,
    /// Every foot has reached its plant at least once; the cycle and the stroke wait for this.
    ready: bool,
    /// The "armed but not walking" line was already printed for this run.
    unready_logged: bool,
    /// How long a standing trot has been still, and whether it has locked its joints.
    idle_hold: f32,
    idle_latched: bool,
    /// The hull's world point on the previous frame, and the largest speed that single frame implied
    /// since the last frame line: the number the game's G-force blackout is fed.
    last_x: f32,
    last_y: f32,
    peak_speed: f32,
    /// The largest the hull's **own velocity** has been since the last line, in units per second.
    ///
    /// Not the same as `peak_speed`: that is the position delta over the frame, this is what the body
    /// says it is doing. A velocity that pops every frame and is cancelled again barely moves the hull
    /// but shows on anything that reads velocity - the in-battle speedometer was flashing `x` / `x+5`
    /// km/h while the displacement stayed in the tens (2026-12-09).
    peak_velocity: f32,
    /// The hull's velocity on the previous frame, and the largest **change** of it per frame since the
    /// last line, divided by that frame, in units per second squared.
    ///
    /// This is the number the game's G-force blackout actually consumes; see [`jerk_of`].
    last_velocity: Vec2,
    peak_jerk: f32,
    /// The same pair of numbers, taken from `creature+0x1854/+0x1858` - the field the game differences
    /// itself (`hull_game_velocity`), so `gj` is the blackout's input rather than our guess at it.
    last_game_velocity: Vec2,
    peak_game_jerk: f32,
    /// The hull's rate of rise and its angular rate as the holds see them, low-passed by
    /// [`RATE_SMOOTHING_SECONDS`].
    smooth_rise_rate: f32,
    smooth_pitch_rate: f32,
    /// The longest frame since the last line, in game seconds: a hitch is what lets the blackout level
    /// fill even when the hull is slow, because its accumulation is scaled by the frame time.
    peak_dt: f32,
    elapsed: f32,
    last_log: f32,
    hull_start: Vec2,
    /// The terrain height under the hull when the trot armed: the height hold keeps the hull's gap
    /// above the ground, not its absolute altitude, so a slope is followed instead of fought.
    hull_ground: f32,
    /// The hull's own angle when the trot armed, for the tip guard and the thigh cone.
    angle_start: f32,
    /// The world angle of the line through the four feet at arming: the ground the hull stands on.
    feet_start: f32,
    /// The angle the pitch hold measures against ([`config::PitchReference`]): [`Self::feet_start`]
    /// or [`Self::angle_start`].
    pitch_start: f32,
}

/// The live trot, or `None` when no walker is standing.
static RUN: Mutex<Option<Walk>> = Mutex::new(None);
/// One line per distinct setup problem.
static LAST_COMPLAINT: Mutex<Option<&'static str>> = Mutex::new(None);
/// The creature whose "waiting for the ground" line was already printed.
static WAITING_FOR: Mutex<usize> = Mutex::new(0);

/// What the debug overlay draws for one driven leg.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Marker {
    /// The IK target (the wish position).
    pub(crate) target: Vec2,
    /// The plant the foot is being held on.
    pub(crate) plant: Vec2,
    /// Where the foot point actually is.
    pub(crate) foot: Vec2,
    /// The terrain point under the foot.
    pub(crate) ground: Vec2,
}

/// The markers of the last frame, and the game clock when they were written.
static MARKERS: Mutex<Vec<Marker>> = Mutex::new(Vec::new());
static MARKERS_AT: Mutex<Option<f64>> = Mutex::new(None);

/// The markers to draw, or `None` when the trot is not writing them any more.
pub(crate) fn markers() -> Option<Vec<Marker>> {
    let now = mem::game_clock()?;
    let at = (*MARKERS_AT.lock().unwrap_or_else(|error| error.into_inner()))?;
    if now < at || now - at > 0.5 {
        return None;
    }

    Some(
        MARKERS
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone(),
    )
}

/// True when the hull and every leg hip sit close to the terrain under them.
///
/// Every gait and probe write has to wait for this: the parachute drop, the pre-combat card and the
/// strategic map all show the ship far above the terrain the battle will use, and a joint driven in
/// those screens belongs to a ship that is about to be replaced.
pub(crate) fn on_ground(creature: usize) -> bool {
    let Some(hull) = crate::battle::creature_world_point(creature) else {
        return false;
    };
    if !near_ground(gait::ground_under(hull.x) - hull.y) {
        return false;
    }

    gait::assemblies(creature).iter().all(|assembly| {
        gait::hip_point(*assembly).is_some_and(|hip| near_ground(gait::ground_under(hip.x) - hip.y))
    })
}

/// True when a point's gap above the terrain (ground minus its y) means it is standing on it.
fn near_ground(gap: f32) -> bool {
    gap.is_finite() && gap.abs() <= AIRBORNE_GAP
}

/// Runs one physics frame of the trot.
pub(crate) fn tick(config: &'static config::Config, dt: f32) {
    let settings = &config.gait;

    // The ship has to still be the player's standing walker.
    let Some(creature) = gait::last_player_walker() else {
        *RUN.lock().unwrap_or_else(|error| error.into_inner()) = None;
        return;
    };

    let mut run = RUN.lock().unwrap_or_else(|error| error.into_inner());
    if !matches!(run.as_ref(), Some(walk) if walk.creature == creature) {
        // The plants are taken from the live pose, so the ship must have landed first.
        if !on_ground(creature) {
            let mut waiting = WAITING_FOR
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if *waiting != creature {
                log::info!(
                    "hf_walkers: trot waiting for {creature:#x} to stand on the terrain (still in \
                     the air: parachute, squad card or map)"
                );
                *waiting = creature;
            }
            return;
        }
        *run = arm(creature, settings);
    }

    let Some(walk) = run.as_mut() else {
        return;
    };

    walk.elapsed += dt;
    walk.peak_dt = walk.peak_dt.max(dt);

    if !walk.armed {
        if !on_ground(walk.creature) || !at_rest(walk.creature) {
            walk.settle = 0.0;
            return;
        }
        walk.settle += dt;
        if walk.settle >= SETTLE_SECONDS {
            if !take_models(walk, settings) {
                *run = None;
                return;
            }
            // Lower a hull that armed too high for its legs to work, then measure everything again from
            // the pose it will actually stand in (the plants are taken from the feet).
            if lower_hull_to_its_legs(walk) && !take_models(walk, settings) {
                *run = None;
                return;
            }
            walk.armed = true;
            log_setup(walk, settings);
        }
        return;
    }

    // An armed trot must stop the moment the battle scene goes away. The physics hook keeps running
    // on the map and across battles, and the joints of the ship that just left are freed or
    // replaced; a write then reaches the game's link distance code with a dead node and crashes
    // (Link_UpdateDistance, the 2026-12-06 crash). Both gates are cheap and run before any write.
    let live = walk
        .legs
        .iter()
        .all(|leg| gait::owns_assembly(walk.creature, leg.assembly));
    if !on_ground(walk.creature) || !live {
        log::info!(
            "hf_walkers: trot standing down: {}",
            if !live {
                "the scene replaced the legs"
            } else {
                "the ship left the battle terrain"
            }
        );
        stand_down(walk);
        *run = None;
        return;
    }

    // Input: a held key sets the direction and keeps the cycle running.
    let held = key_direction(settings);
    if let Some(direction) = held {
        walk.direction = direction;
        walk.stopping = false;
    } else if walk.clock > 0.0 {
        walk.stopping = true;
    }

    let running = held.is_some() || walk.stopping;
    // The cycle waits for the feet. Right after arming they hang a few units above their plants
    // (`spawn_clearance`), and a step that starts then drags the hull while half of it has no support:
    // 2026-12-08, the first battle rolled -35 degrees and rose 10.7 units in 1.5 s that way.
    if running && walk.ready {
        walk.clock += dt / settings.period.max(1e-3);
        if walk.clock >= 1.0 {
            walk.clock -= 1.0;
            // The cycle boundary is the one moment both legs are planted.
            if walk.stopping {
                walk.stopping = false;
                walk.clock = 0.0;
            }
        }
    }

    // The hull's own angle since arming: the thigh cone is measured in the hull's frame, and the tip
    // guard asks how far it has rolled since it stood up.
    let hull_angle_now = hull_angle(walk.creature).unwrap_or(0.0);
    // The hull is the body everything else hangs from, so it is kept awake too (see `gait::wake_body`).
    // SAFETY: the trot only exists for a live creature, which the frame-angle read above already used.
    let frame = unsafe { crate::battle::root_part(walk.creature) };
    if frame != 0 {
        gait::wake_body(frame);
    }
    let hull_delta = gait::wrap_angle(hull_angle_now - walk.angle_start);
    // The pitch the holds correct is measured against the **feet** by default, not against the arming
    // attitude: the spawn places the hull level from its lowest point, so on sloping or broken ground
    // it arms tilted (2026-12-08: one pair 42.5 units over the ground, the other 28.3 on a 47.5-unit
    // leg). Measuring against the arming pose makes that tilt the attitude to keep, and the first
    // step then starts from an extremity.
    let pitch = gait::wrap_angle(hull_angle_now - walk.pitch_start);
    // Its rate, for the hold's damping term. The frame part's own angular velocity already has the
    // same sign as that angle, and it is measured, not differenced, so a 60 Hz frame cannot alias it.
    let hull_rate_raw = hull_angle_rate(walk.creature).unwrap_or(0.0);

    // The hull's height and x since arming, for the stance legs' height/pitch hold. Both are measured
    // from the arming pose, so the terrain's own tilt is what the hull keeps; the height is the gap
    // above the ground under the hull, so a slope is followed rather than fought. `rise` is positive
    // when the hull is *higher* than it armed, which is the sign `stance_correction` expects.
    let hull = crate::battle::creature_world_point(walk.creature);
    // How far the hull's own position moved in one frame, as a speed. Kept because it is the honest
    // measure of how fast the ship is really travelling (the `moved` tail is the same number averaged).
    if let Some(point) = hull {
        let step = (point.x - walk.last_x).hypot(point.y - walk.last_y);
        if dt > 0.0 && step.is_finite() {
            walk.peak_speed = walk.peak_speed.max(step / dt);
        }
        walk.last_x = point.x;
        walk.last_y = point.y;
    } else {
        walk.last_x = walk.hull_start.x;
        walk.last_y = walk.hull_start.y;
    }
    // The frame's own velocity: the height hold's rate, and a reading the game itself uses - the
    // in-battle speedometer shows a hull speed, and 2026-12-09 it was **flashing between x and x+5
    // km/h**, i.e. the hull's own velocity is flipping by ~1.4 units/s every frame while its *position*
    // barely moves (the displacement `peak` above was 1-22 u/s). A velocity that pops and is cancelled
    // again is invisible to a position measure and very visible to anything that reads the velocity, so
    // keep its maximum too.
    let velocity = hull_velocity(walk.creature).unwrap_or_default();
    let speed = velocity.x.hypot(velocity.y);
    if speed.is_finite() {
        walk.peak_velocity = walk.peak_velocity.max(speed);
        let jerk = jerk_of(walk.last_velocity, velocity, dt);
        if jerk.is_finite() {
            walk.peak_jerk = walk.peak_jerk.max(jerk);
        }
    }
    walk.last_velocity = velocity;
    // The same reading from the field the game itself differences (`creature+0x1854/+0x1858`), so the
    // line can say whether the blackout's input agrees with the hull we are measuring.
    if let Some(game) = hull_game_velocity(walk.creature) {
        let jerk = jerk_of(walk.last_game_velocity, game, dt);
        if jerk.is_finite() {
            walk.peak_game_jerk = walk.peak_game_jerk.max(jerk);
        }
        walk.last_game_velocity = game;
    }
    // The holds read **filtered** rates: the raw ones flip sign with the frame's noise (see
    // `RATE_SMOOTHING_SECONDS`). Both the wish correction and the idle lock's stillness test use them,
    // so a buzzing hull can still be recognised as standing still.
    let rise_rate = -velocity.y;
    walk.smooth_rise_rate = smoothed(walk.smooth_rise_rate, rise_rate, dt, RATE_SMOOTHING_SECONDS);
    walk.smooth_pitch_rate = smoothed(
        walk.smooth_pitch_rate,
        hull_rate_raw,
        dt,
        RATE_SMOOTHING_SECONDS,
    );
    // From here on the holds and the lock see the filtered rate, not the frame's own noise.
    let hull_rate = walk.smooth_pitch_rate;
    let mut balance = Balance {
        rise: hull.map_or(0.0, |point| {
            let ground = gait::ground_under(point.x);
            if ground.is_finite() && walk.hull_ground.is_finite() {
                (ground - point.y) - (walk.hull_ground - walk.hull_start.y)
            } else {
                walk.hull_start.y - point.y
            }
        }),
        // y points down, so a hull sinking has a positive `vy` and a negative rate of rise.
        rise_rate: walk.smooth_rise_rate,
        hull_x: hull.map_or(walk.hull_start.x, |point| point.x),
        hull_y: hull.map_or(walk.hull_start.y, |point| point.y),
        hull_velocity: velocity,
        hull_omega: hull_rate_raw,
        half_couple: false,
    };
    // The stroke only runs while the cycle does: a trot that stands still must not drive the hull.
    let advance = if running && walk.ready { dt } else { 0.0 };
    // Settled and not walking: the legs hold the pose with their revolute limits. A brake sags under
    // load (the hull sank while the user idled) and a driven servo lets it creep; a hard limit cannot.
    // Not while the pose is still wrong, though: a hull that is tilted or sunk but standing still has to
    // be levelled by the holds, and the locks would freeze it where it is (2026-12-08 13:57: 12 degrees
    // of nose-up appeared *while standing*, and every re-arm then kept it).
    //
    // The lock has hysteresis, or it chatters: it engages only after the pose has been good for
    // `IDLE_SETTLE_SECONDS`, and it lets go only once the pose is properly out again.
    if !walk.ready || advance > 0.0 {
        walk.idle_hold = 0.0;
        walk.idle_latched = false;
    } else if pitch.abs() > IDLE_RELEASE_LEVEL || balance.rise.abs() > IDLE_RELEASE_RISE {
        walk.idle_hold = 0.0;
        walk.idle_latched = false;
    } else if balance.rise_rate.abs() <= IDLE_STILL_RISE && hull_rate.abs() <= IDLE_STILL_RATE {
        walk.idle_hold += dt;
        if walk.idle_hold >= IDLE_SETTLE_SECONDS {
            walk.idle_latched = true;
        }
    } else {
        walk.idle_hold = 0.0;
    }
    let idle = walk.ready && advance <= 0.0 && walk.idle_latched;

    // Which ends of the hull are carrying it, from the last frame's reports. A stance leg's hip motor
    // reacts against the hull, so its whole torque budget ends up as a torque **on the hull**: with the
    // other end airborne there is no second half of the couple to take it up, and all that torque does
    // is lever the hull over the pair that is left (2026-12-08: the front pair lost the ground, the
    // pitch then ran 10.6 -> 33.7 degrees in 0.8 s). Releasing the hip while that is true takes the
    // drive force out instead of turning it into rotation.
    let (mut plus, mut minus) = (false, false);
    let (mut touch_plus, mut touch_minus) = (false, false);
    for leg in walk.legs.iter() {
        if leg.held {
            if leg.held_plus {
                plus = true;
            } else {
                minus = true;
            }
        }
        if leg.touching {
            if leg.held_plus {
                touch_plus = true;
            } else {
                touch_minus = true;
            }
        }
    }
    // Nothing has reported carrying anything yet (the arming frames): give every leg its authority
    // instead of releasing the whole ship onto the ground.
    let (plus, minus) = if plus || minus {
        (plus, minus)
    } else {
        (true, true)
    };
    balance.half_couple = !(touch_plus && touch_minus);

    let mut report: Vec<Report> = Vec::with_capacity(walk.legs.len());
    for (index, leg) in walk.legs.iter_mut().enumerate() {
        if is_active(index, settings) {
            // The single-leg diagnosis has no second end to lose: releasing there would disable it.
            let supported = settings.active_leg >= 0 || if leg.held_plus { minus } else { plus };
            report.push(drive(
                walk.clock,
                walk.direction,
                walk.forward,
                hull_delta,
                pitch,
                hull_rate,
                balance,
                supported,
                advance,
                idle,
                leg,
                settings,
                dt,
            ));
        } else {
            // Left exactly as the gear deployed it: motors off, deployed struts, no pin.
            report.push(Report {
                idle: true,
                ..Report::default()
            });
        }
    }

    // Publish the driven legs' target/plant/foot for the debug overlay.
    {
        let mut markers = MARKERS.lock().unwrap_or_else(|error| error.into_inner());
        markers.clear();
        for (leg, entry) in walk.legs.iter().zip(report.iter()) {
            if !entry.idle {
                markers.push(Marker {
                    target: entry.target,
                    plant: leg.plant,
                    foot: entry.foot,
                    ground: Vec2 {
                        x: entry.foot.x,
                        y: entry.ground,
                    },
                });
            }
        }
    }
    *MARKERS_AT.lock().unwrap_or_else(|error| error.into_inner()) = mem::game_clock();

    // Latch the walk once every foot is down (or cannot be: an idle or passive leg) **and the hull has
    // levelled itself**. Until then the cycle and the stroke stay frozen and the legs only reach for
    // their plants and correct the pose.
    if !walk.ready {
        walk.ready = report.iter().zip(walk.legs.iter()).all(|(entry, leg)| {
            entry.idle
                || entry.passive
                || leg.gap <= settings.stance_grip_gap * leg_scale(leg.ik.l1 + leg.ik.l2)
        }) && pitch.abs() <= READY_LEVEL_LIMIT;
        if walk.ready {
            log::info!(
                "hf_walkers: trot walking: every foot is on its plant and the hull is level"
            );
        } else if walk.elapsed >= UNREADY_SECONDS && !walk.unready_logged {
            // A trot that never latches used to be completely silent, and that is exactly what "the legs
            // did nothing" looks like from the outside: no stroke, no holds, the motors only reaching.
            // 13:31 and 13:44 logs had four armings each and only two/one of them ever walking.
            walk.unready_logged = true;
            let mut off = 0_usize;
            let mut worst = 0.0_f32;
            for (leg, entry) in walk.legs.iter().zip(report.iter()) {
                if entry.idle || entry.passive {
                    continue;
                }
                let grip = settings.stance_grip_gap * leg_scale(leg.ik.l1 + leg.ik.l2);
                if leg.gap > grip {
                    off += 1;
                    worst = worst.max(leg.gap);
                }
            }
            log::info!(
                "hf_walkers: trot armed for {:.1} s but not walking: {off} of {} feet are still off \
                 their plants (worst {worst:.1} units away) and the hull stands {:.1} deg out of line \
                 (it may walk at {:.0}); the cycle and the stroke wait for it",
                walk.elapsed,
                walk.legs.len(),
                pitch.to_degrees(),
                READY_LEVEL_LIMIT.to_degrees()
            );
        }
    }

    if walk.elapsed >= walk.last_log + settings.log_interval {
        log_frame(walk, &report, held);
        walk.last_log = walk.elapsed;
        walk.peak_speed = 0.0;
        walk.peak_velocity = 0.0;
        walk.peak_jerk = 0.0;
        walk.peak_game_jerk = 0.0;
        walk.peak_dt = 0.0;
    }

    let stale = report
        .iter()
        .any(|leg| leg.error.is_finite() && leg.error > STALE_PLANT);
    let tipped = hull_delta.abs() > TIP_LIMIT;
    let lost = ground_lost_legs(&report) >= GROUND_LOST_LEGS;
    if stale || tipped || lost {
        log::info!(
            "hf_walkers: trot standing down: {}",
            if lost {
                "the hull climbed out of its legs' reach"
            } else if tipped {
                "the hull tipped past the limit"
            } else {
                "the plants are in a different scene"
            }
        );
        stand_down(walk);
        *run = None;
    }
}

/// How many legs this frame have their ground further below the hip than the leg is long.
fn ground_lost_legs(report: &[Report]) -> usize {
    report.iter().filter(|leg| leg.ground_lost).count()
}

/// Stops every motor of the trot, but only for legs that are still live.
fn stand_down(walk: &Walk) {
    for leg in &walk.legs {
        // A leg that the scene took away must not be written: its joints may already be freed.
        if !gait::owns_assembly(walk.creature, leg.assembly) {
            continue;
        }
        gait::set_motor(leg.assembly.hip, 0.0, 0.0);
        gait::set_motor(leg.assembly.knee, 0.0, 0.0);
    }
}

/// How fast the hull may still be moving for the trot to arm, in game units per second.
///
/// A hull that is already sliding or spinning must not be armed. Arming plants every foot where it
/// finds it and switches the motors on; on 2026-12-08 07:37 the trot armed **five times in two
/// seconds** into a hull that was already going over, and each arming threw another pair of feet at
/// the ground. Standing still is the only state in which "every foot is on its plant" means anything.
const ARM_SPEED_LIMIT: f32 = 1.0;
/// How fast the hull may still be turning for the trot to arm, in radians per second.
const ARM_RATE_LIMIT: f32 = 0.5;
/// How long an armed trot may go without every foot on its plant before it says so, in game seconds.
const UNREADY_SECONDS: f32 = 2.0;
/// How level and how close to its arming height the hull must stand before the trot **starts walking**.
///
/// A trot that starts from a tilted pose walks tilted: the arming attitude is taken from the feet, so a
/// hull that re-armed 10 degrees nose-up asks the couple for 10 degrees of correction from its first
/// step, and the step is spent fighting instead of walking (2026-12-08 13:57: -10.3, -21.5, -29.2,
/// -37.2, -40.2 on six successive armings). Standing still is exactly when the holds can fix that, so
/// the cycle waits for it.
const READY_LEVEL_LIMIT: f32 = 6.0_f32.to_radians();
/// How still a standing trot must be before it lets go of the holds and locks its joints, in units per
/// second of hull rise and radians per second of hull turn.
///
/// Stillness, not a pose: the first version asked for the pose to be *inside* 2 degrees and 1 unit, and
/// a rig that could not reach that (2026-12-09: `rise -1.1..-1.3` on `walkersmall2biglegs2`) never
/// locked at all - so the servos kept driving a hull that was rocking, with the pitch term throwing the
/// legs 18 units each way and the ship shaken into a g-force blackout. A trot that has stopped moving is
/// a trot to clamp, whatever angle it stopped at; it only unlocks when the pose is properly out again.
const IDLE_STILL_RISE: f32 = 0.5;
const IDLE_STILL_RATE: f32 = 0.1;
/// How long a standing trot must already be still before the joints may lock.
const IDLE_SETTLE_SECONDS: f32 = 0.5;
/// How far out of line a locked trot may get before it lets go of the locks and corrects again.
const IDLE_RELEASE_LEVEL: f32 = 8.0_f32.to_radians();
/// How far from its arming height a locked trot may drift before it unlocks.
const IDLE_RELEASE_RISE: f32 = 3.0;

/// The hull is at rest: slow enough, and not turning, for its feet to be planted and trusted.
fn at_rest(creature: usize) -> bool {
    let slow = hull_velocity(creature).map_or(true, |v| v.x.hypot(v.y) <= ARM_SPEED_LIMIT);
    let steady = hull_angle_rate(creature).map_or(true, |rate| rate.abs() <= ARM_RATE_LIMIT);

    slow && steady
}

/// The fraction of the leg the hips are made to stand at when the trot arms.
///
/// **TEMPORARY (user request, 2026-12-08):** a hard clamp for testing the rest of the gait. The spawn
/// placement puts the hull where its own lowest point is `spawn_clearance` above the terrain, which on
/// sloped ground leaves one pair at 0.87-0.90 of its legs - no horizontal room, so the plants come down
/// under the hips and the hull can only step in place. Arming lowers the hull until its hips average
/// this fraction of the legs' reach. It never lifts a hull. The real fix is to place and tilt the arming
/// pose from the legs' geometry; this is the blunt version so the gait itself can be judged.
const ARM_EXTENSION: f32 = 0.74;

/// Lowers the hull so its hips stand at [`ARM_EXTENSION`] of the legs' reach, and so that **every**
/// hip is inside the reach its leg actually has. Returns whether it moved.
///
/// The mean is not enough: the spawn places the hull level, so a tilted arming can put one pair at
/// 0.74 of its legs and the other at 1.05 in the same placement (2026-12-08: `hip 42.5` and `hip
/// 28.3` over the ground on a 47.5-unit leg, the front plants then `short by 3.3` and passive from
/// the first frame). Lowering until the **highest** hip fits is the only lever a translation has.
fn lower_hull_to_its_legs(walk: &Walk) -> bool {
    let mut total = 0.0;
    let mut count = 0_usize;
    let mut reach: f32 = 0.0;
    let mut highest = f32::NEG_INFINITY;
    let mut top = 0.0_f32;
    let mut lowest = f32::INFINITY;
    for leg in &walk.legs {
        let Some(hip) = gait::hip_point(leg.assembly) else {
            continue;
        };
        let ground = gait::ground_under(hip.x);
        if !ground.is_finite() {
            continue;
        }

        let gap = ground - hip.y;
        let leg_reach = leg.ik.l1 + leg.ik.l2;
        total += gap;
        reach = leg_reach;
        count += 1;
        highest = highest.max(gap - PLANT_MARGIN * leg_reach);
        top = top.max(gap);
        lowest = lowest.min(gap);
    }

    if count == 0 || reach <= 0.0 {
        return false;
    }

    let mean = total / count as f32;
    let target = ARM_EXTENSION * reach;
    // The mean is the placement that gives the gait the most room; the highest hip is a hard floor,
    // because a hip beyond its own leg cannot stand at all.
    let delta = (mean - target).max(highest);
    if delta <= 0.0 {
        return false;
    }

    let moved = crate::battle::shift_creature(walk.creature, delta);
    let top = top - delta;
    log::info!(
        "hf_walkers: trot hull armed {mean:.1} over the ground ({:.2} of its legs, spread {:.1}); \
         lowered {delta:.1} to {:.1} ({ARM_EXTENSION:.2}) on {moved} bodies, its highest hip now \
         {top:.1} ({:.2} of its legs)",
        mean / reach,
        top - lowest,
        mean - delta,
        top / reach,
    );

    moved > 0
}

/// The hull's own b2 angle, through the creature's frame part.
fn hull_angle(creature: usize) -> Option<f32> {
    // SAFETY: the caller proved the creature readable; `root_part` returns its frame.
    let frame = unsafe { crate::battle::root_part(creature) };
    if frame == 0 {
        return None;
    }

    gait::body_angle(frame)
}

/// The hull's own angular velocity, through the creature's frame part.
fn hull_angle_rate(creature: usize) -> Option<f32> {
    // SAFETY: the caller proved the creature readable; `root_part` returns its frame.
    let frame = unsafe { crate::battle::root_part(creature) };
    if frame == 0 {
        return None;
    }

    gait::body_angular_velocity(frame)
}

/// The hull's own velocity, through the creature's frame part.
fn hull_velocity(creature: usize) -> Option<Vec2> {
    // SAFETY: the caller proved the creature readable; `root_part` returns its frame.
    let frame = unsafe { crate::battle::root_part(creature) };
    if frame == 0 {
        return None;
    }

    gait::body_velocity(frame)
}

/// The hull velocity field the **game** differences for its G-force blackout.
///
/// `Creature_CalculateStats` copies the frame part's `+0x130/+0x134` into `creature+0x1854/+0x1858`
/// (`0x14007ffbb`), and `combatEvents` differences that pair against the value it stored on the
/// previous frame (`0x14029aac1`..`0x14029aad6`). Reading it here is the only way to tell whether the
/// number the overlay is fed is the hull we are measuring or something else entirely.
fn hull_game_velocity(creature: usize) -> Option<Vec2> {
    const HULL_VELOCITY: usize = 0x1854;

    if !mem::readable(creature + HULL_VELOCITY, 8) {
        return None;
    }

    // SAFETY: the two fields were just proved readable.
    let game = unsafe {
        Vec2 {
            x: mem::read_f32(creature + HULL_VELOCITY),
            y: mem::read_f32(creature + HULL_VELOCITY + 4),
        }
    };

    game.x.is_finite().then_some(game)
}

/// The frame part's own `+0x130/+0x134`, the field `Creature_CalculateStats` copies into
/// `creature+0x1854`. Printed beside `gv` so a copy that is not what the frame body says is visible.
fn hull_body_velocity(creature: usize) -> Option<Vec2> {
    const BODY_VELOCITY: usize = 0x130;

    // SAFETY: the caller proved the creature readable; `root_part` returns its frame.
    let frame = unsafe { crate::battle::root_part(creature) };
    if frame == 0 || !mem::readable(frame + BODY_VELOCITY, 8) {
        return None;
    }

    // SAFETY: the two fields were just proved readable.
    let body = unsafe {
        Vec2 {
            x: mem::read_f32(frame + BODY_VELOCITY),
            y: mem::read_f32(frame + BODY_VELOCITY + 4),
        }
    };

    body.x.is_finite().then_some(body)
}

/// One frame of a first-order low-pass towards `target`, with a `tau` second time constant.
///
/// `dt` of zero (a frozen clock) or a non-positive `tau` pass the target through, so a caller can turn
/// the filter off by asking for no time constant.
fn smoothed(previous: f32, target: f32, dt: f32, tau: f32) -> f32 {
    if !(dt > 0.0) || !(tau > 0.0) || !target.is_finite() {
        return if target.is_finite() { target } else { previous };
    }

    previous + (target - previous) * (1.0 - (-dt / tau).exp())
}

/// The hull's acceleration over one frame, in game units per second squared.
///
/// This is exactly what the game's G-force blackout is fed: `combatEvents` differences
/// `creature+0x1854` against the value it stored on the previous frame, takes the length of that
/// difference and divides by the frame length (`0x14029aac1`..`0x14029ab0b` on Steam 1.163, and
/// `Creature_CalculateStats` copies `+0x1854` from the frame part's `+0x130`, the body's velocity).
/// The vanilla gain is `min(a^2 / 800000, 0.02)` per frame against a `0.5`/s decay, so it wins above
/// `a = sqrt(0.01 * 800000) = 89.4` units/s^2 - at 100 fps a velocity **change** of just 0.89 units/s
/// per frame. A hull whose velocity buzzes by a couple of units every frame therefore reads as a
/// permanent heavy manoeuvre, whatever its speed shows.
fn jerk_of(previous: Vec2, now: Vec2, dt: f32) -> f32 {
    if !(dt > 0.0) {
        return 0.0;
    }

    (now.x - previous.x).hypot(now.y - previous.y) / dt
}

/// A solved pose after the movement cone, with the requests it came from (for the log).
#[derive(Clone, Copy, Debug, Default)]
struct Limbed {
    a1: f32,
    a2: f32,
    /// The thigh's joint-space delta (hull frame excluded) before and after the cone.
    thigh_raw: f32,
    thigh_clamped: f32,
    /// The knee's relative angle before and after the cone.
    calf_raw: f32,
    calf_clamped: f32,
}

/// Keeps a solved pose inside the leg's movement cone.
///
/// `thigh_cone` is symmetric around the rest thigh angle; `calf_in`/`calf_out` are the knee's two
/// halves, measured from the rest relative angle, in the direction that folds the calf inwards
/// (`knee_in`). Without this the free joints can solve to a backwards knee and the leg folds the
/// wrong way.
///
/// `hull_delta` is the hull's own angle change since arming. A thigh's cone lives on the hull, so the
/// thigh request is converted to the hull frame before it is clamped: otherwise a hull that sinks or
/// pitches drifts every leg toward one side of its cone while the joint itself is fine.
fn limbed(
    a1: f32,
    a2: f32,
    rest_a1: f32,
    rest_a2: f32,
    knee_in: f32,
    hull_delta: f32,
    settings: &config::Gait,
) -> Limbed {
    let cone = settings.thigh_cone_degrees.to_radians();
    let inward = settings.calf_in_degrees.to_radians();
    let outward = settings.calf_out_degrees.to_radians();

    let thigh_raw = gait::wrap_angle(gait::wrap_angle(a1 - rest_a1) - hull_delta);
    let thigh_clamped = thigh_raw.clamp(-cone, cone);
    let thigh_angle = rest_a1 + hull_delta + thigh_clamped;

    let rest_relative = gait::wrap_angle(rest_a2 - rest_a1);
    let calf_raw = gait::wrap_angle((a2 - a1) - rest_relative);
    let (low, high) = if knee_in >= 0.0 {
        (-outward, inward)
    } else {
        (-inward, outward)
    };
    let calf_clamped = calf_raw.clamp(low, high);

    Limbed {
        a1: thigh_angle,
        a2: thigh_angle + rest_relative + calf_clamped,
        thigh_raw,
        thigh_clamped,
        calf_raw,
        calf_clamped,
    }
}

/// Which way the knee folds inwards: `+1` when a larger calf angle brings the foot toward the hip,
/// `-1` when a smaller one does.
fn knee_inward(ik: Ik, hip: Vec2, a1: f32, a2: f32) -> f32 {
    let rest = gait::distance(gait::foot_at(ik, hip, a1, a2), hip);
    let bent = gait::distance(gait::foot_at(ik, hip, a1, a2 + 0.02), hip);
    if bent < rest {
        1.0
    } else {
        -1.0
    }
}

/// A swing that starts and ends with zero velocity (both the horizontal lerp and the arc use it).
fn smooth(u: f32) -> f32 {
    0.5 - 0.5 * (PI * u).cos()
}
/// The stance's foot wish, kept **inside the leg**.
///
/// The stroke pushes the wish backwards `stance_pull` units over a stance, and the holds push it up or
/// down; on a rig whose plants already sit far from the hip this can take the wish past `l1 + l2`, and
/// past that point it is not a command any more. Measured 2026-12-08 on the 47.5-unit rig: a stance
/// `reach 1.16` with `err 14.8`, the servo straight against its knee limit, the pin holding a foot the
/// hull had already left, and a hold that was asking the other way in the same frame. The couple is
/// only as good as the length the legs have to give, so the stroke gives way first (it can always be
/// shorter) and the hold keeps whatever vertical room is left at the wish's own x.
///
/// Returns the wish, the y offset it ended up carrying (so the log can print the hold that was really
/// applied) and whether anything had to be taken back.
fn stance_wish(hip: Vec2, plant: Vec2, x: f32, want: f32, reach: f32) -> (Vec2, f32, bool) {
    if reach <= 0.0 {
        return (
            Vec2 {
                x,
                y: plant.y - want,
            },
            want,
            false,
        );
    }

    let reach_margin = REACH_MARGIN * reach;
    let working = PLANT_MARGIN * reach;
    let dy0 = plant.y - hip.y;
    let dx_plant = plant.x - hip.x;
    let mut limited = false;

    // The hold may only use the room the leg has **at its plant's own x**. Measured from the reach
    // instead, a wide rig over-drives it: the pitch term scales with `hip_x - hull_x`, and on
    // `walkersmall2biglegs2` (hips 107 units apart on 47.5-unit legs) that lever turns 5 degrees of
    // error into a 23-unit offset - half the leg - so the wish was clamped onto the reach circle, the
    // servo held the leg straight (`err` 36), and a straight leg is a strut: the pin drags the hull
    // instead of holding it (13:57 and 14:21 logs, `reach 0.95 hold -22.9 REACH`).
    let room = (working * working - dx_plant * dx_plant).max(0.0).sqrt();
    let used = want.clamp(dy0 - room, dy0 + room);
    if (used - want).abs() > 1e-3 {
        limited = true;
    }

    let dy = dy0 - used;
    // Now the stroke: whatever the hold left, in the same circle. `y` points down, so the wish sits
    // `dy` above the hip.
    let room = (reach_margin * reach_margin - dy * dy).max(0.0).sqrt();
    let dx = x - hip.x;
    let x = if dx.abs() > room {
        limited = true;
        hip.x + room * dx.signum()
    } else {
        x
    };

    (Vec2 { x, y: hip.y + dy }, used, limited)
}

/// The world angle of the line through the feet: the ground the hull stands on, in the angle
/// convention of the bodies (a positive angle tips the `+x` end down).
///
/// A least-squares fit through every foot rather than a slope between two of them, so one foot on a
/// step edge cannot name the whole attitude. `None` when every foot shares an x or the heights are
/// unreadable, which leaves the caller with the hull's own angle.
fn feet_line_angle(feet: &[Vec2]) -> Option<f32> {
    let mut count = 0.0_f32;
    let mut mean_x = 0.0_f32;
    let mut mean_y = 0.0_f32;
    let mut spread = 0.0_f32;
    let mut covariance = 0.0_f32;

    for point in feet {
        if !point.x.is_finite() || !point.y.is_finite() {
            continue;
        }
        count += 1.0;
        mean_x += point.x;
        mean_y += point.y;
    }
    if count <= 0.0 {
        return None;
    }
    mean_x /= count;
    mean_y /= count;

    for point in feet {
        if !point.x.is_finite() || !point.y.is_finite() {
            continue;
        }
        spread += (point.x - mean_x) * (point.x - mean_x);
        covariance += (point.x - mean_x) * (point.y - mean_y);
    }
    if spread <= 1e-3 {
        return None;
    }

    Some((covariance / spread).atan())
}

/// How a hip's torque share moves toward `wanted` in one frame: the whole way in `seconds`, no faster.
///
/// A torque that vanishes in one frame is a jolt of its own (the hull is a mass on a springy leg), and
/// a torque that comes back in one frame snaps the leg. Both directions use the same time.
fn support_ramp(current: f32, wanted: f32, dt: f32, seconds: f32) -> f32 {
    if seconds <= 0.0 || !seconds.is_finite() {
        return wanted.clamp(0.0, 1.0);
    }

    let step = dt.max(0.0) / seconds;
    (current + (wanted - current).clamp(-step, step)).clamp(0.0, 1.0)
}

/// Pulls `want` in toward `origin` when it is further than `max`, keeping its direction.
fn clamp_reach(origin: Vec2, want: Vec2, max: f32) -> Vec2 {
    let delta = Vec2 {
        x: want.x - origin.x,
        y: want.y - origin.y,
    };
    let length = (delta.x * delta.x + delta.y * delta.y).sqrt();
    if !length.is_finite() || length <= max || length < 1e-3 {
        return want;
    }

    Vec2 {
        x: origin.x + delta.x / length * max,
        y: origin.y + delta.y / length * max,
    }
}

/// The point on the terrain nearest to `x` that the leg can still reach from `hip`.
///
/// `ground` must be the height **at `x`**: a plant's x and its height always come from the same
/// sample (pairing them across a slope is what put a leading foot 4 units above the bricks on
/// 2026-12-08). [`plant_toward`] is the planner for a swing step, which searches several x values;
/// this one is for a point that is already chosen (the foot's own x at arming, or the fallback when
/// no part of a step can be stood on).
///
/// A plant has to sit **on the ground**. Clamping it straight toward the hip (which is what
/// [`clamp_reach`] does) lifts it into the air when the leg is short, and a foot pinned a couple of
/// units above the terrain carries nothing: 2026-12-08, the leading pair were clamped onto plants
/// 1.4-1.8 above the bricks, became straight weightless struts that held the front of the hull *up*,
/// and the hull reared from 9 to 34 degrees until the tip guard ended the run. So an over-long step
/// is shortened along the ground instead.
///
/// Only a hip that already stands further above the ground than the leg is long falls back to the
/// reach line: there is no ground for that leg to touch at all.
fn plant_at(hip: Vec2, x: f32, ground: f32, fallback_y: f32, reach: f32) -> Vec2 {
    if !ground.is_finite() || ground < hip.y {
        let want = Vec2 {
            x,
            y: if ground.is_finite() {
                ground
            } else {
                fallback_y
            },
        };
        return clamp_reach(hip, want, PLANT_MARGIN * reach);
    }

    let max = PLANT_MARGIN * reach;
    let drop = ground - hip.y;
    if drop >= max {
        return clamp_reach(hip, Vec2 { x, y: ground }, max);
    }

    let span = (max * max - drop * drop).sqrt();
    Vec2 {
        x: hip.x + (x - hip.x).clamp(-span, span),
        y: ground,
    }
}

/// The first plant of a leg: the terrain under `x`, kept inside the leg's reach.
///
/// `fallback` is where the foot hangs when the terrain cannot be read. Starting on a hanging foot
/// leaves the stance with nothing to push against, so the terrain under the foot is preferred; when
/// the leg is too short to reach it, the plant is pulled onto the closest reachable point and the
/// ground-gated stance skips the pull (see `drive`).
///
/// `hip_ground` is the terrain read **under the hip**, used only for the case where the ground under
/// the foot is so far below the hip that nothing on it is standable inside [`PLANT_MARGIN`]. A plant
/// drawn onto the reach line there hangs *above* the terrain it was sampled from, and a pair that arms
/// that way never makes contact: 2026-12-08 07:37, a 21.8-unit hip over a 24.1-unit leg put both back
/// plants 4.0 units above the bricks, the pair stayed `passive (plant off the ground)` for the whole
/// arming, the hull climbed out of its legs and tumbled. Standing under the hip is worse for the stride
/// and better than a foot in the air.
fn first_plant(
    hip: Vec2,
    x: f32,
    ground: f32,
    hip_ground: f32,
    fallback: Vec2,
    reach: f32,
) -> Vec2 {
    // A "ground" above the hip cannot be the floor a deployed leg hangs from: the leg is below the
    // hull, so that value is a stale or foreign body (a scene transition put it 200 units up in the
    // 2026-12-08 first battle). Plant under the foot instead, so one bad sample cannot make the leg
    // passive and leave the hull on two legs.
    if ground.is_finite() && ground >= hip.y {
        if ground - hip.y >= PLANT_MARGIN * reach && hip_ground.is_finite() && hip_ground >= hip.y {
            return Vec2 {
                x: hip.x,
                y: hip_ground,
            };
        }

        plant_at(hip, x, ground, fallback.y, reach)
    } else {
        clamp_reach(hip, fallback, PLANT_MARGIN * reach)
    }
}

/// The plant the trot's first stance takes: **under the hip**, on the ground there.
///
/// The deployed gear pose is an L - the gear snap leaves the calf horizontal - so the foot sits about a
/// quarter of a leg out to the side and a quarter of a leg above the ground. Taking the first plant
/// under that foot (which is what this did) starts every leg at 0.85-0.90 of its reach, on the thigh
/// cone and at `PLANT_MARGIN` from the first frame, and a leg pinned there can only fold or straighten
/// along the splay. That is the big rigs' *"legs sprawl all over the place"*: 2026-12-09 11:57, the front
/// plants 23.5 units out on a 47.5-unit leg, `reach 0.87` and `REACH` on every frame line. Under the hip
/// the same leg stands at 0.69-0.82 with the stroke's room on both sides, and the first swing's
/// `leading_step` puts the next plant where the walk actually wants it.
///
/// A hip with no terrain under it falls back to the foot's own plant, so one failed sample cannot leave
/// the leg passive.
fn first_plant_under_hip(
    hip: Vec2,
    foot: Vec2,
    hip_ground: f32,
    foot_ground: f32,
    reach: f32,
) -> Vec2 {
    if hip_ground.is_finite() {
        first_plant(hip, hip.x, hip_ground, hip_ground, foot, reach)
    } else {
        first_plant(hip, foot.x, foot_ground, hip_ground, foot, reach)
    }
}

/// How many points of a step are tried before its ground is given up on.
const PLANT_TRIES: usize = 8;
/// The nearest fraction of a step that is still worth planting: under the hip there is no reach.
const PLANT_NEAREST: f32 = 0.25;

/// How far either side of a foot the terrain is sampled for its normal, in game units.
const REST_PROBE: f32 = 2.0;
/// How fast a leg's rest **wish** may creep toward the pose, in rad/s.
///
/// The wish is slewed, not the motor: a leg told to jump its aim 90 degrees in one frame pushes with
/// everything it has for as long as the error lasts, and that reaction is what lifted the hull in the
/// 03:43 log. Creeping the wish keeps the servo's error at a frame's worth, so the pose arrives slowly
/// and the hull barely feels it. The thigh's wish is derived from the calf's, so the knee stays square
/// on the way in instead of the calf arriving first and leaving the leg stretched.
const REST_SPEED: f32 = 0.6;

/// The direction the calf hangs at on the ground under `x`: down along the terrain's own normal.
///
/// Two probes either side of the foot give the local slope; the answer is the angle of `(slope, 1)`,
/// which is straight down (`pi/2`) on flat ground and tipped with a slope, so a shin stands square to
/// the bricks instead of square to the world.
fn ground_normal_angle(x: f32) -> Option<f32> {
    let left = gait::ground_under(x - REST_PROBE);
    let right = gait::ground_under(x + REST_PROBE);
    if !left.is_finite() || !right.is_finite() {
        return None;
    }

    let slope = (right - left) / (2.0 * REST_PROBE);
    Some(1.0_f32.atan2(slope))
}

/// The joint angles that put a leg into its rest pose at `at_x`: calf along the ground's normal, thigh
/// square to it, on the side the thigh is already on.
///
/// The joint angles are link angles plus [`gait::Ik::theta0`]/[`gait::Ik::phi0`] (measured at arming),
/// so the pose is expressed through those offsets. The square thigh is what keeps the leg *compact*: a
/// calf that is vertical under a thigh that is 45 degrees down leaves the leg stretched, which is how a
/// clamped leg ends up unable to reach anything at all.
fn rest_aim(ik: Ik, thigh_world: f32, normal: f32) -> (f32, f32) {
    let side = if gait::wrap_angle(thigh_world - normal) >= 0.0 {
        FRAC_PI_2
    } else {
        -FRAC_PI_2
    };

    (normal + side - ik.theta0, normal - ik.phi0)
}

/// Moves `current` toward `want` by at most `step`, the short way round.
fn slew(current: f32, want: f32, step: f32) -> f32 {
    current + gait::wrap_angle(want - current).clamp(-step, step)
}

/// The nearest fraction of the leg's reach a **plant** may sit at, measured from the hip.
///
/// A plant close to the hip is a folded leg, and a folded leg cannot carry anything: the knee has to
/// fold past the cones, the servo clamps the aim, the foot never reaches its plant and the stance drags.
/// 2026-12-08, the tilted spawn: the front hips stood 4 to 13 units over a 24.1-unit leg, their plants
/// sat 5.2 units behind the hip, `reach` was 0.49 to 0.62, and the calf request came in 134 degrees
/// outside the limit - the legs the user describes as *"constantly bent under the ship"*, with the
/// front pair barely moving while the hull held its tilt.
///
/// This is a floor on the **distance**, not on the step: on rising ground the far end of a step is the
/// folded end, so "the farthest point of the step" and "the farthest point the leg can work at" are not
/// the same point.
const PLANT_MIN_EXTENSION: f32 = 0.70;

/// The plant for a step toward `x`: the farthest point of the step the leg can stand on.
///
/// Two things make a stretch of ground unplantable, and both were left in the 02:43 log:
///
/// * it can sit further below the hip than the leg is long (a step down, the edge of a brick), and
///   then the plant used to be pulled onto the reach line *in the air*;
/// * the height has to be read **at the point's own x**. A plant clamped toward the hip while
///   keeping the height sampled further away ends up above or below the terrain, which is how the
///   front-left leg spent a whole stance `passive (plant off the ground)` with its foot 4 to 16
///   units up while the hull walked on three legs.
///
/// So the step is walked from near to far, every sample is read at its own x and checked against the
/// reach, and the first point that cannot be stood on ends the step: a foot never skips ground it
/// cannot stand on. Of the points that can be stood on, the farthest one that also leaves the leg
/// **extended** ([`PLANT_MIN_EXTENSION`]) wins; only when the whole step is folded is the farthest
/// point taken, so a leg on broken ground still gets a plant instead of none.
fn plant_toward<F>(hip: Vec2, x: f32, reach: f32, mut ground_at: F) -> Option<Vec2>
where
    F: FnMut(f32) -> f32,
{
    let max = PLANT_MARGIN * reach;
    let floor = PLANT_MIN_EXTENSION * reach;
    let step = x - hip.x;
    let mut best: Option<Vec2> = None;
    let mut extended: Option<Vec2> = None;

    for attempt in 0..PLANT_TRIES {
        let u = PLANT_NEAREST + (1.0 - PLANT_NEAREST) * attempt as f32 / (PLANT_TRIES - 1) as f32;
        let at = hip.x + step * u;
        let ground = ground_at(at);

        // No walkable sample here (no brick under it, or a value above the hip): the step ends here.
        if !ground.is_finite() || ground < hip.y {
            return extended.or(best);
        }

        let drop = ground - hip.y;
        let room = if drop < max {
            (max * max - drop * drop).sqrt()
        } else {
            0.0
        };
        if drop >= max || (at - hip.x).abs() > room {
            return extended.or(best);
        }

        let point = Vec2 { x: at, y: ground };
        if gait::distance(hip, point) >= floor {
            extended = Some(point);
        }
        best = Some(point);
    }

    extended.or(best)
}

/// The plant a stance keeps this frame, or `None` when it is still inside the leg's reach.
///
/// A stance whose live hip has stretched the leg onto its reach limit has no articulation left: it is
/// a rigid strut between the hull and a foot that cannot carry anything, so the hull hangs from it
/// (2026-12-08: `passive (plant out of reach)` on both leading legs, then the rear pair lifted the
/// hull until it tipped). Re-planning the plant onto the terrain under it keeps the leg's job.
fn kept_plant<F>(hip: Vec2, plant: Vec2, reach: f32, ground_at: F) -> Option<Vec2>
where
    F: FnMut(f32) -> f32,
{
    if reach <= 0.0 || gait::distance(hip, plant) <= PLANT_MARGIN * reach {
        return None;
    }

    let moved = plant_toward(hip, plant.x, reach, ground_at)?;
    (gait::distance(hip, moved) < gait::distance(hip, plant)).then_some(moved)
}

/// Where a stance's anchor belongs once its foot has drifted: on the ground where the foot stands.
///
/// The pin and the holds are both gated on how far a foot is from its **plant**, so a foot that slides
/// behind its anchor while still bearing the hull loses the pin, the stroke and the height/pitch hold
/// at once, and nothing is left that can pull the hull back down: 2026-12-08, walking toward -x, the
/// back-left foot sat on the bricks (`clr 0.1`) with `err` 5 -> 7 and `hold +0.0`, its reach climbed
/// 0.91 -> 0.99, and the hull rode 10 units up out of its stance until every leg was `passive (plant
/// out of reach)` with its foot 15-34 units from the target. Re-anchoring where the foot really is
/// keeps the stance a stance.
///
/// Only a foot that is **on the ground** is re-anchored (within `capture` of the surface), so this can
/// never drag a foot that is in the air.
fn drifted_plant(plant: Vec2, foot: Option<Vec2>, ground: f32, capture: f32) -> Option<Vec2> {
    let foot = foot?;
    if !ground.is_finite() || ground - foot.y > capture {
        return None;
    }

    (gait::distance(foot, plant) > capture).then_some(Vec2 {
        x: foot.x,
        y: ground,
    })
}

/// A plant that reads above its own terrain is put back on it, when the offset is close enough to be
/// a footing rather than a different step.
///
/// The terrain under a plant is a stack of bricks whose top faces differ by up to five units, so a
/// plant taken at one x can read above the surface at the next one and the leg would go
/// `passive (plant off the ground)` for its whole stance. Only a drop within `foot_capture` is
/// repaired: a bigger one means the foot never got near that ground.
fn grounded_plant(plant: Vec2, ground: f32, capture: f32) -> Option<Vec2> {
    if !ground.is_finite() {
        return None;
    }

    let drop = ground - plant.y;
    (drop > 0.0 && drop <= capture).then_some(Vec2 {
        x: plant.x,
        y: ground,
    })
}

/// The phase offset of one leg: `group` is its hip position and `leg` its near/far copy.
///
/// Parity makes the diagonal pairs walk together: (near, front) with (far, rear), and their twins
/// half a cycle later.
fn diagonal_offset(group: usize, leg: usize) -> f32 {
    if (group + leg) % 2 == 0 {
        0.0
    } else {
        REAR_OFFSET
    }
}

/// The hull's own error from the pose it armed in, which the stance legs correct through their
/// targets. Both numbers are zero at arming, so the hull keeps the terrain's tilt: only the drift the
/// gait itself adds is cancelled.
#[derive(Clone, Copy, Debug, Default)]
struct Balance {
    /// How far the hull has risen above its arming height, in game units (`+` = higher).
    rise: f32,
    /// How fast that gap is changing, in game units per second (`+` = rising). The height hold's D
    /// term: with a P only, a hull that a step lifted took nine seconds to settle again.
    rise_rate: f32,
    /// The hull's own x, so a leg knows which end of the body it stands on.
    hull_x: f32,
    /// The hull's own y and its centre point for the rotation arm, plus its measured velocity and
    /// angular rate: the `foot` stance hold turns those into the joint rates that keep a foot still.
    hull_y: f32,
    hull_velocity: Vec2,
    hull_omega: f32,
    /// Only one end of the hull has a foot on the ground, so the pitch term is not a couple at all:
    /// it is a single force that *lifts* that end. See `stance_correction`.
    half_couple: bool,
}

/// How far a stance leg's foot wish moves to hold the hull's height and pitch.
///
/// The stroke drives the hull by pulling at the feet, below the hull's centre: it drags the hull up as
/// the targets slide away from their hips (2026-12-08: `+7.6` units in the first walking second) and
/// rears it up at the leading end (`+23` degrees in two) until the trailing legs lose the ground. Both
/// errors are corrected with the only lever a stance leg has Р Р†Р вЂљРІР‚Сњ where it wants its foot:
///
/// * a wish **above** the plant shortens the leg, so the hull is pulled back down onto its feet;
/// * a wish **below** the plant lengthens it, so that end of the hull is pushed up.
///
/// The pitch term scales with the hip's distance from the hull's centre, so the two ends correct in
/// opposite directions and the correction is a pure couple. A positive `pitch` tips the hull's `+x`
/// end down, so the `+x` leg (the low one) gets a wish below its plant, which lengthens it and pushes
/// that end back up.
///
/// Two more terms work on the same couple, so a high enough gain stays stable:
///
/// * `pitch_rate_gain` opposes the hull's rate of turn, i.e. it starts correcting before the angle has
///   grown (`pitch_rate` is the hull's own angular velocity, positive in the same direction as
///   `pitch`);
/// * `pitch_bias` is the lean into the walk: the couple ramps the angle whatever the gain is, so a
///   walking hull holds `pitch_bias` *nose down* in the direction it walks (the sign that makes the
///   leading end lead) and only the residual has to be corrected.
///
/// Above `max_rise` the correction is never allowed to be negative, i.e. the couple keeps its
/// downward half and loses its lifting half: see [`config::Gait::max_rise`].
///
/// **The ceiling is on the *height* half, not on the couple.** A couple rotates the hull: one end is
/// pulled down while the other is pushed up, so it does not raise the hull on net, and clipping it
/// removes the only way down for a hull that is nose-up *and* high - which is exactly how a walker
/// ends up standing on its heels (2026-12-08 13:57, `walkersmall2`: `pitch` -4 -> -12.5 with `rise`
/// +1 -> +5, every hold clipped to +0.0, then the leading feet 4-11 units in the air). The ceiling
/// still applies to a **half** couple, where the one grounded end's term is a lift, which is what it
/// was written for (2026-12-08 04:55).
fn stance_correction(
    settings: &config::Gait,
    balance: Balance,
    pitch: f32,
    pitch_rate: f32,
    direction: f32,
    hip_x: f32,
) -> f32 {
    let height =
        settings.height_gain * balance.rise + settings.height_rate_gain * balance.rise_rate;
    let height = if balance.rise > settings.max_rise {
        height.max(0.0)
    } else {
        height
    };

    let hold = settings.pitch_gain * (pitch - settings.pitch_bias * direction)
        + settings.pitch_rate_gain * pitch_rate;
    let couple = -hold.clamp(-HOLD_PITCH_LIMIT, HOLD_PITCH_LIMIT) * (hip_x - balance.hull_x);
    let couple = if balance.half_couple && balance.rise > settings.max_rise {
        couple.max(0.0)
    } else {
        couple
    };

    height + couple
}

/// The two **joint** rates that keep a planted foot's world point still while the hull moves under it.
///
/// This is the physics the teleport pin was standing in for. The foot point is
/// `hip + l1 dir(a1 + theta0) + l2 dir(a2 + phi0)` with `a1`/`a2` the thigh's and calf's own b2 world
/// angles, so its world velocity is `J (ȧ1, ȧ2)`; asking for zero against the hip's own velocity - the
/// hull's translation plus its rotation about the hull's centre - gives the world rates the foot needs.
/// The motors take **joint** rates, and the two joints are a serial chain, so `ȧ1 = ω + q̇1` and
/// `ȧ2 = ω + q̇1 + q̇2`. Nothing here writes a body: a motor that runs out of torque simply lets the foot
/// slip, instead of the hull being jerked by a position correction.
fn foot_hold_rates(
    ik: gait::Ik,
    hip: Vec2,
    a1: f32,
    a2: f32,
    balance: Balance,
) -> Option<(f32, f32)> {
    // The hip's own world velocity: the hull's translation plus its rotation about the hull's centre.
    let arm = Vec2 {
        x: hip.x - balance.hull_x,
        y: hip.y - balance.hull_y,
    };
    let hip_velocity = Vec2 {
        x: balance.hull_velocity.x - balance.hull_omega * arm.y,
        y: balance.hull_velocity.y + balance.hull_omega * arm.x,
    };

    let thigh = a1 + ik.theta0;
    let calf = a2 + ik.phi0;
    let (sin1, cos1) = thigh.sin_cos();
    let (sin2, cos2) = calf.sin_cos();
    let (x11, x12) = (-ik.l1 * sin1, -ik.l2 * sin2);
    let (x21, x22) = (ik.l1 * cos1, ik.l2 * cos2);
    let det = x11 * x22 - x12 * x21;
    // A leg stretched out cannot absorb motion along its own length: no joint rate moves the foot that
    // way, so there is no rate to ask for (`REACH_MARGIN`/`KNEE_EXTEND` keep the IK off this line).
    if det.abs() < FOOT_HOLD_SINGULAR {
        return None;
    }

    let (want_x, want_y) = (-hip_velocity.x, -hip_velocity.y);
    let world1 = (want_x * x22 - x12 * want_y) / det;
    let world2 = (x11 * want_y - want_x * x21) / det;

    let hip_joint = world1 - balance.hull_omega;
    let knee_joint = world2 - world1;
    (hip_joint.is_finite() && knee_joint.is_finite()).then_some((hip_joint, knee_joint))
}

/// How closely the wish must lie **along the leg** before the hip may be released to reach it.
///
/// The push branch exists because lowering a foot with the hip held pushes the hull up instead: with the
/// hip free, extending the knee drops the foot. That only works while the wish is in the leg's own
/// direction. With a wish out to the side - the first stance now stands under the hip, which is ~25 units
/// inward of the gear's L pose - a free hip can only fold and unfold, never swing in, so the foot never
/// arrives, `support` stays 0, and the hull sinks onto that pair (2026-12-09, 12:05 log, battle two:
/// `rise` fell 15.6 units over 28 s with the back pair `FREE`, feet 10 units in the air, `err 25`).
/// The cosine of the angle between `foot - hip` and `wish - hip` is the test: 0.95 is about 18 degrees.
const FOOT_PUSH_ALIGNMENT: f32 = 0.95;

/// Whether `target` lies within [`FOOT_PUSH_ALIGNMENT`] of the leg's own direction from `hip`.
fn wish_along_the_leg(hip: Vec2, foot: Vec2, target: Vec2) -> bool {
    let leg = Vec2 {
        x: foot.x - hip.x,
        y: foot.y - hip.y,
    };
    let want = Vec2 {
        x: target.x - hip.x,
        y: target.y - hip.y,
    };
    let lengths = leg.x.hypot(leg.y) * want.x.hypot(want.y);
    if !(lengths > 0.0) {
        return false;
    }

    (leg.x * want.x + leg.y * want.y) / lengths >= FOOT_PUSH_ALIGNMENT
}

/// Whether a foot that has landed is far enough from the hip to carry the hull.
///
/// The counterpart of [`PLANT_MIN_EXTENSION`] for a landing: a foot that came down folded under the
/// hip is not a step, and taking it as the plant keeps the leg in the band the cones forbid, so every
/// later step starts from the fold.
fn landing_extends(hip: Vec2, foot: Vec2, reach: f32) -> bool {
    reach <= 0.0 || gait::distance(hip, foot) >= PLANT_MIN_EXTENSION * reach
}
/// Whether a landing sits **ahead** of its hip in the direction the hull is walking.
///
/// A stance only ever slides its wish further back, so a plant that lands behind the hip has no stroke
/// left in it: the leg pulls the hull the wrong way and the two pairs cancel each other out. That is the
/// whole of the 2026-12-08 07:43 stall - the back pair's plants sat 4.0 to 4.7 units ahead while the
/// front pair's sat 0.4 to 0.9 units **behind**, and the hull rocked between `moved -13` and `-16` for
/// eighteen seconds without advancing, which the user saw as "bouncing back and walking in place".
fn landing_leads(hip_x: f32, foot_x: f32, direction: f32) -> bool {
    (foot_x - hip_x) * direction > 0.0
}

/// Where a stance that has just begun must hold its foot.
///
/// The servo can lag the swing's fast half, so the foot often lands short of the planned point.
/// Pinning the plan anyway reels the hull toward it at whatever speed the lag left (the 2026-12-07
/// log: 10-14 u/s against a 5 u/s gait, with the hull tipping 12-30 degrees), so the stance takes the
/// foot where it actually landed instead, on the planned plant's terrain height. A foot that is
/// further off than a whole stride is a different step and the planned plant wins.
fn landed_plant(leg: &mut Leg, settings: &config::Gait, direction: f32, grip: f32) -> Vec2 {
    let Some(foot) = gait::foot_world(leg.assembly.calf, leg.ik.foot_shift) else {
        return leg.to;
    };
    // A foot that is still in the air did **not** land: taking it as the plant would snap the plant
    // down onto the terrain under its x, and the pin would then drag the hull to a point it never
    // stood on (2026-12-08: a swing into a hole with the hull rolled flung the ship into the air).
    let ground = gait::ground_under(foot.x);
    if !ground.is_finite() || ground - foot.y > grip {
        return leg.to;
    }

    let shortfall = gait::distance(foot, leg.to);
    if shortfall > settings.stride.abs().max(1.0) {
        return leg.to;
    }

    // A foot that landed folded under the hip is not a step: taking it as the plant keeps the leg in
    // the band the cones forbid, and every later step then starts from the fold. 2026-12-08, the
    // tilted spawn: the first two front swings landed 9.1 and 8.1 short, their plants ended up 5.2
    // units behind the hip, and that pair held `reach` 0.62 with the calf clipped for the whole walk -
    // the "constantly bent under the ship" the user sees. The planned plant is the extended one, so
    // it wins.
    let hip = gait::hip_point(leg.assembly).unwrap_or(foot);
    if !landing_extends(hip, foot, leg.ik.l1 + leg.ik.l2) {
        return leg.to;
    }

    // A landing behind the hip has no stroke in it: the stance only ever slides its wish further back,
    // so that leg pulls the hull the wrong way and cancels the pair that is planted ahead. 2026-12-08
    // 07:43: the back pair planted 4.0-4.7 ahead, the front pair 0.4-0.9 **behind**, and the hull
    // rocked between `moved -13` and `-16` for eighteen seconds without advancing. The plan is ahead of
    // the hip by construction, so it wins.
    if !landing_leads(hip.x, foot.x, direction) {
        return leg.to;
    }

    if shortfall > grip && !leg.short_logged {
        leg.short_logged = true;
        log::info!(
            "hf_walkers: trot {} landed {shortfall:.1} short of its plant (the servo lags the swing); \
             the stance holds the foot where it landed",
            leg.corner.map_or("?", |corner| corner.label())
        );
    }

    Vec2 {
        x: foot.x,
        y: ground,
    }
}
/// A leg's position in the cycle: `clock` plus its offset, wrapped into `[0, 1)`.
fn leg_phase(clock: f32, offset: f32) -> f32 {
    (clock + offset).rem_euclid(1.0)
}

/// True while the leg is planted.
fn is_stance(phase: f32, duty: f32) -> bool {
    phase < duty
}

/// True when the gait drives this leg; `active_leg < 0` means every leg.
fn is_active(index: usize, settings: &config::Gait) -> bool {
    settings.active_leg < 0 || index as i32 == settings.active_leg
}

/// How far through its swing the leg is, `0..1`.
fn swing_progress(phase: f32, duty: f32) -> f32 {
    ((phase - duty) / (1.0 - duty)).clamp(0.0, 1.0)
}

/// What one leg did this frame, for the log line.
#[derive(Clone, Copy, Debug, Default)]
struct Report {
    stance: bool,
    /// A stance whose plant is not on the terrain: the motors are off and the leg just hangs.
    passive: bool,
    /// Why the leg is passive (`None` when it is driven).
    passive_reason: Option<&'static str>,
    /// The ground under this leg's plant is further below the hip than the leg is long.
    ground_lost: bool,
    /// The leg is left exactly as the gear deployed it (the single-leg diagnosis).
    idle: bool,
    foot: Vec2,
    target: Vec2,
    error: f32,
    phase: f32,
    corner: Option<Corner>,
    /// The hull's own angle delta since arming, which the thigh cone must subtract.
    hull_delta: f32,
    /// The thigh's joint-space angle request before and after the cone, in radians.
    thigh_raw: f32,
    thigh_clamped: f32,
    /// The knee's relative angle request before and after the cone, in radians.
    calf_raw: f32,
    calf_clamped: f32,
    /// `distance(hip, target)` as a fraction of the leg's `l1 + l2`.
    reach: f32,
    /// This leg is holding its rest pose (its foot is in the air): calf along the ground's normal.
    rest: bool,
    /// The height/pitch hold's own offset this frame, in game units (`+` = the wish above the plant,
    /// which pulls that end of the hull down).
    hold: f32,
    /// The foot was snapped onto the terrain this frame (the contact clamp).
    clamped: bool,
    /// The stance wish had to be pulled back inside the leg's reach this frame (see `stance_wish`).
    reach_limited: bool,
    /// The hip's motor torque as a fraction of the nominal one (`1` = full authority). Below 1 the
    /// other end of the hull has no foot, so the hip is being released (see
    /// `support_release_seconds`).
    support: f32,
    /// The terrain height under the foot's x.
    ground: f32,
    /// The live pose of the controlled leg: the hip pin, the two body angles and the two revolute
    /// angles (radians).
    hip: Vec2,
    a1: f32,
    a2: f32,
    joint1: f32,
    joint2: f32,
    /// The pose the servo is being commanded to (world angles, after the cone).
    aim_a1: f32,
    aim_a2: f32,
    /// The foot point's b2 linear velocity.
    velocity: Vec2,
}

/// Moves one leg: pick the target for its phase, solve the IK, drive both joints.
fn drive(
    clock: f32,
    direction: f32,
    forward: f32,
    // The hull's own angle since arming (the frame the thigh cone lives in).
    hull_delta: f32,
    // The hull's tilt from the attitude the holds keep (the feet's line by default), for the couple.
    pitch: f32,
    // The hull's own angular velocity, in radians per second (the pitch hold's D term).
    hull_rate: f32,
    balance: Balance,
    // The other end of the hull has a foot on the ground, so this leg's hip motor has something to
    // react against.
    supported: bool,
    // How much of the cycle this frame advanced, in seconds (`0` while the trot stands still).
    advance: f32,
    // The trot is settled and idle: the joints are locked by their own revolute limits.
    idle: bool,
    leg: &mut Leg,
    settings: &config::Gait,
    dt: f32,
) -> Report {
    let duty = settings.duty;
    let phase = leg_phase(clock, leg.offset);
    let stance = is_stance(phase, duty);
    // Distances are lengths, so the ones the config writes in absolute units are scaled to this leg:
    // a 47-unit leg needs a 4-unit contact band, not the 2 units a 24-unit leg wants.
    let scale = leg_scale(leg.ik.l1 + leg.ik.l2);
    let grip = settings.stance_grip_gap * scale;
    let capture = settings.foot_capture * scale;
    let swing_lift = settings.lift * scale;

    // Standing still, hold the pose with the joints' own revolute limits: a narrow band around where
    // each joint is now. A brake (motor speed 0) only has the leg's torque and the hull sinks under
    // it; a limit is a hard constraint with no torque budget. Leaving the lock restores the gait range.
    if idle && !leg.locked {
        let hip = gait::joint_angle(leg.assembly.hip);
        let knee = gait::joint_angle(leg.assembly.knee);
        if hip.is_finite() && knee.is_finite() {
            crate::battle::limit_joint(leg.assembly.hip, hip - IDLE_LOCK, hip + IDLE_LOCK);
            crate::battle::limit_joint(leg.assembly.knee, knee - IDLE_LOCK, knee + IDLE_LOCK);
            leg.locked = true;
        }
    } else if !idle && leg.locked {
        crate::battle::set_angle_limit(leg.assembly.hip, false);
        crate::battle::limit_joint(leg.assembly.knee, leg.limit_low, leg.limit_high);
        leg.locked = false;
    }

    if stance && !leg.stance {
        // The swing just planted. The servo can lag the swing's fast half, so the foot often lands
        // short of the planned point; pinning that point anyway reels the hull toward it at whatever
        // speed the lag left (the 2026-12-07 log: 10-14 u/s against a 5 u/s gait). Take the foot
        // where it actually landed instead, as long as it is still the same step.
        leg.plant = landed_plant(leg, settings, direction, grip);
    } else if !stance && leg.stance {
        // The stance just lifted: the next plant is ahead of where the hip is now.
        leg.from = leg.plant;
        let hip = gait::hip_point(leg.assembly).unwrap_or(leg.plant);
        // A designated leg plants by its role: the one on the leading side of the hull reaches out,
        // the trailing one comes down under its own hip. An undesignated leg keeps the neutral half
        // stride, which is what every leg used to take.
        let step = match leg.corner {
            Some(corner) if corner.leads(direction * forward) => settings.leading_step,
            Some(_) => settings.trailing_step,
            None => 0.5,
        };
        let reach = leg.ik.l1 + leg.ik.l2;
        // A step is sized by the leg, so the huge and the small rigs plant comparably far out.
        let scale = leg_scale(reach);
        // The plant must be aimed past the hip's *current* place: a swing takes `1 - duty` of the
        // cycle and the hull moves one stride per cycle, so by the time the foot lands the hip has
        // carried it that much further. Without this the foot lands at (or behind) the hip, the leg
        // has no forward reach, and the stroke pushes the hull up instead of forward (2026-12-08:
        // every leg landed 5 units short, i.e. under the hip, and the hull walked 3.5 u/s of the 5
        // the config asks for).
        let lead = (step + 1.0 - duty).max(0.0);
        let x = hip.x + direction * settings.stride * lead * scale;
        // Never ask for a plant the leg can only reach fully stretched, and never plant on ground the
        // leg cannot touch: the step is shortened along the terrain until it can be stood on (see
        // `plant_toward`), and only ground no part of the step can reach falls back to a plant on the
        // reach line, which leaves the leg hanging for its stance.
        let ground = gait::ground_under(x);
        leg.to = plant_toward(hip, x, reach, |at| gait::ground_under(at))
            .unwrap_or_else(|| plant_at(hip, x, ground, leg.plant.y, reach));
    }
    leg.stance = stance;

    // Where the foot really is, and the terrain under it: the anchor repair and the stance's contact
    // test both need it (the pin and the holds are gated on contact, not on the anchor distance).
    let live_foot = gait::foot_world(leg.assembly.calf, leg.ik.foot_shift);
    let live_ground = live_foot.map_or(f32::NAN, |foot| gait::ground_under(foot.x));
    // The foot is on the ground this frame: what the holds need, and what decides whether a stance may
    // push at all (see `pushing` below).
    let in_contact =
        live_ground.is_finite() && live_ground - live_foot.map_or(f32::NAN, |foot| foot.y) <= grip;

    // A stance's anchor follows the foot: a foot that has drifted behind its plant while still
    // bearing the hull is re-anchored where it stands, a plant the live hip has stretched the leg onto
    // its limit is re-planned nearer, and one that reads above its own terrain is put back on it.
    // Left alone each of them ends the same way, with a stance that carries nothing
    // (see `drifted_plant`, `kept_plant` and `grounded_plant`).
    if stance && !idle {
        let reach_now = leg.ik.l1 + leg.ik.l2;
        let hip_now = gait::hip_point(leg.assembly).unwrap_or(leg.plant);
        let ground = gait::ground_under(leg.plant.x);
        // Re-anchoring only makes sense at a foot the leg could actually **stand on**: a leg already
        // stretched onto its limit has its foot on the reach line, so `drifted_plant` would put the
        // anchor back at that stretched foot every frame and win the race against `kept_plant`, which
        // is the repair that would have brought it in (2026-12-08, 03:17: `reach 0.98 -> 1.04`, then
        // `passive (plant out of reach)` for the whole stance with its foot 1.6 above the bricks).
        let standable =
            live_foot.filter(|foot| gait::distance(hip_now, *foot) <= REACH_MARGIN * reach_now);
        let repair = drifted_plant(leg.plant, standable, live_ground, capture)
            .map(|moved| (moved, "re-anchored at its foot (it drifted off the plant)"))
            .or_else(|| {
                kept_plant(hip_now, leg.plant, reach_now, |at| gait::ground_under(at)).map(|kept| {
                    (
                        kept,
                        "re-planted nearer (the hull stretched it out of reach)",
                    )
                })
            })
            .or_else(|| {
                grounded_plant(leg.plant, ground, capture).map(|down| {
                    (
                        down,
                        "put back on the ground (its footing is a step's edge)",
                    )
                })
            });
        if let Some((plant, why)) = repair {
            if !leg.replant_logged {
                leg.replant_logged = true;
                log::info!(
                    "hf_walkers: trot {} plant {why}, {:.1} units; the stance keeps the leg",
                    leg.corner.map_or("?", |corner| corner.label()),
                    gait::distance(leg.plant, plant)
                );
            }
            if plant != leg.plant {
                // The anchor moved: the stroke is measured from it, and a foot that drifted is a
                // stance that starts again from where it stands.
                leg.slide = 0.0;
            }
            leg.plant = plant;
        }
    }

    // A stance can only carry the hull when its foothold really sits on the terrain **and** the leg
    // can still reach it. With the feet in the air (a rig on stilts), or a plant further than the
    // leg's `l1 + l2` (the hull rose after the plant was taken), a stance command would only
    // straighten the leg against nothing and throw the hull, so such a leg is left hanging.
    let plant_ground = gait::ground_under(leg.plant.x);
    let on_terrain = plant_ground.is_finite() && plant_ground - leg.plant.y <= grip;
    let hip_now = gait::hip_point(leg.assembly).unwrap_or(leg.plant);
    let reach_now = leg.ik.l1 + leg.ik.l2;
    let in_reach = reach_now > 0.0 && gait::distance(hip_now, leg.plant) <= reach_now;
    // The ground under the plant can sit further below the hip than the leg is long, and then **no**
    // point on it is standable: that is a hull that has climbed out of its legs, not a leg that is
    // merely late, and every repair in this function is guaranteed to fail (2026-12-08: hip 25.5 over
    // a 24.1 leg, both front legs lost the ground, and the nose-up pitch ran away into a somersault).
    // Two such legs end the walk (`GROUND_LOST_LEGS`).
    let ground_lost =
        reach_now > 0.0 && plant_ground.is_finite() && plant_ground - hip_now.y > reach_now;
    let planted = on_terrain && in_reach;
    let passive_reason = if !stance {
        None
    } else if !on_terrain {
        Some("plant off the ground")
    } else if !in_reach {
        Some("plant out of reach")
    } else {
        None
    };
    let passive = passive_reason.is_some();

    let mut report_hold = 0.0_f32;
    let mut reach_limited = false;
    let target = if stance {
        // The stance holds the far plant and **slides its target backwards** at the gait's own speed.
        // With the foot pinned, the leg cannot follow, so the hull is what moves: a leading foot
        // (ahead of its hip) makes the leg shorten and pulls the hull forward, a trailing one (behind
        // its hip) makes it extend and pushes it forward. A *vertical* lift instead moves the hull
        // toward the planted foot, i.e. forward for a leading leg and backward for a trailing one, and
        // drops it into the ground (2026-12-07: the wish rose 4.4 and the hull sank 12).
        //
        // The slide is a *rate*, counted only while the cycle clock runs, and it resets when the leg
        // lifts. A distance counted from the stance phase ran while the trot was standing still and
        // applied most of itself in one frame after arming mid-stance (2026-12-08: the hull was
        // dragged 5 units and rolled 34 degrees with no key held).
        if planted {
            // Two gates, because they answer different questions:
            //
            // * the **stroke** only runs from a foot that is still on its plant (`on_anchor`), since a
            //   target sliding away from a foot that has already drifted would yank the hull;
            // * the **holds** only need the foot to be on the **ground**. A foot that slid behind its
            //   anchor is still carrying the hull, and gating the holds on the anchor left such a leg
            //   with no pin, no stroke and no hold at all: 2026-12-08, `clr 0.1` with `hold +0.0` and
            //   `err` 7, and the hull rode 10 units up out of its stance until every leg was out of
            //   reach. The anchor itself is re-taken at the foot by `drifted_plant`.
            let on_anchor = leg.gap <= grip;
            let reach = leg.ik.l1 + leg.ik.l2;
            let scale = if reach > 1.0 {
                (reach / REFERENCE_REACH).clamp(0.5, 3.0)
            } else {
                1.0
            };
            if on_anchor {
                let stance_seconds = (duty * settings.period).max(1e-3);
                let span = settings.stance_pull * scale;
                leg.slide = (leg.slide + span / stance_seconds * advance).min(span);
            } else {
                leg.slide = 0.0;
            }

            let span = settings.stance_pull * scale;
            let progress = if span > 1e-3 {
                (leg.slide / span).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let lift = settings.stance_lift * reach * progress;
            // The holds only work through a foot that is **on** the ground. A wish above or below the
            // plant is a length command: with the foot in the air it only folds or straightens the leg
            // (lifting the foot away from its plant) instead of moving the hull, and the arming frame
            // has every foot a few units up while it settles Р Р†Р вЂљРІР‚Сњ 2026-12-08, first battle: the holds
            // "corrected" a level hull, all four feet ended 1-5 units up, the hull rose 10.7 and
            // rolled -35 degrees in 1.5 s.
            let correction = if in_contact && !idle {
                // The holds no longer wait for the cycle: a standing trot has to level itself and keep
                // its height, because that is the only time a hull that armed tilted can be brought
                // back (see `READY_LEVEL_LIMIT`). A locked (idle) leg skips them - its motors are off,
                // so a correction there commands nothing.
                let correction =
                    stance_correction(settings, balance, pitch, hull_rate, direction, hip_now.x);
                // A hold is a displacement, and the pin turns it into hull motion: see
                // `HOLD_OFFSET_LIMIT`. Without this a wide rig's couple is a limb throw every frame.
                let limit = HOLD_OFFSET_LIMIT * reach_now;
                correction.clamp(-limit, limit)
            } else {
                0.0
            };
            // The leading end walks with its knee a touch more folded: a wish above its plant shortens
            // that leg, which sinks that end of the hull and leaves the leg room to extend into the
            // stride (see `Gait::lead_sink`; `0` is the untouched stance). It is a distance, so it is
            // scaled to the leg like every other one.
            let sink = if leg
                .corner
                .is_some_and(|corner| corner.leads(direction * forward))
            {
                settings.lead_sink * scale
            } else {
                0.0
            };
            // The wish has to stay **inside the leg**: see `stance_wish`. The stroke gives way first,
            // and the hold keeps whatever vertical room is left at the wish's own x.
            let (target, offset, limited) = stance_wish(
                hip_now,
                leg.plant,
                leg.plant.x - direction * leg.slide,
                lift + correction + sink,
                reach_now,
            );
            report_hold = offset - lift - sink;
            reach_limited = limited;
            target
        } else {
            leg.slide = 0.0;
            leg.plant
        }
    } else {
        // Eased in time as well as in space, so the foot leaves and meets the ground with no
        // vertical speed; a linear swing slams the foot down at the plant and that impulse tips
        // the hull.
        //
        // The foot reaches the plant at `SWING_ARRIVE` of the swing and **holds** there for the rest.
        // The servo cannot follow the whole of a long, fast swing (it lands 5-8 units short, which
        // folds the knee: the leading leg comes down at 75-90 degrees instead of the 35-45 a planted
        // reach should give), so the last fifth of the swing is the time it needs to extend into the
        // plant before the stance starts.
        leg.slide = 0.0;
        let u = swing_progress(phase, duty);
        let eased = smooth((u / SWING_ARRIVE).clamp(0.0, 1.0));
        let mut point = gait::lerp(leg.from, leg.to, eased);
        point.y -= swing_lift * (PI * eased).sin();
        point
    };

    let mut report = Report {
        stance,
        passive,
        passive_reason,
        ground_lost,
        target,
        hold: report_hold,
        reach_limited,
        support: 1.0,
        phase,
        corner: leg.corner,
        hull_delta,
        ..Report::default()
    };

    // A driven leg has to move, so its struts are softened the way vanilla softens a leg that is
    // walking (1 Hz) and their length is servoed every frame. The deployed stiffness (3-10 Hz) plus
    // a per-frame length update turns the strut into a stiff lock that fights the motor and drags
    // the hull up with the leg (the lift probe hit the same thing); standing on that lock is not a
    // gait.
    let strut_hz = settings.strut_hz;
    if strut_hz > 0.0 {
        gait::set_strut_frequency(leg.assembly.hip_strut, strut_hz);
        gait::set_strut_frequency(leg.assembly.knee_strut, strut_hz);
    }
    gait::servo(leg.assembly.hip_strut);
    gait::servo(leg.assembly.knee_strut);

    let Some(pose) = gait::ik_pose(leg.assembly, leg.ik) else {
        return report;
    };
    // The legs and the hull are kept awake here, where their bodies were just read: box2d's `autoSleep`
    // otherwise stops a settled trot from answering its own motors (see `gait::wake_body`).
    gait::wake_body(leg.assembly.thigh);
    gait::wake_body(leg.assembly.calf);
    report.hip = pose.hip;
    report.a1 = pose.a1;
    report.a2 = pose.a2;
    report.joint1 = gait::joint_angle(leg.assembly.hip);
    report.joint2 = gait::joint_angle(leg.assembly.knee);
    let reach = leg.ik.l1 + leg.ik.l2;
    report.reach = if reach > 0.0 {
        gait::distance(pose.hip, target) / reach
    } else {
        f32::NAN
    };
    let Some(aim) = gait::solve_ik(
        pose.hip,
        target,
        leg.ik.l1,
        leg.ik.l2,
        leg.ik.theta0,
        leg.ik.phi0,
        pose.a1,
    ) else {
        return report;
    };

    // A stance leg whose foot is in the air has no target worth reaching: its plant is out of reach or
    // the hull is too high for it, and driving it toward that plant only pushes the hull about. Give it
    // a **rest pose** instead - the calf along the ground's normal and the thigh square to it - so it
    // hangs like a leg rather than sticking out sideways, which is the "clamped" look the user kept
    // seeing (2026-12-08).
    // Only a leg that **cannot carry the hull** gets the rest pose: `passive` means its plant is off the
    // terrain or out of reach. Gating on "not in contact" hijacked every leg whose foot was merely a
    // couple of units above the ground (a lagging servo is normal) and folded it up, which kept it off
    // the ground for good - no pin, no stroke, no hold, and the walker stopped (04:31 log: `clr` 2.6-3.0,
    // `reach` 0.8, `REST` on the whole back pair, 7.7 units in 23 s).
    let rest = if stance && passive {
        live_foot.and_then(|foot| {
            ground_normal_angle(foot.x)
                .map(|normal| rest_aim(leg.ik, pose.a1 + leg.ik.theta0, normal))
        })
    } else {
        None
    };
    // Slew the *wish*: the first frame of a rest pose starts from where the leg is, and it creeps from
    // there, so the thigh follows the calf in instead of snapping square while the calf is still out.
    let slew_step = REST_SPEED * dt.max(0.0);
    let rest = rest.map(|want| {
        if !leg.rest_active {
            leg.rest_from = (pose.a1, pose.a2);
            leg.rest_active = true;
        }

        leg.rest_from.0 = slew(leg.rest_from.0, want.0, slew_step);
        leg.rest_from.1 = slew(leg.rest_from.1, want.1, slew_step);
        leg.rest_from
    });
    if rest.is_none() {
        leg.rest_active = false;
    }

    let (a1, a2) = rest.map_or(aim, |pose| pose);
    let resting = rest.is_some();
    report.rest = resting;

    // The design's own limits are only the deploy/retract ends; keep every leg inside a sane cone
    // instead of letting the free joint fold backwards. The cone is relative to the pose measured
    // at arming, so it is the same on both mirrored sides. The thigh's half is measured in the
    // hull's frame: a sinking or pitching hull moves every thigh's world angle, which must not walk
    // the leg into the side of its cone.
    let limbed = limbed(
        a1,
        a2,
        leg.rest_a1,
        leg.rest_a2,
        leg.knee_in,
        hull_delta,
        settings,
    );
    report.thigh_raw = limbed.thigh_raw;
    report.thigh_clamped = limbed.thigh_clamped;
    report.calf_raw = limbed.calf_raw;
    report.calf_clamped = limbed.calf_clamped;
    report.aim_a1 = limbed.a1;
    report.aim_a2 = limbed.a2;
    let (a1, a2) = (limbed.a1, limbed.a2);

    // A PD servo: the angle error moves the joint, the joint's own speed brakes it. Without the
    // brake the hull bounces around the target instead of settling onto its legs.
    //
    // The speed is **read from the bodies**, not differenced between frames: `a1`/`a2` are the thigh's
    // and the calf's own world angles, so their b2 angular velocities are exactly the two rates, and a
    // difference over a frame is that measurement plus the frame's own noise (a short frame divides a
    // tiny angle by a tiny dt). The joints were being damped by a noisy term, which is one more thing
    // that made a heavy leg buzz instead of settle.
    let thigh = gait::wrap_angle(a1 - pose.a1);
    let calf = gait::wrap_angle(a2 - pose.a2) - thigh;
    let omega1 = gait::body_angular_velocity(leg.assembly.thigh).unwrap_or(0.0);
    let omega2 = gait::body_angular_velocity(leg.assembly.calf).unwrap_or(0.0);
    leg.last_a1 = pose.a1;
    leg.last_a2 = pose.a2;

    let torque = gait::leg_torque(leg.assembly.thigh) * settings.torque_scale;
    // A stance whose foot is in the air must never *push* the hull: its wish is below the foot, so
    // reaching for it **lengthens** the leg, and with the hip driven that reaction lifts the hull
    // instead of dropping the foot (2026-12-08: the front half of a walker went 14 units up during the
    // arming settle, its legs stretched forward with `clr` 4 -> 14, while the back pair held). The rest
    // pose is not a reach, so it is allowed.
    let pushing = stance
        && !in_contact
        && !resting
        && target.y > live_foot.map_or(f32::NAN, |foot| foot.y)
        && live_foot.is_none_or(|foot| wish_along_the_leg(pose.hip, foot, target));
    // The hip's motor is the only actuator whose reaction goes straight into the hull: the knee's
    // reaction dies in the thigh/calf pair. So it is released while the other end of the hull has
    // nothing that can stand (otherwise the torque that should drive the walk is a pure rotation over
    // the pair that is left), and outright while this leg has to lower its foot onto a plant below it.
    // The ramp is for the first case; the second carries nothing, so there is nothing to jolt.
    let wanted = if (stance && !supported) || pushing {
        0.0
    } else {
        1.0
    };
    if pushing {
        leg.support = 0.0;
    } else if settings.support_release_seconds > 0.0 && dt > 0.0 {
        leg.support = support_ramp(leg.support, wanted, dt, settings.support_release_seconds);
    } else {
        leg.support = 1.0;
    }
    let hip_torque = torque * leg.support;
    let mut hip_rate = settings.servo_gain * thigh - settings.servo_damping * omega1;
    let mut knee_rate = settings.servo_gain * calf - settings.servo_damping * (omega2 - omega1);
    // `foot` mode: a planted leg holds its foot with motor force instead of a body write. The rates are
    // **added** to the PD's, so the leg still follows its wish and the stroke still moves the hull; what
    // they add is the drive that cancels the hull's own motion at the foot (see `foot_hold_rates`).
    if settings.stance_hold == config::StanceHold::Foot
        && stance
        && !passive
        && !idle
        && !resting
        && in_contact
    {
        if let Some((hold_hip, hold_knee)) =
            foot_hold_rates(leg.ik, pose.hip, pose.a1, pose.a2, balance)
        {
            hip_rate += hold_hip;
            knee_rate += hold_knee;
        }
    }
    if resting {
        // The wish creeps (see `REST_SPEED`), so the servo's error is a frame's worth and the motor
        // never has to shove the hull: no torque share, no special speed.
        gait::drive_joint(leg.assembly.hip, hip_rate, hip_torque, settings.servo_speed);
        gait::drive_joint(leg.assembly.knee, knee_rate, torque, settings.servo_speed);
    } else if passive {
        // A stance with no terrain under its plant has nothing to push against; driving it toward
        // the plant only torques the hull around (the 16:44 log lifted it 12 units). Let it hang.
        gait::set_motor(leg.assembly.hip, 0.0, 0.0);
        gait::set_motor(leg.assembly.knee, 0.0, 0.0);
    } else if pushing {
        // The foot has to come **down** onto its plant, and the only way down is to unfold the leg. With
        // the hip held it would lift the hull instead; with the hip free the knee can unfold the leg
        // without a reaction on the hull, and the leg is carrying nothing, so there is nothing to lose.
        // Turning both motors off (the old behaviour here) left the foot hanging: the strut length is
        // re-synced every frame (`gait::servo`), so a leg cannot droop under its own weight, and the
        // trot then never latched "every foot is on its plant" - 13:31 and 13:44 logs, four armings
        // each, two and one of them ever walking, with one pair 4-20 units above the bricks.
        gait::drive_joint(leg.assembly.hip, hip_rate, hip_torque, settings.servo_speed);
        gait::drive_joint(leg.assembly.knee, knee_rate, torque, settings.servo_speed);
    } else if idle {
        // A limiter alone is a bounce. The clamped pose is a **narrow revolute window** (`IDLE_LOCK`,
        // +-2.9 degrees) with the motors off, so a heavy leg rattles from one stop to the other at the
        // physics rate and shakes the hull with nothing damping it - 2026-12-09: the heavy legs
        // *"constantly shaking while they're supposed to be clamped"*, in both idle and walking
        // directions of the blackout. A brake (speed 0 at the full motor torque) damps that motion
        // while the limits keep holding the pose, which is exactly the state "clamped" should mean.
        gait::set_motor(leg.assembly.hip, 0.0, torque);
        gait::set_motor(leg.assembly.knee, 0.0, torque);
    } else {
        gait::drive_joint(leg.assembly.hip, hip_rate, hip_torque, settings.servo_speed);
        gait::drive_joint(leg.assembly.knee, knee_rate, torque, settings.servo_speed);
    }

    report.foot = gait::foot_world(leg.assembly.calf, leg.ik.foot_shift).unwrap_or_default();
    report.velocity = gait::body_velocity(leg.assembly.calf).unwrap_or_default();
    report.error = gait::distance(report.foot, target);
    report.ground = gait::ground_under(report.foot.x);

    // A planted foot must not creep with the hull. The velocity freeze damps it; the position pin
    // holds the foot point on the plant outright, which is what turns the stance servo into a pull
    // on the hull instead of a slide of the foot. The swing releases it.
    //
    // A foot that stops just above the terrain is the other half: it has no contact, so the servo
    // keeps pulling and the hull is what moves. Inside `foot_capture` the foot is snapped onto the
    // heightmap under it, which is the leg-contact clamp From the Depths uses.
    //
    // Both of these are **body writes**, and `stance_hold: "foot"` replaces them with the joint rates
    // above: a leg that holds its foot through motor force needs no teleport to undo a drift it did not
    // cause, and the two must never run together (the pin would fight the very motion the hold drives).
    let written = settings.stance_hold == config::StanceHold::Pin;
    let gap = gait::distance(report.foot, leg.plant);
    // A locked leg is held by its limits; pinning its foot as well would only fight them.
    let plant_grip = stance && !passive && !idle && settings.stance_grip && gap <= grip;
    let ground_here = gait::ground_under(report.foot.x);
    let clearance = ground_here - report.foot.y;
    let capture = stance
        && !passive
        && !idle
        && capture > 0.0
        && clearance.is_finite()
        && clearance <= capture;
    if plant_grip && written {
        if settings.stance_pin {
            gait::pin_foot(leg.assembly.calf, leg.ik.foot_shift, leg.plant);
        }
        if settings.stance_freeze {
            gait::hold_body(leg.assembly.calf);
        }
        report.foot = gait::foot_world(leg.assembly.calf, leg.ik.foot_shift).unwrap_or(report.foot);
        report.error = gait::distance(report.foot, target);
    } else if capture && written {
        let at = Vec2 {
            x: report.foot.x,
            y: ground_here,
        };
        gait::pin_foot(leg.assembly.calf, leg.ik.foot_shift, at);
        if settings.stance_freeze {
            gait::hold_body(leg.assembly.calf);
        }
        report.clamped = true;
        report.foot = gait::foot_world(leg.assembly.calf, leg.ik.foot_shift).unwrap_or(report.foot);
        report.error = gait::distance(report.foot, target);
    }
    leg.gap = gait::distance(report.foot, leg.plant);

    // What the next frame's support test will see: a stance leg whose plant is on the terrain and
    // inside the leg's reach **can** carry the hull, whether or not its foot is on that plant this
    // frame, and which end of the hull it stands on. Requiring contact here was wrong and cost a whole
    // battle: a pair that was merely late (feet 4 units up, plants fine) released the pair that was
    // standing, and then neither pair had a driven hip (13:44 log, 38 ` FREE` frames).
    leg.held = stance && !passive && !idle;
    leg.touching = leg.held && (in_contact || plant_grip || capture);
    leg.held_plus = report.hip.x >= balance.hull_x;
    report.support = leg.support;

    report
}

/// The world sign of the hull's front: `+1` when the designated front hips sit at a higher x.
///
/// The designation is hull-relative, so the gait cannot assume the bow points +x: on a ship facing
/// -x, walking left is walking *forward* and the front legs must lead. With no front/back tags (or
/// all hips at one x) this stays `+1`, the old behaviour.
fn front_direction(picked: &[(Assembly, f32, Option<Corner>)]) -> f32 {
    let mut front = (0.0_f32, 0_usize);
    let mut back = (0.0_f32, 0_usize);
    for (assembly, _, corner) in picked {
        let Some(corner) = corner else {
            continue;
        };
        let Some(hip) = gait::hip_point(*assembly) else {
            continue;
        };
        if corner.is_front() {
            front = (front.0 + hip.x, front.1 + 1);
        } else {
            back = (back.0 + hip.x, back.1 + 1);
        }
    }

    if front.1 > 0 && back.1 > 0 {
        let difference = front.0 / front.1 as f32 - back.0 / back.1 as f32;
        if difference.abs() > 1.0 {
            return difference.signum();
        }
    }

    1.0
}

/// Builds the two legs (nothing is measured yet).
fn arm(creature: usize, settings: &config::Gait) -> Option<Walk> {
    for assembly in gait::assemblies(creature) {
        let oid = mem::oid(assembly.thigh).unwrap_or("?");
        let hip = gait::hip_point(assembly);
        let thigh_tag =
            designation::of(assembly.thigh).map_or("none", |(_, corner)| corner.label());
        let calf_tag = designation::of(assembly.calf).map_or("none", |(_, corner)| corner.label());
        log::info!(
            "hf_walkers: trot found {oid} at hip ({:.1}, {:.1}); thigh {thigh_tag}, calf {calf_tag}",
            hip.map_or(f32::NAN, |point| point.x),
            hip.map_or(f32::NAN, |point| point.y)
        );
    }

    let picked = pick_legs(creature);
    if picked.len() < 2 {
        complaint("the trot needs two legs at different x; this walker has fewer");
        return None;
    }

    // A leg the gait does not drive must keep the design's joint limits. The spawn cleared them for
    // every leg so the driven one can swing past the deploy ends, but the deployed pose stands *on*
    // those limits: a freed joint with its motors off cannot carry the hull and the ship settles onto
    // its belly (2026-12-07, the small rig: the hips ended 3-6 units above the terrain).
    for (index, (assembly, _, _)) in picked.iter().enumerate() {
        if is_active(index, settings) {
            continue;
        }
        crate::battle::set_angle_limit(assembly.hip, true);
        crate::battle::set_angle_limit(assembly.knee, true);
    }

    // A placeholder model; `take_models` replaces it once the joints have settled.
    let empty = Ik {
        hip_shift: Vec2 { x: 0.0, y: 0.0 },
        l1: 1.0,
        l2: 1.0,
        theta0: 0.0,
        phi0: 0.0,
        foot_shift: Vec2 { x: 0.0, y: 0.0 },
        start: Vec2 { x: 0.0, y: 0.0 },
        target: Vec2 { x: 0.0, y: 0.0 },
    };
    let forward = front_direction(&picked);
    let legs = picked
        .into_iter()
        .map(|(assembly, offset, corner)| Leg {
            assembly,
            ik: empty,
            plant: Vec2 { x: 0.0, y: 0.0 },
            from: Vec2 { x: 0.0, y: 0.0 },
            to: Vec2 { x: 0.0, y: 0.0 },
            offset,
            corner,
            rest_a1: 0.0,
            rest_a2: 0.0,
            knee_in: 1.0,
            stance: true,
            last_a1: 0.0,
            last_a2: 0.0,
            gap: f32::MAX,
            limit_low: 0.0,
            limit_high: 0.0,
            locked: false,
            slide: 0.0,
            short_logged: false,
            replant_logged: false,
            rest_from: (0.0, 0.0),
            rest_active: false,
            support: 1.0,
            held: true,
            touching: true,
            held_plus: true,
        })
        .collect();

    Some(Walk {
        creature,
        legs,
        clock: 0.0,
        direction: 1.0,
        forward,
        stopping: false,
        settle: 0.0,
        armed: false,
        ready: false,
        unready_logged: false,
        idle_hold: 0.0,
        idle_latched: false,
        last_x: 0.0,
        last_y: 0.0,
        peak_speed: 0.0,
        peak_velocity: 0.0,
        last_velocity: Vec2 { x: 0.0, y: 0.0 },
        peak_jerk: 0.0,
        last_game_velocity: Vec2 { x: 0.0, y: 0.0 },
        peak_game_jerk: 0.0,
        smooth_rise_rate: 0.0,
        smooth_pitch_rate: 0.0,
        peak_dt: 0.0,
        elapsed: 0.0,
        last_log: 0.0,
        hull_start: Vec2 { x: 0.0, y: 0.0 },
        hull_ground: f32::NAN,
        angle_start: 0.0,
        feet_start: 0.0,
        pitch_start: 0.0,
    })
}

/// Measures both legs and pins their feet where they already are.
fn take_models(walk: &mut Walk, settings: &config::Gait) -> bool {
    let Some(hull) = crate::battle::creature_world_point(walk.creature) else {
        complaint("the trot could not read the hull position");
        return false;
    };
    walk.hull_start = Vec2 {
        x: hull.x,
        y: hull.y,
    };
    walk.hull_ground = gait::ground_under(hull.x);
    walk.angle_start = hull_angle(walk.creature).unwrap_or(0.0);

    let mut seen = Vec::new();
    for (index, leg) in walk.legs.iter_mut().enumerate() {
        let Some(ik) = gait::ik_model(leg.assembly) else {
            complaint("the trot could not measure a leg (pins or angles unreadable)");
            return false;
        };
        leg.ik = ik;
        let hip = gait::hip_point(leg.assembly).unwrap_or(ik.start);
        // The deployed foot hangs wherever the gear snap left it, which is out to the side in the
        // gear's L pose; the first stance stands under the hip instead (see `first_plant_under_hip`).
        let plant = first_plant_under_hip(
            hip,
            ik.start,
            gait::ground_under(hip.x),
            gait::ground_under(ik.start.x),
            ik.l1 + ik.l2,
        );
        leg.plant = plant;
        leg.from = plant;
        leg.to = plant;
        leg.stance = true;
        leg.gap = f32::MAX;
        // The support test starts from "this leg carries the hull", so a trot that arms already on one
        // pair releases nothing on its first frame; an idle leg never carries anything.
        leg.held = is_active(index, settings);
        leg.touching = leg.held;
        leg.held_plus = hip.x >= walk.hull_start.x;
        leg.support = 1.0;
        leg.last_a1 = gait::body_angle(leg.assembly.thigh).unwrap_or(0.0);
        leg.last_a2 = gait::body_angle(leg.assembly.calf).unwrap_or(0.0);
        leg.rest_a1 = leg.last_a1;
        leg.rest_a2 = leg.last_a2;
        leg.knee_in = knee_inward(ik, hip, leg.rest_a1, leg.rest_a2);
        // Give the knee its own range instead of none: it may fold far (the swing and the stance fold
        // it) but only 70 degrees towards straight Р Р†Р вЂљРІР‚Сњ the deployed pose is the L, so straight is 90
        // degrees away and the joint stops 20 short of it. Without this a pinned foot that the hull has
        // moved away from forces the leg past straight and the knee inverts (2026-12-08: -133 degrees
        // from arming, i.e. 43 past straight, and the leg snapped).
        let rest_joint = gait::joint_angle(leg.assembly.knee);
        let rest_joint = if rest_joint.is_finite() {
            rest_joint
        } else {
            0.0
        };
        let fold = KNEE_FOLD.to_radians();
        let unfold = KNEE_UNFOLD.to_radians();
        let (low, high) = if leg.knee_in >= 0.0 {
            (rest_joint - unfold, rest_joint + fold)
        } else {
            (rest_joint - fold, rest_joint + unfold)
        };
        leg.limit_low = low;
        leg.limit_high = high;
        crate::battle::limit_joint(leg.assembly.knee, low, high);
        seen.push((index, leg.assembly, leg.offset, ik, leg.corner, plant));
    }

    for (index, assembly, offset, ik, corner, plant) in seen {
        // The numbers that decide whether the leg can carry the hull at all: the ground under the
        // hip, the leg's own reach, and the gap between them. The foot's own clearance says whether
        // the planted point is touching the terrain or hanging above it.
        let (hip_height, shortfall, plant_gap, foot_gap) = match gait::hip_point(assembly) {
            Some(hip) => {
                let ground = gait::ground_under(hip.x);
                let height = ground - hip.y;
                (
                    height,
                    height - (ik.l1 + ik.l2),
                    gait::ground_under(plant.x) - plant.y,
                    gait::ground_under(ik.start.x) - ik.start.y,
                )
            }
            None => (f32::NAN, f32::NAN, f32::NAN, f32::NAN),
        };
        log::info!(
            "hf_walkers: trot leg {index} ({} phase {offset:.2}) plant ({:.1}, {:.1}) \
             {plant_gap:.1} above the ground (the foot started {foot_gap:.1} above it), \
             thigh {:.1} + calf {:.1} units; hip {hip_height:.1} above the ground, reach {:.1} -> {}",
            corner.map_or("undesignated,", |corner| corner.label()),
            plant.x,
            plant.y,
            ik.l1,
            ik.l2,
            ik.l1 + ik.l2,
            if shortfall > 0.0 {
                format!("short by {shortfall:.1}")
            } else {
                format!("{:.1} to spare", -shortfall)
            },
        );
    }

    // The line through the feet is the ground the hull is standing on, which is what the pitch hold
    // measures against: the arming pose comes from the spawn placement (level, from the hull's lowest
    // point) and is not a statement about the terrain.
    let feet: Vec<Vec2> = walk.legs.iter().map(|leg| leg.plant).collect();
    walk.feet_start = feet_line_angle(&feet).unwrap_or(walk.angle_start);
    walk.pitch_start = match settings.pitch_reference {
        config::PitchReference::Terrain => walk.feet_start,
        config::PitchReference::Arming => walk.angle_start,
    };
    log::info!(
        "hf_walkers: trot hull armed at {:.1} deg, the feet stand on a {:.1} deg line: the pitch hold \
         keeps {}",
        walk.angle_start.to_degrees(),
        walk.feet_start.to_degrees(),
        match settings.pitch_reference {
            config::PitchReference::Terrain =>
                "the hull in line with its feet (pitch_reference terrain)",
            config::PitchReference::Arming =>
                "the arming attitude (pitch_reference arming)",
        }
    );

    true
}

/// The legs to walk, each with its phase offset and its designation corner.
///
/// The editor designation is authoritative: a leg part's `m_logic_i1` names its corner, and the
/// corner fixes the diagonal phase (`FRONT_RIGHT` with `BACK_LEFT`, the other diagonal half a cycle
/// later). An untagged walker is picked and phased by hip position.
fn pick_legs(creature: usize) -> Vec<(Assembly, f32, Option<Corner>)> {
    let all = gait::assemblies(creature);
    if let Some(picked) = designated_by_field(&all) {
        log::info!("hf_walkers: trot legs come from the editor designation");
        return picked;
    }

    positioned(&all)
}

/// The legs whose parts carry an editor designation, each phased by its corner.
fn designated_by_field(all: &[Assembly]) -> Option<Vec<(Assembly, f32, Option<Corner>)>> {
    let mut picked = Vec::new();
    for assembly in all {
        let thigh = designation::of(assembly.thigh);
        let calf = designation::of(assembly.calf);

        if let (Some((Segment::Thigh, thigh_corner)), Some((Segment::Calf, calf_corner))) =
            (thigh, calf)
        {
            if thigh_corner != calf_corner {
                log::warn!(
                    "hf_walkers: a leg is tagged {} on the thigh and {} on the calf; using the \
                     thigh",
                    thigh_corner.label(),
                    calf_corner.label()
                );
            }
        }

        let corner = match (thigh, calf) {
            (Some((Segment::Thigh, corner)), _) => Some(corner),
            (_, Some((Segment::Calf, corner))) => Some(corner),
            _ => None,
        };
        let Some(corner) = corner else {
            continue;
        };
        picked.push((*assembly, corner.phase(), Some(corner)));
    }

    (!picked.is_empty()).then_some(picked)
}

/// Legs picked and phased by hip position.
fn positioned(all: &[Assembly]) -> Vec<(Assembly, f32, Option<Corner>)> {
    let mut all: Vec<(f32, usize, Assembly)> = all
        .iter()
        .filter_map(|assembly| gait::hip_point(*assembly).map(|hip| (hip.x, 0, *assembly)))
        .collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));

    // Group by hip x (the cloned pair differs by fractions of a unit).
    let mut groups: Vec<Vec<Assembly>> = Vec::new();
    for (_, _, assembly) in all {
        let x = gait::hip_point(assembly).map_or(0.0, |point| point.x);
        match groups.last_mut() {
            Some(group)
                if (gait::hip_point(group[0]).map_or(0.0, |point| point.x) - x).abs() < 2.0 =>
            {
                group.push(assembly);
            }
            _ => groups.push(vec![assembly]),
        }
    }

    // Two hip positions at most: the ones furthest apart.
    if groups.len() > 2 {
        groups = vec![groups.remove(0), groups.pop().unwrap_or_default()];
    }

    let mut picked = Vec::new();
    for (group_index, group) in groups.iter().enumerate() {
        for (leg_index, assembly) in group.iter().take(2).enumerate() {
            picked.push((*assembly, diagonal_offset(group_index, leg_index), None));
        }
    }

    picked
}

/// `Some(+1)` while the right key is held, `Some(-1)` for the left, `None` when neither (or both).
fn key_direction(settings: &config::Gait) -> Option<f32> {
    let left = key_down(vk(settings.left_key.trim()));
    let right = key_down(vk(settings.right_key.trim()));

    match (left, right) {
        (true, false) => Some(-1.0),
        (false, true) => Some(1.0),
        _ => None,
    }
}

/// A key name to a virtual-key code: a single letter or digit, or `LEFT`/`RIGHT`/`UP`/`DOWN`.
fn vk(name: &str) -> i32 {
    let upper = name.to_ascii_uppercase();
    match upper.as_str() {
        "" => 0,
        "LEFT" => 0x25,
        "UP" => 0x26,
        "RIGHT" => 0x27,
        "DOWN" => 0x28,
        _ => {
            let mut chars = upper.chars();
            match (chars.next(), chars.next()) {
                (Some(character), None) if character.is_ascii_alphanumeric() => character as i32,
                _ => 0,
            }
        }
    }
}

fn key_down(vk: i32) -> bool {
    if vk == 0 {
        return false;
    }

    // SAFETY: reading a key state has no preconditions.
    let state = unsafe { GetAsyncKeyState(vk) };
    (state as u16 & 0x8000) != 0
}

/// The game's G-force blackout level, `breathAcceleration_` (the global `highfleet-qol` names in its
/// own `blackout` module, `0x1_43a1_1934` on 1.163). Read-only here: it is the only way to know whether
/// what the screen shows is that overlay at all, because the overlay is fed the hull's displacement per
/// frame (see [`gait::PIN_MAX_STEP`] for the threshold arithmetic) and the walker's own hull moves far
/// slower than that - 2026-12-09, the largest single-frame hull speed over a whole walk was 22 u/s
/// against the ~89 u/s the gain needs to beat its decay, with two exceptions at the arming teleports.
const BLACKOUT_LEVEL: usize = 0x1_43a1_1934;

/// The blackout level, and the longest frame since the last line (a hitch is what can fill that level
/// even with a slow hull, because the accumulation is scaled by the frame time).
fn blackout_level() -> f32 {
    if !crate::mem::readable(BLACKOUT_LEVEL, 4) {
        return f32::NAN;
    }

    // SAFETY: the global was just proved readable.
    unsafe { crate::mem::read_f32(BLACKOUT_LEVEL) }
}

/// One line per interval: both legs, the hull and the ground under it.
fn log_frame(walk: &Walk, report: &[Report], held: Option<f32>) {
    let hull = crate::battle::creature_world_point(walk.creature);
    let (hull_x, hull_y) = hull.map_or((f32::NAN, f32::NAN), |point| (point.x, point.y));
    let ground = crate::gait::ground_under(hull_x);
    let moved = hull_x - walk.hull_start.x;
    // The same number the stance hold uses: the hull's gap above the ground, against the arming one.
    // Positive means the hull is *higher* than it armed.
    let rise = if ground.is_finite() && walk.hull_ground.is_finite() {
        (ground - hull_y) - (walk.hull_ground - walk.hull_start.y)
    } else {
        walk.hull_start.y - hull_y
    };
    // SAFETY: the caller proved the creature readable; `root_part` returns its frame.
    let frame = unsafe { crate::battle::root_part(walk.creature) };
    let velocity = if frame == 0 {
        Vec2::default()
    } else {
        gait::body_velocity(frame).unwrap_or_default()
    };
    let body = hull_body_velocity(walk.creature).unwrap_or_default();
    let angle = hull_angle(walk.creature).unwrap_or(f32::NAN);
    let hull_angle = angle.to_degrees();
    let tilt = gait::wrap_angle(angle - walk.angle_start).to_degrees();
    let pitch = gait::wrap_angle(angle - walk.pitch_start).to_degrees();
    let state = if held.is_some() {
        "walking"
    } else if walk.stopping {
        "stopping"
    } else {
        "standing"
    };

    let mut line = format!(
        "hf_walkers: trot {:.1} s {state} dir {:+.0}:",
        walk.elapsed, walk.direction
    );
    for (index, leg) in report.iter().enumerate() {
        if leg.idle {
            line.push_str(&format!(" | {index} idle"));
            continue;
        }
        let what = if leg.passive {
            format!("passive ({})", leg.passive_reason.unwrap_or("not driven"))
        } else if leg.stance {
            "stance".to_owned()
        } else {
            format!("swing {:.2}", leg.phase)
        };
        let corner = leg.corner.map_or("-", |corner| corner.label());
        let clearance = gait::ground_under(leg.foot.x) - leg.foot.y;
        line.push_str(&format!(
            " | {index} {what} {corner} hip ({:.1}, {:.1}) a1 {:.1} a2 {:.1} j1 {:.1} j2 {:.1} \
             aim {:.1}/{:.1} foot ({:.1}, {:.1}) v ({:.1}, {:.1}) -> ({:.1}, {:.1}) err {:.2} \
             clr {:.1}; thigh {:+.0}->{:+.0} calf {:+.0}->{:+.0} hull {:+.0} reach {:.2} hold {:+.1}{}",
            leg.hip.x,
            leg.hip.y,
            leg.a1.to_degrees(),
            leg.a2.to_degrees(),
            leg.joint1.to_degrees(),
            leg.joint2.to_degrees(),
            leg.aim_a1.to_degrees(),
            leg.aim_a2.to_degrees(),
            leg.foot.x,
            leg.foot.y,
            leg.velocity.x,
            leg.velocity.y,
            leg.target.x,
            leg.target.y,
            leg.error,
            clearance,
            leg.thigh_raw.to_degrees(),
            leg.thigh_clamped.to_degrees(),
            leg.calf_raw.to_degrees(),
            leg.calf_clamped.to_degrees(),
            leg.hull_delta.to_degrees(),
            leg.reach,
            leg.hold,
            if leg.rest {
                " REST"
            } else if leg.clamped {
                " CLAMP"
            } else if leg.reach_limited {
                " REACH"
            } else if leg.support < 0.999 {
                " FREE"
            } else {
                ""
            },
        ));
    }
    // The couple is meant to *rotate*: each half must carry the opposite sign because `hip_x` does.
    // A net of `correction * (hip_x - hull_x)` that does not cancel is a hold that translates the
    // hull up or down instead, which is how a hull climbed out of its stance with its two ends
    // fighting (2026-12-08). Printed so the next log answers it without another build.
    let couple: f32 = report
        .iter()
        .filter(|leg| leg.stance && !leg.passive && !leg.idle)
        .map(|leg| leg.hold * (leg.hip.x - hull_x))
        .sum();
    line.push_str(&format!(
        " | hull ({hull_x:.1}, {hull_y:.1}) v ({:.1}, {:.1}) angle {hull_angle:.1} pitch \
         {pitch:.1} tilt {tilt:.1} rise {:.1} ground {ground:.1} moved {moved:.1} couple {couple:.1} \
         peak {:.0} u/s vpeak {:.0} u/s jerk {:.0} u/s2 gj {:.0} u/s2 gv ({:.2}, {:.2}) bv ({:.2}, \
         {:.2}) dtmax {:.3} s blackout {:.2}",
        velocity.x,
        velocity.y,
        rise,
        walk.peak_speed,
        walk.peak_velocity,
        walk.peak_jerk,
        walk.peak_game_jerk,
        walk.last_game_velocity.x,
        walk.last_game_velocity.y,
        body.x,
        body.y,
        walk.peak_dt,
        blackout_level(),
    ));

    log::info!("{line}");
}

/// The one-time setup line.
fn log_setup(walk: &Walk, settings: &config::Gait) {
    let hull = crate::battle::creature_world_point(walk.creature);
    let active = if settings.active_leg < 0 {
        "every leg".to_owned()
    } else {
        format!("leg #{} only (the others are idle)", settings.active_leg)
    };
    log::info!(
        "hf_walkers: trot armed on {:#x}: {active}, stride {:.1}, period {:.1} s, duty {:.2}, \
         lift {:.1}, stance grip {} (gap {:.1}), pin {}, steps lead/trail {:+.2}/{:+.2} of stride, \
         stance pull {:.1} + lift {:.2} of reach, holds height {:.2} pitch {:.2} (rate {:.2}, bias \
         {:+.0} deg, reference {}), hips release in {:.2} s, keys {}/{} (vk {}/{})",
        walk.creature,
        settings.stride,
        settings.period,
        settings.duty,
        settings.lift,
        if settings.stance_grip { "on" } else { "off" },
        settings.stance_grip_gap,
        if settings.stance_pin { "on" } else { "off" },
        settings.leading_step,
        settings.trailing_step,
        settings.stance_pull,
        settings.stance_lift,
        settings.height_gain,
        settings.pitch_gain,
        settings.pitch_rate_gain,
        settings.pitch_bias.to_degrees(),
        match settings.pitch_reference {
            config::PitchReference::Terrain => "terrain",
            config::PitchReference::Arming => "arming",
        },
        settings.support_release_seconds,
        settings.left_key,
        settings.right_key,
        vk(settings.left_key.trim()),
        vk(settings.right_key.trim()),
    );
    if let Some(hull) = hull {
        log::info!(
            "hf_walkers: trot hull starts at ({:.1}, {:.1})",
            hull.x,
            hull.y
        );
    }
    log::info!(
        "hf_walkers: trot front is {} (from the designated front/back hips); walking toward the \
         front is direction {:+.0}",
        if walk.forward > 0.0 { "+x" } else { "-x" },
        walk.forward
    );
}

/// Logs a setup problem once per distinct message.
fn complaint(message: &'static str) {
    let mut last = LAST_COMPLAINT
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if last.as_deref() != Some(message) {
        log::warn!("hf_walkers: trot: {message}");
        *last = Some(message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_foot_hold_cancels_the_hulls_motion_at_the_foot() {
        let ik = gait::Ik {
            hip_shift: Vec2::default(),
            l1: 20.0,
            l2: 18.0,
            theta0: 0.3,
            phi0: -0.2,
            foot_shift: Vec2::default(),
            start: Vec2::default(),
            target: Vec2::default(),
        };
        // The hull's centre at the origin and the hip out on an arm: a pure spin moves the hip too.
        let hip = Vec2 { x: 10.0, y: 4.0 };
        let (a1, a2) = (0.6_f32, 1.4_f32);
        let balance = Balance {
            hull_x: 0.0,
            hull_y: 0.0,
            hull_velocity: Vec2 { x: 1.7, y: -0.4 },
            hull_omega: 0.25,
            ..Default::default()
        };

        let (q1, q2) =
            foot_hold_rates(ik, hip, a1, a2, balance).expect("a bent leg has a solution");

        // The hip's own world velocity, exactly as the hold computes it.
        let hip_velocity = Vec2 {
            x: balance.hull_velocity.x - balance.hull_omega * hip.y,
            y: balance.hull_velocity.y + balance.hull_omega * hip.x,
        };
        // The foot point is `gait::foot_at`'s own formula, repeated in `f64`: everything above is `f32`,
        // and at these coordinates its quantisation swamps a small-step derivative. The pose is checked
        // against the real `foot_at` first so the two cannot drift apart.
        let foot = |a1: f64, a2: f64| -> (f64, f64) {
            let thigh = a1 + ik.theta0 as f64;
            let calf = a2 + ik.phi0 as f64;
            (
                hip.x as f64 + ik.l1 as f64 * thigh.cos() + ik.l2 as f64 * calf.cos(),
                hip.y as f64 + ik.l1 as f64 * thigh.sin() + ik.l2 as f64 * calf.sin(),
            )
        };
        let at = gait::foot_at(ik, hip, a1, a2);
        let (bx, by) = foot(a1 as f64, a2 as f64);
        assert!((at.x as f64 - bx).abs() < 1e-3 && (at.y as f64 - by).abs() < 1e-3);

        // A small step of the world angles the commanded joint rates imply, plus that hip motion:
        // the foot point must not move.
        let step = 1e-6;
        let now = foot(a1 as f64, a2 as f64);
        let jointed = foot(
            a1 as f64 + (balance.hull_omega as f64 + q1 as f64) * step,
            a2 as f64 + (balance.hull_omega as f64 + q1 as f64 + q2 as f64) * step,
        );
        let moved = (
            (jointed.0 - now.0) / step + hip_velocity.x as f64,
            (jointed.1 - now.1) / step + hip_velocity.y as f64,
        );

        assert!(moved.0.abs() < 1e-3 && moved.1.abs() < 1e-3, "{moved:?}");
    }

    #[test]
    fn the_hip_is_only_released_to_reach_along_the_leg() {
        let hip = Vec2 { x: 0.0, y: 0.0 };
        // The arming case: the gear's L pose leaves the foot out to the side and a little down, and the
        // plant stands under the hip - across the leg, so the hip has to be driven to swing in.
        let foot = Vec2 { x: 24.0, y: 12.0 };
        assert!(!wish_along_the_leg(hip, foot, Vec2 { x: 0.0, y: 38.0 }));

        // A wish straight on past the foot: freeing the hip can drop the foot onto it.
        assert!(wish_along_the_leg(hip, foot, Vec2 { x: 49.0, y: 24.0 }));

        // Degenerate poses never release the hip.
        assert!(!wish_along_the_leg(hip, hip, Vec2 { x: 0.0, y: 10.0 }));
    }

    #[test]
    fn a_straight_leg_has_no_rate_that_holds_its_foot() {
        let ik = gait::Ik {
            hip_shift: Vec2::default(),
            l1: 20.0,
            l2: 18.0,
            theta0: 0.0,
            phi0: 0.0,
            foot_shift: Vec2::default(),
            start: Vec2::default(),
            target: Vec2::default(),
        };

        // Lying along one line: the foot cannot move along that line at all, so nothing is asked.
        assert!(foot_hold_rates(ik, Vec2::default(), 0.3, 0.3, Balance::default()).is_none());
    }

    #[test]
    fn a_filtered_rate_keeps_a_step_and_drops_a_frame_s_flip() {
        // Averaged over `RATE_SMOOTHING_SECONDS` frames, a value that flips sign every frame has to
        // shrink towards zero: this is the wish flip going away.
        let mut value = 0.0_f32;
        for _ in 0..100 {
            value = smoothed(value, 0.05, 0.01, RATE_SMOOTHING_SECONDS);
            value = smoothed(value, -0.05, 0.01, RATE_SMOOTHING_SECONDS);
        }
        assert!(value.abs() < 0.005, "{value}");

        // A sustained 0.05 rad/s is still there after a few time constants, so the hold keeps its real
        // damping term instead of losing it.
        let mut value = 0.0_f32;
        for _ in 0..50 {
            value = smoothed(value, 0.05, 0.01, RATE_SMOOTHING_SECONDS);
        }
        assert!(value > 0.045, "{value}");

        // A frozen clock and a zero time constant pass the reading through.
        assert_eq!(smoothed(0.0, 0.05, 0.0, RATE_SMOOTHING_SECONDS), 0.05);
        assert_eq!(smoothed(0.0, 0.05, 0.01, 0.0), 0.05);
    }

    #[test]
    fn a_steady_velocity_is_no_jerk_and_a_flip_is_a_hundred_units_per_second_squared() {
        let still = Vec2 { x: 0.5, y: -0.25 };

        // A hull that keeps its velocity frame after frame reads as zero acceleration, whatever it is
        // doing - which is why a slow gait never darkened the screen before the pin was touched.
        assert_eq!(jerk_of(still, still, 0.01), 0.0);

        // At 100 fps one unit per second of change in one frame is exactly 100 units/s^2, over the
        // 89.4 the vanilla gain needs to beat its decay.
        let flipped = Vec2 { x: -0.5, y: -0.25 };
        assert!((jerk_of(still, flipped, 0.01) - 100.0).abs() < 1e-3);

        // A frozen clock cannot divide, and the value is only ever used for a log.
        assert_eq!(jerk_of(still, flipped, 0.0), 0.0);
    }

    #[test]
    fn the_stance_freeze_is_on_by_default_so_an_old_config_walks_the_same() {
        assert!(config::Gait::default().stance_freeze);
    }

    #[test]
    fn the_stance_hold_lowers_a_risen_hull_and_pushes_the_low_end_up() {
        let settings = config::Gait {
            height_gain: 1.0,
            pitch_gain: 1.0,
            pitch_rate_gain: 0.0,
            pitch_bias: 0.0,
            ..Default::default()
        };

        // A hull four units above its arming height: every leg wants its wish above the plant, which
        // pulls the hull back down (`correction > 0` moves the wish up).
        let risen = Balance {
            rise: 4.0,
            hull_x: 0.0,
            ..Default::default()
        };
        assert!((stance_correction(&settings, risen, 0.0, 0.0, 1.0, 10.0) - 4.0).abs() < 1e-5);
        assert!((stance_correction(&settings, risen, 0.0, 0.0, 1.0, -10.0) - 4.0).abs() < 1e-5);

        // A positive pitch tips the +x end down, so that leg's wish goes below the plant and pushes it
        // back up, while the -x leg is pulled down.
        let level = Balance::default();
        assert!(stance_correction(&settings, level, 0.5, 0.0, 1.0, 10.0) < 0.0);
        assert!(stance_correction(&settings, level, 0.5, 0.0, 1.0, -10.0) > 0.0);

        // At the arming attitude there is nothing to correct, and the terrain's tilt is the zero.
        assert_eq!(
            stance_correction(&settings, level, 0.0, 0.0, 1.0, 10.0),
            0.0
        );
    }

    #[test]
    fn the_rate_term_answers_a_pitch_that_has_not_grown_yet() {
        let settings = config::Gait {
            height_gain: 0.0,
            pitch_gain: 1.0,
            pitch_rate_gain: 2.0,
            pitch_bias: 0.0,
            ..Default::default()
        };
        let level = Balance::default();

        // The hull is still level but already turning nose-up (`pitch` is negative on that side, and
        // so is its rate): the leading (+x) leg must pull that end down now, before the angle grows.
        let rearing = stance_correction(&settings, level, 0.0, -0.5, 1.0, 10.0);
        assert!(rearing > 0.0, "{rearing}");
        assert!(stance_correction(&settings, level, 0.0, -0.5, 1.0, -10.0) < 0.0);

        // Turning the other way asks for the other side.
        assert!(stance_correction(&settings, level, 0.0, 0.5, 1.0, 10.0) < 0.0);

        // The term is a pure D: with no rate it changes nothing.
        assert_eq!(
            stance_correction(&settings, level, 0.2, 0.0, 1.0, 10.0),
            stance_correction(
                &config::Gait {
                    pitch_rate_gain: 0.0,
                    ..settings
                },
                level,
                0.2,
                0.0,
                1.0,
                10.0
            )
        );
    }

    #[test]
    fn the_height_rate_term_damps_a_rise_that_has_not_grown_yet() {
        let settings = config::Gait {
            height_gain: 0.0,
            height_rate_gain: 2.0,
            pitch_gain: 0.0,
            pitch_rate_gain: 0.0,
            ..Default::default()
        };
        let level = Balance::default();

        // The hull is still at its arming height but already moving up: every leg pulls down now.
        let rising = Balance {
            rise_rate: 1.5,
            ..level
        };
        assert!((stance_correction(&settings, rising, 0.0, 0.0, 1.0, 10.0) - 3.0).abs() < 1e-5);

        // Sinking is pushed back up, and a hull that is not moving gets nothing from this term.
        let sinking = Balance {
            rise_rate: -1.5,
            ..level
        };
        assert!((stance_correction(&settings, sinking, 0.0, 0.0, 1.0, 10.0) + 3.0).abs() < 1e-5);
        assert_eq!(
            stance_correction(&settings, level, 0.0, 0.0, 1.0, 10.0),
            0.0
        );
    }

    #[test]
    fn the_hold_cannot_ask_for_more_than_a_tip_it_could_answer() {
        let settings = config::Gait {
            height_gain: 0.0,
            pitch_gain: 1.0,
            pitch_rate_gain: 1.0,
            pitch_bias: 0.0,
            ..Default::default()
        };
        let level = Balance::default();

        // A rate the gait cannot catch used to become a 10-unit wish offset (`hold -10` / `+9.5` at
        // 36.8 s in the 2026-12-08 02:43 log): the correction saturates at the tip it could answer.
        let wild = stance_correction(&settings, level, 0.0, -2.0, 1.0, 10.0);
        let capped = HOLD_PITCH_LIMIT * 10.0;
        assert!((wild - capped).abs() < 1e-5, "{wild}");

        // The same angle reached the P-only way saturates there too, and normal work is untouched.
        assert!((stance_correction(&settings, level, 1.0, 0.0, 1.0, 10.0) + capped).abs() < 1e-5);
        let working = stance_correction(&settings, level, 0.05, 0.0, 1.0, 10.0);
        assert!((working + 0.5).abs() < 1e-5, "{working}");
    }

    #[test]
    fn a_hull_above_its_ceiling_is_only_ever_pulled_down() {
        let settings = config::Gait {
            height_gain: 0.6,
            pitch_gain: 1.0,
            pitch_rate_gain: 3.0,
            max_rise: 3.0,
            ..Default::default()
        };
        let mut free = settings.clone();
        free.max_rise = 1000.0;

        // The 2026-12-08 04:55 frame that started the somersault, on the back-left leg: `rise +6.8`,
        // pitch -8.3 degrees and falling at 9 degrees a second. The pitch term alone asks -5.7 there,
        // which cancels the height hold's +4.1 and lands the wish below the plant: a hull that is
        // already out of its stance gets pushed higher by the leg meant to hold it. That frame had only
        // the back pair on the ground, so the pitch term was a **half** couple - a lift - and the ceiling
        // drops its lifting half.
        let high = Balance {
            rise: 6.8,
            rise_rate: 0.0,
            hull_x: 0.0,
            half_couple: true,
            ..Default::default()
        };
        let lifting = stance_correction(&free, high, -0.145, -0.156, 1.0, -16.4);
        assert!(lifting < -1.0, "{lifting}");
        assert!(
            stance_correction(&settings, high, -0.145, -0.156, 1.0, -16.4) >= 0.0,
            "the lifting half must be dropped above the ceiling"
        );

        // Below the ceiling the couple keeps both halves: that is the correction that holds a walking
        // hull level, and taking it away would make the gait nose down instead.
        let level = Balance { rise: 1.0, ..high };
        assert!(stance_correction(&settings, level, -0.145, -0.156, 1.0, -16.4) < 0.0);
        assert!(stance_correction(&settings, level, -0.145, -0.156, 1.0, 16.4) > 0.0);

        // With a foot at **both** ends the pitch term is a couple: it rotates the hull instead of lifting
        // it, so the ceiling leaves it alone even above it. Clipping it there is what left a nose-up
        // hull with no way down (13:57 log, `walkersmall2`: every hold +0.0 at rise +3..+5 while the
        // nose went from -4 to -12.5 and the leading feet ended 4-11 units up).
        let both = Balance {
            half_couple: false,
            ..high
        };
        assert!(
            stance_correction(&settings, both, -0.145, -0.156, 1.0, -16.4) < -1.0,
            "a couple has to survive the ceiling"
        );
        // The ceiling is on the height hold's *lifting* half: a high hull may only be pulled down, and
        // a sinking one may not be lifted while it is already above the ceiling.
        let height_only = |balance: Balance| {
            stance_correction(
                &config::Gait {
                    pitch_gain: 0.0,
                    pitch_rate_gain: 0.0,
                    height_rate_gain: 3.0,
                    ..settings.clone()
                },
                balance,
                0.0,
                0.0,
                1.0,
                16.4,
            )
        };
        assert!((height_only(both) - 0.6 * 6.8).abs() < 1e-4);
        let sinking = Balance {
            rise_rate: -2.0,
            ..both
        };
        assert_eq!(height_only(sinking), 0.0);
    }

    #[test]
    fn two_legs_without_their_ground_end_the_walk() {
        let mut report = vec![Report::default(); 4];

        // One leg out of reach is routine: it re-plants, and the other three carry the hull.
        report[2].ground_lost = true;
        assert_eq!(ground_lost_legs(&report), 1);
        assert!(ground_lost_legs(&report) < GROUND_LOST_LEGS);

        // Two means no point on the ground under either hip is standable: the hull has climbed out of
        // its legs and standing down is the only way to keep it upright.
        report[3].ground_lost = true;
        assert_eq!(ground_lost_legs(&report), 2);
        assert!(ground_lost_legs(&report) >= GROUND_LOST_LEGS);
    }

    #[test]
    fn the_bias_leans_the_hull_into_its_walk() {
        let settings = config::Gait {
            height_gain: 0.0,
            pitch_gain: 1.0,
            pitch_rate_gain: 0.0,
            pitch_bias: 0.1,
            ..Default::default()
        };
        let level = Balance::default();

        // Walking toward +x the hull is asked to hold its +x end *down*, so the leading leg's wish
        // sits above its plant: that is the couple that cancels the drive's nose-up ramp.
        let forward = stance_correction(&settings, level, 0.0, 0.0, 1.0, 10.0);
        assert!(forward > 0.0, "{forward}");
        assert!(stance_correction(&settings, level, 0.0, 0.0, 1.0, -10.0) < 0.0);

        // Walking the other way mirrors it, and a hull that already holds the bias has nothing to do.
        assert!(stance_correction(&settings, level, 0.0, 0.0, -1.0, 10.0) < 0.0);
        assert!(stance_correction(&settings, level, 0.1, 0.0, 1.0, 10.0).abs() < 1e-5);
    }

    #[test]
    fn the_two_legs_are_half_a_cycle_apart() {
        for clock in [0.0_f32, 0.1, 0.4, 0.55, 0.9] {
            let first = leg_phase(clock, 0.0);
            let second = leg_phase(clock, REAR_OFFSET);
            let difference = (second - first).rem_euclid(1.0);
            assert!((difference - 0.5).abs() < 1e-6, "{clock}: {difference}");
        }
    }

    #[test]
    fn the_cycle_boundary_has_both_legs_planted() {
        // The stop point is clock 0: the leading leg has just planted, and the other is still in
        // its stance because the duty is above half.
        let duty = 0.55;
        assert!(is_stance(leg_phase(0.0, 0.0), duty));
        assert!(is_stance(leg_phase(0.0, REAR_OFFSET), duty));

        // And exactly one leg swings in the middle of the cycle.
        assert!(!is_stance(leg_phase(0.25, REAR_OFFSET), duty));
        assert!(is_stance(leg_phase(0.25, 0.0), duty));
    }

    #[test]
    fn a_swing_runs_from_zero_to_one() {
        let duty = 0.5;
        assert!((swing_progress(0.5, duty) - 0.0).abs() < 1e-6);
        assert!((swing_progress(0.75, duty) - 0.5).abs() < 1e-6);
        assert!((swing_progress(1.0, duty) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_swing_reaches_the_plant_before_its_end() {
        let duty = 0.55;
        // The wish is at the plant from `SWING_ARRIVE` of the swing onwards, so the servo has the rest
        // of the swing to extend the leg into it instead of landing short and folded.
        let arrive = |phase: f32| {
            let u = swing_progress(phase, duty);
            smooth((u / SWING_ARRIVE).clamp(0.0, 1.0))
        };
        let at_arrive = duty + (1.0 - duty) * SWING_ARRIVE;
        assert!((swing_progress(at_arrive, duty) - SWING_ARRIVE).abs() < 1e-4);
        assert!((arrive(at_arrive) - 1.0).abs() < 1e-6);
        assert!((arrive(1.0) - 1.0).abs() < 1e-6);
        assert!(arrive(duty) < 1e-6, "it still leaves from the old plant");
        assert!(arrive(duty + (1.0 - duty) * 0.5) < 1.0);
    }

    #[test]
    fn key_names_map_to_virtual_keys() {
        assert_eq!(vk("a"), 0x41);
        assert_eq!(vk("D"), 0x44);
        assert_eq!(vk("7"), 0x37);
        assert_eq!(vk("left"), 0x25);
        assert_eq!(vk("RIGHT"), 0x27);
        assert_eq!(vk(""), 0, "no key");
        assert_eq!(vk("ab"), 0, "only single characters");
        assert_eq!(vk("Shift"), 0, "named keys outside the list");
    }
}

#[test]
fn a_swing_starts_and_ends_without_speed() {
    assert!(smooth(0.0).abs() < 1e-6);
    assert!((smooth(1.0) - 1.0).abs() < 1e-6);

    // The slope at both ends is ~0, which is what keeps the foot from stomping.
    let step = 1e-3_f32;
    assert!((smooth(step) - smooth(0.0)) / step < 0.01);
    assert!((smooth(1.0) - smooth(1.0 - step)) / step < 0.01);
}

#[test]
fn the_active_leg_switch_drives_one_leg_or_every_leg() {
    let mut settings = config::Gait::default();
    assert_eq!(settings.active_leg, -1);
    assert!(is_active(0, &settings) && is_active(3, &settings));

    settings.active_leg = 2;
    assert!(!is_active(0, &settings));
    assert!(is_active(2, &settings));
    assert!(!is_active(3, &settings));
}

#[test]
fn the_cone_keeps_a_solved_pose_inside_it() {
    let settings = config::Gait::default();
    let rest_a1 = 1.5_f32;
    let rest_a2 = 0.2_f32;
    let cone = settings.thigh_cone_degrees.to_radians();
    let inward = settings.calf_in_degrees.to_radians();
    let outward = settings.calf_out_degrees.to_radians();
    let rest_relative = gait::wrap_angle(rest_a2 - rest_a1);

    // A thigh target far above the cone lands on the cone edge.
    let pose = limbed(
        rest_a1 + 3.0,
        rest_a2,
        rest_a1,
        rest_a2,
        1.0,
        0.0,
        &settings,
    );
    assert!((gait::wrap_angle(pose.a1 - rest_a1) - cone).abs() < 1e-5);

    // Knee folding inwards (larger angle with knee_in +1) stops at `calf_in`.
    let pose = limbed(
        rest_a1,
        rest_a1 + rest_relative + 3.0,
        rest_a1,
        rest_a2,
        1.0,
        0.0,
        &settings,
    );
    assert!((gait::wrap_angle((pose.a2 - rest_a1) - rest_relative) - inward).abs() < 1e-5);

    // The same pose with the knee folding the other way stops at `calf_out`.
    let pose = limbed(
        rest_a1,
        rest_a1 + rest_relative + 3.0,
        rest_a1,
        rest_a2,
        -1.0,
        0.0,
        &settings,
    );
    assert!((gait::wrap_angle((pose.a2 - rest_a1) - rest_relative) - outward).abs() < 1e-5);

    // Inside the cone nothing moves.
    let pose = limbed(
        rest_a1 + 0.1,
        rest_a2 + 0.1,
        rest_a1,
        rest_a2,
        1.0,
        0.0,
        &settings,
    );
    assert!((pose.a1 - rest_a1 - 0.1).abs() < 1e-5);
    assert!((pose.a2 - rest_a2 - 0.1).abs() < 1e-5);
}

#[test]
fn the_thigh_cone_is_measured_on_the_hull_not_in_the_world() {
    let settings = config::Gait::default();
    let rest_a1 = 1.5_f32;
    let rest_a2 = 0.2_f32;
    let cone = settings.thigh_cone_degrees.to_radians();

    // The hull pitched 0.5 rad while the thigh joint itself stayed on its rest delta: the pose is
    // inside the cone even though its world angle moved by 0.5.
    let hull = 0.5_f32;
    let pose = limbed(
        rest_a1 + hull,
        rest_a2 + hull,
        rest_a1,
        rest_a2,
        1.0,
        hull,
        &settings,
    );
    assert!((pose.thigh_raw).abs() < 1e-5, "{}", pose.thigh_raw);
    assert!((pose.thigh_clamped).abs() < 1e-5);

    // A request that is one radian past the cone still lands on the cone edge in the hull frame,
    // and the returned world angle carries the hull's own delta plus the cone.
    let pose = limbed(
        rest_a1 + hull + cone + 1.0,
        rest_a2 + hull,
        rest_a1,
        rest_a2,
        1.0,
        hull,
        &settings,
    );
    assert!((pose.thigh_clamped - cone).abs() < 1e-5);
    assert!((gait::wrap_angle(pose.a1 - rest_a1 - hull) - cone).abs() < 1e-5);
}

#[test]
fn a_ship_in_the_air_is_not_on_the_ground() {
    // The 2026-12-05 logs: a standing battle hull sits 21..28 units above the terrain; the
    // parachute drop and the squad card put it 800+ above it.
    assert!(near_ground(21.2));
    assert!(
        near_ground(-5.0),
        "a hull sunk into the terrain is still near it"
    );
    assert!(near_ground(28.0));
    assert!(!near_ground(AIRBORNE_GAP + 1.0));
    assert!(!near_ground(862.4));
    assert!(
        !near_ground(f32::NAN),
        "an unreadable ground is not standing on it"
    );
}

#[test]
fn a_plant_is_kept_inside_the_legs_reach() {
    let hip = Vec2 { x: 0.0, y: 0.0 };
    let far = Vec2 { x: 10.0, y: 100.0 };
    let clamped = clamp_reach(hip, far, 20.0);

    assert!((gait::distance(clamped, hip) - 20.0).abs() < 1e-3);
    assert!(clamped.x > 0.0 && clamped.y > 0.0, "the direction is kept");

    let near = Vec2 { x: 1.0, y: 2.0 };
    assert_eq!(clamp_reach(hip, near, 20.0), near);
}

#[test]
fn the_first_plant_goes_to_the_terrain_when_the_leg_can_reach_it() {
    let hip = Vec2 { x: 0.0, y: 0.0 };
    let hanging = Vec2 { x: 8.0, y: 6.9 };

    // Ground under the foot within reach: the plant lands on it, at the foot's own x.
    let plant = first_plant(hip, 8.0, 20.0, 20.0, hanging, 24.0);
    assert_eq!(plant, Vec2 { x: 8.0, y: 20.0 });

    // Ground further below than the plant margin allows: stand under the hip on the ground read
    // there. Pulling the plant onto the reach line instead leaves it hanging **above** the bricks,
    // which is how a whole pair armed 4 units up in the air on 2026-12-08 and the hull went over.
    let plant = first_plant(hip, 8.0, 40.0, 20.0, hanging, 24.0);
    assert_eq!(plant, Vec2 { x: 0.0, y: 20.0 });

    // No terrain sample: the hanging foot is kept.
    let plant = first_plant(hip, 8.0, f32::NAN, 20.0, hanging, 24.0);
    assert_eq!(plant, hanging);
}

#[test]
fn the_first_plant_prefers_the_ground_under_the_hip() {
    let hip = Vec2 { x: 0.0, y: 0.0 };
    // The gear's L pose leaves the foot out to the side, 10 units up.
    let hanging = Vec2 { x: 8.0, y: 6.9 };

    // Terrain under the hip: the stance stands there, not under the splayed foot.
    assert_eq!(
        first_plant_under_hip(hip, hanging, 20.0, 20.0, 24.0),
        Vec2 { x: 0.0, y: 20.0 }
    );

    // No sample under the hip: the foot's own ground is kept rather than nothing.
    assert_eq!(
        first_plant_under_hip(hip, hanging, f32::NAN, 20.0, 24.0),
        Vec2 { x: 8.0, y: 20.0 }
    );
}

#[test]
fn a_step_that_is_too_long_is_shortened_along_the_ground() {
    // The hip stands 16 above the ground and the leg reaches 0.95 x 24 = 22.8, so the foot may be
    // sqrt(22.8^2 - 16^2) = 16.2 units ahead of the hip at most.
    let hip = Vec2 { x: 0.0, y: 0.0 };
    let span = ((PLANT_MARGIN * 24.0).powi(2) - 16.0_f32.powi(2)).sqrt();

    // A perfectly reachable step keeps its x and stays on the terrain.
    let plant = plant_at(hip, 10.0, 16.0, 0.0, 24.0);
    assert_eq!(plant, Vec2 { x: 10.0, y: 16.0 });

    // A step past the reach is shortened, and **not** lifted off the ground: that is what turned the
    // leading pair into weightless struts (2026-12-08).
    let plant = plant_at(hip, 30.0, 16.0, 0.0, 24.0);
    assert!((plant.x - span).abs() < 1e-3, "{}", plant.x);
    assert_eq!(plant.y, 16.0);
    assert!((gait::distance(plant, hip) - PLANT_MARGIN * 24.0).abs() < 1e-3);

    // The same on the other side, and a step behind the hip is shortened the same way.
    assert!((plant_at(hip, -30.0, 16.0, 0.0, 24.0).x + span).abs() < 1e-3);

    // A hip already higher than the leg is long cannot touch the ground at all: it hangs on its
    // reach line instead of being planted in the air.
    let high = Vec2 { x: 0.0, y: 0.0 };
    let plant = plant_at(high, 4.0, 30.0, 0.0, 24.0);
    assert!((gait::distance(plant, high) - PLANT_MARGIN * 24.0).abs() < 1e-3);
    assert!(plant.y < 30.0);
}

#[test]
fn a_stance_re_plants_itself_when_the_hull_stretches_the_leg() {
    let reach = 24.0;
    let max = PLANT_MARGIN * reach;
    let hip = Vec2 { x: 0.0, y: 0.0 };
    let level = |_x: f32| 18.0;

    // Comfortably inside the reach: nothing to do.
    let near = Vec2 { x: 10.0, y: 16.0 };
    assert_eq!(kept_plant(hip, near, reach, level), None);

    // Stretched onto the limit: the plant moves back toward the hip, along the ground.
    let stretched = Vec2 { x: 30.0, y: 18.0 };
    let kept = kept_plant(hip, stretched, reach, level).expect("the plant moves");
    let distance = gait::distance(hip, kept);
    assert!(distance <= max + 1e-3, "{kept:?}");
    assert!(
        distance > max - 1.0,
        "{kept:?} moved further than it had to"
    );
    assert_eq!(kept.y, 18.0, "the new plant is still on the terrain");
    assert!(kept.x < stretched.x);

    // Nothing to re-plan from a leg without a length.
    assert_eq!(kept_plant(hip, stretched, 0.0, level), None);
}

#[test]
fn a_step_down_the_leg_cannot_span_is_planted_before_the_drop() {
    let reach = 24.0;

    // Level ground everywhere: a step inside the reach keeps its far end.
    let flat = |_x: f32| 16.0;
    let plant = plant_toward(Vec2::default(), 12.0, reach, flat).expect("planted");
    assert_eq!(plant, Vec2 { x: 12.0, y: 16.0 });
    // ...and one past it is shortened along the ground (21.6 of reach at a 16-unit drop is 14.5 out).
    let plant = plant_toward(Vec2::default(), 16.0, reach, flat).expect("planted");
    assert!((plant.y - 16.0).abs() < 1e-6 && plant.x < 16.0, "{plant:?}");

    // A brick edge 6 units out falling away to a footing 24 below the hip, which the leg (22.8 at the
    // margin) cannot reach: the step stops on the upper brick instead of hanging in the air.
    let ledge = |x: f32| if x < 6.0 { 16.0 } else { 24.0 };
    let plant = plant_toward(Vec2::default(), 16.0, reach, ledge).expect("a plant before the drop");
    assert!(plant.x < 6.0, "{plant:?}");
    assert_eq!(plant.y, 16.0);

    // No walkable ground at all: the caller keeps its own fallback.
    assert_eq!(
        plant_toward(Vec2::default(), 16.0, reach, |_| f32::NAN),
        None
    );
}

#[test]
fn a_landing_behind_the_hip_is_not_a_step() {
    // The 2026-12-08 07:43 stall, walking toward -x: the front pair's plants sat 0.4-0.9 units **behind**
    // their hips while the back pair's sat 4 ahead, so one stance pulled the hull back and the other
    // forward and the hull rocked in place for eighteen seconds.
    let front = (402.8_f32, 403.8_f32);
    let back = (367.2_f32, 363.8_f32);
    assert!(!landing_leads(front.0, front.1, -1.0));
    assert!(landing_leads(back.0, back.1, -1.0));

    // The same feet the other way round when the hull walks toward +x.
    assert!(landing_leads(front.0, front.1, 1.0));
    assert!(!landing_leads(back.0, back.1, 1.0));

    // A foot exactly under the hip has no stroke in either direction.
    assert!(!landing_leads(0.0, 0.0, 1.0));
}

#[test]
fn a_folded_landing_is_not_a_step() {
    // The 2026-12-08 tilted-spawn numbers: a 24.1-unit leg whose foot came down 5.2 units from the hip
    // (reach 0.21) is folded past the cones and must not become the plant; a foot 20 units away
    // (reach 0.83) is a step and is kept.
    let reach = 24.1;
    let hip = Vec2::default();
    assert!(!landing_extends(hip, Vec2 { x: -3.8, y: 3.6 }, reach));
    assert!(!landing_extends(hip, Vec2 { x: 13.2, y: 4.4 }, reach));
    assert!(landing_extends(hip, Vec2 { x: 13.2, y: 15.0 }, reach));
    // A leg with no length cannot judge, and must not block its own stance.
    assert!(landing_extends(hip, hip, 0.0));
}

#[test]
fn a_rising_step_is_planted_where_the_leg_can_work() {
    // Ground that steps up to a shelf only 8 units below the hip: planting on the shelf folds the leg
    // to 0.5 of its reach, which is the "constantly bent under the ship" pose. The farthest point the
    // leg can still work at is on the lower brick.
    let reach = 24.0;
    let ledge = |x: f32| if x < 8.0 { 20.0 } else { 8.0 };
    let hip = Vec2::default();
    let plant = plant_toward(hip, 12.0, reach, ledge).expect("planted");

    assert!(plant.x < 8.0, "picked the folded shelf: {plant:?}");
    assert!(
        gait::distance(hip, plant) >= PLANT_MIN_EXTENSION * reach,
        "{plant:?} is folded"
    );
}

#[test]
fn a_plant_takes_its_height_from_its_own_x() {
    // A slope that gets deeper with x. The step is shortened by the reach, and the plant's height has
    // to be the ground **under the point it was shortened to**: pairing a clamped x with the far
    // sample's height is what put the front-left foot 4 units above the terrain on 2026-12-08.
    let slope = |x: f32| 10.0 + x;
    let plant = plant_toward(Vec2::default(), 16.0, 24.0, slope).expect("planted");

    assert!(plant.x < 16.0, "the reach shortened the step: {plant:?}");
    assert!(
        (plant.y - (10.0 + plant.x)).abs() < 1e-3,
        "{plant:?} is not on the slope"
    );
}

#[test]
fn a_foot_that_drifted_while_bearing_the_hull_is_re_anchored_where_it_stands() {
    let plant = Vec2 { x: 100.0, y: 180.0 };
    let on_ground = |foot: Vec2| foot.y;

    // A foot six units behind its anchor, on the bricks: the anchor moves onto it.
    let foot = Vec2 { x: 94.0, y: 180.5 };
    let moved = drifted_plant(plant, Some(foot), on_ground(foot), 3.5).expect("re-anchored");
    assert_eq!(moved, Vec2 { x: 94.0, y: 180.5 });

    // Close enough for the pin to reel in: leave the anchor alone.
    let foot = Vec2 { x: 98.0, y: 180.2 };
    assert_eq!(drifted_plant(plant, Some(foot), on_ground(foot), 3.5), None);

    // A foot in the air is never re-anchored, however far it has drifted: that would plant a plant the
    // foot never reached (the 2026-12-08 fling).
    let foot = Vec2 { x: 90.0, y: 172.0 };
    assert_eq!(drifted_plant(plant, Some(foot), 180.0, 3.5), None);

    // No foot, no terrain: nothing to anchor to.
    assert_eq!(drifted_plant(plant, None, 180.0, 3.5), None);
    assert_eq!(
        drifted_plant(plant, Some(Vec2 { x: 90.0, y: 180.0 }), f32::NAN, 3.5),
        None
    );
}

#[test]
fn the_rest_pose_stands_the_calf_on_the_ground_normal_with_a_square_knee() {
    // Flat ground: the calf hangs straight down (pi/2 in the y-down angle convention).
    let ik = Ik {
        l1: 11.8,
        l2: 12.3,
        theta0: 0.0,
        phi0: 0.0,
        hip_shift: Vec2::default(),
        start: Vec2::default(),
        target: Vec2::default(),
        foot_shift: Vec2::default(),
    };
    let (hip, knee) = rest_aim(ik, 0.0, FRAC_PI_2);
    assert!((knee - FRAC_PI_2).abs() < 1e-5, "{knee}");
    // The thigh keeps the side it is on: it already points along +x, so it stays there and is square to
    // the vertical calf.
    assert!(hip.abs() < 1e-5, "{hip}");

    // A thigh that reaches past the calf's direction (a knee on the other side) is squared the other
    // way instead of snapping through the leg.
    let (hip, _) = rest_aim(ik, FRAC_PI_2 + 0.1, FRAC_PI_2);
    assert!((hip - PI).abs() < 1e-5, "{hip}");

    // The offsets measured at arming are part of the answer, not extra.
    let offset = Ik {
        theta0: 0.3,
        phi0: -0.2,
        ..ik
    };
    let (hip, knee) = rest_aim(offset, 0.0, FRAC_PI_2);
    assert!((knee - FRAC_PI_2 - 0.2).abs() < 1e-5, "{knee}");
    assert!((hip + 0.3).abs() < 1e-5, "{hip}");

    // A slope tips the calf with it: the rest pose follows the ground's normal, not the world.
    let (_, knee) = rest_aim(ik, 0.0, FRAC_PI_2 + 0.2);
    assert!((knee - FRAC_PI_2 - 0.2).abs() < 1e-5, "{knee}");
}

#[test]
fn the_rest_wish_creeps_instead_of_jumping() {
    // Half a second at 0.6 rad/s moves the wish 0.3 rad, never more, however far it has to go.
    let step = REST_SPEED * 0.5;
    assert!((slew(0.0, 1.2, step) - 0.3).abs() < 1e-5);
    assert!((slew(0.0, -1.2, step) + 0.3).abs() < 1e-5);

    // Close enough is exactly a step, and it wraps the short way round (-3 is 0.28 past 3, not 6 back).
    assert!((slew(1.0, 1.1, step) - 1.1).abs() < 1e-5);
    assert!((slew(3.0, -3.0, 0.5) - (3.0 + gait::wrap_angle(-6.0))).abs() < 1e-5);
}

#[test]
fn a_plant_that_reads_above_its_terrain_is_put_back_on_it() {
    let plant = Vec2 { x: 5.0, y: 180.0 };

    // A brick boundary moved the surface 3 units down under the same x: put the plant on it.
    assert_eq!(
        grounded_plant(plant, 183.0, 3.5),
        Some(Vec2 { x: 5.0, y: 183.0 })
    );

    // Already on the ground, or already below it: nothing to do.
    assert_eq!(grounded_plant(plant, 180.0, 3.5), None);
    assert_eq!(grounded_plant(plant, 178.0, 3.5), None);

    // Further below than a footstep: the foot never got near that ground, so leave the leg hanging.
    assert_eq!(grounded_plant(plant, 190.0, 3.5), None);
    assert_eq!(grounded_plant(plant, f32::NAN, 3.5), None);
}

#[test]
fn the_diagonal_pairs_walk_together() {
    // Two hip positions, each with a near and a far copy: (near, front) and (far, rear) share
    // phase 0, their twins share 0.5.
    assert_eq!(diagonal_offset(0, 0), 0.0);
    assert_eq!(diagonal_offset(1, 1), 0.0);
    assert_eq!(diagonal_offset(0, 1), REAR_OFFSET);
    assert_eq!(diagonal_offset(1, 0), REAR_OFFSET);

    // A two-leg walker (one leg per hip) is also half a cycle apart.
    assert_eq!(diagonal_offset(0, 0), 0.0);
    assert_eq!(diagonal_offset(1, 0), REAR_OFFSET);
}

#[test]
fn a_stance_wish_stays_inside_the_leg_it_is_given_to() {
    // A 24-unit leg, its plant 8 ahead and 16 below the hip. Its working range ends at
    // PLANT_MARGIN (0.90 x 24 = 21.6), which at that x leaves sqrt(21.6^2 - 8^2) = 20.1 of height.
    let hip = Vec2 { x: 0.0, y: 0.0 };
    let plant = Vec2 { x: 8.0, y: 16.0 };
    let reach = REACH_MARGIN * 24.0;
    let room = ((PLANT_MARGIN * 24.0).powi(2) - 64.0).sqrt();

    // A stroke inside the reach is untouched, with its hold exactly as asked.
    let (wish, offset, limited) = stance_wish(hip, plant, plant.x - 4.0, 2.0, 24.0);
    assert_eq!(wish, Vec2 { x: 4.0, y: 14.0 });
    assert_eq!(offset, 2.0);
    assert!(!limited);

    // A stroke that would take the wish 30 units behind the hip is pulled in, and the hold still gets
    // its 2 units: the leg has the length for both, and only the stroke is over its share.
    let (wish, offset, limited) = stance_wish(hip, plant, -30.0, 2.0, 24.0);
    assert!(limited);
    assert!(gait::distance(wish, hip) <= reach + 1e-3);
    assert!((offset - 2.0).abs() < 1e-5, "{offset}");
    assert_eq!(wish.y, 14.0);

    // A hold the leg does not have the room for is taken back to the room there is, rather than turned
    // into a straight leg: an unreachable target is a servo pressed onto its limit (`reach 1.16`,
    // `err 14.8` measured on 2026-12-08). Lengthening is what runs out first.
    let (wish, offset, limited) = stance_wish(hip, plant, hip.x, -60.0, 24.0);
    assert!(limited);
    assert!((offset - (16.0 - room)).abs() < 1e-3, "{offset}");
    assert_eq!(wish.x, 0.0);

    // Shortening has far more room - the leg can fold - so a big positive hold is not limited here.
    let (_, offset, _) = stance_wish(hip, plant, hip.x, 12.0, 24.0);
    assert!((offset - 12.0).abs() < 1e-4, "{offset}");

    // A hold past even that is taken back to the room on the other side.
    let (_, offset, limited) = stance_wish(hip, plant, hip.x, 60.0, 24.0);
    assert!(limited);
    assert!((offset - (16.0 + room)).abs() < 1e-3, "{offset}");

    // A leg with no reach is left exactly as it was.
    let (wish, offset, limited) = stance_wish(hip, plant, -30.0, 2.0, 0.0);
    assert_eq!(wish, Vec2 { x: -30.0, y: 14.0 });
    assert_eq!(offset, 2.0);
    assert!(!limited);
}

#[test]
fn the_hip_releases_over_its_own_time_and_never_snaps() {
    // A quarter-second release, at 60 frames per second: 4 % of the way per frame, full power gone
    // after a quarter of a second - gradual, but quicker than the pitch can run away (26 deg/s in the
    // 04:55 log needs a tenth of a second per degree).
    let mut share = 1.0_f32;
    for _ in 0..15 {
        share = support_ramp(share, 0.0, 1.0 / 60.0, 0.25);
    }
    assert!((share - 0.0).abs() < 1e-5, "{share}");
    assert!((support_ramp(1.0, 0.0, 1.0 / 60.0, 0.25) - (1.0 - 1.0 / 15.0)).abs() < 1e-4);

    // It comes back the same way, and it stays in 0..1 whatever it is given.
    assert!((support_ramp(0.0, 1.0, 1.0 / 60.0, 0.25) - 1.0 / 15.0).abs() < 1e-4);
    assert_eq!(support_ramp(0.5, 1.0, 10.0, 0.25), 1.0);
    assert_eq!(support_ramp(0.5, 0.0, 10.0, 0.25), 0.0);
    assert_eq!(support_ramp(0.5, 1.0, 0.0, 0.25), 0.5);

    // No time budget at all: it is the target, not a half-release for ever.
    assert_eq!(support_ramp(1.0, 0.0, 1.0 / 60.0, 0.0), 0.0);
}

#[test]
fn the_feet_line_is_the_ground_the_hull_stands_on() {
    // Level feet say nothing tilted.
    let level = [
        Vec2 { x: -18.0, y: 170.0 },
        Vec2 { x: -18.0, y: 170.0 },
        Vec2 { x: 18.0, y: 170.0 },
        Vec2 { x: 18.0, y: 170.0 },
    ];
    assert!(feet_line_angle(&level).unwrap().abs() < 1e-5);

    // The ground dropping 4 units toward +x is a positive angle: the +x end is the low one, exactly
    // the convention `pitch` uses.
    let dropping = [Vec2 { x: -18.0, y: 170.0 }, Vec2 { x: 18.0, y: 174.0 }];
    let angle = feet_line_angle(&dropping).unwrap();
    assert!((angle - (4.0_f32 / 36.0).atan()).abs() < 1e-5, "{angle}");

    // One foot on a step edge cannot name the whole attitude: three feet at 170 and one 12 lower still
    // fit a shallow line rather than a cliff.
    let mut stepped = level;
    stepped[3] = Vec2 { x: 18.0, y: 182.0 };
    let angle = feet_line_angle(&stepped).unwrap();
    assert!(angle > 0.0 && angle < (12.0_f32 / 36.0).atan(), "{angle}");

    // Feet at one x, or no readable height, leave the caller with the hull's own angle.
    let stacked = [Vec2 { x: 4.0, y: 170.0 }, Vec2 { x: 4.0, y: 176.0 }];
    assert_eq!(feet_line_angle(&stacked), None);
    assert_eq!(
        feet_line_angle(&[Vec2 {
            x: 0.0,
            y: f32::NAN
        }]),
        None
    );
    assert_eq!(feet_line_angle(&[]), None);
}

#[test]
fn the_pitch_hold_measures_a_tilted_arming_against_the_feet() {
    // A hull that armed 10 degrees nose-up on the feet's own line: with the feet as the reference the
    // couple asks for a correction, which is what levels it before a pair runs out of reach. With its
    // own arming attitude as the reference the same pose is "level" and nothing is asked for.
    let settings = config::Gait {
        height_gain: 0.0,
        pitch_gain: 1.0,
        pitch_rate_gain: 0.0,
        pitch_bias: 0.0,
        ..Default::default()
    };
    let level = Balance::default();
    let tilt = 10.0_f32.to_radians();

    let from_feet = stance_correction(&settings, level, tilt, 0.0, 1.0, 18.0);
    // `pitch` positive is the `+x` end down, so that end's wish goes *below* its plant to lengthen the
    // leg and push it back up (a negative correction).
    assert!(from_feet < 0.0, "{from_feet}");
    assert!(stance_correction(&settings, level, tilt, 0.0, 1.0, -18.0) > 0.0);
    assert_eq!(
        stance_correction(&settings, level, 0.0, 0.0, 1.0, 18.0),
        0.0
    );
}
