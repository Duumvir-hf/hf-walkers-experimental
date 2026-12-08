# AGENTS.md — read this before touching the walker

This repository is `hf_walkers`, a Rust mod that gives HighFleet a walkable legged ship.
It is worked on iteratively: a hypothesis is coded, compiled, installed into a **test game install**, played,
and the resulting log decides whether the hypothesis was right.
You cannot play the game. The maintainer plays it and pastes the log or its findings.
So every change you ship must come with **what to look for in the next log**.

## Where the state lives

`docs/PHASE4-GAIT.md` is the design log and the authority.
It is chronological; **read its last four or five sections first** (`###` headings, newest at the bottom),
then go back only if you need the history of a specific decision.
`README.md` is the player-facing page (config keys, data-file recipe).
`docs/DESIGN.md` carries the engine findings that do not depend on the gait.

The `###` sections at the end of `PHASE4-GAIT.md` each describe one play check:
what was seen, what the log proved, what was changed, and what the next check has to answer.
Every claim in there is backed by a line from a `Highfleetcracked_*.log`.

## Hard rules

* **The hull moves through the legs only.** The only hull writes allowed are the battle spawn placement
  and the stance foot pin. No hull teleport, no hull force, no hull velocity write.
  If you "fix" walking by pushing the frame body, it is not this mod.
* **Never read or write the real game install.** All testing happens in a throwaway copy of the game
  (`163 Highfleet`). File/asset questions are answered from that copy or from the docs.
* `cargo fmt` and `cargo test` before every build. Tests are pure functions; the engine work is not unit-testable.
* The DLL in `release/Modloader/mods/` is tracked. Rebuild it with the source and commit both.
* No version bumps and no `CHANGELOG.md` in a feature commit; releases are cut deliberately.
* The modloader reports the executable version as `Unknown` for the test build, so a `version()` gate must stay
  advisory — never refuse to install because of it.

## What the mod is made of

| file | what it owns |
|---|---|
| `src/walk.rs` | the trot: cycle clock, phases, plants, the stance stroke, the height/pitch hold, the frame log |
| `src/gait.rs` | the engine layer: two-link IK, motor/strut driving, body and joint reads, `ground_under` |
| `src/terrain.rs` | `flat_ground` (the generator hook) and `surface_at` (the walkable surface, from the bricks) |
| `src/battle.rs` | the battle spawn hook, `deploy_legs`, joint/part helpers, the body walk |
| `src/designation.rs` | the editor `TAB` leg roles (`m_logic_i1`) |
| `src/overlay.rs` | the debug markers and the ground rectangles, drawn from the battle HUD |
| `src/legs.rs` | map-side walker stats and fuel (not the gait) |
| `src/config.rs` | serde config, defaults and validation (unknown keys reject the whole file) |
| `src/sweep.rs`, `src/motion.rs`, `src/sound.rs`, `src/warning.rs`, `src/patches.rs` | diagnostics, probe motion, sounds, the mixed-fleet warning, patch plumbing |

## How the gait actually works (the mental model you need)

The gait never tells a joint an angle. Each frame it gives a leg a **foot point in world space**, solves the
two-link IK, and drives the two revolute motors by the angle error (a PD: `servo_gain` on the error,
`servo_damping` on the joint speed, capped at `servo_speed` rad/s).

A **stance** leg holds its plant and slides its foot wish **backwards** along the walk direction.
The foot is pinned to the plant every frame, so the leg cannot satisfy the wish by moving the foot:
the hull is what moves. That slide is the stroke, and it is the only thing that propels the ship.
A **swing** leg follows an eased arc from the old plant to the new one with `lift` units of clearance.

Two holds keep the hull's pose, both through the same foot wishes:

* **height**: the hull's gap above the ground under it, against the gap it had when the trot armed;
* **pitch**: the hull's angle delta since arming (so the terrain's own tilt is kept, never flattened).

A wish **above** the plant shortens the leg and pulls the hull toward that foot (down);
a wish **below** it lengthens the leg and pushes the hull away (up).
Both holds are zero at the arming pose, which is the deployed stance on that slope.

The stroke is a **rate** in game units per second, scaled with the leg's reach, and it advances only while the
cycle clock advances (a key held). It resets when the leg lifts. One stance advances the hull one
`stance_pull`.

## The play loop

1. Change the code and/or the installed config; `cargo test`; `cargo build --release`.
2. Copy `hf_walkers.dll` into the test install's `Modloader/mods/` (and `release/Modloader/mods/`), commit both.
3. Tell the maintainer exactly what to do in game and what to look for in the next log.
4. Read `Modloader/logs/Highfleetcracked_<date>.log` (the modloader keeps one per launch, and it is huge).

The frame line is the whole instrument; it is written every `gait.log_interval` seconds:

```text
trot 4.2 s walking dir -1: | 0 stance back-left hip (x, y) a1 <deg> a2 <deg> j1 <deg> j2 <deg>
  aim <deg>/<deg> foot (x, y) v (vx, vy) -> (tx, ty) err <u> clr <u>;
  thigh <raw>-><clamped> calf <raw>-><clamped> hull <delta deg> reach <ratio> [CLAMP]
  | 1 swing 0.62 ... | 2 idle | 3 idle
  | hull (x, y) v (vx, vy) angle <deg> pitch <deg> rise <u> ground <y> moved <x>
```

* `a1`/`a2` — where the leg **is** (world thigh/calf angles); `aim` — where the servo is told to put it.
  If `aim` moves and `a1` does not, the motor is not moving the leg (torque, limits, or a soft strut).
* `foot` vs `->` — the real foot point against the wish; `err` is the distance between them.
  On a stance the stroke makes `err` grow to about `stance_pull` by the end of the stance by design.
* `clr` — the ground minus the foot's y (`0` = touching).
* `thigh`/`calf` `raw->clamped` — the movement cone biting. A constantly clipped value names the limit.
* `passive (<reason>)` — the leg is not driven: the plant is off the terrain or out of reach.
* `reach` — `distance(hip, wish) / (l1 + l2)`; above 1.0 the target is out of reach.
* `CLAMP` — the foot was snapped onto the surface this frame (`foot_capture`).
* hull tail: `pitch` and `rise` are the hold's two errors (see above), `moved` is x since arming.
* Other lines: the one-time setup line per leg (`plant`, `hip N above the ground`, `reach`),
  `landed N short` (the servo lagged the swing; the stance takes the foot where it landed),
  `trot armed` (every value the run uses), `trot standing down: <reason>` (`the hull tipped past the
  limit`, `the scene replaced the legs`, `the plants are in a different scene`).

## Engine facts worth not rediscovering

Steam 1.163, image base `0x140000000`.

| what | where |
|---|---|
| `Body+0x178` | the part's b2 body (`0` = mounted, no body of its own) |
| `Body+0x1b8` | mesh; `+0x48` vertex array (x, y floats), `+0x50` count, part-local |
| `Body+0x210/+0x214`, `+0x218/+0x21c` | mesh bbox centre, W/H; the collision fixture is `±W/2, ±H/2` about the body origin |
| `Body+0x1f0`, `+0x8d8` | collision layer, stage; ground bricks are layer `0x1f`, stage `0x2a` |
| the hull's world position | the frame part's own b2 position (`Body_GetWorldPos`, vtable `+0xe8`), not `Creature+0x128` |
| `Joint`: `+0xd0` type (0 strut, 1 revolute), `+0xc8` b2, `+0xf4` angleEnable, `+0xf8` angleRef, `+0xfc/+0x100` min/max, `+0x104/+0x108/+0x10c` motor, `+0x110` `m_cw` | joint layout |
| b2 revolute: `+0xac` enableLimit, `+0xb0` ref, `+0xb4/+0xb8` lower/upper | live solver fields |
| b2 body: `+0xc` xf.p, `+0x38` sweep.a, `+0x40/+0x44` linear velocity, `+0x48` angular | |
| `Joint_UpdateDistance 0x140192f50`, `Joint_SetMotor 0x1401949d0`, `b2RevoluteJoint_GetJointAngle 0x14031c200` | joint calls |
| `Landscape_GroundHeightAt 0x1402ee0c0` | the generator polyline (NOT the walkable surface) |
| `Gfx_DrawWorldLine 0x140248ba0`, `BattleHud_DrawCombatMarkers 0x14029c5c0` (7 bytes, continuation `+7`) | the overlay |
| `generateCityLandscape 0x1402eeb90`, `LVL_LANDSCAPE_L1 0x1403c2b70`, `LVL_LANDSCAPE_HILL 0x147fc6fa0` | the flat-ground hook |
| battle spawn hook `0x1401bcded`, physics hook `0x14028639b` | where the mod runs |

The game clock for gameplay timers is `HGE 0x143a119e0` `+0xd68` (`mem::game_clock`); never wall-clock.
A part with `Body+0x178 == 0` is mounted and has no body; only parts whose master is `GlobalNode_` own one
(engines, guns, legs, debris), which is why the debug mesh walk goes through the master chain.

## Traps that cost real builds (read before you "simplify" anything)

1. **The pin is the actuator.** `pin_foot` teleports the calf so the foot sits on the plant; box2d's position
   correction then drags the hull. The hull therefore follows the *wish*, not the leg's torque, and a wish it
   cannot reach reels it at arbitrary speed (measured 10-14 u/s against a 5 u/s gait).
   That is why a stance takes the foot where it landed (`landed_plant`) and why the stroke is a rate.
2. **A stiff strut plus a per-frame length update winches the hull up.** A driven leg must be soft
   (`gait.strut_hz`, vanilla's 1 Hz while a leg moves).
3. **The deployed pose stands on the revolute limits.** Clearing them for a leg the gait does not drive makes
   the ship sag onto its belly; only driven legs may keep them cleared.
4. **`Frame_GetOrientedSize` is not an oriented AABB** (it swaps W/H only near 90°). The foot point is the
   middle of the calf's **distal bbox edge** (`Ik.foot_shift`), used by the IK, the pin, the clamp and the log.
5. **`Landscape_GroundHeightAt` is not the walkable ground.** The bricks' top faces are 13.7-18.7 units above
   it and vary per brick; `terrain::surface_at` reads them, and the polyline is only a fallback.
6. **y points down.** A wish above the plant lowers the hull; a wish below it raises it. `rise` is
   `gap_now - gap_at_arming` (positive = higher); `pitch` is the angle delta since arming.
   Getting either sign backwards produces a runaway, not a wobble.
7. **A plant computed from the hip at the swing start lands under the hip**, because the hull moves during the
   swing. Add the swing's share of the cycle (`1 - duty`) or the stroke pulls mostly upward.
8. **Distances scale with the leg** (`reach / 24`): stride, plant, stroke. Without it the same config walks the
   small and the huge rig at different speeds.
9. **`servo_speed` must cover the swing's peak joint rate**, or the foot lands short every step and the stance
   starts with no reach.
10. **A stance that is driven toward an unreachable or airborne plant throws the hull.** That is why a leg
    goes `passive` instead: no motors, no pin, no stroke.

## The one remaining problem: it is too slow (2026-12-08)

The gait works and the ship walks, but the speed is roughly **half of what the config asks for**, in every
configuration tried. This is now the whole remaining problem.

Measured, on logs that were otherwise clean:

| commanded | delivered | ratio |
|---|---|---|
| 3.33 u/s (`stance_pull 5.5`, period 3) | 2.09 u/s | 63 % |
| 5.0 u/s (`stance_pull 5.5`, period 2) | 3.0-3.9 u/s | ~70 % |
| 10 u/s (`stance_pull 23`, period 3) | 3.17 u/s | 32 % |
| 4.75 u/s (`stride 19`, period 4, `stance_pull 10.5`) | unmeasured | - |

The ratio is a **constant fraction**, not a constant deficit, which is the single most useful clue: it rules
out "the hull is too heavy to go faster" and points at something taking a share of every stroke.

### Every suspicion of the cause of the slow speed

Ordered by how much evidence supports each. **All of them are unproven**; several are mutually exclusive.

1. **The pin loses the foot at speed.** Measured on the `stance_pull 23` log: during a stance the foot advances
   0.81 of what the hip does, so most of the stroke drags the foot instead of the hull. At the low stroke the
   foot was nailed (3.2 units of drift over 59 s) and the hull was *slower*. The delivered speed plateaus at
   ~3.2 u/s across every configuration, which is what a holding limit looks like.
2. **`drifted_plant` hides (1) by moving the goalposts.** It re-anchors the plant onto the foot whenever the
   foot is more than `foot_capture` from it, and every re-anchor sets the stroke's `slide` back to 0, so the
   stroke restarts from the slipped position. The design notes say this repair is for a foot that slid
   *behind* its anchor; the code never checks which way it slid. It is also logged once per leg, so the log
   cannot show how often it happens. **Do not add the direction check before the pin can hold**: it would
   turn the slip into a dead stop (no anchor, no stroke).
3. **Only one pair's stroke reaches the hull.** Over 59 s the hull advanced 6.3 units per cycle where the two
   stances ask 11 (2 x 5.5). The pairs are half a cycle apart with `duty 0.55`, so they overlap for 0.05 of a
   cycle - almost never two legs driving at once. A higher `duty` is untested.
4. **The stroke is larger than the leg can sweep.** Above `stance_pull` ~12 the wish goes past the leg's length
   (`reach` 1.0-1.6 in the frame log) and the extra stroke is simply not reachable. That is why raising
   `stance_pull` from 7.7 to 23 bought only +50 %.
5. **The plants are planned to 90 % of reach, not to the leg's length.** `PLANT_MARGIN` 0.90 leaves ~4 units per
   side unused on purpose (room for the holds). It caps the stride, and therefore the sweep, at 12.4 units
   when the leg can physically do 16.3.
6. **The hull arms too high, which shrinks that room further.** `spawn_clearance` is measured from the hull's
   lowest point, not from the legs, so the hips land at 0.79-0.90 of the leg's reach; every unit of height
   costs ~1.2 units of horizontal room. The temporary `ARM_EXTENSION` clamp corrects this to 0.74 by moving
   the hull, which is why the clamp looks like it works.
7. **The arming ignores the ground's tilt.** The hull is placed level, so on sloping ground one pair is always
   at its extreme (0.90 against 0.68 measured) and only that pair limits the stride in one direction. This is
   also why A and D behave differently.
8. **The struts are the transmission.** `strut_hz` 1.0 lets the stroke leak into the leg's spring (the foot
   rides with the hull, 0.81); 6.0 transmits it but the per-frame strut length servo hoists the hull until it
   leaves its legs' reach. The usable band looks narrow and is only three points wide so far (1 / 3 / 6).
9. **The holds share the same wish as the stroke.** The height and pitch corrections are added to the stance
   wish, so part of every stroke's displacement is spent holding the hull up or down rather than moving it.
   Untested: run with `height_gain 0` and `pitch_gain 0` on flat ground and see whether the speed rises.
10. **Cleared, do not re-investigate:** joint power and speed (`torque_scale` 12 with `servo_speed` 4 changed
    nothing and threw the hull), and the stroke pausing because a foot left its anchor (`on_anchor` was true on
    100 % of stance frames in the log it was checked on, and the feet were within 0.5 units of the ground).

### Edge cases that are still undiagnosed

Sporadically the ship **tilts or jumps** instead of walking, and the visible behaviour does not identify the
cause - in every case investigated so far the log *did* show it, but only in numbers that took a specific
comparison to read (the `foot/hip` ratio, `reach` over 1.0, `rise` climbing with `pitch`, plants behind their
hips). So:

* The current diagnostics are **not enough to catch these on sight**. When one happens, the useful additions
  would be: log every `drifted_plant` re-anchor (not once per leg), log the pin's per-frame correction and the
  residual it could not take, and log the plant-to-foot distance at every stance transition.
* Known triggers already found and guarded: plants that hang above the terrain; a landing behind the hip; a
  landing folded under the hip; arming a hull that is still moving; the hull climbing out of its legs' reach
  (this one stands the trot down instead of letting it tumble).
* Known *un*guarded trigger: re-arming while the hull is in the air or inverted. It is rare because the
  `at_rest` gate needs a stationary hull, but a hull that has tipped and come to rest can still arm with its
  feet in the air.

## Flat ground is on, and it matters

The installed config has **`flat_ground: true`**, so every play test so far has been on **generated flat
ground**: `terrain.rs` hooks `generateCityLandscape` and zeroes the two noise amplitudes
(`LVL_LANDSCAPE_L1` noise and `LVL_LANDSCAPE_HILL` cosine hills).

That does not mean the ground is smooth. The walkable surface is the **brick** layer, and its top faces vary
by up to several units per brick, which is why the logs show `ground` values drifting by 5-7 units across a
walk and why the user reports "a slight corner of the terrain mesh". Every plant, `reach` and arming
measurement in this file includes that brick variation.

Turn it off and the battle keeps the game's own hills (hundreds of units of amplitude). The gait has never
been tested on them, and the `PLANT_MARGIN`, `stance_grip_gap` and arming-height reasoning above will not hold
there: expect plant searches to fail far more often and the hull to arm at extreme extensions.

## Where the work stands

**The walking logic is *probably* finished - `probably` is the load-bearing word (user, 2026-12-08).**
It walks, holds its height and its terrain tilt, keeps its feet planted, and no longer folds, hangs or
somersaults, and every recent failure has been a tuning value rather than a missing mechanism.
That is a judgement from the play checks so far, not a proof: the pin still loses at speed and the arming
still ignores the ground's tilt (see the open items), so do not treat the behaviour as settled.

The last play check (2026-12-08 12:11 config) reported the ship walking well, no standing down, and a small
upward hop at each plant; `foot_capture` was cut 3.5 -> 1.5 for that and has not been played yet.

The tuned values that produced the current behaviour (installed play config, not the shipped template):

| key | value | why |
|---|---|---|
| `stride` / `period` / `stance_pull` | 19 / 4.0 s / 10.5 | a big, slow sweep; plants at the physical reach (16.2 of 16.3) |
| `strut_hz` | 3.0 | 1.0 lets the stroke leak into the spring, 6.0 hoists the hull out of its legs |
| `height_gain` / `height_rate_gain` | 0.6 / 3.0 | the D term is what stops the per-step bounce |
| `foot_capture` | 1.5 | caps the plant snap, which lifts the hull through the fixed leg length |
| `torque_scale` / `servo_speed` | 4.0 / 2.0 | *proven* not to be the limit: 12 / 4 changed nothing and threw the hull |
| `spawn_clearance` | 6.5 | arms near 0.74 of the legs; the floating clamp catches the rest |
| `stance_pull` above ~12 | — | the wish goes past the leg's length (`reach` 1.0-1.6) and the stroke is wasted |

What is left, now that speed has its own section above:

1. **Fix the speed** - see *The one remaining problem* above, which lists every suspicion in evidence order.
   The two code-level candidates are the pin (it loses the foot at ~3.2 u/s) and the plant margin / arming
   height that keep the stride short.
2. **Place and tilt the arming pose from the legs' geometry.** The hull is placed level from
   `spawn_clearance`, so on uneven ground one pair always arms near its extremes (0.90 against 0.68) and A and
   D behave differently. `ARM_EXTENSION` (0.74) is the temporary clamp, and it teleports the hull by up to 6.7
   units when a re-arm catches the hull high - that teleport is one of the "ship freaks out" reports.
3. **Ramp the capture snap** instead of teleporting the foot onto the surface: the hull follows through the
   fixed leg length, which is the small upward hop at every plant that `foot_capture 1.5` only blunts.
4. Replace the teleport pin with a real b2 distance joint to the ground. This is the intended end state and it
   subsumes items 1 and 3.
5. The far pair (`m_z` render offset), claw/clawed support, and the gear gate / damage fallback / release for
   a finished feature.

Set `verbose_logging: true` and `gait.draw_targets: true` while iterating; both are off in the shipped config.
