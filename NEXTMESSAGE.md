# hf_walkers — the hull-tilt patch is BUILT, awaiting the play check (2026-12-08, after the 12:55 log)

**State: one build installed, not played. Read the last `###` of `docs/PHASE4-GAIT.md` (the authority)
first; this file is the resume note.** `AGENTS.md` is stale on purpose (the user says it is for other
people's LLMs).

## What was just built and installed

Branch `phase4-gait`. 146 tests (was 143). DLL `C83016CAE3E063A3B4401FC5D4C27722481C48B4DC6C4DB6F631245D52CBD3E0`
(618 496 B), in `release\Modloader\mods\` and `163 Highfleet\Modloader\mods\` **not yet committed**.

Four changes, all in `src/walk.rs` + one config key:

| # | change | why (evidence) |
|---|---|---|
| 1 | `pitch_reference: "terrain"` (default) / `"arming"` — the couple now measures the hull against the **line through its own feet at arming** (`feet_line_angle`, weighted LSQ over the plants), not against its arming angle | the spawn places the hull *level* from its lowest point, so on broken/sloped ground the arming is tilted (12:51 log: hips **44.7 vs 25.6** over the ground, one on a 47.5-unit leg = 0.94; the next arming **50.8 vs 25.1**, one pair `short by 3.3` and passive from frame 0). With the tilt as the reference the couple asks for nothing and the rear-up is only the stroke's |
| 2 | `stance_wish()` — the stance wish is clamped inside `REACH_MARGIN`(0.95); the **hold's y gets its length first**, the stroke gets the rest of the horizontal room | `reach 1.16` + `err 14.8` on a *stance* in the 12:51 log; the stroke is applied on top of a plant already at `PLANT_MARGIN`. An unreachable wish is not a command: the leg jams on its knee limit and the hold is spent asking for a length the leg does not have |
| 3 | arming fits **every** leg: `lower_hull_to_its_legs` keeps the mean at `ARM_EXTENSION` **and** lowers until the highest hip is inside `PLANT_MARGIN` | same arming logs |
| 4 | `lead_sink * leg_scale` | it is a distance; half-size on a 2x rig. `0` by default, nothing moves |

Logging (answers the handoff's diagnostic list in the existing frame line, no separate build):
frame tail gained **`tilt`** (raw angle since arming) beside `pitch` (the hold's error) and
**`couple`** = Σ `hold x (hip_x - hull_x)` over grounded stance legs (a non-cancelling sum = the hold
is *translating* the hull, which is "the ends fight and the hull climbs"); legs print **` REACH`** when
the wish had to be taken back; setup prints `trot hull armed at A deg, the feet stand on a B deg line:
the pitch hold keeps ...`; the arming line now reports `spread` and the highest hip, and the
`-> short by N` bug (a `{:.1}` applied to a `String`, printed `-> s`) is fixed.

## What the next log has to answer (in this order)

1. `trot hull armed at A ... feet stand on a B deg line`: A != B by more than ~2 deg means the spawn was
   tilted, and `pitch` should **start at that difference and shrink**. `pitch` drifting while `tilt`
   follows the terrain = the reference works.
2. `standing down: the hull tipped past the limit` gone? If the tilt still runs away, `couple` says why:
   near 0 with `pitch` growing = the stroke wins; ` REACH` on the high legs = the legs have no length
   left to give (then the lever is `stance_pull`/`stride`, not the gains).
3. ` REACH` on an ordinary stance = the stroke is over-driven for that rig (also the "it is slow" item:
   `stance_pull` 10.5 x scale 1.98 = 20.8 on top of plants at +-22 from the hip).

## Do not repeat

* `torque_scale` 10/12 and `servo_speed` 4: proven to buy lift, not speed (03:52 log).
* A half couple is **not** dropped when a pair is airborne: that end's leg is already not commanded
  (`passive`), so `max_rise` is the guard there. Considered and rejected this session.
* The 04:55 somersault was read as "the two holds fight at the back end" — with `max_rise` +
  `GROUND_LOST_LEGS` the hull now stands down instead.

## Next levers, in order

1. **`pitch_bias 0.10`** (config only, still 0) — the documented, never-tested lever for the *stroke's*
   steady rear-up: 5.7 deg nose-down into the walk. Now worth trying because the hold is no longer
   spent on an unreachable wish. Sign check: `hold = pitch_gain*(pitch - bias*direction)`, so **positive
   bias = nose down in the travel direction**, which opposes a leading-end rear-up on both keys.
2. `pitch_gain`/`pitch_rate_gain` (play 1.0/3.0) only after (1).
3. The real stride fix if ` REACH` is common: scale `stance_pull` down to what the leg sweeps
   (`sqrt((0.95 R)^2 - drop^2) - |plant_x - hip_x|`), or plan plants with the stroke reserved.
4. Arming: a **per-leg** placement (or a slow rotation) would remove the hard drop that change 3 can
   cause on a badly tilted arming (12:51: 8 units in one frame, logged as `spread`).

## Traps still true

* The pin is the actuator (`pin_foot` teleports the calf, box2d drags the hull); a wish it cannot reach
  reels the hull at whatever speed. That is why (2) exists.
* `y` points down; `pitch` positive = the `+x` end down. The user's key sign: **A = clockwise = pitch
  positive** (his edit to the handoff).
* Which pair he calls "leading" is **not** established: the 04:55 log (walking -x) lost the mod's
  **front (+x)** pair. Nothing in the new code depends on his labels — only `hip_x - hull_x` and the
  feet line — so this is not a blocker.
* Frame log, build/install and the test-install paths: unchanged from the previous handoff, plus
  `cargo fmt` before every build. Never the real Steam folder.
