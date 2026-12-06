//! The sweep probe: turn every leg joint 45 degrees and back, one joint at a time.
//!
//! It exists to expose a joint whose motor order is inverted. Each leg has two joints (hip and
//! knee), and a leg on the mirrored side of the hull is built with mirrored joints, so commanding a
//! positive motor speed can turn one joint the other way. The sweep drives +45 degrees at a fixed
//! speed, logs how far the joint actually moved, then returns it and moves to the next joint.
//!
//! It runs on the same physics hook as the lift probe and is selected with
//! `lift_probe.mode = "sweep"`. `seconds` is the nominal time of one 45-degree stroke, so the whole
//! sequence takes `joints x 2 x seconds` plus the settles.

use std::sync::Mutex;

use crate::config::{Config, LiftProbe};
use crate::designation;
use crate::gait;

/// How far one stroke turns the joint.
const STROKE_DEGREES: f32 = 45.0;
/// Time the joint rests before its stroke, so a freshly spawned pose has settled.
const SETTLE_SECONDS: f32 = 0.3;
/// A stroke has arrived this close to its mark (radians, about one degree).
const ARRIVE_RADIANS: f32 = 0.02;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    Settle,
    Up,
    Down,
    Done,
}

/// One joint to turn: the revolute, the part it drives, its segment, and the designation role the
/// part carries in the editor (`UNDESIGNATED` when it has none).
struct Step {
    joint: usize,
    part: usize,
    kind: &'static str,
    role: &'static str,
    /// The designation table step, so the sweep walks the eight roles in their own order.
    order: usize,
}

struct Sweep {
    creature: usize,
    steps: Vec<Step>,
    index: usize,
    phase: Phase,
    start: f32,
    phase_elapsed: f32,
    /// Joints whose positive stroke moved them the other way.
    inverted: Vec<String>,
}

static RUN: Mutex<Option<Sweep>> = Mutex::new(None);
static LAST_COMPLAINT: Mutex<Option<&'static str>> = Mutex::new(None);

/// Runs one physics frame of the sweep, or starts it on the newest player walker.
pub(crate) fn tick(config: &'static Config, dt: f32) {
    let settings = &config.lift_probe;

    let Some(creature) = gait::last_player_walker() else {
        // The walker is gone (battle over, gear up, dead): release the motor while its joint is
        // still the one this run was driving, then forget the run.
        release(true);
        return;
    };

    // Every write waits for the battle ground: on the squad card and during the parachute drop the
    // ship sits far above the terrain, and the joints of a pre-battle ship are about to be replaced.
    if settings.wait_for_ground && !crate::walk::on_ground(creature) {
        release(true);
        return;
    }

    let mut run = RUN.lock().unwrap_or_else(|error| error.into_inner());
    if !matches!(run.as_ref(), Some(sweep) if sweep.creature == creature) {
        *run = arm(creature, settings);
    }

    let Some(sweep) = run.as_mut() else {
        return;
    };

    // The ship can be re-spawned with new joint objects while the run is alive; a joint that is no
    // longer one of this creature's assemblies must not be written again.
    let index = sweep.index.min(sweep.steps.len().saturating_sub(1));
    if !gait::owns_joint(creature, sweep.steps[index].joint) {
        // Do not touch the old joint: it may already be freed.
        *run = None;
        return;
    }

    advance(sweep, settings, dt);
}

/// Stops the run: zero the current joint's motor (when it is still safe to touch it) and forget.
fn release(stop_motor: bool) {
    let mut run = RUN.lock().unwrap_or_else(|error| error.into_inner());
    if stop_motor {
        if let Some(sweep) = run.as_ref() {
            if let Some(step) = sweep.steps.get(sweep.index) {
                gait::set_motor(step.joint, 0.0, 0.0);
            }
        }
    }
    *run = None;
}

/// Builds the joint list: every assembly's hip and knee, ordered by the editor designation.
///
/// The step label is the role (`THIGH_FRONT_RIGHT`, `CALF_BACK_LEFT`, ...), because every leg part
/// of one design usually shares the same `m_oid` and the oid alone cannot tell the eight apart.
fn arm(creature: usize, settings: &LiftProbe) -> Option<Sweep> {
    let mut steps = Vec::new();
    for assembly in gait::assemblies(creature) {
        for (joint, part, kind) in [
            (assembly.hip, assembly.thigh, "hip"),
            (assembly.knee, assembly.calf, "knee"),
        ] {
            let (role, order) = match designation::of(part) {
                Some((segment, corner)) => {
                    let step = designation::step_of(segment, corner);
                    (designation::designation_name(step), step as usize)
                }
                None => ("UNDESIGNATED", usize::MAX),
            };
            steps.push(Step {
                joint,
                part,
                kind,
                role,
                order,
            });
        }
    }

    if steps.is_empty() {
        complaint("the sweep probe found no leg joint to turn");
        return None;
    }

    // Walk the eight designations in their own order; undesignated joints keep their assembly order.
    steps.sort_by_key(|step| step.order);

    log::info!(
        "hf_walkers: sweep probe on {creature:#x}: {} joint(s), {STROKE_DEGREES:.0} deg each, \
         {:.2} s per stroke",
        steps.len(),
        settings.seconds
    );

    Some(Sweep {
        creature,
        steps,
        index: 0,
        phase: Phase::Settle,
        start: f32::NAN,
        phase_elapsed: 0.0,
        inverted: Vec::new(),
    })
}

/// One frame of the current joint's settle/up/down.
fn advance(sweep: &mut Sweep, settings: &LiftProbe, dt: f32) {
    if sweep.phase == Phase::Done {
        return;
    }

    let total = sweep.steps.len();
    let step = &sweep.steps[sweep.index];
    let role = step.role;
    let angle = gait::joint_angle(step.joint);
    if !angle.is_finite() {
        log::warn!(
            "hf_walkers: sweep {}/{} {role} {}: the joint angle is unreadable, skipping",
            sweep.index + 1,
            total,
            step.kind
        );
        next(sweep);
        return;
    }

    let speed = STROKE_DEGREES.to_radians() / settings.seconds.max(1e-3);
    let torque = gait::leg_torque(step.part) * settings.torque_scale;
    let guard = settings.seconds * 2.0 + 0.5;
    sweep.phase_elapsed += dt;

    match sweep.phase {
        Phase::Settle => {
            gait::set_motor(step.joint, 0.0, 0.0);
            if sweep.phase_elapsed >= SETTLE_SECONDS {
                sweep.start = angle;
                sweep.phase = Phase::Up;
                sweep.phase_elapsed = 0.0;
                log::info!(
                    "hf_walkers: sweep {}/{} {role} {}: start {:.1} deg, turning +{STROKE_DEGREES:.0} \
                     deg",
                    sweep.index + 1,
                    total,
                    step.kind,
                    angle.to_degrees()
                );
            }
        }
        Phase::Up => {
            let delta = gait::wrap_angle(angle - sweep.start);
            if delta.abs() >= STROKE_DEGREES.to_radians() - ARRIVE_RADIANS
                || sweep.phase_elapsed >= guard
            {
                gait::set_motor(step.joint, 0.0, 0.0);
                let inverted = delta < 0.0 && delta.abs() > ARRIVE_RADIANS;
                log::info!(
                    "hf_walkers: sweep {}/{} {role} {}: + commanded, moved {:+.1} deg{}",
                    sweep.index + 1,
                    total,
                    step.kind,
                    delta.to_degrees(),
                    if inverted { " (INVERTED)" } else { "" }
                );
                if inverted {
                    sweep.inverted.push(format!("{role} {}", step.kind));
                }
                sweep.phase = Phase::Down;
                sweep.phase_elapsed = 0.0;
            } else {
                gait::set_motor(step.joint, speed, torque);
            }
        }
        Phase::Down => {
            let delta = gait::wrap_angle(angle - sweep.start);
            if delta.abs() <= ARRIVE_RADIANS || sweep.phase_elapsed >= guard {
                gait::set_motor(step.joint, 0.0, 0.0);
                next(sweep);
            } else {
                gait::set_motor(step.joint, -speed, torque);
            }
        }
        Phase::Done => {}
    }
}

/// Moves to the next joint, or logs the summary after the last one.
fn next(sweep: &mut Sweep) {
    sweep.index += 1;
    sweep.phase_elapsed = 0.0;
    if sweep.index >= sweep.steps.len() {
        sweep.phase = Phase::Done;
        if sweep.inverted.is_empty() {
            log::info!("hf_walkers: sweep probe done: no joint turned against a positive command");
        } else {
            log::info!(
                "hf_walkers: sweep probe done: {} joint(s) turned against a positive command: {}",
                sweep.inverted.len(),
                sweep.inverted.join(", ")
            );
        }
        return;
    }

    sweep.phase = Phase::Settle;
}

/// Logs a setup problem once per distinct message.
fn complaint(message: &'static str) {
    let mut last = LAST_COMPLAINT
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if last.as_deref() != Some(message) {
        log::warn!("hf_walkers: {message}");
        *last = Some(message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stroke_is_the_configured_forty_five_degrees() {
        // One stroke is 45 degrees; `seconds` only sets the motor speed.
        assert_eq!(STROKE_DEGREES, 45.0);
        let seconds = 1.0_f32;
        let speed = STROKE_DEGREES.to_radians() / seconds;
        assert!((speed - 0.7853982).abs() < 1e-5);
    }
}
