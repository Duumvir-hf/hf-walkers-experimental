# hf_walkers

Walker legs drive the strategic-map speed of a HighFleet ship.
A leg contributes a top speed and a load capacity, and the game's own formula is made to show the
walk the ship can actually manage.
In battle a walker is a ground unit: it spawns on the terrain with its legs deployed and stands there.
It has no in-battle thrust, so it cannot fly.

Steam 1.163 only.
Requires the logdot Modloader.

## Install

Copy the contents of `release/` into the game folder.
The modloader creates `Modloader/config/walkers.json` from the shipped copy on first start.

## The model

**Only a ship with no engine parts is a walker.**
A ship with any part in the engine category (`m_category` bit `0x100`) keeps vanilla behaviour and its
legs stay ordinary landing gear.

A walker's speed is the slower of two things:

1. **Top speed.** Every leg type declares one in `walkers.json` (km/h).
   The ship walks no faster than its **slowest** leg, so four heavy legs plus one fast pair still walk
   at the heavy pace, and a mixed design is limited by its slowest legs.
2. **Capacity.** Every leg type carries weight.
   One point of `m_mdl_leg_force` carries `mass_per_leg_force` of ship mass at that top speed (the
   default `5000` is five tonnes per point), and a ship heavier than its legs allow walks slower:

   ```text
   ratio = sum(m_mdl_leg_force * damage) / (mass / mass_per_leg_force)
   speed = top_speed * min(1, ratio) ^ capacity_exponent
   ```

Damage counts: a leg contributes `0.5 + 0.5 * health/maxHealth` of its force, so a shot-up walker
slows down by itself.

The result is written back as the map thrust the stock formula expects
(`speed = 50 * sqrt(TWR - 1)` m/s, `TWR = thrust / (mass * 9.82)`), so the ship card, the fleet speed,
the range arcs and the AI all keep reading vanilla numbers.

## Config

`Modloader/config/walkers.json`

```json
{
  "verbose_logging": false,
  "start_sound": "engine_ignit_int",
  "start_sound_volume": 100.0,
  "walk_sound": "gear_loop",
  "walk_sound_pitch": 1.0,
  "walk_sound_volume": 1.0,
  "walk_cycle_sound": "",
  "walk_cycle_seconds": 1.0,
  "walk_cycle_min_throttle": 0.01,
  "walk_cycle_volume": 100.0,
  "fuel_burn": true,
  "battle_engines": [],
  "spawn_clearance": 10.0,
  "deploy_gear_on_spawn": true,
  "free_leg_limits": true,
  "mixed_fleet_warning": "MIXED ALTITUDE FLEET IMMOBILE - PLEASE SPLIT FLEET",
  "mass_per_leg_force": 1250.0,
  "capacity_exponent": 0.5,
  "designation_key": "TAB",
  "legs": {
    "MDL_LEG_WALKER_FAST": {
      "top_speed_kmh": 70.0,
      "dependency": {
        "part": "MDL_WALKER_GYRO",
        "top_speed_multiplier": 0.5,
        "capacity_multiplier": 0.5,
        "fuel_multiplier": 0.45
      }
    },
    "MDL_LEG_WALKER_HEAVY": { "top_speed_kmh": 30.0 }
  }
}
```

* `verbose_logging` prints one line per walker and period with its top speed, its leg force against
  the force it needs, the ratio and the speed it walks at.
* `start_sound` is the sample played once when a walker fleet is ordered to move (any name from
  `Media/Snd/sound.res`); an empty string plays nothing, `start_sound_volume` is on vanilla's `0..100`
  scale.
* `walk_sound` is the sample a walker fleet's ambient map loop plays instead of the vanilla turbine
  (any name from `Media/Snd/sound.res`); an empty string keeps the turbine.
* `walk_sound_pitch` is that loop's pitch. Vanilla drives the ambient pitch from the fleet's speed and
  pins a grounded fleet at `0.1` (a ten times slowed, barely audible rumble), so walkers use this value
  instead; `1.0` plays the sample at its own rate.
* `walk_sound_volume` multiplies that loop's base volume (`1.0` is vanilla's level, `2.0` is twice as
  loud).
* `walk_cycle_sound` is a second, repeating sample: the footstep/leg cycle played over the loop while
  the fleet actually walks (any name from `Media/Snd/sound.res`).
  An empty string turns it off.
* `walk_cycle_seconds` is the delay between two cycle sounds at full throttle (`1.0` s).
  The delay is divided by the map throttle and by 2 while the map's speed-up key is held, so the
  footsteps stay in step with the walk.
* `walk_cycle_min_throttle` is the smallest divisor, so a fleet crawling at a hair of throttle
  repeats slowly instead of never: `1.0 / 0.01` is a 100 s gap.
* `walk_cycle_volume` is the cycle's volume on vanilla's `0..100` scale (`100` is the ignition's).
* `fuel_burn` makes a walking fleet burn map fuel exactly like a flying fleet at the same speed.
  `false` keeps the stock behaviour, where a grounded fleet never burns; see *Fuel* below.
* `battle_engines` lists engine parts that must not make a walker a flyer (see *In battle*).
  Part names, case-insensitive; an empty list lets any engine ground the ship.
* `spawn_clearance` is how far above the terrain a walker's lowest point is placed when it spawns in
  a battle, in world units (`10.0` is ten metres).
* `deploy_gear_on_spawn` puts the legs down at that spawn instead of folding them.
  `false` keeps vanilla's airborne spawn, where the ship falls with its gear up.
* `free_leg_limits` removes the angular limit from every walker leg's hip and knee at that spawn,
  so a gait can swing a joint past the design's deploy/retract ends.
  The limit values stay in the design; the vanilla gear snap still uses them to find the deployed pose.
* `mixed_fleet_warning` is the sentence drawn over a fleet that mixes walkers and flyers.
  It is visual only, single line, ASCII; an empty string turns the warning off.
* `mass_per_leg_force` sets how much weight a leg force point carries.
  At `1250` a 1 000 000-mass hull needs 800 force, so one fast leg pair (`MDL_LEG_WALKER_FAST` is 400
  a part, and a leg is a thigh plus a calf) already carries it at full speed.
  Raise it to make walkers harder to load, lower it to make legs stronger.
* `capacity_exponent` shapes the shortfall: `0.5` (default) is forgiving, `1.0` is linear, above
  `1.0` is harsh.
* `designation_key` is the key that cycles a held leg's designation in the editor (`TAB` by default;
  a letter, a digit, `F1`..`F12` or a name such as `Tab`, `Space` or `Backslash`).
* `legs` is the registry of walker legs, keyed by part name (case-insensitive).
  Only parts named here are affected.
* `top_speed_kmh` is that leg's top speed; it is required, so one table shows every walker's pace.
* `dependency` (optional) names a part the ship must carry.
  While it is missing, the leg contributes `top_speed_multiplier` of its top speed,
  `capacity_multiplier` of its leg force and `fuel_multiplier` times its fuel need.
  The two speed multipliers default to `1.0`.
* **`fuel_multiplier` works backwards on purpose.** The stock map range is
  `1000 x fuel need / min(1, speed/25)`, so it *grows* with the ship's fuel need and with a slower
  walk. The shipped values are therefore below `1` (`0.45` fast, `0.68` medium, `0.77` heavy), which
  makes the dependency-less walker's range about 10 % worse than with its part fitted.
  A value above `1` would give it *more* range instead.
* An unknown key, a negative or non-finite multiplier, or a non-positive `mass_per_leg_force`
  rejects the file and installs nothing.

## What a leg part needs in the data files

`Libraries/parts.seria`: the part keeps the vanilla leg logic id `400` and its usual leg joints.

A leg in the editor is **two parts**, a thigh and a calf joined at 90 degrees.
Both parts are counted, so one pair of `MDL_LEG_WALKER_FAST` (400 each) is 800 force.
Register the name of every leg part you want counted.

`Libraries/OL.seria`:

| Field | Meaning for a walker leg |
|---|---|
| `m_mdl_leg_force` | how much the leg carries; one point carries `mass_per_leg_force` mass units |
| `m_mdl_fuel_need` | the leg's strategic-map fuel need, exactly like an engine's |

The leg's top speed lives in `walkers.json`, not in `OL.seria`, because no vanilla Stats field means
"top speed" and `m_mdl_thrust_map` is the engine map thrust.

The fuel need is a **range, not a cost**: the map range grows with it, so the numbers are a ladder
across the leg types rather than one shared value.
For a four-part (two-pair) walker the shipped guidance is `FAST 3.1`, `MEDIUM 2.2`, `HEAVY 1.3` per
part, which is about 16 000 km with a fast pair; halve them for half the range.
A slow leg needs *less* per point because the range formula stretches a slow walk, so heavy legs do not
carry the same number as fast ones.

## Naming the legs in the editor (`TAB`)

The mod can find a thigh, its calf and their joints on its own, but it cannot tell which hip is front
or back, which of two coincident assemblies is the near copy, or (once a claw exists) which part is
the foot.
Press the designation key (default `TAB`) while a leg part is held in the shipyard editor and the
part takes one of these roles:

| Press | Designation |
|---|---|
| 1 | `THIGH_FRONT_RIGHT` |
| 2 | `THIGH_FRONT_LEFT` |
| 3 | `THIGH_BACK_RIGHT` |
| 4 | `THIGH_BACK_LEFT` |
| 5 | `CALF_FRONT_RIGHT` |
| 6 | `CALF_FRONT_LEFT` |
| 7 | `CALF_BACK_RIGHT` |
| 8 | `CALF_BACK_LEFT` |
| 9 | back to no designation |

Only parts with the leg logic id `400` respond, so `TAB` on a hull or a gun does nothing.
While a leg is held, its current designation is drawn in the bottom-left corner of the editor, with
the label on one line and the role under it.
The designation is stored in the part's own `m_logic_i1` (written as `m_logic_i1=` in the ship
file), so it is saved with the design and survives reloads.
The part's name stays its `parts.seria` prototype name on purpose: the game's ship conversion looks
every part up by name, and one name that is not in `parts.seria` aborts the whole design.
The key is `designation_key` in `walkers.json` (`TAB` by default).

The corner is what the trot phases: `FRONT_RIGHT` and `BACK_LEFT` walk together, `FRONT_LEFT` and
`BACK_RIGHT` half a cycle later.
The `THIGH`/`CALF` half names the segment, so both parts of one leg carry the same corner.

## Fuel

A walker is on the ground, and vanilla only burns fuel for a fleet that is in the air (or climbing to
it), so a grounded fleet never spends fuel.
That is why a data-only fuel need changes the range reading and nothing else: the number was applied,
but the burn path was never reached.
Since 0.7.0 the mod sends a **moving walker fleet** down the game's own flying burn path, so the fuel
falls while it walks and the fleet stops when it runs dry, exactly like a flyer.
The `fuel_burn` key turns that off if you want the old free walk.

The burn is the game's own rate: `dt x m_tele_fuel_burn` per frame, where the fleet's
`m_tele_fuel_burn` is `sum(max(fleet speed, 25 m/s) / ship speed x ship fuel need)` over its ships.
Walking below 25 m/s therefore costs the full rate, which is vanilla's "slow travel is inefficient"
rule.
A parked walker (throttle at 0, or arrived) burns nothing.

Do **not** give a leg the engine spasm codes `0x66`/`0x67`.
The game would then also treat it as an engine bank in battle.
Do **not** give a leg the engine category bit either, or the ship stops being a walker.

## Worked examples

With `mass_per_leg_force: 1250` and `capacity_exponent: 0.5`.
A leg is a thigh plus a calf, so one fast pair is 800 force and one heavy pair is 6 400 force:

| Ship | Legs | Top | Force vs needed | Walks at |
|---|---|---|---|---|
| `walkersmall` 802 883, 2 fast pairs | 1 600 vs 642 | 70 | 2.49 | 70 km/h |
| `walkersmall`, 1 fast pair | 800 vs 642 | 70 | 1.25 | 70 km/h |
| `walkersmall`, 1 fast part | 400 vs 642 | 70 | 0.62 | 55 km/h |
| 4 000 000 hull, 1 fast pair | 800 vs 3 200 | 70 | 0.25 | 35 km/h |
| 35 337 000 hull, 1 heavy pair | 6 400 vs 28 270 | 30 | 0.23 | 14 km/h |
| 35 337 000 hull, 8 heavy pairs | 51 200 vs 28 270 | 30 | 1.81 | 30 km/h |

Small legs are light, so they only reach their pace on a hull they can carry; heavy legs carry far
more but never beat 30 km/h, and mixing types is limited by the slowest leg.

## On the strategic map

A fleet that carries a walker **stays on the ground**.
Every order that a flying fleet would answer by climbing is answered with "stay down" instead:
the map order handler, the map-mode entry and the fleet's own route logic all end at the same
altitude need, and the mod clears it there, just before the game's climb/land state machine reads it.

Because the takeoff branch never runs for a walker, none of its side effects repeat either: no ignition
noise, no thrust-slider reset and no missile reset on every order.
That one change also gives the radar behaviour: the detection horizon is geometric, ~330 km per side
at 9 000 m and ~15 km at ground level, so a grounded walker sees a flying fleet at about 330 km and
another grounded one at about 30 km, with no radar code involved.

A mixed fleet walks too: one walker in the fleet grounds all of it.

**A fleet that mixes walkers and flying ships cannot move at all.**
It neither takes off nor walks, so it also spends no fuel and the flying ships it carries are simply
cargo: split the walkers out (the `SPLIT` order) and the walker fleet walks while the flyers fly.
A fleet that is walkers all the way down is the only one the mod moves.

While a fleet is mixed, the mod **draws a warning over its map marker** (text only: nothing is written
to the game, and orders are accepted exactly as before, they simply cannot move it).
The text is `mixed_fleet_warning` in the config; it blinks in the game's own warning yellow, drawn with
the same font and label calls the map's own labels use.

A grounded fleet is also *parked* in vanilla: the movement block is skipped when the altitude is 0,
and the travel speed is multiplied by the cube root of `altitude / 9000`, which is 0 on the ground.
Walker fleets therefore bypass that movement gate, and their travel speed is put back to
`slowest member speed x map throttle` after the stock store, so they walk at their normal pace and the
**map speed lever works**: it scales the walk from standing still to full pace.
Only an all-walker fleet is let through that gate; a mixed fleet keeps vanilla's landed behaviour.

## Sound

Ordering a walker fleet to move plays `start_sound` from the config on that frame, once.
Vanilla's ignition is what the mod replaces, so the key defaults to `engine_ignit_int` and the fleet
sounds like the rest of your map until you change it.
An empty `start_sound` silences the order.
The sound is per order (at most once a second), so ordering several times in a row repeats it.
That is deliberate: it is the fleet acknowledging the order, and the sample is yours to choose.

While a walker sits on the map, its ambient loop is `walk_sound` instead of the vanilla turbine.
The game keeps its own loop, its volume ramp and its pitch; only the sample name changes, so any name
from `Media/Snd/sound.res` works (`gear_loop` is the default, `servo_01`, `metall_01` or
`engine_rocket_03` are the other obvious candidates).
An empty `walk_sound` keeps the vanilla turbine.

A grounded fleet has no engine loop at all — that is the flying background an airship has and a walker
does not. The walking loop is what fills that gap.

The loop is the engine rumble; the **legs** are a separate sample, `walk_cycle_sound`.
It is a one-shot replayed while the fleet moves, and its gap is
`walk_cycle_seconds / (throttle x speed factor)`:

| Situation | Delay with the defaults |
|---|---|
| full throttle, time normal | 1 s |
| half throttle | 2 s |
| throttle at 0 (standing still) | no steps (the fleet is parked) |
| throttle at a hair, clamped to `0.01` | 100 s |
| full throttle while holding the map's speed-up key | 0.5 s |

Throttle is the map's own speed lever, the same one the walk speed uses; the speed-up key is the one
bound to "boost" in `Config.ini` (Shift by default), which is what speeds the map up.
Nothing plays while the fleet is parked, paused, or not the player's.
The first step of a walk comes one delay after the fleet starts moving, not on the starting frame.
The delay is counted from the moment a step starts, so a step longer than the delay overlaps the next
one on purpose; the gap never waits for the sample to finish.

## In battle

A walker arrives on the ground.
Every battle spawn places a walker's lowest point `spawn_clearance` units above the terrain under
its hull instead of leaving it in the air, and its landing gear is **already deployed**, so the ship
stands on its own legs from the first frame instead of falling with them folded.

Battle engines are what keeps that working when the design carries thrusters.
Ordinary engine parts make a ship a flyer and turn its legs into plain landing gear, which is exactly
what would happen to an "Armored Core" walker.
List those parts in `battle_engines` and the walker test ignores them: they add nothing to the
strategic-map speed (a walker's map thrust is written for it every frame), they do not ground the
fleet and they do not stop the ground spawn.

The key only changes how the mod *reads* the design; the parts themselves stay ordinary engines.

## Lift probe (diagnostic)

`lift_probe` lifts **one** leg and puts it back down, once per battle, and logs what the leg does.
It exists to measure the phase-4 gait, so it ships disabled.
`leg` picks the assembly, `lift_degrees` how far the hip turns (a negative value lowers it) and
`seconds` how long one stroke takes, `hold_seconds` how long the leg stays at the top, `torque_scale`
the motor torque and `strut_hz` the strut spring frequency while the leg moves (`0` keeps vanilla's,
`1.0` matches what the game uses for a leg in motion).
`log_interval` is the sample spacing.
Each sample reports the phase, the hip and knee angle, the foot and hull heights and the terrain
under the foot.
The lines start with `hf_walkers: lift probe`, and nothing else is touched: the hull is never moved
and no other joint is driven.

## Not in this build

* Battle mobility: a walker stands where it spawned.
  It has no in-battle thrust, so it cannot fly, and it cannot walk yet either.
* A per-leg walking loop or cycle: both are one sample for the whole fleet.

## The squad screen

The stock pre-combat squad list only keeps ships whose battle TWR (`+0x1604`) is non-zero, because
`Creature_HasTWRStat` uses it as a "can this ship fight" test.
A walker has no engines, so its battle TWR would be 0 and it would never appear on a card.
The mod therefore adds **twice the map thrust to each battle-thrust bank** (`+0x1664`, `+0x1668`)
before the game derives the battle TWR, so the ship carries a real battle TWR of `2 x map TWR`.
Nothing physical changes: in-battle force comes from `Engine_ApplyThrustForce`, which needs an engine
part.

## License

MIT, copyright (c) 2026 Duumvir-hf.
The engine findings in `docs/` are shared as notes, not as a library.
