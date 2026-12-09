# hf_walkers — THE BLACKOUT IS AN ACCELERATION LIMIT. Resume note (2026-12-09, after the 07:20 log)

**Read `docs/PHASE4-GAIT.md`'s last 3 `###` sections (the newest is *The blackout does not read speed, it
reads the hull's acceleration*); this file is the resume. `AGENTS.md` is stale (user says it is for other
people's LLMs), and its "too slow" section is settled: do not chase speed.**

## State

* Branch `phase4-gait`, remote `experimental`. HEAD `35dc30e`-ish (`jerk` + `stance_freeze`); before it
  `de55ed5` (`vpeak`), `02bb193` (brake + body-spin damping), `db7b626` (docs).
* DLL `40F4FD21227541A94EE1BF2969DDEFC50512FCCCFBB75A63F25C98F0CD75DFA5` (626 176 B, 149 tests),
  installed in `release\Modloader\mods\` **and** `163 Highfleet\Modloader\mods\`. The installed
  `walkers.json` has the new `gait.stance_freeze: true` (default = unchanged behaviour).
* Test install: `AI funnies\163 Highfleet`. Logs `Modloader\logs\Highfleetcracked_<date>.log`.
* Build: `cargo fmt; cargo test; cargo build --release`, copy the DLL to both places, `git push
  experimental HEAD:main`. Never touch the real Steam install.

## SOLVED (read this before re-deriving anything)

**The G-force blackout is fed the hull's frame-over-frame *velocity change*, not its speed.** 1.163
`combatEvents`, `0x14029aac1..0x14029ab0b`: `|hull_v - prev_hull_v| / dt`, where `hull_v` is
`creature+0x1854/+0x1858`, copied every `Creature_CalculateStats` call (`0x14007ffbb`) from the frame
`Body`'s `+0x130/+0x134`. Then `min(v²/800000, 0.02)` per vanilla frame against a `0.5`/s decay, clamped
0..1, stored at `0x143a11934`. `highfleet-qol` replaces the 42 bytes from `0x14029ab29`.

* Threshold: **89.4 u/s²** = a velocity **change of 0.89 u/s per frame at 100 fps** (`Config.ini`
  `CORE_FRAMERATE=100`). NOT 89 u/s of speed. Every earlier note in this repo that used a speed
  threshold is wrong.
* Proof: 07:20 log, `blackout` 0.00 -> 0.25 -> 0.50 -> 0.76 -> 1.00 in 2.0 s (= saturated net fill
  `0.02*50-0.5`), then constant 1.00 for 10 s with `peak` 3-9 u/s and `v` ~0 at the samples.
* `highfleet-qol`'s key stays **true** (user decision; never edit another mod's config again — a
  previous session's `Set-Content -Encoding UTF8` BOM made qol reject the whole file).

## The mechanism the gait feeds it with

A planted calf gets ~50 u/s from the step (log: `foot ... v (0.4, -0.5)` per frame), `hold_body` zeroes
it (a velocity step of that size), the pin teleports it back <= 0.5 u, and the reaction goes into the
hull through the joints: ~2 u/s per frame, i.e. 200-500 u/s². Medium legs are light enough to stay
under; the big-leg rigs are not. `PIN_MAX_STEP` was irrelevant — the *step in velocity*, not the size of
the teleport, is the input.

## NEXT: the 4 config-only rows, one launch each, no rebuild

`163 Highfleet\Modloader\config\walkers.json` only. Read `jerk` + `blackout` on the frame line.

| # | change | verdict if `jerk` drops |
|---|---|---|
| 1 | `gait.stance_freeze: false` (only) | `hold_body` is the source; the pin holds the foot alone |
| 2 | `stance_freeze: false` + `stance_pin: false` | the whole grip; then motors/struts are next |
| 3 | `stance_pin: false` only | the teleport with the freeze still on |
| 4 | `gait.enabled: false` | the gait at all |

`jerk` is `max |v - v_prev| / dt` (`walk::jerk_of`), the game's own number. `blackout > 0` needs
`jerk > 89`. If `jerk` is small and the level still fills, the feed is not the hull velocity after all —
then hook `0x14029ab29` ourselves is impossible (qol owns it), so read the two history globals
`0x147fc68f8/0x147fc68fc` and the frame part's `+0x130` per frame instead.

If row 1 or 3 wins, the follow-up is a **velocity servo** in place of teleport+freeze (`pin_foot` +
`hold_body` in `gait.rs`, called from `walk.rs` at the `plant_grip`/`capture` branches): write the calf's
target velocity toward the plant, bounded, instead of a position write followed by a full zero. That
would also fix the "pin loses the foot at speed" item (the foot advances only 0.81 of the hip).

## Still true / do not regress

* **Medium legs walk correctly** (24.1-unit rig); the user is happy.
* **Speed is CLOSED by user decision:** *"people are happy with walking being as fast as it is."*
  Do not raise `stride`/`stance_pull`.
* The lag was `overlay::terrain` (cached per battle now). The standing idler never latches because the
  pose is outside the release window (07:20: pitch -10.8, rise -5.4 on a ledge) — the *pose* gate, not
  the stillness gate, is why `idle` is never reached on the big rigs.
* Wide-rig geometry: `walkersmall2biglegs2` hips 107 apart on 47.5 legs; `Seva_walker` 146 apart. Both
  arm with one pair at 0.90 of its legs; the real fix is still *placing the hull tilted at arming*.

## Other traps worth keeping

* `creature_world_point` returns `battle::Vec2`, not `gait::Vec2`.
* `engine+0x1c4` / the HUD blend byte belong to `hf_custom-hud`; not this.
* The frame line is ~1.6 KB; with `verbose_logging` on it is the only per-second cost. The user runs
  `verbose_logging: true`, `log_interval: 0.5`.
* PowerShell: `cargo`/`git` write progress to stderr, so `$LASTEXITCODE` lies; read the output.
