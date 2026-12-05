# Attic: phase 2, the kinematic battle walk (2026-12-05)

This folder is a **complete snapshot of the phase-2 experiment**, kept because the user asked for the
work to stay accessible after it was pulled from the mod. Nothing here is compiled: the active tree
is back to the phase-1 behaviour (battle ground spawn only).

Verdict after one play check: the movement is technically functional but unpleasant to play.
Do not continue this design as it stands; if walking is ever attempted again, start from this
snapshot and rethink the feel, not just the mechanics.

## What the snapshot contains

* `src/` - the whole crate at 0.9.1 (all files, self-contained).
* `Cargo.toml` - 0.9.1.
* `walkers.json` - the release config with `battle_walk` / `battle_speed`.

The phase-2 files that did not exist before are `src/walk.rs` and `src/keys.rs`. The rest differ from
the phase-1 tree in these places:

* `src/lib.rs`: `mod keys; mod walk;`, the conditional walk hook install, and the walk-key logging.
  `init` also calls `keys::speed_up_key()` instead of `sound::speed_up_key()`.
* `src/config.rs`: `battle_walk` / `battle_speed` fields, docs, defaults, normalisation, tests.
* `src/battle.rs`: shared helpers `root_position`, `ground_at`, `lowest_point` (parts only),
  `lowest_point_with_bodies`, `consider_lowest`, and `shift_creature(creature, dx, dy)` which also
  moves hull `+0x1840`; `Vec2` fields were made `pub(crate)`.
* `src/sound.rs`: the boost-key parser moved to `keys.rs`; `boost_held` delegates to `keys::held`.

To re-apply: copy `src/walk.rs` and `src/keys.rs` back into `hf_walkers/src/`, then re-apply the
`lib.rs` / `config.rs` / `battle.rs` / `sound.rs` differences from this snapshot (diff the files
against the live tree).

## The physical design, as built

* One hook inside `SomethingPhysicTask` `0x140286380`, at `0x14028639b`, stealing
  `48 89 58 10 48 89 68 18` (`MOV [RAX+0x10],RBX` + `MOV [RAX+0x18],RBP`), resume `0x1402863a3`.
  The physics task runs **before** `SomethingInputTask` in `!FrameFunc`, so the ship is moved before
  `b2World_Step`.
* Player ships from `Get_Profile_ 0x140292a90` -> `Profile + 0x48` (`Link[4]`, stride `0x18`, node at
  `+8`, count `+0xa8`, max 4); gates `ai_flag +0xbd4 == 0`, gear `+0xb48 == 3`,
  `IS_IN_ARCADE_BATTLE 0x147fc6fb7`, A/D from `Config.ini` (`binding=4098|65` / `4099|68`).
* dt = `time_related_global_ 0x1403c126c`, clamped 0.1 s; `dx = battle_speed * dt`.
* `dy = (ground_at(frame.x + dx) - spawn_clearance) - lowest_point`, then every part with
  `+0x178 != 0` is moved with `safeSetBodyPosition 0x1400521f0` by `(dx, dy)` and the hull centre
  `+0x1840/+0x1844` follows. Mounted parts are never written. Velocities are never written.

## The trap that crashed the first build

The first site was `0x140286394`, whose 7 bytes are `MOV RCX,[0x143a33c20]` - **RIP-relative**. It
was replayed from the trampoline page, so its displacement resolved against the trampoline address,
loading a garbage profiler pointer; ntdll then faulted
(`error.log` access at `A9C91598`, WER `ntdll.dll + 0xe1598`) on the first physics-enabled frame in
battle. Never steal a RIP-relative instruction unless the trampoline recomputes it. The snapshot uses
the position-independent stores instead.

## Why it was unpleasant (starting points for a redesign)

* The move is a per-frame teleport of every body, not force or animation: at 60 u/s the hull glides
  without stepping, and the legs do not visibly do any work.
* The terrain follow snaps the lowest point to the heightmap every frame; on slopes this fights the
  leg contacts (jitter / unnatural tilt is likely).
* There is no gait, no body bob, no acceleration or deceleration; A/D is instant.
* `battle_speed` 60 u/s is a third of the ship length per second and reads as a slow slide.

A future attempt probably needs: acceleration/deceleration, a gait driver (leg angle targets or a
small step cycle), a deadband or spring for the ground follow, and legs that actually drive the hull
(velocity/impulse) instead of a rigid translation.

## Builds

* 0.9.0 `9CDFBA17...99BF3C` - crashed on the first battle (RIP-relative replay).
* 0.9.0 (rebuilt) `FD2D4A6B...8F31` - crash fixed, not played.
* 0.9.1 `24DA7A71...8E22C` (432 640 B, 86 tests) - the build the user played and rejected.
* The active tree after the revert is 0.9.2 with the phase-2 code removed and no battle-walk config
  keys.
