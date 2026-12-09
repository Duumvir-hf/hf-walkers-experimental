# hf_walkers — THE SHAKE / G-FORCE BLACKOUT. Resume note (2026-12-09, after the 07:15 log)

**Read `docs/PHASE4-GAIT.md`'s last 8 `###` sections for the history; this file is the resume. `AGENTS.md` is
stale (user says it is for other people's LLMs).**

## State

* Branch `phase4-gait`, remote `experimental`. Latest commits: `02bb193` (brake + read velocities), `db7b626`
  (docs). Before those: `cace16d` (PIN_MAX_STEP 0.5 + `peak`), `73d898f` (overlay cache + hold cap).
* DLL `28748FC14C6859F233DC3B22F5F78A1D6371166902AFB5FD3175F5A756FDC573`, 147 tests, installed in
  `release\Modloader\mods\` **and** `163 Highfleet\Modloader\mods\` (this build adds `vpeak`; not committed).
* Test install: `AI funnies\163 Highfleet`. Logs `Modloader\logs\Highfleetcracked_<date>.log`.
* Build: `cargo fmt; cargo test; cargo build --release` then copy the DLL to both places; `git push
  experimental HEAD:main`. Never touch the real Steam install.

## What WORKS (do not regress)

* **Medium legs walk correctly** (24.1-unit rig): `trot walking ... level` 2 s after arming, stance `err`
  0.5-1.6, holds +-1-2, net speed fine. The user is happy with it.
* **Speed is CLOSED by user decision (2026-12-09):** *"speed isn't a problem anymore; people are happy with
  walking being as fast as it is."* Do not chase speed, do not raise `stride`/`stance_pull`.
* **The lag is FIXED** (`73d898f`): `overlay::terrain` walked every body in the world with 4-5
  `mem::readable` (= `VirtualQuery`) per body **every HUD frame**. It is cached once per battle now.
* Tilt spiral (arming into its own tilt, -10 -> -40 deg) fixed: `max_rise` no longer clips the couple, the
  holds run while standing, `ready` needs ≤6 deg of level, idle lock has hysteresis.

## THE OPEN DEFECT: G-force blackout while idling AND while walking, on the big-leg rigs

User: *"still blacking out. bottom left speedometer is constantly flashing between x and x+5 km/h."*

### The blackout is `highfleet-qol`'s, and he wants it ON

`enable_g_force_blackout: true` in `163 Highfleet\Modloader\config\qol.json` **by his decision** (2026-12-09:
*"i turned the blackout on for a reason. revert the config back"*). **A previous session broke that file:
`Set-Content -Encoding UTF8` (PowerShell 5.1) adds a BOM, qol's parser rejects the whole file and silently
falls back to defaults.** Restored from `qol.json.before-walker-blackout` (sha256 `2064450B...39424C`).
**Never write JSON the game reads with `Set-Content -Encoding UTF8`; use the edit/write tool or
`[System.IO.File]::WriteAllText(path, text, [Text.UTF8Encoding]::new($false))`.** Do not edit another mod's
config unasked.

### Its arithmetic (read from qol `src/frame_time/blackout.rs`, 1.163)

* The game raises `PLAYER_BLACKOUT` once per frame from **the player's hull distance since the previous
  frame / frame length**, adding `min(speed²/800000, 0.02)` per vanilla frame against a `0.5`/s decay.
* Gain saturates at `speed² >= 16000` = **126 u/s**; net-positive above **~89 u/s**. Per-frame *velocity
  spikes*, not sustained motion, but they must be big.
* The level global is `breathAcceleration_` = **`0x143a11934`** (1.163). qol's hook site (for reading what the
  game feeds it): `HOOK 0x14029ab29`, 42 stolen bytes; the speed arrives in `XMM0`.

### What has been measured (07:15 log, 67 frame lines, big-leg rig)

| measure | value |
|---|---|
| hull **displacement / dt** per frame, steady state | **1-22 u/s** (only exceptions: the arming/spawn teleports, 141k and 44k u/s) |
| displayed speed (user) | flashing **x <-> x+5 km/h** (~1.4 u/s), i.e. the hull's **velocity** pops every frame |

So the *position* barely moves while the *velocity* flips - and 89 u/s is nowhere near. Either the overlay is
fed something else (the speed stat? a frame-time spike?), or the level is being held. **That is why the frame
line now ends `peak N u/s vpeak N u/s dtmax S blackout L`**: `peak` = displacement/dt, `vpeak` = max b2
velocity of the frame body, `dtmax` = longest frame, `blackout` = the level global above.

### Fixed already, did not stop it

* `PIN_MAX_STEP` 1.0 -> 0.5 (1.0 was exactly 100 u/s at 100 fps, i.e. above the 89 threshold).
* `HOLD_OFFSET_LIMIT` 0.15 of the leg: the pitch couple could throw a wish 18 units (54-unit lever on a
  47.5-unit leg).
* Idle lock: latches on **0.5 s of stillness** (0.5 u/s, 0.1 rad/s), releases at 8 deg / 3 units.
* **The clamped leg now gets a brake** (speed 0, full torque) instead of `(0, 0)` - `IDLE_LOCK` is a +-2.9 deg
  window and with no torque a heavy leg rattled stop-to-stop.
* PD damping now **reads** `body_angular_velocity(thigh/calf)` instead of differencing angles over dt.
* The overlay's ground drawing is cached (the lag).

## NEXT SESSION: do the config-only bisect first, it halves the space in one launch each

All of these are `163 Highfleet\Modloader\config\walkers.json` edits, no rebuild. Ask for the log after each.

| # | change | if the blackout disappears, the cause is |
|---|---|---|
| 1 | `gait.enabled: false` (legs deploy, nothing drives them) | the **gait** (pin/holds/servo motors), not the spawn or the scenery |
| 2 | `gait.stance_pin: false` (alone) | `pin_foot` / `hold_body` - the per-frame position write + velocity zero |
| 3 | `gait.height_gain: 0`, `pitch_gain: 0`, `pitch_rate_gain: 0` | the holds' per-frame wish changes |
| 4 | `gait.support_release_seconds: 0`, `lead_sink: 0` | the release/pushing logic |
| 5 | `gait.servo_gain: 0.5`, `servo_damping: 0`, `servo_speed: 0.5` | the joint servos |
| 6 | `gait.draw_targets: false` | the overlay (should already be gone after the cache) |

**The one per-frame actuator never A/B tested: `gait::servo(hip_strut)` / `servo(knee_strut)`** - the mod
calls `Link_UpdateDistance 0x140192f50` on both struts of every driven leg **every frame**, which rewrites
the distance joint's rest length from the current anchor distance. That is a per-frame length write on a
joint between the hull (or thigh) and a **heavy** leg part, i.e. a velocity impulse scaled by the leg's mass -
exactly the rigs that black out. Try calling it every N frames (or not at all while `idle`), and read `vpeak`.

If all of the above leaves `vpeak` and `blackout` low while the screen still darkens, then what he sees is
**not** this overlay and ask what it looks like (vignette? whole screen? breathing sound?). If `blackout` is
high with `peak`/`vpeak` low, hook qol's `0x14029ab29` and log the `XMM0` speed the game feeds it - then there
is nothing left to guess.

## Other traps worth keeping

* `creature_world_point` returns `battle::Vec2`, not `gait::Vec2` (they are different types).
* `engine+0x1c4` / the HUD blend byte are the *other* mod's business; do not confuse them with this.
* The frame line prints ~1.5 KB; with `verbose_logging` on it is the only per-second cost (the modloader's
  window is slow). The user still runs `verbose_logging: true`, `log_interval: 0.5`.
* Wide-rig geometry: `walkersmall2biglegs2` hips 107 apart on 47.5 legs (2.25x); `Seva_walker` hips **146**
  apart (3.1x). Both arm with one pair at 0.90 of its legs on sloping ground, so the leading pair goes out of
  reach when the hull pitches. The real fix (offered, not implemented) is **placing the hull tilted at
  arming** - rotate all 55 bodies about the hull pivot once, `safeSetBodyPosition` + a b2 `SetTransform` -
  instead of arming it level and letting the controller tilt it (that tilt animation is also what lifts the
  rear of `Seva_walker` by ~15 units).
