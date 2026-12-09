# hf_walkers — base `de55ed5` + three fixes. Resume note

**STATE (2026-12-09 13:25): tree `dc745f5`, installed DLL
`C9C010AD84178FA337E371D10E1903C96EACDD09BEF9112696C245F112DBB825` (625 152 B, 150 tests). The user
confirmed the **wish jitter is gone** on this line of builds.**

1. **Filtered hold rates** (`RATE_SMOOTHING_SECONDS` 0.1, `walk::smoothed`): the user's wish square jumping
   7-14 units every frame, and the blackout that follows it, are the two D terms differentiating a
   per-frame signal.
2. **`gait::wake_body`**: box2d `autoSleep` stops a settled island and `Joint_SetMotor` does not wake it
   (`b2Body+0x04` bit `0x02`, `+0xAC` timer).
3. **Push deadband**: `pushing` needs the foot more than a grip gap above its wish, not any fraction
   (every leg within 0.45 units of its plant was released forever, so A/D did nothing).
4. **`Pace`**: durations × the leg's scale and joint rates ÷ it, so a 47-unit rig walks the *same* walk as
   a 24-unit one at the same foot speed (cycle 4 s -> 7.9 s, `servo_speed` 2 -> 1.01 rad/s). The `trot
   armed` line prints the effective period. Not scaled: `torque_scale`, `strut_hz`, the frame-derived
   time constants.
5. **Per-leg torque**: `legs.<oid>.torque_scale` (optional, `Option<f32>`, validated > 0 and finite)
   overrides `gait.torque_scale` for one part; resolved once at arming in `walk::torque_scale_of`, so the
   frame cost is unchanged. The per-leg setup line prints `torque x<value>`.

**STATE (2026-12-09 13:40): tree `44b07bf`, installed DLL
`F191399712F32B28F778C775C9EED21EFEF0D853F1754A2747042FCB65375265` (629 248 B, 151 tests).**

`stance_hold`/`foot` mode, the plant-under-hip change and the `stance_freeze` key are **gone** (reverted
in `1b8bb94`, their reasoning is in the doc). **The pin is the actuator**; a real foothold has to be a
joint, not a velocity servo.

## Still open

* The trailing pair lifting the ship when the leading pair goes out of reach (the pitch couple as a lift;
  `half_couple`/`max_rise` only partly cover it).
* The blackout's real input: `jerk` (frame line) is `|Δ hull velocity|/dt` from `creature+0x1854`; the
  `dag` question is whether the level follows it - the 12:22 log had `gj` 500-1000 with `blackout` 0.00,
  so do not assume it.
* Lag: acceptable per the user. `draw_targets` / `verbose_logging` are the levers.

Read `docs/PHASE4-GAIT.md`'s last 8 `###` sections for the history. `AGENTS.md` is stale (user says it is
for other people's LLMs), and its "too slow" section is settled: do not chase speed.

## State

* Branch `phase4-gait`, remote `experimental`. HEAD `…` (`gj`/`gv`/`bv` + filtered hold rates); before it
  `218efa7` (`jerk` + `stance_freeze`), `de55ed5` (`vpeak`), `02bb193` (brake + body-spin damping).
* DLL `6648F62A535A8592ACF57FE726C57BB6C9EBA4D617BA22CD62C72D5B9DAD6296` (629 760 B, 152 tests),
  installed in `release\Modloader\mods\` **and** `163 Highfleet\Modloader\mods\`. The installed
  `walkers.json` runs `gait.stance_hold: "foot"` (the new actuator); the shipped template stays `"pin"`.
* Test install: `AI funnies\163 Highfleet`. Logs `Modloader\logs\Highfleetcracked_<date>.log`.
* Build: `cargo fmt; cargo test; cargo build --release`, copy the DLL to both places, `git push
  experimental HEAD:main`. Never touch the real Steam install.

## SOLVED (read this before re-deriving anything)

**The G-force blackout's input is `|Δv|/dt` where `v` is `creature+0x1854/+0x1858`**: `combatEvents`,
`0x14029aac1..0x14029ab0b`, differences that pair against the value it stored the frame before, and
`Creature_CalculateStats 0x14007ffbb` copies it from the frame `Body`'s `+0x130/+0x134`. Then
`min(v²/800000, 0.02)` per vanilla frame against a `0.5`/s decay, clamped 0..1, stored at
`0x143a11934`; `highfleet-qol` replaces the 42 bytes from `0x14029ab29` with a frame-time-independent
version (saturated net fill = **+0.5/s**, which is what the logs show).

**But `jerk` (the frame body's b2 velocity change) reads 7-30 u/s² while `blackout` still fills**, so
the number the overlay gets is NOT that. The build prints `gj`/`gv` (the game's own pair, via
`walk::hull_game_velocity`) and `bv` (the frame `Body`'s `+0x130`). **Read those three on the next log
first**: `gj` >= 126 with `jerk` ~20 means the difference lives in `bv`/`gv`; `gj` ~20 too means the
accumulation is fed something else entirely (then check `0x147fc68f8/0x147fc68fc` and whether qol's
site runs).

Threshold if `gj` is the number: **89.4 u/s²** = a velocity **change of 0.89 u/s per frame at 100 fps**
(`Config.ini` `CORE_FRAMERATE=100`), NOT 89 u/s of speed.

`highfleet-qol`'s key stays **true** (user decision; never edit another mod's config again — a
previous session's `Set-Content -Encoding UTF8` BOM made qol reject the whole file).

## The wish flip (fixed 2026-12-09, needs its play check)

`pitch_rate_gain 3.0` and `height_rate_gain 3.0` were reading the hull's raw per-frame rates, which flip
sign every frame; on the 52-unit hip lever that swung `hold` from `-7.1` to `+7.1` every frame (the wish
squares jumping above/below the foot, user report). Both holds and the idle lock now read a 0.1 s
first-order filtered rate (`RATE_SMOOTHING_SECONDS`, `walk::smoothed`). Expect the wish to stand still
and `aim`/`hold` constant; the D gains may need to go up once they no longer answer noise.

## The actuator (new key, THE root-cause path)

`gait.stance_hold`: `"pin"` (default = the old teleport + velocity zero) or `"foot"` (= **no body writes
at all**: `foot_hold_rates` gives the hip/knee motors the joint rates that keep the foot's world point
still, added to the servo's). The installed config runs **`"foot"`** for the play check. The pin is the
root cause of the shake, the foot slip, the speed ceiling and probably the blackout; `foot` is the fix
and the reading of `foot ... v`, `moved`, `jerk`/`gj` decides it. If the motors cannot hold (large `foot
v`, no `moved`), raise `torque_scale` - the old 12/4 experiment proved nothing because the pin was on.

## 2026-12-09 11:57 play check (foot mode)

* **Idle blackout GONE** -> the pin/freeze was its cause, confirmed.
* **`blackout` is NOT fed by `creature+0x1854` after all**: `gj` 271-1083 u/s² with `blackout` 0.00-0.02
  on the same lines. Next thread: re-run with `stance_hold: "pin"` to see the level come back, then find
  what the pin did that the accumulator reads. Do not trust the "acceleration limit" section.
* **Sprawl** = the arming plant was taken under the *deployed foot* (24 units out in the gear's L pose),
  so every leg armed at `reach 0.87-0.90`, on the thigh cone, with `REACH` from the first frame; and with
  no foot touching, all four hips were released and the hull sagged ~10 units onto the 3 Hz struts.
  Fixed: `first_plant_under_hip` (stance under the hip, fallback to the foot's ground).
* Log shape to read first: `reach` and the `REACH`/`FREE` flags on the first 10 lines, `a2` (the calf's
  world angle; `0` = horizontal = the deployed L), and `rise`'s dip after arming.

## 2026-12-09 12:05 play check (foot + hip-first plants; two idle screenshots)

Both screenshots are settled idles after 5-10 s and show two different bugs (details in the doc):

1. **Battle two sank 15.6 units**: the hip-first plant put the wish *across* the leg (~25 units inward) and
   `pushing` freed the hip, which cannot swing a leg sideways - the back pair stayed `FREE` with feet 10
   units up for the whole battle and the hull sank onto the useful pair. Fixed by
   `wish_along_the_leg` (release the hip only within ~18 degrees of the leg's own direction).
2. **Battle one froze**: `a1`/`j1` identical to three decimals for 8 s with `jerk 0`, `gj 0` - box2d
   `autoSleep`, which `Joint_SetMotor` does not wake. Fixed by `gait::wake_body` (b2 `+0x04` awake bit,
   `+0xAC` sleep timer) for the hull and every driven thigh/calf per frame. The pin had masked this.
3. **Both**: the arming sag is gone in the lift (`rise -2.7` settled, feet planted) but the pose is folded
   (`reach 0.89`, calf horizontal) and the height hold is clipped at the margin. Next levers: the plant's
   place after the first stance, `torque_scale` (in `foot` mode the motors carry what the pin faked - the
   old 12/4 test had the pin on), and whether the settled idle should keep `hold` alive.
4. Lag reported gone; do not chase it. Blackout stays 0.00 idle, and `gj` no longer matches `blackout`
   (see above) - the accumulator thread is still open.
5. The test install's DLL could not be replaced (the game was running); `release\` has the new build.

## Still true / do not regress

* **Medium legs walk correctly** (24.1-unit rig); the user is happy.
* **Speed is CLOSED by user decision:** *"people are happy with walking being as fast as it is."*
  Do not raise `stride`/`stance_pull`.
* The lag was `overlay::terrain` (cached per battle now). The standing idler never latches because the
  pose is outside the release window (11:43: `pitch -0.1..-0.4`, `rise -5.1` after the holds fought the
  ledge) — the *pose* gate, not the stillness gate.
* Wide-rig geometry: `walkersmall2biglegs2` hips 107 apart on 47.5 legs; `Seva_walker` 146 apart. Both
  arm with one pair at 0.90 of its legs; the real fix is still *placing the hull tilted at arming*.
* Next build after this one, if the flip is gone but `blackout` fills: the pin/brake/motor impulse hunt
  (the 4 config rows that used to live here — `stance_freeze: false` first, `stance_pin: false` next,
  `gait.enabled: false` last), plus `gv`/`gj`/`bv` which are now on the line.

## Other traps worth keeping

* `creature_world_point` returns `battle::Vec2`, not `gait::Vec2`.
* `engine+0x1c4` / the HUD blend byte belong to `hf_custom-hud`; not this.
* The frame line is ~1.6 KB; with `verbose_logging` on it is the only per-second cost. The user runs
  `verbose_logging: true`, `log_interval: 0.5`.
* PowerShell: `cargo`/`git` write progress to stderr, so `$LASTEXITCODE` lies; read the output.
