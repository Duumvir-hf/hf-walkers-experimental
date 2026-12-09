# hf_walkers — patch #8 is BUILT, awaiting the play check (2026-12-09, after the 07:15 log)

**State: one build installed, not played. Read the last eight `###` of `docs/PHASE4-GAIT.md` (the
authority) first; this file is the resume note.** `AGENTS.md` is stale on purpose.

## User decisions this round

* **The G-force blackout stays ON** (his qol key). My attempt to switch it off was reverted; the file that
  broke it is explained below. Never edit another mod's config again without being asked.
* **Speed is settled**: "people are happy with walking being as fast as it is". No speed work, and
  `stride`/`stance_pull` are not to be raised again.
* *"querying the legs every frame"* is welcome if it kills the shake.

## The qol edit (my mistake, reverted)

`Set-Content -Encoding UTF8` (PowerShell 5.1) writes a **BOM**; qol's parser rejected the whole file, so
it silently fell back to its defaults (blackout `true`) and ignored every other key. `qol.json` is restored
byte for byte from `qol.json.before-walker-blackout` (sha256 `2064450B...39424C`). **Use the `edit`/`write`
tools, or `[System.IO.File]::WriteAllText` with `UTF8Encoding($false)`, never `Set-Content -Encoding UTF8`,
for any JSON the game reads.**

## What `peak` measured

67 frame lines of the big-leg rig: steady state **1-22 u/s** per-frame hull speed; the only >89 u/s events
are the arming/spawn teleports (141k and 44k u/s, `shift_creature` by 2060 and 1068 units in one frame).
So the hull is **not** moving fast enough to fill qol's overlay by displacement - the level needs >~89 u/s
against a 0.5/s decay.

## Patch #8

* **The idle clamp gets a brake** (`speed 0`, full torque) instead of `(0, 0)`: `IDLE_LOCK` is a +-2.9 deg
  window, so a heavy leg with *no torque* could rattle from stop to stop at the physics rate - "constantly
  shaking while supposed to be clamped".
* **The PD damping reads the bodies' angular velocities** (`body_angular_velocity` of thigh and calf)
  instead of differencing angles over `dt`, which divided the frame's quantisation by the frame's length.
* The frame tail now ends `peak N u/s dtmax S blackout L`, L read from `breathAcceleration_`
  (`0x1_43a1_1934`, the global qol's own module names). A hitch is the other way that level fills.

DLL `602F5F395A1C9731ADF684DD239C02DF2D32C2B26730E60B81CB2D3C54BFA389` (624 640 B), 147 tests, in
`release\Modloader\mods\` + `163 Highfleet\Modloader\mods\`. Shipped config unchanged; installed config
unchanged (stride 14, stance_pull 7.7, pitch_bias 0.1, release 0.25, terrain reference).

## What the next log has to answer

1. `blackout` while idling and while walking. High with `peak` in the tens and `dtmax` small = the overlay
   is held by something outside this mod's hull motion (next: read the value the game feeds it, i.e.
   `combatEvents`' hull speed). Low while the screen still darkens = what he sees is not that overlay and
   the symptom needs describing.
2. Standing trot: `j1`/`j2` frozen *and* `peak` small. If `peak` still spikes while clamped, the brake is
   not the whole story.
3. Ignore `peak` on the first frame line after an arming: that is the teleport.

## Open, in order

1. The blackout question above (patch #8's instrument).
2. Tilted arming (place the hull at the feet line) - offered, not implemented; the real fix for the
   146-unit `Seva_walker` hull (needs a 55-body rotation write at arming).
3. Wide-rig articulation (`spawn_clearance` down / gains down / longer legs).


## The blackout is qol's, not this mod's

`highfleet-qol`'s `enable_g_force_blackout` (was `true` in the installed `qol.json`, now switched to
`false`, backup `qol.json.before-walker-blackout`). qol's own docs describe the mechanic it scales: the
game adds `min(hull_speed²/800000, 0.02)` per frame against a 0.5/s decay - saturates at **126 u/s**,
accumulates above **~89 u/s** - from *the hull's distance moved since the previous frame / frame length*.
So it is a per-frame velocity spike, not sustained motion. **`PIN_MAX_STEP` was 1.0 = exactly 100 u/s at
100 fps**, i.e. the pin could feed it by itself; now 0.5 (= 50 u/s, still 14x the gait).

## Patch #7

* `PIN_MAX_STEP` 1.0 -> 0.5.
* Frame line gains **`peak N u/s`**: the largest single-frame hull speed since the last line, i.e. exactly
  the blackout's input. This is the instrument that settles "is it shaking" objectively.

DLL `F0452F67AEF929DE59346CF241421846FF4CF14647FD6AE866AC09A2CF70BEE6` (624 640 B), 147 tests, in
`release\Modloader\mods\` + `163 Highfleet\Modloader\mods\`. Shipped config unchanged. Also set
`enable_g_force_blackout: false` in the **installed** `163 Highfleet\Modloader\config\qol.json`.

## What the next log has to answer

1. **`peak`** on a standing trot: > ~90 = the hull is genuinely being kicked (and the next job is finding
   which actuator: pin, per-frame strut sync, or the idle lock's limit stops); 5-20 = the shake is at the
   noise floor and nothing in the game can read it as g.
2. Does the frame rate stay normal with `draw_targets: true` (the overlay cache)?
3. If `peak` is high, send `peak` with `hold`, `rise` and `clr` for all four legs, plus whether the legs
   are ` idle`-locked at the time.

## Open, in order

1. Tilted arming (place the hull at the feet line) - offered, not implemented; the real fix for the
   146-unit `Seva_walker` hull (needs a 55-body rotation write at arming).
2. Wide-rig articulation (spawn_clearance down / gains down / longer legs).
3. `pitch_rate_gain` 3.0 -> 1.5 if the couple still rocks while walking.


## 06:56 log: lag + shaking

**Lag = the overlay, not the log.** `overlay::terrain` walked every body in the world with 4-5
`mem::readable` (= `VirtualQuery`) per body **every HUD frame**. Now cached once per battle (the marker
stream re-arms it when a trot stops) and filtered per frame. Second suspect if it persists:
`verbose_logging` (the frame line is ~1.5 KB at 2 Hz).

**Shaking = the pitch hold throwing a limb.** `walkersmall2biglegs2` hips 107 apart, lever
`hip_x - hull_x` = 54, D term 3.0 on a 5 deg/s rock -> 0.33 rad x 54 = **18-unit** wish offset, slamming
+18 / -12 twice a second while the hull stood still; a hold offset is a *displacement*, so the pin moved
the hull 18 units at that end. Plus the idle lock **never engaged** (it required `|rise| <= 1` and this rig
sits at -1.1..-1.3), so the servos never stopped and the lock/motor change chattered.

Fixed: `HOLD_OFFSET_LIMIT` 0.15 of the leg on the whole hold; idle lock now latches on **0.5 s of
stillness** (0.5 u/s, 0.1 rad/s) and releases at 8 deg / 3 units or on a key press.

DLL `DD30922292A240B02EF29EDD51CE84734F7D46A4C612EF094C1777FF518F421A` (624 128 B), 147 tests, in
`release\Modloader\mods\` + `163 Highfleet\Modloader\mods\`, **not committed yet at the time of writing**.
Config unchanged (stride 14, stance_pull 7.7, pitch_bias 0.1, support_release 0.25, reference terrain).

## What the next log has to answer

1. Frame rate normal with `draw_targets: true`? If not: `verbose_logging: false`, and report.
2. Standing trot: `hold +0.0` on every leg and `j1`/`j2` static for seconds (lock latched), no shake.
3. Walking: does the `HOLD_OFFSET_LIMIT` cap show as more ` REACH`, and is the tilt still tolerable?
4. The wide rig's leading pair out of reach: still the open item (geometry; see the 14:21 section for the
   levers: `spawn_clearance` down, `pitch_gain`/`pitch_rate_gain` down, or longer legs).

## Open, in order

1. Tilted arming (place the hull at the feet line) - offered to the user, not implemented; it is the real
   fix for the 146-unit `Seva_walker` hull, needs a 55-body rotation write at arming.
2. `pitch_rate_gain` 3.0 -> 1.5 if the couple still rocks while walking.
3. Wide-rig articulation (spawn_clearance / gains / leg length).


## 14:21 log: medium rig GOOD, `walkersmall2biglegs2` BAD

* Medium (`FAST_A`, 24.1 legs, hips 35 apart): `trot walking ... level` 2 s after arming, stance `err`
  0.5-1.6, holds +-1-2, walked. User: *"the medium legs work perfectly fine"*. **Do not disturb it.**
* Wide rig (`HEAVY`, 47.5 legs, **hips 107 apart = 2.25x the leg**): the pitch lever `hip_x - hull_x` is
  **54**, so 5 deg of pitch asked for a **23-unit** wish offset (half the leg); the wish hit the reach
  circle, the leg went straight (`err` 36), and a straight pinned leg is a strut that drags the hull ->
  the leading pair ends beyond reach -> stand down -> re-arm (`-0.0 -> -10.3 -> ... -> -40.2` in the
  13:57 log; `standing down: the hull climbed out of its legs' reach` here).

## Patch #5

`stance_wish` caps the **hold** by the room the leg has at its **plant's x** (working range
`PLANT_MARGIN` = 0.90 of the leg) instead of capping the wish by the reach afterwards. Lengthening runs out
first (shortening is cheap), so the couple keeps its downward half, loses what the leg cannot give, and the
leg stays articulated. Medium rig unaffected (its holds are far inside the room).

DLL `D24AB929DC0E3FDB8DE903566869EB55826CAD68D186F9EDD930D10C266D901D` (622 080 B), 147 tests, in
`release\Modloader\mods\` + `163 Highfleet\Modloader\mods\`. Config unchanged (stride 14, stance_pull 7.7,
pitch_bias 0.1, support_release_seconds 0.25, pitch_reference terrain).

## What the next log has to answer

1. On the wide rig: does the leading pair still go out of reach, and is ` REACH` still routine?
   `hold` should now stay inside ~+-10 on that rig and the stance `err` should stay small (a jammed leg
   reads 20-40).
2. Does it still stand down / re-arm at increasing angles?
3. If it still loses the pair, the levers in order: `spawn_clearance` 6.5 -> 4.0 (arms both pairs lower,
   more articulation), `pitch_gain`/`pitch_rate_gain` 1.0/3.0 -> 0.6/1.5 (the couple is over-geared for a
   long beam), or longer legs. **The medium rig needs none of it - keep its config working.**

## Next levers, in order

1. `spawn_clearance` down for the wide rig (see above).
2. `pitch_gain`/`pitch_rate_gain` down for the wide rig.
3. `support_release_seconds` (0.25) / `pitch_bias` (0.1) tuning.
4. If ` REACH` is common on the medium rig too, `stance_pull` down again (it scales with the leg).


## The 13:57 log (`walkersmall2`): "stepping in place 5 s, then the nose lifted again"

Two separate defects.

**1. The tilt spiral (fixed this build).** The arming lines walk away: -0.0 -> -10.3 -> -21.5 -> -29.2 ->
-37.2 -> -39.7 -> -40.2 -> -39.0 on the same hull. The trot re-armed into its own tilt eight times.
Causes, each visible in the frames: (a) `max_rise` clipped the **whole** correction, so a nose-up *and*
high hull lost the one half that lowers the nose (every hold +0.0 once `rise` > 3); (b) the holds only ran
while the cycle did (`advance > 0`), so a standing trot could not level itself, and 12 deg of nose-up
appeared *while standing*; (c) `ready` started the cycle from whatever pose it caught. Fixes: the ceiling
now applies to the height half always and to the pitch term only for a **half** couple
(`Balance::half_couple`, from the per-end contact tally); holds run whenever the foot is down and the leg
is not idle-locked; the idle lock waits for level (`IDLE_LEVEL_LIMIT` 2 deg, `IDLE_RISE_LIMIT` 1);
`ready` needs `READY_LEVEL_LIMIT` 6 deg of level. The "armed but not walking" line prints the tilt.

**2. "Stepping in place" (config).** `stride 19` + `leading_step 1.15` = 22 units of reach-out on a
24-unit leg with `stance_pull 10.5` on top; ` REACH` fires at the end of nearly every stance and `moved`
advances 1.2 then falls back 2 each cycle. The installed config goes back to the 07:59 values the user
liked: **stride 14, stance_pull 7.7** (still `duty * stride`).

DLL `1AB831075749DFEC75B7A37528439102040A2DE2D053B2C2871A36546FA888DF` (622 080 B), 147 tests, in
`release\Modloader\mods\` + `163 Highfleet\Modloader\mods\`. Installed config delta: stride 19 -> 14,
stance_pull 10.5 -> 7.7 (everything else as patch #3: `pitch_bias 0.1`, `support_release_seconds 0.25`,
`pitch_reference terrain`).

## What the next log has to answer

1. Do the arming angles stay near the feet line (they went -10 -> -40)? A tilted arming should sit at
   `trot armed for N s but not walking` with `pitch` shrinking, then walk.
2. Is ` REACH` no longer routine, and does `moved` stop falling back every cycle (net speed)?
3. Does the nose still creep with both pairs down? Then send `pitch`, `rise` and `hold` on both ends:
   `hold` near +-5 with a small `pitch` means the **rate** term (`pitch_rate_gain 3.0`) is driving it -
   cut it to 1.0.

## Next levers, in order

1. `pitch_rate_gain` 3.0 -> 1.0 if the holds are dominated by the rate term (see above).
2. `support_release_seconds` (0.25) - torque vs rotation; `0` off.
3. `pitch_bias` (0.1) - the steady rear-up; `0.15` / `0.05`.
4. `stride`/`stance_pull` upward again only if ` REACH` stays quiet (they scale with the leg).


## "The legs were completely inactive" (13:31 and 13:44 logs) — SOLVED, cause found

**Not a bad spawn.** Four armings per battle, and only 2 (13:31) / 1 (13:44) ever printed
`trot walking: every foot is on its plant`. That latch starts the cycle *and* the holds
(`advance = running && ready`), so the other armings gave a walker with **no stroke and no holds** -
`hold +0.0`, `couple 0.0`, `rise` sinking to -10.7, `moved` -4.7 in 10 s.

Cause: one pair's feet sat 4-20 units above their plants (`clr` 4.4/9.9/12.2/20.6) for the whole walk.
The old `pushing` branch turned **both** motors off (right: driving them lengthens the leg and lifts the
hull) and `gait::servo` re-syncs the strut length **every frame**, so the leg cannot droop either: the foot
hangs, `gap > grip` for ever, `ready` never latches. Present in 13:31 **without** the release.

The release stacked on top: `held` required contact, so a merely-late pair released the pair that was
standing → 38/74 frames ` FREE` → all four hips free.

## Patch #3

* `held` = `stance && !passive && !idle` (a leg whose plant is on the terrain and in reach **can** carry).
  The release only fires when the other end has nothing that can stand (all `passive`), and cannot cascade.
* `pushing` now: hip torque **0 outright** (no ramp; nothing is carried) + **knee driven**, so the leg
  unfolds downward to its plant with no reaction on the hull. Foot lands → latch → walk.
* New diagnostic: `trot armed for N s but not walking: K of 4 feet are still off their plants (worst M
  units away)`, once per arming. A stuck trot was previously silent.

DLL `BDABE99C7AE1CC591E17327550F4344E2FD59416B1852E73825C529AD20D0F8F` (621 568 B), 147 tests,
in `release\Modloader\mods\` + `163 Highfleet\Modloader\mods\`, **not committed yet at the time of
writing**. Config unchanged from patch #2 (`pitch_bias 0.1`, `support_release_seconds 0.25`,
`pitch_reference terrain`).

## What the next log has to answer

1. `trot walking` after **every** arming (it was 1-2 of 4). If `trot armed ... but not walking` appears,
   it names how many feet and how far - send that with the frames around it.
2. ` FREE` only on a pair that has really lost its ground (`passive`), not on a pair still lowering its feet.
3. The tilt: `pitch` vs `tilt` in the tail, `couple` (near 0 with `pitch` growing = the stroke wins),
   ` REACH` (no length left → `stance_pull`/`stride`, not gains).
4. Patch #2's play check is still outstanding for `pitch_bias 0.1` (steady creep, was clockwise on A) and
   for the release.

## Next levers, in order

1. `support_release_seconds` (0.25) - torque-vs-rotation; `0` off.
2. `pitch_bias` (0.1) - the steady rear-up; `0.15` / `0.05`.
3. `pitch_gain`/`pitch_rate_gain` (play 1.0/3.0) only after those two.
4. Stride: if ` REACH` is common, scale `stance_pull` to what the leg sweeps.
5. Arming: per-leg placement (or a slow rotation) would remove the hard drop from the highest-hip rule.


## Play check of patch #1 (the user's words)

*"towards the end of the engagement, the ship was tilting clockwise (i held A). it seems to reach critical
mass much less."* So: `pitch_reference terrain` + `stance_wish` + the arming fit did not stop the tilt,
but the catastrophe (out-of-reach pair, somersault) is much rarer. He then asked whether the **hip** has a
motor and suggested releasing it when the other end cannot reach the ground.

## Patch #2 (which is what is installed now)

The actuator chain, from the code: **hip = b2 revolute motor, knee = b2 revolute motor, foot = NO motor**
(`pin_foot` is a position write on the calf + a velocity freeze), plus two strut distance joints whose
`frequency` and length are servoed. The hip is the only actuator whose torque reacts on the hull.

* **`support_release_seconds` (0.25, `0` = off):** a stance leg whose opposite end carried nothing on the
  last frame ramps its **hip** torque to 0 over that time and back the same way. Knee torque is untouched.
  Only stance legs; the single-leg diagnosis (`active_leg >= 0`) always keeps full torque.
  `leg.held` / `leg.held_plus` carry the last frame's test (`stance && !passive && (in_contact ||
  plant_grip || capture)`, plus which side of the hull). `. FREE` in the frame line.
* **`pitch_bias 0.1`** in the installed config (was 0): the steady-rear-up lever, applied together with the
  release on purpose - the release only acts once an end is airborne, the bias acts while both are down.
  5.7 deg leading-end-down; revert to `0.0` to separate the two.

DLL `301598DDCCEDE3A71FE7DD6775E7FE38A44D1AE8081D83E27529473CC5414361` (620 032 B), 147 tests,
`release\Modloader\mods\` + `163 Highfleet\Modloader\mods\`, not committed yet at the time of writing.
Installed config delta vs the previous check: `support_release_seconds 0.25` added, `pitch_bias 0.0 ->
0.1`; `pitch_reference` stays `terrain`.

## What the next log has to answer

1. `. FREE` - does it appear when a pair loses the ground, and does the hull **come back down** instead of
   levering over? If the ship goes limp at every hiccup: raise `support_release_seconds` or set it 0.
2. Is the *steady* clockwise creep gone with `pitch_bias 0.1`? (5.7 deg is the whole lean; the observed
   pivot in the 12:52 log was ~2.4 deg/s against a 2.7 deg feet line, so 0.1 rad should more than cover it.)
3. ` pitch` vs ` tilt` in the frame tail, and ` couple`: near 0 with `pitch` growing = the stroke wins;
   ` REACH` on the high legs = no length left (then `stance_pull`/`stride`, not gains).

## Previous handoff content (still valid context)

**Patch #1: the build the play check above was for.**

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

1. **`support_release_seconds`** (0.25): the release is a torque-vs-rotation trade. Shorter = the tilt is
   caught sooner but the hull is dropped harder; longer = smoother and the tilt has more time. `0` off.
2. **`pitch_bias`** (0.1 installed): the steady rear-up. `0.15` if the creep is still there, `0.05` if the
   ship walks visibly nose-down.
3. `pitch_gain`/`pitch_rate_gain` (play 1.0/3.0) only after those two.
4. The stride fix if ` REACH` is common: scale `stance_pull` down to what the leg sweeps
   (`sqrt((0.95 R)^2 - drop^2) - |plant_x - hip_x|`), or plan plants with the stroke reserved.
5. Arming: a **per-leg** placement (or a slow rotation) would remove the hard drop from the
   highest-hip rule (12:51: 8 units in one frame, logged as `spread`).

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
