//! The walker arithmetic, kept pure so it can be tested without the game.
//!
//! # The model
//!
//! Legs do two separate jobs, and the slower one decides the walker's speed:
//!
//! 1. **Top speed.** Every leg type declares a top speed in km/h (`m_mdl_thrust_map`).
//!    The ship walks no faster than its **slowest** leg, so a heavy leg pair cannot be carried by one
//!    fast pair, and a mixed design is limited by the walk of its slowest legs.
//! 2. **Capacity.** Every leg type carries weight (`m_mdl_leg_force`).
//!    One point of leg force carries `mass_per_leg_force` of ship mass at the full top speed, and a
//!    ship that is heavier than that walks slower: `speed = top * ratio ^ capacity_exponent`.
//!
//! The result is converted back into the game's own map thrust so that the stock formula
//! `speed = 50 * sqrt(TWR - 1)` m/s produces exactly the wanted speed.
//! That keeps the ship card, the fleet speed, the range arcs and the AI all on vanilla code.

/// One leg's contribution, resolved from the config and the game data.
pub(crate) struct LegFacts {
    /// This leg's top speed in km/h.
    pub(crate) top_speed_kmh: f32,
    /// This leg's carry capacity (`m_mdl_leg_force`, damage scaled).
    pub(crate) capacity: f32,
    /// The penalty part of this leg's fuel need.
    pub(crate) fuel_extra: f64,
}

/// Everything the solver needs from the ship.
pub(crate) struct WalkerInputs {
    /// One entry per walker leg.
    pub(crate) legs: Vec<LegFacts>,
    /// The ship's mass (`creature + 0x15b8`).
    pub(crate) mass: f32,
    /// The game's own gravity constant, read from the binary.
    pub(crate) gravity: f32,
    /// Mass one point of `m_mdl_leg_force` carries at the full top speed.
    pub(crate) mass_per_leg_force: f32,
    /// Shortfall shape.
    pub(crate) capacity_exponent: f32,
}

/// What the solver decided.
pub(crate) struct WalkerOutput {
    /// The slowest leg's top speed, km/h.
    pub(crate) ceiling_kmh: f32,
    /// Total damage-scaled leg force.
    pub(crate) force: f32,
    /// The leg force the ship would need for its full top speed.
    pub(crate) needed: f32,
    /// Capacity over demand; `1.0` or more means the ship walks at its ceiling.
    pub(crate) ratio: f32,
    /// The speed the game should show, km/h.
    pub(crate) speed_kmh: f32,
    /// The map thrust to put into each of the two banks.
    pub(crate) bank_thrust: f32,
    /// Extra fuel need from missing dependencies.
    pub(crate) fuel_extra: f64,
}

/// The engine's own map-thrust damage factor for one part.
pub(crate) fn damage_scale(health: f32, max_health: f32) -> f32 {
    if !(max_health > 0.0) || !health.is_finite() || !max_health.is_finite() {
        return 1.0;
    }

    let fraction = (health / max_health).clamp(0.0, 1.0);
    0.5 + 0.5 * fraction
}

/// Resolves one leg's facts.
///
/// `declared_kmh` is the leg's `m_mdl_thrust_map`, `declared_force` its `m_mdl_leg_force`.
pub(crate) fn leg_facts(
    declared_kmh: f32,
    declared_force: f32,
    fuel_need: f32,
    damage: f32,
    dependency_present: bool,
    top_speed_multiplier: f32,
    capacity_multiplier: f32,
    fuel_multiplier: f32,
) -> LegFacts {
    let top_speed = if dependency_present {
        declared_kmh
    } else {
        declared_kmh * top_speed_multiplier
    };
    let capacity = if dependency_present {
        declared_force
    } else {
        declared_force * capacity_multiplier
    };

    LegFacts {
        top_speed_kmh: finite_or_zero(top_speed),
        capacity: finite_or_zero(capacity) * damage,
        fuel_extra: fuel_extra(fuel_need, dependency_present, fuel_multiplier),
    }
}

/// The penalty part of a leg's fuel need, to be added on top of the game's own add.
pub(crate) fn fuel_extra(fuel_need: f32, dependency_present: bool, fuel_multiplier: f32) -> f64 {
    if dependency_present || !fuel_need.is_finite() || fuel_need <= 0.0 {
        return 0.0;
    }

    f64::from(fuel_need) * (f64::from(fuel_multiplier) - 1.0)
}

/// Solves the walker, or `None` when the ship is not walkable.
pub(crate) fn solve(inputs: &WalkerInputs) -> Option<WalkerOutput> {
    if inputs.legs.is_empty() || !(inputs.mass > 0.0) || !inputs.mass.is_finite() {
        return None;
    }

    let ceiling = inputs
        .legs
        .iter()
        .map(|leg| leg.top_speed_kmh)
        .fold(f32::INFINITY, f32::min);
    if !ceiling.is_finite() {
        return None;
    }

    let capacity: f32 = inputs.legs.iter().map(|leg| leg.capacity).sum();
    let demand = inputs.mass / inputs.mass_per_leg_force;
    let ratio = if demand > 0.0 { capacity / demand } else { 1.0 };

    let coverage = ratio.clamp(0.0, 1.0).powf(inputs.capacity_exponent);
    let speed_kmh = ceiling * coverage;
    let fuel_extra = inputs.legs.iter().map(|leg| leg.fuel_extra).sum();
    let bank_thrust = bank_thrust_for(speed_kmh, inputs.mass, inputs.gravity);

    Some(WalkerOutput {
        ceiling_kmh: ceiling,
        force: capacity,
        needed: demand,
        ratio,
        speed_kmh,
        bank_thrust,
        fuel_extra,
    })
}

/// The map thrust one bank needs for the stock formula to show `speed_kmh`.
///
/// The game computes `TWR = (bank1 + bank2) / (mass * gravity)` and
/// `speed = 50 * sqrt(TWR - 1)` m/s.
pub(crate) fn bank_thrust_for(speed_kmh: f32, mass: f32, gravity: f32) -> f32 {
    if !(speed_kmh > 0.0) || !(mass > 0.0) || !(gravity > 0.0) {
        return 0.0;
    }

    let speed_ms = speed_kmh / 3.6;
    let twr = 1.0 + (speed_ms / 50.0) * (speed_ms / 50.0);

    0.5 * twr * mass * gravity
}

/// The stock formula, for documentation and tests.
#[cfg(test)]
pub(crate) fn speed_kmh_from_twr(map_twr: f32) -> f32 {
    180.0 * (map_twr - 1.0).max(0.0).sqrt()
}

/// The game's own map range estimate.
///
/// `Creature_GetFuelRate` burns `(fuel / need) * speed / 1000` per second, so the distance a fleet
/// covers is `1000 * need` kilometres, and a speed below 25 m/s stretches it further by `speed / 25`.
pub(crate) fn range_km(fuel_need: f32, speed_kmh: f32) -> f32 {
    if !(fuel_need > 0.0) || !fuel_need.is_finite() {
        return 0.0;
    }

    let speed_mps = speed_kmh.max(0.0) / 3.6;
    let taper = if speed_mps < 25.0 {
        (speed_mps / 25.0).max(0.001)
    } else {
        1.0
    };

    1000.0 * fuel_need / taper
}

/// Case-insensitive comparison for part names.
pub(crate) fn matches(left: &str, right: &str) -> bool {
    left.len() == right.len() && left.eq_ignore_ascii_case(right)
}

fn finite_or_zero(value: f32) -> f32 {
    if value.is_finite() {
        value
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One million mass units, the round number the arithmetic is checked against.
    const MASS: f32 = 1_000_000.0;
    const GRAVITY: f32 = 9.82;
    /// The shipped default: one force point carries 1 250 mass units.
    const MASS_PER_FORCE: f32 = 1250.0;
    /// A two-part fast leg pair is 800 force in the current data.
    const FAST_PAIR: f32 = 800.0;

    fn leg(top_speed_kmh: f32, capacity: f32) -> LegFacts {
        LegFacts {
            top_speed_kmh,
            capacity,
            fuel_extra: 0.0,
        }
    }

    fn inputs(legs: Vec<LegFacts>) -> WalkerInputs {
        WalkerInputs {
            legs,
            mass: MASS,
            gravity: GRAVITY,
            mass_per_leg_force: MASS_PER_FORCE,
            capacity_exponent: 0.5,
        }
    }

    #[test]
    fn a_full_health_part_keeps_its_thrust() {
        assert_eq!(damage_scale(100.0, 100.0), 1.0);
    }

    #[test]
    fn a_dead_part_keeps_half() {
        assert_eq!(damage_scale(0.0, 100.0), 0.5);
    }

    #[test]
    fn half_health_is_three_quarters() {
        assert_eq!(damage_scale(50.0, 100.0), 0.75);
    }

    #[test]
    fn missing_health_data_does_not_crash() {
        assert_eq!(damage_scale(0.0, 0.0), 1.0);
        assert_eq!(damage_scale(f32::NAN, 100.0), 1.0);
    }

    #[test]
    fn the_declared_battle_twr_stays_above_one() {
        // The squad list drops a ship whose battle TWR (`+0x1604`) is zero. The hook adds twice the
        // map bank to each battle bank, so the battle TWR is twice the map TWR.
        for kmh in [30.0, 50.0, 70.0] {
            let bank = bank_thrust_for(kmh, MASS, GRAVITY);
            let battle_twr = 4.0 * bank / (MASS * GRAVITY);

            assert!(battle_twr > 1.0, "{kmh} km/h -> {battle_twr}");
        }
    }

    #[test]
    fn the_range_estimate_matches_a_measured_walker() {
        // 2 500 km at 70 km/h with a fuel need of 1.95, measured in play.
        let range = range_km(1.95, 70.0);

        assert!((range - 2506.0).abs() < 5.0, "{range}");
    }

    #[test]
    fn a_slow_walk_is_more_efficient_in_the_stock_formula() {
        // 35 km/h is below the 25 m/s taper, so the same need carries further.
        assert!(range_km(1.95, 35.0) > range_km(1.95, 70.0));
    }

    #[test]
    fn the_slowest_leg_sets_the_ceiling() {
        // 4 heavy legs and 1 fast pair: the heavy legs limit the walk.
        let walker = inputs(vec![
            leg(30.0, 5000.0),
            leg(30.0, 5000.0),
            leg(70.0, 400.0),
            leg(70.0, 400.0),
        ]);
        let output = solve(&walker).unwrap();

        assert_eq!(output.ceiling_kmh, 30.0);
        assert_eq!(output.speed_kmh, 30.0);
    }

    #[test]
    fn a_real_walker_ship_reaches_its_ceiling() {
        // `Ships/walkersmall.seria`: mass 802 883, four fast parts (400 each), gyro present.
        let mut walker = inputs(vec![
            leg(70.0, 400.0),
            leg(70.0, 400.0),
            leg(70.0, 400.0),
            leg(70.0, 400.0),
        ]);
        walker.mass = 802_883.0;
        let output = solve(&walker).unwrap();

        assert!((output.ratio - 2.49).abs() < 0.02, "{}", output.ratio);
        assert_eq!(output.speed_kmh, 70.0);
    }

    #[test]
    fn a_leg_pair_counts_both_parts() {
        // A thigh and a calf are two parts, so a pair is 800 force at 400 each.
        let walker = inputs(vec![leg(70.0, 400.0), leg(70.0, 400.0)]);
        let output = solve(&walker).unwrap();

        assert_eq!(output.force, FAST_PAIR);
        assert_eq!(output.ratio, 1.0);
        assert_eq!(output.speed_kmh, 70.0);
    }

    #[test]
    fn one_leg_is_not_enough() {
        let walker = inputs(vec![leg(70.0, 400.0)]);
        let output = solve(&walker).unwrap();

        assert!((output.ratio - 0.5).abs() < 0.01, "{}", output.ratio);
        assert!(
            (output.speed_kmh - 49.5).abs() < 0.2,
            "{}",
            output.speed_kmh
        );
    }

    #[test]
    fn a_heavy_ship_with_fast_legs_is_capacity_limited() {
        let mut walker = inputs(vec![leg(70.0, 400.0), leg(70.0, 400.0)]);
        walker.mass = 4_000_000.0;
        let output = solve(&walker).unwrap();

        // 800 force against 3 200 demand: 0.25, sqrt = 0.5.
        assert!(
            (output.speed_kmh - 35.0).abs() < 0.2,
            "{}",
            output.speed_kmh
        );
    }

    #[test]
    fn the_exponent_shapes_the_shortfall() {
        let mut walker = inputs(vec![leg(70.0, 400.0)]);
        walker.capacity_exponent = 1.0;
        let output = solve(&walker).unwrap();

        // 400 force against 800 demand: 0.5, linear.
        assert!(
            (output.speed_kmh - 35.0).abs() < 0.2,
            "{}",
            output.speed_kmh
        );
    }

    #[test]
    fn a_ship_without_legs_is_not_a_walker() {
        assert!(solve(&inputs(Vec::new())).is_none());
    }

    #[test]
    fn a_ship_without_mass_is_not_a_walker() {
        let mut walker = inputs(vec![leg(50.0, 2500.0)]);
        walker.mass = 0.0;

        assert!(solve(&walker).is_none());
    }

    #[test]
    fn an_undeclared_top_speed_stops_the_walk() {
        let walker = inputs(vec![leg(0.0, 2500.0)]);
        let output = solve(&walker).unwrap();

        assert_eq!(output.speed_kmh, 0.0);
        assert_eq!(output.bank_thrust, 0.0);
    }

    #[test]
    fn the_thrust_round_trips_through_the_stock_formula() {
        for kmh in [30.0, 50.0, 70.0] {
            let bank = bank_thrust_for(kmh, MASS, GRAVITY);
            let twr = 2.0 * bank / (MASS * GRAVITY);

            assert!((speed_kmh_from_twr(twr) - kmh).abs() < 0.01, "{kmh} km/h");
        }
    }

    #[test]
    fn zero_speed_means_zero_thrust() {
        assert_eq!(bank_thrust_for(0.0, MASS, GRAVITY), 0.0);
        assert_eq!(bank_thrust_for(50.0, 0.0, GRAVITY), 0.0);
    }

    #[test]
    fn the_documented_ceilings_are_the_stock_curve() {
        for (twr, kmh) in [(1.1512, 70.0), (1.0772, 50.0), (1.0278, 30.0)] {
            let speed = speed_kmh_from_twr(twr);
            assert!((speed - kmh).abs() < 0.1, "{twr} -> {speed} km/h");
        }
    }

    #[test]
    fn a_missing_dependency_slows_the_leg_and_weakens_it() {
        let leg = leg_facts(70.0, 3200.0, 3.0, 1.0, false, 0.5, 0.5, 2.0);

        assert_eq!(leg.top_speed_kmh, 35.0);
        assert_eq!(leg.capacity, 1600.0);
        assert_eq!(leg.fuel_extra, 3.0);
    }

    #[test]
    fn a_present_dependency_changes_nothing() {
        let leg = leg_facts(70.0, 3200.0, 3.0, 1.0, true, 0.5, 0.5, 2.0);

        assert_eq!(leg.top_speed_kmh, 70.0);
        assert_eq!(leg.capacity, 3200.0);
        assert_eq!(leg.fuel_extra, 0.0);
    }

    #[test]
    fn damage_scales_capacity() {
        let leg = leg_facts(70.0, 3200.0, 3.0, 0.75, true, 1.0, 1.0, 1.0);

        assert_eq!(leg.capacity, 2400.0);
    }

    #[test]
    fn the_solver_adds_the_fuel_penalties() {
        let mut walker = inputs(vec![leg(50.0, 2500.0), leg(50.0, 2500.0)]);
        walker.legs[0].fuel_extra = 1.5;
        walker.legs[1].fuel_extra = 2.5;

        assert_eq!(solve(&walker).unwrap().fuel_extra, 4.0);
    }

    #[test]
    fn fuel_is_only_added_when_the_dependency_is_missing() {
        assert_eq!(fuel_extra(3.0, true, 2.0), 0.0);
        assert_eq!(fuel_extra(3.0, false, 2.0), 3.0);
        assert_eq!(fuel_extra(3.0, false, 1.0), 0.0);
        assert_eq!(fuel_extra(0.0, false, 2.0), 0.0);
    }

    #[test]
    fn part_names_match_without_case() {
        assert!(matches("MDL_WALKER_GYRO", "mdl_walker_gyro"));
        assert!(!matches("MDL_WALKER_GYRO", "MDL_WALKER_GYRO_2"));
        assert!(!matches("MDL_WALKER_GYRO", ""));
    }
}
