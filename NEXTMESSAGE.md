# hf_walkers — the hull-tilt problem. Handoff for research (2026-12-08)

**Read this file, then `docs/PHASE4-GAIT.md` (the design log, authority, ~2100 lines, chronological;
read the last 12 `###` sections). Do not trust `AGENTS.md` for state — the user says it is for other
people's LLMs and it is stale.**

## The task this file is for

Find and implement a fix for **one** defect: **while walking, the hull rotates about the pitch axis, its
*leading* end rises, and the leading pair of legs is stretched until it is out of reach; from then on the
walk degrades (legs out of reach, sometimes a somersault).**

The user's statements (2026-12-08), in his words, are the ground truth for *what happens*:

* *"holding A tilts the hull clockwise, thus putting the legs out of reach"*;
* *"holding D, the ship almost instantly tilted and put the front legs out of reach"*;
* and the correction to this file: **"it's not the trailing, it's the leading pair. hold A = clockwise,
  hold D = counter-clockwise."**

So the invariant to design against:

| key held | travel | hull rotation | the end that rises | the pair that loses the ground |
|---|---|---|---|---|
| **A** | towards `-x` | **clockwise** | the `-x` end | the pair at the `-x` end = **the leading pair** |
| **D** | towards `+x` | **counter-clockwise** | the `+x` end | the pair at the `+x` end = **the leading pair** |

In other words: **the leading end rear-up**, which is the same thing the design notes describe as inherent
to the stroke ("the stroke's drive force sits at the feet, below the hull's centre, so the hull rears up at
the leading end"). The failure is that the rear-up is not arrested and the leading legs run out of reach.

**Sign trap, check this before coding anything keyed on "leading":** `pitch` is the hull's angle delta
since arming, **positive = the `+x` end down**. So A (clockwise, the `-x` end up) is `pitch` **positive**,
and D is `pitch` **negative**. And note that the mod derives "front" from the editor's front/back hip
designation, which the user may have inverted on his rig — in the 04-55 log (walking toward `-x`) the pair
that actually lost the ground was the mod's **front** (`+x`) pair, which under his labels would be the
*leading* one only if his designation is mirrored. **Ask him which end of the model his editor calls the
front before writing a rule that says "the leading pair".**


## Where the code is

`D:\Desktop\asd\1 other\folders\AI funnies\hf_walkers` — branch `phase4-gait`, remote `experimental`
(`Duumvir-hf/hf-walkers-experimental`), `origin` = public repo (untouched). Current: `0d1d78a`,
143 tests, DLL `C2AE1A39205C0CECC49E37BC37B90BB05D8C8403C27B624E35C809577D52D35B` (613 888 B).

| file | owns |
|---|---|
| `src/walk.rs` | the trot: cycle, phases, plants, stroke, holds, the frame log, guards |
| `src/gait.rs` | engine layer: IK, motors, struts, **`pin_foot`**, body/joint reads, `ground_under` |
| `src/battle.rs` | spawn hook, `deploy_legs`, `shift_creature`, joint helpers, body walk |
| `src/config.rs` | serde config (`deny_unknown_fields`), defaults, validation |
| `src/terrain.rs` | `surface_at` (the walkable surface) and the flat-ground hook |

Build/install (PowerShell):

```powershell
cd 'D:\Desktop\asd\1 other\folders\AI funnies\hf_walkers'
cargo fmt; cargo test; cargo build --release
Copy-Item target\release\hf_walkers.dll release\Modloader\mods\hf_walkers.dll -Force
Copy-Item target\release\hf_walkers.dll 'D:\Desktop\asd\1 other\folders\AI funnies\163 Highfleet\Modloader\mods\hf_walkers.dll' -Force
git push experimental HEAD:main
```

Test install **only**: `163 Highfleet` (never the real Steam folder). Logs:
`163 Highfleet\Modloader\logs\Highfleetcracked_<date>.log`, one per launch, huge. Git writes progress to
stderr so a PowerShell "failing" exit code usually means success. Ghidra MCP: `Highfleet.exe.unpacked.exe
v1.163` (load the `ghidra-mcp` skill before the first call).

## How the gait works (the part that matters here)

The gait never commands joint angles. Each frame it computes a **foot point in world space (the "wish")**,
solves the two-link IK, and drives the two revolute motors by a PD on the angle error.

For a **stance** leg (`walk.rs::drive`):

```text
wish.x = plant.x - direction * slide            // the stroke: slides backwards at stance_pull per stance
wish.y = plant.y - lift - correction - lead_sink
```

* `plant` is a fixed world point, pinned every frame: `gait::pin_foot(calf, foot_shift, plant)` **teleports
  the calf** so the foot sits on the plant (capped `PIN_MAX_STEP = 1.0` u/frame); box2d's position
  correction then drags the hull. The pin is **the actuator**.
* `correction` comes from `walk.rs::stance_correction` — the **height and pitch hold**:

```text
hold        = pitch_gain * (pitch - pitch_bias * direction) + pitch_rate_gain * pitch_rate
correction  = height_gain * rise + height_rate_gain * rise_rate
            - clamp(hold, +-HOLD_PITCH_LIMIT=0.35 rad) * (hip_x - hull_x)
if rise > max_rise { correction = correction.max(0.0) }        // the climb ceiling
```

* A **positive** correction moves the wish *above* the plant → the leg shortens → that end of the hull is
  **pulled down**. Negative → below the plant → the leg lengthens → that end is **pushed up**. Measured
  and confirmed; the doc comments in `walk.rs` were once inverted and have been fixed.
* The pitch term is a **couple**: it scales with `hip_x - hull_x`, so the two ends get opposite signs. That
  is the design's answer to the tilt, and it is the part that fails.

## Rules the code enforces (do not break these; each was paid for with a play test)

1. **The hull moves through the legs only.** Only two hull writes are allowed: the battle spawn placement
   and the stance foot pin. No hull force, no hull velocity, no teleport to "fix" a tilt.
2. **Holds act only through a foot on the ground** (`in_contact`: `ground - foot.y <= stance_grip_gap`,
   scaled by `leg_scale`). With the foot in the air, a wish above/below the plant only folds the leg.
3. **A stance whose plant is off the ground or out of reach goes `passive`**: no pin, no stroke, no hold.
   Otherwise it throws the hull.
4. **A plant must sit on the ground and take its height from its own x** (pairing one x with another x's
   height put a foot 4 units in the air).
5. **The pin is an impulse source**; a multi-unit plant snap flings the hull.
6. **`y` points down.** `rise` = gap now minus gap at arming, positive = higher. `pitch` = hull angle delta
   since arming, **positive = the `+x` end down**.

## What is measured about the tilt (evidence, not hypothesis)

All from `Highfleetcracked_*.log`, frame lines every `gait.log_interval` (0.1 s). The frame line format:

```text
trot <t> s walking dir <+-1>: | <i> stance|swing <corner> hip (x, y) a1 <deg> a2 <deg> j1 <deg> j2 <deg>
  aim <deg>/<deg> foot (x, y) v (vx, vy) -> (tx, ty) err <u> clr <u>; thigh <raw>-><clamped>
  calf <raw>-><clamped> hull <delta> reach <ratio> hold <u> [REST|CLAMP]
  | ... 4 legs ...
  | hull (x, y) v (vx, vy) angle <deg> pitch <deg> rise <u> ground <y> moved <x>
```

* **The holds do command the right couple.** 04-48 log at `pitch +5.9` (walking +x): front legs
  `hold -3.7..-6.8` (push the front end up), back legs `hold +1.7..+5.6` (pull the back end down). Both
  signs oppose the +5.9.
* **They still lose.** That same run held `pitch +5.9` for 20 s. The pushes are ~4-7 units of *wish
  height*, through legs whose stance geometry is already near its limit, at a rate the servo tracks to only
  a few degrees.
* **The failure is a two-stage collapse.** 04-55 log (walking toward `-x`, i.e. **A**): `rise` +4.4..+5.5,
  `pitch` −5.7 → −8.9 — i.e. the `+x` end **up**, which is the leading end in the user's terms — while the
  pair at that end is **cone-clipped every frame** (`thigh +73->+45`, `+105->+45`, 30-60 degrees of the
  solved pose thrown away); then at 15.1 s one hip at that end is **25.5 above the ground on a 24.1-unit
  leg** and the leg goes `passive (plant out of reach)`; the pitch then ran −10.6 → −33.7 in 0.8 s
  (26 deg/s) and the hull somersaulted (`angle` 401 → 1183).
* **Once one end has no grounded foot, the pitch is unrecoverable by construction.** The couple needs a
  reaction at both ends; with only one pair grounded its correction degenerates into a pure upward push
  (measured: `rise +6.8` but the back-left hold at **−1.0**, i.e. pushing that end up). The two holds are
  then fighting and the hull climbs.
* **The arming is level while the ground is not**, so one pair always starts at the extreme: e.g.
  07-43 log back pair armed `hip 20.9 above the ground` (0.87 of reach, ~2 units of slack) against the
  front pair's 17.2 (0.71). The pair with no slack is the one that dies first, and which pair that is
  depends on the slope.
* **Direction asymmetry has the same root.** Which pair leads depends on the key held, so a rig that armed
  with one pair tight will fail in one direction and walk in the other: measured 07-26 log, **A 0.6 u/s
  (steps in place) against D 3.9 u/s** on the same spawn.
* **The stroke itself produces the pitch.** It drives at the feet, below the hull's centre of mass, so the
  leading end rears. This is inherent to "hull moves through the legs".

## What has already been tried (verdicts — do not repeat blindly)

| change | verdict |
|---|---|
| `pitch_gain` 0.3 → 1.0, `pitch_rate_gain` 0 → 3.0 | helps, insufficient; the ramp continues at ~1 deg/s |
| `HOLD_PITCH_LIMIT` bounds the term at 0.35 rad | prevents a wild wish; does not stop the ramp |
| `pitch_bias` (lean into the walk) | **untested** — still 0.0 in the play config; documented as the intended fix for the rear-up |
| `torque_scale` 4 → 10 (twice) | **zero speed, and converts the surplus into lift** (`rise` +6.9 in 5 s) |
| `torque_scale` 12 + `servo_speed` 4 | nothing but thrash; user: "the ship is freaking out, AND it's not moving faster" |
| `strut_hz` 1.0 → 6.0 | **wins speed** (+2.1 → 4.5 u/s) but the stiff strut winches the hull up until it leaves its legs; 3.0 is the compromise |
| `max_rise` ceiling (holds may not lift an already-high hull) | stops the *lift*, cannot *reverse* it |
| `thigh_cone_degrees` 45 (was 105) | the user wants it (thighs looked wrong at 90° down) but it **is** what stops the leg tracking when the hull is low/high — 30-60 deg of pose request is thrown away per frame |
| arming height clamp (`ARM_EXTENSION` 0.74 via `shift_creature`) | fixes a bad arming, but teleports the hull when the arming is far off (6.7 units in one frame) |
| plant guards (`landing_extends` 0.70, `landing_leads`, fold-free `plant_toward`) | **worked** — removed the "feet folded under the ship" and "walking in place" failures |
| leg-length scaling of `lift`/`stance_grip_gap`/`foot_capture` | just added for the 47.5-unit-leg rig; untested |

## The sharpest open questions, in the order I would attack them

1. **The couple has no reaction when one end is airborne.** Any correction that needs a foot at the high
   end cannot be applied. Options: (a) when a pair is passive, drop *both* halves of the pitch term so the
   hull is never levered by half a couple; (b) express the pitch correction as a *push along the leg axis*
   of the grounded pair (which is what a real leg can do); (c) hold the pitch by shortening/lengthening
   both grounded legs equally instead of differentially.
2. **The stroke rears the hull by design.** `pitch_bias` is the untried, documented lever and it is one
   config value (radians, leaning the reference into the walk). Try it before anything structural.
3. **The pin is the actuator and it is a teleport.** `gait.rs::pin_foot` moves the calf directly and lets
   box2d drag the hull. The documented end state is a **real b2 distance joint to the ground**. A
   legitimate constraint would both fix the foot slip measured at 0.81 (foot rides with the hull at soft
   struts, see below) and remove the impulse that helps rotate the hull. This is the biggest single
   structural improvement available; it is also the largest job.
4. **The arming should be tilted to the terrain, not level.** Legal (spawn placement may write the hull)
   and it removes the "one pair starts at the extremity" asymmetry that decides which direction fails.
5. **Cone clipping at the stance limit.** With `thigh_cone 45` the solved stance pose is clipped 30-60°
   when the hull is far from its arming height, and a clipped leg stops tracking (`err` grows, foot drags),
   which is what converts "slightly tilted" into "leg out of reach". A cone expressed relative to the
   *plant's* geometry (or the rest pose per plant) rather than the arming pose may be the real fix.

## Numbers worth having before you start

* Frame log is the only instrument; `err` on a stance is the stroke's own slide (~`stance_pull` by the end
  of a stance) unless it is above that.
* `reach` = `|hip - wish| / (l1 + l2)`. Above 1.0 the wish is beyond the leg. The gait plans plants at
  `PLANT_MARGIN = 0.90` of reach to leave the holds room; `REACH_MARGIN = 0.95` is the hard limit.
* Leg of the reference rig: `l1 11.8 + l2 12.3 = 24.1`; the big rig is `23.4 + 24.1 = 47.5`
  (`scale = reach / REFERENCE_REACH(24)`, clamped 0.5-3.0).
* Soft struts (1 Hz) leak the stroke into the leg: measured **foot/hip displacement ratio 0.81** — the foot
  rides with the hull and the stroke does nothing. Stiff struts fix that and hoist the hull.
* Hull mass is huge relative to a leg (~1.5 % of the hull); the leg cannot lift it, only lever it.

## Installed play config (NOT in the repo; `163 Highfleet\Modloader\config\walkers.json`)

`verbose_logging true`, `spawn_clearance 6.5`, `flat_ground true`, `ground_height_offset 13.0`,
`deploy_gear_on_spawn true`, `free_leg_limits true`, `mass_per_leg_force 1250`, `capacity_exponent 0.5`,
`lift_probe.enabled false`; `gait`: `enabled true`, A/D, `stride 19.0`, `period 4.0`, `duty 0.55`,
`lift 8.0`, `torque_scale 4.0`, `strut_hz 3.0`, `stance_grip true`, `stance_grip_gap 2.0`,
`foot_capture 1.5`, `draw_targets true`, `leading_step 1.15`, `trailing_step 0.4`, `stance_pull 10.5`,
`stance_pin true`, `height_gain 0.6`, `height_rate_gain 3.0`, `pitch_gain 1.0`, `pitch_rate_gain 3.0`,
`pitch_bias 0.0`, `max_rise 3.0`, `lead_sink 0.0`, `thigh_cone_degrees 45`, `calf_in 45`, `calf_out 75`,
`log_interval 0.1`, `servo_gain 4.0`, `servo_speed 2.0`, `servo_damping 0.5`.

The shipped `release\Modloader\config\walkers.json` is the disabled template and is parsed by a test.

## If you prefer a diagnostic build

The instrument that would settle the tilt question fastest, in `walk.rs::drive`/`tick`, one line per
frame under `verbose_logging`:

1. **Per stance leg**: the hold it actually received (`correction`), whether it was gated off
   (`in_contact`), and the joint torque / motor speed the servo asked for vs got. Today the log prints the
   wish offset only.
2. **The couple's net**: sum over grounded legs of `correction * (hip_x - hull_x)` — a nonzero sum means the
   hull is being *translated* by the pitch hold rather than rotated, which would explain why the ramp never
   stops.
3. **The hull's angular momentum budget**: `pitch`, `pitch_rate`, `rise`, `rise_rate` and the two foothold
   x's, so the reaction can be computed offline.
4. **Why a plant was re-anchored** with a direction tag (forward drift vs backward), because the log prints
   only the first per leg (`replant_logged`), which has hidden a continuous slip feedback in the past.

## Markers the user reads (use his words)

**white = IK target (the wish)**, **amber = plant**, **green = foot**, **cyan cross = ground under the
foot**. White trailing amber by up to `stance_pull` is by design (the stroke). Green far from white = the
leg is not tracking. `REST` in the log = the leg holds the rest pose (only when passive).
