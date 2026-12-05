//! "Is this fleet actually walking?" - shared by the fuel burn and the walk cycle.
//!
//! The fleet's travel speed (`+0x158`) is not a movement test: for a walker it is
//! `slowest member speed x throttle` and it stays above zero after the fleet has arrived.
//! The map position (`+0x150`) is the real signal, so each poll compares it with the previous frame's
//! and remembers when it last changed.
//!
//! A single still frame is not a stop: the fleet keeps counting as moving for [`STOP_GRACE`]
//! simulation seconds, which bridges waypoints and the frame between two positions.

use std::{collections::HashMap, sync::Mutex};

use crate::{mem, patches};

/// How long a fleet may stand still before it counts as parked, in simulation seconds.
pub(crate) const STOP_GRACE: f64 = 1.0;
/// A smaller position change than this (in map units) is no movement.
const MOVED_EPSILON: f32 = 0.5;

/// One fleet's last seen map position and the time it last changed.
struct Motion {
    last_position: (f32, f32),
    last_moved: f64,
}

/// The per-fleet movement memory.
static MOTION: Mutex<Option<HashMap<usize, Motion>>> = Mutex::new(None);

/// True while the fleet's map position is changing, or changed less than [`STOP_GRACE`] ago.
///
/// Called from two places in the same frame (the fuel gate and the walk cycle); the second call sees
/// an unchanged position but the grace keeps it moving, so the answer is stable within a frame.
pub(crate) fn moving(fleet: usize) -> bool {
    let Some((position, _throttle)) = patches::fleet_walk_state(fleet) else {
        forget(fleet);
        return false;
    };
    let Some(now) = mem::game_clock() else {
        return false;
    };

    let mut guard = MOTION.lock().unwrap_or_else(|error| error.into_inner());
    let cache = guard.get_or_insert_with(HashMap::new);
    if cache.len() > 1024 {
        cache.clear();
    }

    let entry = cache.entry(fleet).or_insert(Motion {
        last_position: position,
        // A fleet first seen parked must not be called moving.
        last_moved: now - STOP_GRACE,
    });

    let moved = (position.0 - entry.last_position.0).abs() > MOVED_EPSILON
        || (position.1 - entry.last_position.1).abs() > MOVED_EPSILON;
    if moved {
        entry.last_position = position;
        entry.last_moved = now;
    }

    still_walking(moved, now - entry.last_moved)
}

/// True while the fleet counts as walking: it moved this poll, or it moved less than
/// [`STOP_GRACE`] ago.
fn still_walking(moved: bool, since_moved: f64) -> bool {
    moved || since_moved < STOP_GRACE
}

/// Drops a fleet's memory, so the next sight of it starts from scratch.
fn forget(fleet: usize) {
    let mut guard = MOTION.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(cache) = guard.as_mut() {
        cache.remove(&fleet);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fleet_is_walking_while_it_moves_and_for_one_grace_period() {
        assert!(still_walking(true, 100.0), "a moving frame is walking");
        assert!(still_walking(false, 0.0));
        assert!(still_walking(false, STOP_GRACE / 2.0));
        assert!(
            !still_walking(false, STOP_GRACE),
            "a fleet still for the whole grace is parked"
        );
        assert!(!still_walking(false, 5.0));
    }
}
