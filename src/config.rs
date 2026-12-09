//! `Modloader/config/walkers.json`.
//!
//! ```json
//! {
//!   "verbose_logging": false,
//!   "start_sound": "engine_ignit_int",
//!   "start_sound_volume": 100.0,
//!   "walk_sound": "gear_loop",
//!   "walk_sound_pitch": 1.0,
//!   "walk_sound_volume": 1.0,
//!   "walk_cycle_sound": "",
//!   "walk_cycle_seconds": 1.0,
//!   "walk_cycle_min_throttle": 0.01,
//!   "walk_cycle_volume": 100.0,
//!   "fuel_burn": true,
//!   "battle_engines": ["MDL_ENGINE_ARMORED_CORE"],
//!   "spawn_clearance": 10.0,
//!   "flat_ground": true,
//!   "ground_height_offset": 13.0,
//!   "deploy_gear_on_spawn": true,
//!   "free_leg_limits": true,
//!   "mixed_fleet_warning": "MIXED ALTITUDE FLEET IMMOBILE - PLEASE SPLIT FLEET",
//!   "mass_per_leg_force": 10.0,
//!   "capacity_exponent": 0.5,
//!   "lift_probe": {
//!     "enabled": false,
//!     "wait_for_ground": true,
//!     "leg": 0,
//!     "mode": "hip",
//!     "lift_degrees": 25.0,
//!     "foot_lift": 12.0,
//!     "seconds": 5.0,
//!     "hold_seconds": 1.0,
//!     "torque_scale": 4.0,
//!     "strut_hz": 1.0,
//!     "log_interval": 0.5
//!   },
//!   "gait": {
//!     "enabled": false,
//!     "active_leg": -1,
//!     "left_key": "A",
//!     "right_key": "D",
//!     "stride": 24.0,
//!     "period": 1.2,
//!     "duty": 0.55,
//!     "lift": 10.0,
//!     "torque_scale": 4.0,
//!     "servo_gain": 4.0,
//!     "servo_speed": 2.0,
//!     "strut_hz": 1.0,
//!     "stance_grip": true,
//!     "stance_grip_gap": 2.0,
//!     "foot_capture": 3.5,
//!     "draw_targets": false,
//!     "leading_step": 0.5,
//!     "trailing_step": 0.0,
//!     "stance_pull": 13.2,
//!     "stance_lift": 0.0,
//!     "stance_pin": true,
//!     "stance_hold": "pin",
//!     "stance_freeze": true,
//!     "height_gain": 0.6,
//!     "height_rate_gain": 1.0,
//!     "max_rise": 3.0,
//!     "lead_sink": 0.0,
//!     "pitch_gain": 0.30,
//!     "pitch_rate_gain": 0.5,
//!     "pitch_bias": 0.0,
//!     "pitch_reference": "terrain",
//!     "support_release_seconds": 0.25,
//!     "thigh_cone_degrees": 45.0,
//!     "calf_in_degrees": 90.0,
//!     "calf_out_degrees": 45.0,
//!     "log_interval": 0.5
//!   },
//!   "legs": {
//!     "MDL_LEG_WALKER_FAST": {
//!       "dependency": {
//!         "part": "MDL_WALKER_GYRO",
//!         "top_speed_multiplier": 0.5,
//!         "capacity_multiplier": 0.5,
//!         "fuel_multiplier": 2.0
//!       }
//!     }
//!   }
//! }
//! ```
//!
//! * `lift_probe` is the phase-4 single-leg diagnostic.
//!   `enabled` installs a physics-frame hook that lifts one leg and puts it back down, logging the
//!   pose; `wait_for_ground` makes it wait until the ship stands on the battle terrain (`false` runs
//!   it wherever the ship is shown, e.g. a free-hanging leg on a stilt rig); `leg` picks the assembly
//!   (zero-based, the ship's own part order), `mode` is `hip` (one revolute turns by `lift_degrees`)
//!   or `ik` (both joints follow the foot point a `foot_lift`
//!   units up and back) or `sweep` (every leg joint 45 degrees and back, one at a time), `seconds`
//!   how long one stroke takes (up, and the same back down),
//!   `hold_seconds` how long the leg is held at the top, `torque_scale` the motor torque as a
//!   multiple of the leg's own `m_mdl_leg_force`, `strut_hz` the strut spring frequency while the
//!   leg moves (`0` leaves vanilla's) and `log_interval` the delay between sample lines.
//!   A disabled probe installs no hook at all.
//!
//! * `gait` is the near-pair trot: two legs half a cycle apart, stance feet pinned to the ground.
//!   `enabled` installs the physics hook (and the probe is then ignored), `left_key`/`right_key`
//!   walk toward -x/+x while held, `stride` is how far a foot plants ahead of the hip (the body
//!   advances one stride per cycle), `period` is one cycle in game seconds, `duty` the planted
//!   fraction (above `0.5` the legs overlap), `lift` the swing clearance, `torque_scale` the motor
//!   torque as a multiple of the leg's own `m_mdl_leg_force`, `servo_gain`/`servo_speed` the servo
//!   (speed per radian of error, and its cap in rad/s), `strut_hz` the strut spring frequency while
//!   walking, `stance_grip` freezes a planted foot's b2 velocity so the hull moves over it instead of
//!   sliding with it (`stance_grip_gap` is how far a foot may be from its plant and still count as
//!   planted), `leading_step`/`trailing_step` are where the two legs of a group plant (in `stride`
//!   units ahead of their own hips), `stance_pull` is how far a planted foot's target slides behind
//!   its plant over one stance (the stroke: the hull moves the other way; it scales with the leg and
//!   `duty * stride` makes one stance advance the hull one stride per cycle), `stance_lift` is an
//!   optional vertical squat (`0` is the default: raising the wish lowers the hull), `stance_pin`
//!   teleports the foot back onto its plant every frame, `stance_hold` picks how a planted foot is
//!   held (`pin`: that teleport plus `stance_freeze`'s velocity zero; `foot`: no body writes at all,
//!   the joint motors are given the rates that keep the foot's world point still), `stance_freeze`
//!   zeroes that foot's b2 velocity every frame as well, `height_gain`/`pitch_gain` are the two
//!   stance holds (the hull's gap above the ground and its angle since arming, both through where a
//!   stance leg wants its foot), `pitch_rate_gain` adds the hull's rate of pitch to that hold,
//!   `height_rate_gain` adds its rate of rise, and
//!   `pitch_bias` is the lean into the walk it holds instead of the arming angle,
//!   `thigh_cone_degrees` is how far a thigh may swing either side of its arming angle,
//!   `calf_in_degrees`/`calf_out_degrees` are the knee's two halves (a 90/45 pair is the 2:1 cone),
//!   and `log_interval` is the delay between log lines.
//!
//! * `verbose_logging` prints one line per walker and period with its ceiling, capacity and speed.
//! * `start_sound` is the sample a walker fleet plays when it is ordered to move; vanilla's own
//!   ignition is what the mod replaces, so the default keeps the familiar sound.
//!   An empty name silences it and `start_sound_volume` is on vanilla's `0..100` scale.
//! * `walk_sound` is the sample a walker fleet's ambient map loop plays while it sits on the map,
//!   in place of the vanilla `turbine_01`; the game's own loop, volume ramp and pitch are kept.
//! * `walk_sound_pitch` overrides the loop's pitch for walkers, because vanilla drives it from the
//!   fleet's speed and pins a grounded fleet at `0.1`.
//! * `walk_cycle_sound` is a repeating one-shot (a footstep/leg cycle) played over the loop while the
//!   fleet walks; an empty name turns it off.
//! * `walk_cycle_seconds` is the delay between two cycles at full throttle, and
//!   `walk_cycle_min_throttle` is the smallest divisor, so a fleet that crawls repeats slowly instead
//!   of never; `walk_cycle_volume` is on the same `0..100` scale as `start_sound_volume`.
//! * `fuel_burn` makes a walking fleet burn map fuel the way a flying one does; `false` keeps the
//!   stock grounded behaviour, where a fleet that is not climbing burns nothing.
//! * `battle_engines` lists engine parts the walker test ignores, so a walker may carry them.
//! * `spawn_clearance` is how far above the surface a walker is placed when it spawns in a battle.
//! * `ground_height_offset` is the fallback correction for the sampled landscape polyline; the ground
//!   itself is read from the terrain bricks' own top faces, so it only matters where no brick is near.
//! * `deploy_gear_on_spawn` makes that spawn put the legs down instead of folding them; `false`
//!   keeps vanilla's airborne spawn with folded gear.
//! * `free_leg_limits` clears the angular limit of every walker leg's hip and knee when the ship
//!   spawns, so a gait can swing a joint past the design's deploy/retract ends; their min/max values
//!   are left alone for the vanilla gear snap.
//! * `mixed_fleet_warning` is drawn over a fleet that mixes walkers and flying ships; it is visual
//!   only, writes nothing, and an empty string turns it off.
//! * `mass_per_leg_force` is how much ship mass one point of `m_mdl_leg_force` carries at the legs'
//!   full top speed (5000 = five tonnes per point).
//!   More force than this is wasted, less force walks slower.
//! * `capacity_exponent` shapes that shortfall: `speed = top * ratio ^ exponent`.
//!   `0.5` (the default) is forgiving, `1.0` is linear, above `1.0` is harsh.
//! * `legs` is the registry of walker legs, keyed by part name.
//!   Every entry names the leg's top speed, so a walker's behaviour is one table.
//!   A leg that is not listed behaves as an ordinary vanilla leg.
//! * `top_speed_kmh` is the leg's top speed in km/h; the ship walks no faster than its slowest leg.
//! * `dependency` (optional) names the part the ship must carry.
//!   Without it the leg loses `top_speed_multiplier` of its top speed, `capacity_multiplier` of its
//!   leg force and pays `fuel_multiplier` times its fuel need.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::legs;

/// Where the modloader keeps this mod's settings (relative to the game folder).
pub(crate) const PATH: &str = "Modloader/config/walkers.json";

/// The build's own copy of the config, used when the game folder has none.
pub(crate) const SHIPPED: &str = include_str!("../release/Modloader/config/walkers.json");

/// Key names accepted besides a single letter, digit or `F1`..`F12`.
const NAMED_KEYS: &[(&str, u16)] = &[
    ("backslash", 0xDC),
    ("slash", 0xBF),
    ("comma", 0xBC),
    ("period", 0xBE),
    ("minus", 0xBD),
    ("equals", 0xBB),
    ("semicolon", 0xBA),
    ("quote", 0xDE),
    ("backquote", 0xC0),
    ("leftbracket", 0xDB),
    ("rightbracket", 0xDD),
    ("tab", 0x09),
    ("escape", 0x1B),
    ("space", 0x20),
    ("pageup", 0x21),
    ("pagedown", 0x22),
    ("end", 0x23),
    ("home", 0x24),
    ("insert", 0x2D),
    ("delete", 0x2E),
    ("lshift", 0xA0),
    ("rshift", 0xA1),
    ("lctrl", 0xA2),
    ("rctrl", 0xA3),
    ("lalt", 0xA4),
    ("ralt", 0xA5),
];

/// Turns a key name into a Windows virtual-key code, or `None` when the name is not a key.
///
/// Names are not case sensitive; a single backslash character is accepted as well as `Backslash`.
pub(crate) fn parse_key(name: &str) -> Option<u16> {
    let name = name.trim();
    let lower = name.to_ascii_lowercase();

    if lower == "\\" {
        return Some(0xDC);
    }
    if let Some((_, code)) = NAMED_KEYS.iter().find(|(key, _)| *key == lower) {
        return Some(*code);
    }
    if let Some(number) = lower.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()) {
        if (1..=12).contains(&number) {
            return Some(0x70 + number - 1);
        }
    }

    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(character), None) if character.is_ascii_alphanumeric() => {
            Some(character.to_ascii_uppercase() as u16)
        }
        _ => None,
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Config {
    /// One log line per walker and period.
    pub(crate) verbose_logging: bool,
    /// Sound played when a walker fleet is ordered to move, in place of the vanilla ignition.
    ///
    /// An empty name plays nothing.
    pub(crate) start_sound: String,
    /// Volume of [`Config::start_sound`], the same scale vanilla uses (`100.0` is its ignition).
    pub(crate) start_sound_volume: f32,
    /// Sample a walker fleet's ambient map loop plays instead of the vanilla turbine.
    ///
    /// The game keeps its loop, volume ramp and pitch; only the sample name changes.
    pub(crate) walk_sound: String,
    /// Pitch scale of that loop (`1.0` = the sample's own rate).
    ///
    /// Vanilla drives the ambient pitch from the fleet's speed and pins a grounded fleet at `0.1`,
    /// which turns the walking loop into a barely audible rumble.
    pub(crate) walk_sound_pitch: f32,
    /// Volume multiplier for that loop (`1.0` = vanilla's base volume, `40.0`).
    pub(crate) walk_sound_volume: f32,
    /// Sample of the repeating walk cycle (a footstep/leg one-shot), played while the fleet walks.
    ///
    /// An empty name turns the cycle off; the ambient loop is what remains.
    pub(crate) walk_cycle_sound: String,
    /// Delay between two cycle sounds at full throttle, in game seconds.
    pub(crate) walk_cycle_seconds: f32,
    /// Smallest throttle divisor, so a fleet that crawls repeats slowly instead of never.
    ///
    /// `0.01` makes the longest delay `walk_cycle_seconds / 0.01` = 100 s for the shipped `1.0`.
    pub(crate) walk_cycle_min_throttle: f32,
    /// Volume of the cycle sound, on vanilla's `0..100` scale.
    pub(crate) walk_cycle_volume: f32,
    /// Whether a walking fleet burns strategic-map fuel like a flying one.
    ///
    /// Vanilla burns fuel only for a fleet that is in the air (or climbing from the ground), so a
    /// walker's fuel would never fall without this.
    pub(crate) fuel_burn: bool,
    /// Engine parts the walker test ignores, keyed by part name.
    ///
    /// A walker may carry these "battle engines" (thrusters) without becoming a flying ship: the
    /// strategic-map thrust is overwritten for a walker, so they cannot give it map speed.
    pub(crate) battle_engines: Vec<String>,
    /// How far above the terrain a walker's lowest point is placed when it spawns in a battle.
    pub(crate) spawn_clearance: f32,
    /// Zero the landscape generator's noise and hill amplitudes, so the battle ground is a level
    /// strip (the `hf_wrap` flat-ground recipe).
    ///
    /// The battle scene writes both amplitudes from code, so no level file can flatten the ground;
    /// the hook runs at `generateCityLandscape`'s entry. About +-20 of the generator's own wobble
    /// remains, not a pixel-perfect edge.
    pub(crate) flat_ground: bool,
    /// How far the sampled landscape polyline sits **below** the walkable ground surface, for the
    /// **fallback** only.
    ///
    /// The ground query reads the terrain bricks' own top faces (`terrain::surface_at`), which are the
    /// surface the feet rest on and vary per brick. `Landscape_GroundHeightAt` is only sampled where
    /// no brick is near (the map, the squad card, a gap between bricks); there its polyline is the
    /// chord the bricks are centred on, and a flat brick's top face is `H/2 - 6.43` = 13.7..18.7 units
    /// above it (`battle-terrain.md` section 8), so the average is subtracted.
    pub(crate) ground_height_offset: f32,
    /// Whether a walker's battle spawn puts it on the ground with its legs deployed.
    ///
    /// `false` keeps vanilla's airborne spawn, where the ship falls with its gear folded.
    pub(crate) deploy_gear_on_spawn: bool,
    /// Remove the angular limit from every walker leg's hip and knee when the ship spawns.
    ///
    /// The design's limits are the deploy and retract ends; a gait needs the joints to swing past
    /// them. Only landing-gear joints (`m_logic == 400`) are touched, and their min/max values stay
    /// as they are so the vanilla gear snap still finds its deployed pose.
    pub(crate) free_leg_limits: bool,
    /// Text drawn over a fleet that mixes walkers and flying ships.
    ///
    /// Purely visual: nothing is written to the game and orders are not touched.
    /// An empty string draws nothing.
    pub(crate) mixed_fleet_warning: String,
    /// Mass one point of `m_mdl_leg_force` carries at the full top speed.
    pub(crate) mass_per_leg_force: f32,
    /// Shortfall shape: `speed = top * ratio ^ capacity_exponent`.
    pub(crate) capacity_exponent: f32,
    /// The walker legs, keyed by part name.
    pub(crate) legs: HashMap<String, LegRule>,
    /// The single-leg lift probe (phase 4 diagnostics).
    pub(crate) lift_probe: LiftProbe,
    /// The near-pair trot (phase 4 walking).
    pub(crate) gait: Gait,
    /// Key that cycles a held walker leg's designation in the shipyard editor.
    ///
    /// A single letter or digit, `F1`..`F12`, or a name such as `Tab`, `Space` or `Backslash`.
    /// The designation is stored on the part itself, so front/back and near/far survive a save;
    /// `TAB` on any other held part does nothing.
    pub(crate) designation_key: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            verbose_logging: false,
            start_sound: "engine_ignit_int".to_owned(),
            start_sound_volume: 100.0,
            walk_sound: "gear_loop".to_owned(),
            walk_sound_pitch: 1.0,
            walk_sound_volume: 1.0,
            walk_cycle_sound: String::new(),
            walk_cycle_seconds: 1.0,
            walk_cycle_min_throttle: 0.01,
            walk_cycle_volume: 100.0,
            fuel_burn: true,
            battle_engines: Vec::new(),
            spawn_clearance: 10.0,
            flat_ground: true,
            ground_height_offset: 13.0,
            deploy_gear_on_spawn: true,
            free_leg_limits: true,
            mixed_fleet_warning: "MIXED ALTITUDE FLEET IMMOBILE - PLEASE SPLIT FLEET".to_owned(),
            mass_per_leg_force: 5000.0,
            capacity_exponent: 0.5,
            legs: HashMap::new(),
            lift_probe: LiftProbe::default(),
            gait: Gait::default(),
            designation_key: "TAB".to_owned(),
        }
    }
}

/// How a stance foot is held where it was planted.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub(crate) enum StanceHold {
    /// Write the calf's own body back onto its plant every frame (and, with [`Gait::stance_freeze`],
    /// zero its velocity). The original actuator: box2d's position correction drags the hull through
    /// the joints, so the hull follows a teleport at the frame rate.
    #[default]
    Pin,
    /// No body writes at all: the two joint motors are given the rates that cancel the hull's own
    /// motion at the foot, so the leg holds its foot with motor force the way a real limb does.
    ///
    /// This is what the engine can do natively and what the pin was standing in for. The hull moves only
    /// from forces the solver produces, and a motor that runs out of torque simply lets the foot slip
    /// instead of the hull being yanked.
    Foot,
}

/// What the pitch hold measures the hull's angle **against**.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub(crate) enum PitchReference {
    /// The line through the four feet at arming, i.e. the ground the hull actually stands on.
    ///
    /// This is the attitude a walker can hold: the arming pose itself is placed by the spawn code,
    /// which only knows the hull's lowest point and the terrain under its centre, so on sloping or
    /// broken ground it arms tilted (2026-12-08: hips 42.5 and 28.3 units over the ground on one
    /// arming). Measuring against the feet makes that tilt an **error to correct** instead of the pose
    /// to keep, which is what lets the couple level the hull before a pair runs out of reach.
    #[default]
    Terrain,
    /// The hull's own angle at arming (the behaviour before `pitch_reference` existed).
    ///
    /// Kept as a switch so the two can be compared in play: with this reference a hull that armed
    /// tilted treats the tilt as level, and no correction is ever asked for it.
    Arming,
}

/// The near-pair trot: two legs alternate stance and swing, and A/D set the direction.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Gait {
    /// Whether the trot runs; `false` also means the physics hook is not installed for it.
    pub(crate) enabled: bool,
    /// Drive only this leg (index in the designation table's order) and leave the others exactly as
    /// the gear deployed them; `-1` drives every leg.
    ///
    /// This is the single-leg diagnosis: with one leg walking and three idle, the hull is held by the
    /// vanilla struts, so a leg that cannot plant or that throws the hull shows up on its own.
    pub(crate) active_leg: i32,
    /// Key that walks toward -x.
    pub(crate) left_key: String,
    /// Key that walks toward +x.
    pub(crate) right_key: String,
    /// How far the foot plants ahead of the hip on each step, in game units.
    ///
    /// The body advances one stride per cycle while a key is held.
    pub(crate) stride: f32,
    /// Length of one full cycle (one stance and one swing per leg), in game seconds.
    pub(crate) period: f32,
    /// Fraction of the cycle a leg is planted; above 0.5 the legs overlap, so the hull is never on
    /// one foot.
    pub(crate) duty: f32,
    /// How far the swing foot lifts, in game units.
    pub(crate) lift: f32,
    /// Motor torque as a multiple of the leg's `m_mdl_leg_force`.
    pub(crate) torque_scale: f32,
    /// Servo gain: motor speed per radian of joint-angle error.
    pub(crate) servo_gain: f32,
    /// Servo damping: motor speed per radian per second of joint speed.
    ///
    /// Without it a heavy hull on a stiff leg bounces around the target instead of settling.
    pub(crate) servo_damping: f32,
    /// Highest motor speed the servo may ask for, in radians per second.
    ///
    /// A heavy hull does not need a fast leg; a fast one throws it.
    pub(crate) servo_speed: f32,
    /// Strut spring frequency while the trot runs, in Hz (`0` leaves the deployed value).
    pub(crate) strut_hz: f32,
    /// Zero a planted foot's b2 velocity every frame, so a stance foot grips instead of sliding.
    ///
    /// A stance servo alone lets the hull drift over its feet; freezing the foot makes the hull
    /// rotate over it, which is where a step's traction comes from.
    pub(crate) stance_grip: bool,
    /// How far a foot may be from a plant (or above the terrain) and still be gripped, in game
    /// units.
    pub(crate) stance_grip_gap: f32,
    /// Clamp a stance foot onto the terrain when its lowest point is this close to it (`0` = never).
    ///
    /// A stance foot that stops a couple of units above the ground has no contact, so the servo
    /// keeps pulling; snapping it onto the heightmap turns that into a real foothold, the way
    /// From the Depths does with its leg contact radius.
    pub(crate) foot_capture: f32,
    /// Draw the active legs' wish position, plant and foot as small squares in the battle world.
    pub(crate) draw_targets: bool,
    /// How far the leading leg of a group plants ahead of its hip, in `stride` units.
    ///
    /// A designated leg on the leading side of the hull (front while walking forward) reaches out;
    /// the trailing one comes down under its hip. An undesignated leg keeps the neutral half stride.
    pub(crate) leading_step: f32,
    /// How far the trailing leg of a group plants ahead of its hip, in `stride` units.
    pub(crate) trailing_step: f32,
    /// How far a leg's stance foot target slides behind its plant over one stance, in game units.
    ///
    /// This is the stroke. With the foot pinned to the plant the leg cannot reach that target by
    /// moving the foot, so the servo moves the hull instead: a leading foot (ahead of its hip) makes
    /// the leg shorten and pull the hull forward, a trailing one (behind its hip) makes it extend and
    /// push it forward. Both directions advance the hull, so the slide is direction-safe. It scales
    /// with the leg's reach, and the default (`duty * stride`, i.e. half a stride) makes one stance
    /// advance the hull exactly one stride per cycle. `0` holds the old foot-at-the-plant stance.
    pub(crate) stance_pull: f32,
    /// How far a stance target rises above its plant over one stance, as a fraction of the leg's
    /// reach (`l1 + l2`).
    ///
    /// With the foot pinned, raising the target shortens the leg: the calf folds inwards, the thigh
    /// lifts, and the hull is pulled *toward the planted foot* вЂ” forward for a leading foot but
    /// backward for a trailing one, and always downward. It is a squat, not a stroke: on 2026-12-07 a
    /// wish raised 4.4 units lowered the hull 12. Kept for rigs that want to load a stance; `0` is
    /// the default.
    pub(crate) stance_lift: f32,
    /// Teleport a planted foot back onto its plant every frame, so the stance servo pulls the hull.
    ///
    /// The velocity freeze alone only damps the creep; the pin is the hard clamp.
    pub(crate) stance_pin: bool,
    /// How a planted foot is held: [`StanceHold::Pin`] (the default) or [`StanceHold::Foot`].
    ///
    /// `foot` is the root-cause path: it writes no body position or velocity, and instead gives the two
    /// joint motors the rates that keep the foot's world point still while the hull moves over it. With
    /// it, [`Self::stance_pin`] and [`Self::stance_freeze`] are not used at all.
    pub(crate) stance_hold: StanceHold,
    /// Zero a planted foot's b2 velocity every frame, the other half of [`Self::stance_pin`].
    ///
    /// The freeze removes the whole velocity the step left on the foot, so on a heavy leg it is a
    /// per-frame velocity step of tens of units per second, and the reaction lands on the hull.
    /// The game reads exactly that: its G-force blackout is fed the **change** of the hull's velocity
    /// per frame, divided by the frame length (`combatEvents` differences `creature+0x1854`, which
    /// `Creature_CalculateStats` copies from the frame part's `+0x130`), and its gain beats its decay
    /// above ~89 units per second squared - a velocity change of 0.9 units per second at 100 fps.
    /// `false` keeps the pin teleport and leaves the foot's velocity alone.
    pub(crate) stance_freeze: bool,
    /// How strongly a stance leg's target rises when the hull has dropped below its arming height.
    ///
    /// In game units of target height per unit of hull height error. The stroke drags the hull up as
    /// the targets slide away from their hips (2026-12-08: 7.6 units in the first walking second), and
    /// a leg that is asked to reach further down pulls the hull back onto its feet. `0` turns the
    /// height hold off.
    pub(crate) height_gain: f32,
    /// How strongly a stance leg's target opposes the hull's **rate** of rise, in game units of target
    /// height per game unit per second.
    ///
    /// The height hold is a P, and on a heavy hull that is a slow, lightly damped loop: a step that
    /// lifted the hull took nine seconds to bring it back down (2026-12-08: the hull rose 9 units and
    /// sank 9 again on flat ground over 18 s, while the pitch wandered +7 to -5 degrees). This is the
    /// height hold's D term, as `pitch_rate_gain` is the pitch hold's. `0` leaves the height hold as
    /// it was.
    pub(crate) height_rate_gain: f32,
    /// How far the hull may rise above its arming height before the holds stop pushing it up, in game
    /// units.
    ///
    /// The two holds share one wish per foot, so their corrections can disagree: a hull that is
    /// already high, and also pitching its nose up, gets a *below-the-plant* wish at the rear from the
    /// pitch term (which pushes that end up) that cancels the height term's pull down. Measured
    /// 2026-12-08: `rise +6.8` with the back-left hold at `-1.0`. Above this ceiling a negative
    /// correction is dropped, so a hull that is too high is only ever pulled down; the pitch couple
    /// loses its lifting half instead of winning over the height hold. It is not a hard clamp on the
    /// hull - the stroke and the pin still work - so the trot also stands down once the ground falls
    /// out of the legs' reach (`GROUND_LOST_LEGS`). `0` allows no lift at all above the arming height.
    pub(crate) max_rise: f32,
    /// How far a **leading** stance leg's wish is raised above its plant, in game units.
    ///
    /// A wish above the plant shortens the leg, so this sinks the end of the hull that is walking
    /// forward and gives that leg room to extend into its stride. It is the "bend the leading knee more
    /// by lifting the thigh" the user asked for on 2026-12-08, expressed as what the gait actually
    /// commands: 10 degrees of thigh on an 11.8-unit thigh is about 2 units of sink. `0` leaves the stance
    /// exactly as it was, which is why it ships at `0`: the walk was working when it was added.
    pub(crate) lead_sink: f32,
    /// How strongly a stance leg's target moves to cancel the hull's pitch, in game units of target
    /// height per radian per unit of the hip's distance from the hull's centre.
    ///
    /// The stroke's drive force sits at the feet, below the hull's centre, so the hull rears up at the
    /// leading end (2026-12-08: 23 degrees in two seconds) and the trailing legs lose the ground. The
    /// term pushes the low end up and pulls the high end down through the legs. `0` turns it off.
    pub(crate) pitch_gain: f32,
    /// How strongly a stance leg's target opposes the hull's **rate** of pitch, in game units of
    /// target height per radian per second per unit of the hip's distance from the hull's centre.
    ///
    /// The pitch hold is a pure P, so it can only answer an angle that has already grown, and a gain
    /// high enough to stop the ramp oscillates (2026-12-08: the hull reared to 16 degrees, recovered
    /// to 9, reared again and tipped over). This is the D term that lets the P be raised. `0` leaves
    /// the pitch hold as it was.
    pub(crate) pitch_rate_gain: f32,
    /// The pitch a walking hull is meant to hold, in radians, leaning into the walk direction.
    ///
    /// The drive force sits at the feet, below the hull's centre, so a walking hull rears up at the
    /// leading end until the hold's own steady-state error balances that couple. Leaning into the
    /// walk by a few degrees cancels it in the reference instead of through the gain, which is what a
    /// real walker does. Only applies while the gait runs: a standing hull keeps its arming attitude.
    /// `0` keeps the arming attitude while walking too.
    pub(crate) pitch_bias: f32,
    /// What the pitch hold measures the hull's angle against: the line through its own feet
    /// (`terrain`, the default) or its angle at arming (`arming`).
    ///
    /// See [`PitchReference`]. The choice only changes what a hull that **armed** tilted does: with
    /// `terrain` the couple drives it into line with the ground before a pair runs out of reach, with
    /// `arming` the tilt is the pose it keeps.
    pub(crate) pitch_reference: PitchReference,
    /// How long a stance hip takes to release its motor torque (and to take it back) when the other
    /// end of the hull has no foot on the ground, in seconds; `0` never releases.
    ///
    /// A leg's hip is the only actuator whose reaction goes straight into the hull, so its torque
    /// budget is also a torque *on the hull*. While both ends have feet that is a drive force, because
    /// the opposite pair takes the reaction up through the pitch couple. With one end airborne there is
    /// no second half, and the same torque only levers the hull over the pair that is left (2026-12-08:
    /// the front pair lost the ground and the pitch ran 10.6 -> 33.7 degrees in 0.8 s). Releasing the
    /// hip takes the drive force out instead of turning it into rotation; the walk resumes when the
    /// other end finds the ground again. Short values are jolts, long ones let the tilt run.
    pub(crate) support_release_seconds: f32,
    /// How far the thigh may swing either side of its arming angle, in degrees (the movement cone).
    pub(crate) thigh_cone_degrees: f32,
    /// How far the knee may fold inwards from its arming angle, in degrees (the 2 in the 2:1 cone).
    pub(crate) calf_in_degrees: f32,
    /// How far the knee may unfold outwards from its arming angle, in degrees (the 1 in the 2:1 cone).
    pub(crate) calf_out_degrees: f32,
    /// Delay between two log lines, in game seconds.
    pub(crate) log_interval: f32,
}

impl Default for Gait {
    fn default() -> Self {
        Self {
            enabled: false,
            active_leg: -1,
            left_key: "A".to_owned(),
            right_key: "D".to_owned(),
            stride: 24.0,
            period: 1.2,
            duty: 0.55,
            lift: 10.0,
            torque_scale: 4.0,
            servo_gain: 4.0,
            servo_damping: 0.5,
            servo_speed: 2.0,
            strut_hz: 1.0,
            stance_grip: true,
            stance_grip_gap: 2.0,
            foot_capture: 3.5,
            draw_targets: false,
            leading_step: 0.5,
            trailing_step: 0.0,
            stance_pull: 13.2,
            stance_lift: 0.0,
            stance_pin: true,
            stance_hold: StanceHold::default(),
            stance_freeze: true,
            height_gain: 0.6,
            height_rate_gain: 0.0,
            max_rise: 3.0,
            lead_sink: 0.0,
            pitch_gain: 0.30,
            pitch_rate_gain: 0.5,
            pitch_bias: 0.0,
            pitch_reference: PitchReference::default(),
            support_release_seconds: 0.25,
            thigh_cone_degrees: 45.0,
            calf_in_degrees: 90.0,
            calf_out_degrees: 45.0,
            log_interval: 0.5,
        }
    }
}

/// How the probe moves the leg.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Mode {
    /// Drive the hip revolute by an angle; the knee stays passive (the first probe).
    #[default]
    Hip,
    /// Drive both joints so the foot point follows a straight lift and plant (the two-link IK).
    Ik,
    /// Turn every leg joint 45 degrees and back, one at a time (the sweep probe).
    Sweep,
}

/// The single-leg lift probe: one hip, one run, one log line per interval.
///
/// It is a diagnostic, so it ships disabled and does nothing until a tester turns it on.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct LiftProbe {
    /// Whether the probe runs at all; `false` also means the physics hook is not installed.
    pub(crate) enabled: bool,
    /// Wait for the walker to stand on the battle terrain before probing.
    ///
    /// `false` lets the sweep and the lift probe run wherever the ship is shown (the squad card, a
    /// parachute drop, a rig on stilts whose hips stand too high for the ground check). It is the
    /// honest way to watch a free-hanging leg, but the run can finish before the battle starts.
    pub(crate) wait_for_ground: bool,
    /// Which leg assembly to lift, counted from zero in the ship's own part order.
    pub(crate) leg: u32,
    /// `hip` turns one revolute, `ik` solves both joints for a foot target.
    pub(crate) mode: Mode,
    /// How far to lift the hip in `hip` mode, in degrees; a negative value lowers the leg instead.
    pub(crate) lift_degrees: f32,
    /// How far to lift the foot in `ik` mode, in game units.
    pub(crate) foot_lift: f32,
    /// How long one stroke takes: this many game seconds up, and the same to come back down.
    pub(crate) seconds: f32,
    /// Motor torque as a multiple of the leg's `m_mdl_leg_force`.
    pub(crate) torque_scale: f32,
    /// Strut spring frequency while the probe runs, in Hz.
    ///
    /// Vanilla softens a moving leg's strut to `1.0` Hz, which is what stops the spring from
    /// dragging the hull along as the leg lifts; `0` leaves the deployed stiffness alone.
    pub(crate) strut_hz: f32,
    /// How long the leg is held at the top, in game seconds.
    pub(crate) hold_seconds: f32,
    /// Delay between two sample lines, in game seconds.
    pub(crate) log_interval: f32,
}

impl Default for LiftProbe {
    fn default() -> Self {
        Self {
            enabled: false,
            wait_for_ground: true,
            leg: 0,
            mode: Mode::Hip,
            lift_degrees: 25.0,
            foot_lift: 12.0,
            seconds: 5.0,
            hold_seconds: 1.0,
            torque_scale: 4.0,
            strut_hz: 1.0,
            log_interval: 0.5,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct LegRule {
    /// Top speed of this leg in km/h.
    pub(crate) top_speed_kmh: f32,
    /// The part this leg needs, and what happens without it.
    pub(crate) dependency: Option<Dependency>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Dependency {
    /// Part name that must be present on the ship.
    pub(crate) part: String,
    /// Top-speed multiplier while the part is missing.
    pub(crate) top_speed_multiplier: f32,
    /// Leg-force multiplier while the part is missing.
    pub(crate) capacity_multiplier: f32,
    /// Fuel-need multiplier while the part is missing.
    ///
    /// The game's map range *grows* with the ship's fuel need and with a lower speed, so a value
    /// **below** `1.0` makes the dependency-less walker burn faster; above `1.0` it would carry
    /// further.
    pub(crate) fuel_multiplier: f32,
}

impl Default for Dependency {
    fn default() -> Self {
        Self {
            part: String::new(),
            top_speed_multiplier: 1.0,
            capacity_multiplier: 1.0,
            fuel_multiplier: 1.0,
        }
    }
}

impl Config {
    /// The distinct dependency part names, so one pass over a ship can resolve all of them.
    pub(crate) fn dependency_names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self
            .legs
            .values()
            .filter_map(|rule| rule.dependency.as_ref())
            .map(|dependency| dependency.part.as_str())
            .collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    /// True when `oid` is one of the configured battle engines (case-insensitive).
    pub(crate) fn is_battle_engine(&self, oid: &str) -> bool {
        self.battle_engines
            .iter()
            .any(|engine| legs::matches(engine, oid))
    }

    /// Uppercases every name so lookups do not care about case, then rejects nonsense values.
    fn normalise(self) -> Result<Self, Vec<String>> {
        let mut errors = Vec::new();

        if !self.spawn_clearance.is_finite() {
            errors.push(format!(
                "spawn_clearance: {} is not usable",
                self.spawn_clearance
            ));
        }
        if !self.ground_height_offset.is_finite() {
            errors.push(format!(
                "ground_height_offset: {} is not usable",
                self.ground_height_offset
            ));
        }
        if !self.mass_per_leg_force.is_finite() || self.mass_per_leg_force <= 0.0 {
            errors.push(format!(
                "mass_per_leg_force: {} is not usable",
                self.mass_per_leg_force
            ));
        }
        if !self.capacity_exponent.is_finite() || self.capacity_exponent < 0.0 {
            errors.push(format!(
                "capacity_exponent: {} is not usable",
                self.capacity_exponent
            ));
        }
        if !self.walk_sound_volume.is_finite() || self.walk_sound_volume < 0.0 {
            errors.push(format!(
                "walk_sound_volume: {} is not usable",
                self.walk_sound_volume
            ));
        }
        if !self.walk_sound_pitch.is_finite() || self.walk_sound_pitch <= 0.0 {
            errors.push(format!(
                "walk_sound_pitch: {} is not usable",
                self.walk_sound_pitch
            ));
        }
        if !self.start_sound_volume.is_finite() || self.start_sound_volume < 0.0 {
            errors.push(format!(
                "start_sound_volume: {} is not usable",
                self.start_sound_volume
            ));
        }
        if !self.walk_cycle_seconds.is_finite() || self.walk_cycle_seconds <= 0.0 {
            errors.push(format!(
                "walk_cycle_seconds: {} is not usable",
                self.walk_cycle_seconds
            ));
        }
        if !self.walk_cycle_min_throttle.is_finite() || self.walk_cycle_min_throttle <= 0.0 {
            errors.push(format!(
                "walk_cycle_min_throttle: {} is not usable",
                self.walk_cycle_min_throttle
            ));
        }
        if !self.walk_cycle_volume.is_finite() || self.walk_cycle_volume < 0.0 {
            errors.push(format!(
                "walk_cycle_volume: {} is not usable",
                self.walk_cycle_volume
            ));
        }
        if self.lift_probe.enabled {
            if !self.lift_probe.lift_degrees.is_finite() {
                errors.push(format!(
                    "lift_probe.lift_degrees: {} is not usable",
                    self.lift_probe.lift_degrees
                ));
            }
            if !self.lift_probe.foot_lift.is_finite() || self.lift_probe.foot_lift <= 0.0 {
                errors.push(format!(
                    "lift_probe.foot_lift: {} is not usable",
                    self.lift_probe.foot_lift
                ));
            }
            if !self.lift_probe.seconds.is_finite() || self.lift_probe.seconds <= 0.0 {
                errors.push(format!(
                    "lift_probe.seconds: {} is not usable",
                    self.lift_probe.seconds
                ));
            }
            if !self.lift_probe.hold_seconds.is_finite() || self.lift_probe.hold_seconds < 0.0 {
                errors.push(format!(
                    "lift_probe.hold_seconds: {} is not usable",
                    self.lift_probe.hold_seconds
                ));
            }
            if !self.lift_probe.torque_scale.is_finite() || self.lift_probe.torque_scale <= 0.0 {
                errors.push(format!(
                    "lift_probe.torque_scale: {} is not usable",
                    self.lift_probe.torque_scale
                ));
            }
            if !self.lift_probe.strut_hz.is_finite() || self.lift_probe.strut_hz < 0.0 {
                errors.push(format!(
                    "lift_probe.strut_hz: {} is not usable",
                    self.lift_probe.strut_hz
                ));
            }
            if !self.lift_probe.log_interval.is_finite() || self.lift_probe.log_interval <= 0.0 {
                errors.push(format!(
                    "lift_probe.log_interval: {} is not usable",
                    self.lift_probe.log_interval
                ));
            }
        }
        if self.gait.enabled {
            if self.gait.active_leg < -1 {
                errors.push(format!(
                    "gait.active_leg: {} must be -1 (every leg) or a leg index",
                    self.gait.active_leg
                ));
            }
            for (field, value) in [
                ("stride", self.gait.stride),
                ("period", self.gait.period),
                ("torque_scale", self.gait.torque_scale),
                ("servo_gain", self.gait.servo_gain),
                ("servo_damping", self.gait.servo_damping),
                ("servo_speed", self.gait.servo_speed),
                ("log_interval", self.gait.log_interval),
            ] {
                if !value.is_finite() || value <= 0.0 {
                    errors.push(format!("gait.{field}: {value} is not usable"));
                }
            }
            if !self.gait.duty.is_finite() || self.gait.duty <= 0.0 || self.gait.duty >= 1.0 {
                errors.push(format!(
                    "gait.duty: {} must be a fraction of the cycle (0..1)",
                    self.gait.duty
                ));
            }
            if !self.gait.lift.is_finite() || self.gait.lift < 0.0 {
                errors.push(format!("gait.lift: {} is not usable", self.gait.lift));
            }
            if !self.gait.strut_hz.is_finite() || self.gait.strut_hz < 0.0 {
                errors.push(format!(
                    "gait.strut_hz: {} is not usable",
                    self.gait.strut_hz
                ));
            }
            if !self.gait.stance_grip_gap.is_finite() || self.gait.stance_grip_gap < 0.0 {
                errors.push(format!(
                    "gait.stance_grip_gap: {} is not usable",
                    self.gait.stance_grip_gap
                ));
            }
            if !self.gait.foot_capture.is_finite() || self.gait.foot_capture < 0.0 {
                errors.push(format!(
                    "gait.foot_capture: {} is not usable",
                    self.gait.foot_capture
                ));
            }
            for (field, value) in [
                ("leading_step", self.gait.leading_step),
                ("trailing_step", self.gait.trailing_step),
            ] {
                if !value.is_finite() {
                    errors.push(format!("gait.{field}: {value} is not usable"));
                }
            }
            if !self.gait.stance_pull.is_finite() || self.gait.stance_pull < 0.0 {
                errors.push(format!(
                    "gait.stance_pull: {} is not usable",
                    self.gait.stance_pull
                ));
            }
            if !self.gait.stance_lift.is_finite() || self.gait.stance_lift < 0.0 {
                errors.push(format!(
                    "gait.stance_lift: {} is not usable",
                    self.gait.stance_lift
                ));
            }
            for (field, value) in [
                ("height_gain", self.gait.height_gain),
                ("height_rate_gain", self.gait.height_rate_gain),
                ("max_rise", self.gait.max_rise),
                ("lead_sink", self.gait.lead_sink),
                ("pitch_gain", self.gait.pitch_gain),
                ("pitch_rate_gain", self.gait.pitch_rate_gain),
            ] {
                if !value.is_finite() || value < 0.0 {
                    errors.push(format!("gait.{field}: {value} is not usable"));
                }
            }
            if !self.gait.pitch_bias.is_finite() {
                errors.push(format!(
                    "gait.pitch_bias: {} is not usable",
                    self.gait.pitch_bias
                ));
            }
            for (field, value) in [
                ("thigh_cone_degrees", self.gait.thigh_cone_degrees),
                ("calf_in_degrees", self.gait.calf_in_degrees),
                ("calf_out_degrees", self.gait.calf_out_degrees),
            ] {
                if !value.is_finite() || !(0.0..=180.0).contains(&value) {
                    errors.push(format!("gait.{field}: {value} must be 0..180 degrees"));
                }
            }
            if self.gait.left_key.trim().is_empty() || self.gait.right_key.trim().is_empty() {
                errors.push("gait: left_key and right_key must name a key".to_owned());
            }
        }
        if parse_key(&self.designation_key).is_none() {
            errors.push(format!(
                "designation_key: {:?} is not a key name",
                self.designation_key
            ));
        }

        let mut battle_engines = Vec::with_capacity(self.battle_engines.len());
        for name in self.battle_engines {
            let name = name.trim().to_uppercase();
            if name.is_empty() {
                errors.push("battle_engines: an empty part name".to_owned());
                continue;
            }
            battle_engines.push(name);
        }

        let mut legs = HashMap::with_capacity(self.legs.len());
        for (name, mut rule) in self.legs {
            let name = name.trim().to_uppercase();
            if name.is_empty() {
                errors.push("legs: an empty part name".to_owned());
                continue;
            }

            if !rule.top_speed_kmh.is_finite() || rule.top_speed_kmh <= 0.0 {
                errors.push(format!(
                    "legs.{name}.top_speed_kmh: {} is not a usable top speed",
                    rule.top_speed_kmh
                ));
            }

            if let Some(dependency) = rule.dependency.take() {
                let part = dependency.part.trim().to_uppercase();
                if part.is_empty() {
                    errors.push(format!("legs.{name}.dependency.part: no part name"));
                }
                for (field, value) in [
                    ("top_speed_multiplier", dependency.top_speed_multiplier),
                    ("capacity_multiplier", dependency.capacity_multiplier),
                    ("fuel_multiplier", dependency.fuel_multiplier),
                ] {
                    if !value.is_finite() || value < 0.0 {
                        errors.push(format!(
                            "legs.{name}.dependency.{field}: {value} is not usable"
                        ));
                    }
                }
                rule.dependency = Some(Dependency { part, ..dependency });
            }

            legs.insert(name, rule);
        }

        if errors.is_empty() {
            Ok(Self {
                legs,
                battle_engines,
                ..self
            })
        } else {
            Err(errors)
        }
    }
}

/// Reads the config; a missing file is replaced with [`SHIPPED`].
pub(crate) fn load() -> Result<Config, Vec<String>> {
    let text = match std::fs::read_to_string(PATH) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if let Some(parent) = std::path::Path::new(PATH).parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            match std::fs::write(PATH, SHIPPED) {
                Ok(()) => log::info!("hf_walkers: no {PATH}; wrote the shipped config"),
                Err(error) => log::warn!("hf_walkers: no {PATH} and cannot write it: {error}"),
            }
            SHIPPED.to_owned()
        }
        Err(error) => return Err(vec![format!("{PATH}: cannot be read: {error}")]),
    };

    // A UTF-8 BOM would otherwise be a parse error.
    let text = text.trim_start_matches('\u{feff}');
    let config: Config = serde_json::from_str(text)
        .map_err(|error| vec![format!("{PATH}: cannot be parsed: {error}")])?;

    config.normalise()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_config_parses_and_is_normalised() {
        let config: Config = serde_json::from_str(SHIPPED).expect("the shipped config parses");
        let config = config.normalise().expect("the shipped config is usable");

        assert!(!config.verbose_logging);
        assert!(config.legs.contains_key("MDL_LEG_WALKER_FAST"));
        assert!(config.legs.contains_key("MDL_LEG_WALKER_HEAVY"));
        assert!(config.mass_per_leg_force > 0.0);
    }

    #[test]
    fn the_walk_cycle_defaults_to_off_with_a_one_second_gait() {
        let config = Config::default();

        assert_eq!(config.walk_cycle_sound, "", "no cycle sample is guessed");
        assert_eq!(config.walk_cycle_seconds, 1.0);
        assert_eq!(config.walk_cycle_min_throttle, 0.01);
        assert_eq!(config.walk_cycle_volume, 100.0);
    }

    #[test]
    fn a_walk_cycle_that_cannot_run_is_rejected() {
        for text in [
            r#"{"walk_cycle_seconds": 0}"#,
            r#"{"walk_cycle_seconds": -1}"#,
            r#"{"walk_cycle_min_throttle": 0}"#,
            r#"{"walk_cycle_min_throttle": -0.1}"#,
            r#"{"walk_cycle_volume": -1}"#,
        ] {
            let config: Config = serde_json::from_str(text).unwrap();
            assert!(config.normalise().is_err(), "{text} must be rejected");
        }
    }

    #[test]
    fn a_walker_burns_fuel_unless_it_is_turned_off() {
        assert!(Config::default().fuel_burn);

        let config: Config = serde_json::from_str(r#"{"fuel_burn": false}"#).unwrap();
        assert!(!config.fuel_burn);
    }

    #[test]
    fn the_lift_probe_ships_disabled_and_lifts_a_quarter_turn() {
        let probe = Config::default().lift_probe;

        assert!(!probe.enabled);
        assert_eq!(probe.leg, 0);
        assert_eq!(probe.lift_degrees, 25.0);
        assert_eq!(probe.seconds, 5.0);
        assert_eq!(probe.hold_seconds, 1.0);
        assert_eq!(probe.torque_scale, 4.0);
        assert_eq!(probe.strut_hz, 1.0);
        assert_eq!(probe.log_interval, 0.5);
    }

    #[test]
    fn a_lift_probe_that_cannot_run_is_rejected_only_when_enabled() {
        for text in [
            r#"{"lift_probe": {"enabled": true, "seconds": 0}}"#,
            r#"{"lift_probe": {"enabled": true, "hold_seconds": -1}}"#,
            r#"{"lift_probe": {"enabled": true, "torque_scale": 0}}"#,
            r#"{"lift_probe": {"enabled": true, "strut_hz": -1}}"#,
            r#"{"lift_probe": {"enabled": true, "seconds": 0}}"#,
            r#"{"lift_probe": {"enabled": true, "log_interval": 0}}"#,
        ] {
            let config: Config = serde_json::from_str(text).unwrap();
            assert!(config.normalise().is_err(), "{text} must be rejected");
        }

        // A number serde cannot even parse is rejected before `normalise` sees it.
        assert!(serde_json::from_str::<Config>(
            r#"{"lift_probe": {"enabled": true, "lift_degrees": 1e400}}"#
        )
        .is_err());

        // The same numbers are inert while the probe is off, so a disabled block never vetoes a run.
        let off: Config = serde_json::from_str(
            r#"{"lift_probe": {"enabled": false, "seconds": 0, "hold_seconds": -1}}"#,
        )
        .unwrap();
        assert!(off.normalise().is_ok());
    }

    #[test]
    fn a_negative_lift_is_allowed() {
        let config: Config =
            serde_json::from_str(r#"{"lift_probe": {"enabled": true, "lift_degrees": -30}}"#)
                .unwrap();
        let config = config.normalise().unwrap();
        assert_eq!(config.lift_probe.lift_degrees, -30.0);
    }

    #[test]
    fn the_battle_spawn_defaults_put_a_walker_on_the_ground() {
        let config = Config::default();

        assert_eq!(config.spawn_clearance, 10.0);
        assert!(config.deploy_gear_on_spawn);
    }

    #[test]
    fn a_non_finite_clearance_is_rejected() {
        for text in [
            r#"{"spawn_clearance": 1e400}"#,
            r#"{"spawn_clearance": null}"#,
        ] {
            let parsed = serde_json::from_str::<Config>(text);
            assert!(
                parsed.is_err() || parsed.unwrap().normalise().is_err(),
                "{text} must be rejected"
            );
        }
    }

    #[test]
    fn battle_engines_are_ignored_without_case() {
        let config: Config =
            serde_json::from_str(r#"{"battle_engines": ["mdl_engine_thruster"]}"#).unwrap();
        let config = config.normalise().unwrap();

        assert_eq!(config.battle_engines, vec!["MDL_ENGINE_THRUSTER"]);
        assert!(config.is_battle_engine("mdl_engine_thruster"));
        assert!(!config.is_battle_engine("MDL_ENGINE_03"));
        assert!(!Config::default().is_battle_engine("MDL_ENGINE_03"));
    }

    #[test]
    fn an_empty_battle_engine_name_is_rejected() {
        let config: Config = serde_json::from_str(r#"{"battle_engines": [" "]}"#).unwrap();

        assert!(config.normalise().is_err());
    }

    #[test]
    fn unknown_keys_are_rejected() {
        let error = serde_json::from_str::<Config>(r#"{"verbose": true}"#).unwrap_err();
        assert!(error.to_string().contains("verbose"), "{error}");
    }

    #[test]
    fn unknown_leg_keys_are_rejected() {
        let error =
            serde_json::from_str::<Config>(r#"{"legs": {"MDL_X": {"speed": 2}}}"#).unwrap_err();
        assert!(error.to_string().contains("speed"), "{error}");
    }

    #[test]
    fn names_are_uppercased() {
        let config: Config = serde_json::from_str(
            r#"{"legs": {"mdl_leg_walker_fast": {"top_speed_kmh": 70,
                "dependency": {"part": "mdl_walker_gyro"}}}}"#,
        )
        .unwrap();
        let config = config.normalise().unwrap();

        let rule = config
            .legs
            .get("MDL_LEG_WALKER_FAST")
            .expect("the key is uppercased");
        assert_eq!(rule.dependency.as_ref().unwrap().part, "MDL_WALKER_GYRO");
    }

    #[test]
    fn a_dependency_defaults_to_no_penalty() {
        let config: Config = serde_json::from_str(
            r#"{"legs": {"MDL_X": {"top_speed_kmh": 40, "dependency": {"part": "MDL_GYRO"}}}}"#,
        )
        .unwrap();
        let config = config.normalise().unwrap();

        let dependency = config.legs["MDL_X"].dependency.as_ref().unwrap();
        assert_eq!(dependency.top_speed_multiplier, 1.0);
        assert_eq!(dependency.capacity_multiplier, 1.0);
        assert_eq!(dependency.fuel_multiplier, 1.0);
    }

    #[test]
    fn a_leg_without_a_top_speed_is_rejected() {
        let config: Config = serde_json::from_str(r#"{"legs": {"MDL_X": {}}}"#).unwrap();

        let errors = config.normalise().unwrap_err();
        assert!(
            errors.iter().any(|error| error.contains("top_speed_kmh")),
            "{errors:?}"
        );
    }

    #[test]
    fn negative_and_non_finite_values_are_rejected() {
        for text in [
            r#"{"legs": {"MDL_X": {"top_speed_kmh": -70}}}"#,
            r#"{"legs": {"MDL_X": {"top_speed_kmh": 70,
                "dependency": {"part": "G", "top_speed_multiplier": -1}}}}"#,
            r#"{"legs": {"MDL_X": {"top_speed_kmh": 70,
                "dependency": {"part": "G", "capacity_multiplier": -1}}}}"#,
            r#"{"legs": {"MDL_X": {"top_speed_kmh": 70,
                "dependency": {"part": "G", "fuel_multiplier": -2}}}}"#,
            r#"{"mass_per_leg_force": 0}"#,
            r#"{"mass_per_leg_force": -5}"#,
            r#"{"capacity_exponent": -1}"#,
        ] {
            let config: Config = serde_json::from_str(text).unwrap();
            assert!(config.normalise().is_err(), "{text} must be rejected");
        }
    }

    #[test]
    fn an_empty_leg_name_is_rejected() {
        let config: Config =
            serde_json::from_str(r#"{"legs": {" ": {"top_speed_kmh": 40}}}"#).unwrap();
        assert!(config.normalise().is_err());
    }

    #[test]
    fn an_empty_dependency_part_is_rejected() {
        let config: Config = serde_json::from_str(
            r#"{"legs": {"MDL_X": {"top_speed_kmh": 40, "dependency": {"part": " "}}}}"#,
        )
        .unwrap();
        assert!(config.normalise().is_err());
    }

    #[test]
    fn the_dependency_names_are_distinct() {
        let config: Config = serde_json::from_str(
            r#"{"legs": {
                "A": {"top_speed_kmh": 70, "dependency": {"part": "MDL_GYRO"}},
                "B": {"top_speed_kmh": 50, "dependency": {"part": "mdl_gyro"}},
                "C": {"top_speed_kmh": 30}
            }}"#,
        )
        .unwrap();
        let config = config.normalise().unwrap();

        assert_eq!(config.dependency_names(), vec!["MDL_GYRO"]);
    }

    #[test]
    fn key_names_resolve_to_virtual_keys() {
        assert_eq!(parse_key("TAB"), Some(0x09));
        assert_eq!(parse_key(" tab "), Some(0x09));
        assert_eq!(parse_key("Backslash"), Some(0xDC));
        assert_eq!(parse_key("\\"), Some(0xDC));
        assert_eq!(parse_key("F12"), Some(0x7B));
        assert_eq!(parse_key("f13"), None);
        assert_eq!(parse_key("z"), Some(0x5A));
        assert_eq!(parse_key("7"), Some(0x37));
        assert_eq!(parse_key(""), None);
        assert_eq!(parse_key("nope"), None);
        assert_eq!(parse_key("zz"), None);
    }

    #[test]
    fn the_designation_key_defaults_to_tab_and_rejects_a_non_key() {
        assert_eq!(Config::default().designation_key, "TAB");

        let named: Config = serde_json::from_str(r#"{"designation_key": "F5"}"#).unwrap();
        assert!(named.normalise().is_ok());

        let bad: Config = serde_json::from_str(r#"{"designation_key": "nope"}"#).unwrap();
        assert!(bad.normalise().is_err());
    }
}
