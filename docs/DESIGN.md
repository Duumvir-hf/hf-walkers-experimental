# hf_walkers вЂ” engine notes (Steam 1.163)

Addresses are for `Highfleet.exe.unpacked.exe`, image base `0x140000000`.

## Why one site, after the part loop

`Creature_CalculateStats` `0x14007fcf0` rebuilds every ship's figures each frame
(`SomethingPreTask` в†’ `Creature_RecalcStatsPass` в†’ `CalculateStats`).

```text
0x14007fd53  CALL Creature_ResetStatAccumulators   zeroes mass (+0x15b8), fuel need (+0x1648)
             ... per-part loop, includes the part stats pass ...
0x140080443  MOVSS XMM4, [RSI+0x15b8]              mass, now final           <- patched
0x1400804d3  battle TWR derived from +0x1664/+0x1668
0x1400804cb  MULSS XMM4, [0x14035480c]             9.82 (f32 0x411d1eb8)
0x14008055c  MOVSS XMM1, [RSI+0x167c]              map thrust bank 2
0x140080564  MOVSS XMM0, [RSI+0x1674]              map thrust bank 1
0x14008056c  ADDSS XMM2, XMM1 / DIVSS XMM2, XMM4   TWR = (b1 + b2) / (mass*9.82)
0x140080577  MOVSS [RSI+0x160c], XMM2              m_tele_dynamic_map
0x14008057f..0x140080592                           zeroed when either bank < 1.0
0x140080699  powf(TWR - 1, 0.5) frac 50            m/s, m_tele_speed +0x1614
```

Hooking at `0x140080443` means the mass and the fuel need are already complete, so the walker can be
solved once per ship instead of per part, and both thrust pairs can be written before anything reads
them: the map banks (`+0x1674/+0x167c` and their clean twins) and the battle sums (`+0x1664/+0x1668`)
that the squad screen needs.
Everything downstream stays vanilla.

## The trampoline

```text
140080443  f3 0f 10 a6 b8 15 00 00   MOVSS XMM4, [RSI+0x15b8]     8 bytes stolen
14008044b  ...                       resume here
```

The patched instruction is replaced by `JMP` to a trampoline that does:

```text
MOV RCX, RSI                 the ship is in RSI at this site
call solve_walker            patchy's preserved call
replay the 8 stolen bytes
jmp 0x14008044b
```

**Alignment.** The prologue is `MOV RAX,RSP` + two stores, eight `PUSH`es (64 bytes) and
`SUB RSP,0xc8` (200 bytes). Entry `RSP` is 8 mod 16, so after the prologue it is
`8 - 200 = 0 mod 16`, and every call site in the function keeps it there.
A mid-function site therefore must **not** add `SUB RSP,8`; a function entry must.

## The walker model

```text
top   = min over the ship's walker legs of top_speed_kmh              (from walkers.json)
force = sum over the ship's walker legs of (m_mdl_leg_force * damage)
ratio = force / (mass / mass_per_leg_force)
speed = top * min(1, ratio) ^ capacity_exponent                 km/h
bank  = 0.5 * (1 + (speed / 3.6 / 50) ^ 2) * mass * 9.82        map thrust per bank
```

Damage is the game's own map-thrust factor, `0.5 + 0.5 * health/maxHealth` (reused so a damaged leg
weakens the walk instead of only looking dead).

**Calibration.** `mass_per_leg_force: 1250` comes from the test ship `Ships/walkersmall.seria`
(mass 802 883, four `MDL_LEG_WALKER_FAST` parts at 400 force each, gyro fitted).
A leg is a thigh plus a calf, so the four parts are 1 600 force against a demand of 642, ratio 2.5.
The log line prints the live mass, the leg parts, the force, the demand, the ratio and the walk speed,
so a new hull can be calibrated from one line without guesswork.
The top speed is a mod concept, so it lives in the config; no vanilla Stats field means "top speed",
and `m_mdl_thrust_map` is the engine map thrust (`+0xfc`), which the hook does not touch at all.

**Engine gate.** A part with `m_category` bit `0x100` makes the ship a non-walker, and the hook
returns without touching anything.
The category is read from `GetStats([part+0x188]) + 0xb0`, which is the game's own definition; the
leg bit is `0x2000`.
The logic id `400` is the vanilla leg logic and the parts keep it, but the registry in the config is
what makes a leg a *walker* leg.
A leg pair is two parts, so the force of both is counted automatically.

## Fuel

The game already sums `m_mdl_fuel_need` (`Stats+0xd0`) over tankless parts into `+0x1648`
(`0x1400720ef..0x140072159`, perk 3 scales it), so a leg joins the ship's fuel need with no code.
The dependency's `fuel_multiplier` penalty is added once per ship at the hook, into `+0x1648` and
`+0x1650`.

**The burn gate (found 2026-12-05).** `UpdateStrategicFleet` burns fuel in one place, and a *grounded*
fleet only reaches it while it is climbing:

```text
140112e5d  [fleet+0x460] = 0                      the "burned fuel this frame" byte
140112e64  UCOMISS altitude, 0
140112e6a  JNZ 0x140112e76                        in the air -> burn
140112e6c  COMISS XMM7, 0                         XMM7 = this frame's vertical step (+-9000 / 0)
140112e70  0f 86 b2 00 00 00  JBE 0x140112f28     on the ground, no climb -> no burn   <- patched
140112e76  UCOMISS XMM8, 0                        XMM8 = frame dt; zero when paused
           ... vtable+0x178 (the fleet's side, +0x128): player > 0 -> every ship's map speed must
               be non-zero, else the burn is skipped again
140112efd  CVTSS2SD / MULSD [RSI+0x4b0] / CALL Escadra_BurnFuelAcrossMissiles 0x140111cc0
```

The grounded alternative at `0x140112f39` (reached through the skipped branch) burns
`0.1 * dt * +0x4a8`, but it also requires `Profile+0x2f1` (`m_burn_fuel`, registered at
`0x140298c71`; set by `Dialog_ExecuteChoiceActions`) and a positive side, so it is not what normal play
uses.

**The hook.** `0x140112e70` (six bytes) is replaced by [`patches::fuel_trampoline`]:
`COMISS XMM7, XMM9; JA burn` reproduces the stock test before any call can clobber the flags; then
`walker_burns_fuel(fleet)` answers true for an all-walker fleet that is moving (`motion::moving`), and
the trampoline jumps to `0x140112e76`, the flying path. A parked walker is sent to the stock skip, so
walking still costs nothing while standing still. `fuel_burn` (config, default true) disables the
extra path.

The two fleet need aggregates are built in `Escadra_RecalculateAggregateStats` (`0x14011b450`):

```text
+0x4a8 += (min member speed / ship map speed) * ship fuel need
+0x4b0 += (max(fleet speed, 25) / ship map speed) * ship fuel need      <- what the burn uses
+0x4b8  = (fleet fuel +0x498 / +0x4a8) * min member speed
```

`+0x498` is the fleet's `m_tele_fuel_total` (a double, the sum of the ships' `+0x1638`), and the
per-frame burn is `dt * +0x4b0`. A ship whose map speed is 0 cancels the whole fleet's burn, which is
also why a walker with a zero top speed never pays.

Vanilla consumption scale reference: `Escadra_GetFuelRate 0x1400f6ab0` =
`(fleet +0x498 / fleet +0x4a8) * fleet +0x494 / 1000`, tapered below 25 km/h.

## The squad screen filter

`Precombat_SplitFleetIntoReserveLists 0x1402d9500` walks the fleet and appends each ship to the reserve
or the loadout list, but only when `Creature_HasTWRStat 0x140073450` returns true:

```text
140073450  CMP qword [RCX+0xaa8], 0x10      ship name capacity
140073468  CMP qword [RCX+0xaa0], 5         name length
140073472  CMP dword [RDX], 0x61746954      "Tita"
14007347a  CMP byte [RDX+4], 'n'            "Titan" -> valid
140073480  MOVSS XMM1, [RCX+0x1604]         battle TWR (m_tele_dynamic)
140073490  JNZ -> valid                      any non-zero value passes
```

A walker's battle TWR is zero because nothing feeds the battle thrust sums, so the ship was dropped
from the list entirely.
The hook runs at `0x140080443` (right after the per-part loop, before both TWR derivations) and adds
**twice the map bank to each battle bank** (`+0x1664`, `+0x1668`), so the game derives a battle TWR of
its own, twice the map TWR, exactly the relation a vanilla engine has (`m_mdl_thrust` vs
`m_mdl_thrust_map`).
Nothing physical changes: in-battle force comes from `Engine_ApplyThrustForce`, which needs an engine
part.

Both accumulators are zeroed per frame by `Creature_ResetStatAccumulators` (`+0x1664` and `+0x166c` are
written as qwords, covering `+0x1668` and `+0x1670`), so the add cannot drift.

## The fleet stays on the ground

`UpdateStrategicFleet` (`0x140111ff0`) owns the whole fleet altitude state: `m_altitude` (`+0x168`),
`m_altitude_need` (`+0x368`), `m_velocity_coef` (`+0x464`, the map throttle) and `m_engines_on`
(`+0x461`).

**Fleet classes.** One pass over the fleet's ship list classifies it (`FleetKind`), cached for a second:

```text
NoWalker    no walker at all          vanilla altitude and movement, untouched
AllWalkers  every ship is a walker    grounded, walks, hears walk_sound
Mixed       walkers plus flyers       grounded, but the movement gate refuses it (inert)
```

`grounds()` is `!= NoWalker`, `may_walk()` is `== AllWalkers`.
A property that is not a ship (an evac pod, a missile) has no part list and is not counted, so it cannot
turn a walker fleet into a `Mixed` one.
The user's decision (2026-12-05): a mixed fleet is inert rather than carrying flyers for free — it burns
no fuel, so the balance question disappears, and the player splits it.

Each frame it reads the need, picks a vertical step of `+-9000 * dt / 400`, resolves the frame's
altitude, and then runs a takeoff branch or a landing branch.

A climb request can arrive from four different places, all earlier in the frame:

```text
!ClickFunc                     need = 9000 in six blocks              0x14013261c .. 0x140133be5
Escadra_ApplyMapModeFields     altitude = need = 9000, throttle = 1   0x1400f938e / 0x1400f9398
UpdateStrategicFleet (route)   need = cruise altitude (+0x370)        0x140112d90
UpdateStrategicFleet (AI)      need = cruise altitude, non-player     0x140112d90 via 0x140112d8a
```

Patching those one by one is what made the first version of this mod walk on the first order and fly
afterwards: only the route store was covered, and a real order sets the need from `!ClickFunc`.

The mod therefore patches the **single read** of the need that the state machine uses:

```text
140112df8  MOVSS [RBP-0x70], XMM9
140112dfe  MOVSS XMM0, [RSI+0x368]     8 bytes stolen, resumes at 0x140112e06
140112e06  MOV EAX, 0xffffdcd8         the -9000 / +9000 vertical step
```

The trampoline calls `hold_walker_grounded` and then **replays the load**, so the machine reads `0`
for a walker fleet and behaves exactly as it does for a fleet that is already where it wants to be:
no climb step, no takeoff branch, and the stock store at `0x1401134a1` writes `0`.

Suppressing the takeoff branch also suppresses everything else it does, which is the point:
`engine_ignit_int` and `env_horn` (now the mod's `start_sound`), the `MAPMODE_THRUST_SLIDER` reset, and
the per-missile map-state clear.
The order itself still sets the throttle: the click handler writes `m_velocity_coef = 1.0` next to each
`need = 9000`, and the mod's hook repeats that write on the same frame so an order starts the walk at
full throttle even when the takeoff branch is skipped.

The walker test caches its verdict per fleet for one second (`FLEET_CACHE`), so the ship and part scan
runs at most once a second per fleet rather than on every map tick.

That is also the whole radar story: `Fleet_DetectionStrength` derives its horizon from both fleets'
altitudes (`hf_notes/docs/findings/strategy/fleet-altitude-and-detection.md`), so a grounded walker
gets the landed range without any radar patch.

A grounded fleet is also a *parked* fleet in vanilla, through two separate mechanisms:

* `0x14011353d` (`JZ 0x140113b10`): when the altitude is 0 the whole movement block is skipped.
  The gate trampoline asks `allow_ground_movement`: an **all-walker** fleet always takes the movement
  block, a `Mixed` fleet is refused (it stays inert), and everything else keeps the stock
  `altitude != 0` test.
* `Escadra_RecalculateAggregateStats` (`0x14011b450`) computes the travel speed in **two** stores:

  ```text
  14011b8a7  +0x158 = min member speed (+0x494) * m_velocity_coef (+0x464)
  14011b9c9  +0x158 = that * pow(clamp(altitude / 9000, 0, 1), 1/3)
  ```

  The cube root is 0 on the ground, so a grounded fleet has **no travel speed at all** and never moves,
  whatever the throttle says.
  The hook at `0x14011b9d4` runs right after the second store and, for walker fleets only, writes
  `min member speed * throttle` back: the altitude term is dropped and the map speed lever is kept.
  (An earlier build wrote the plain member speed there, which is why the lever did nothing, and for one
  build it was removed altogether, which is why walkers could not move at all.)

Together they let a walker fleet move at its own pace while the vanilla altitude state (and therefore
the landed radar range) stays untouched.

## Map audio

The player's fleet gets its own per-frame audio block in `UpdateStrategicFleet`
(`0x140114c00` onward), keyed on values the mod now controls:

* `+0x460` (a `byte`, internal — no property name) is "this fleet burned fuel this frame": `0` makes
  the engine loop silent, `1` plays it at `(9000 - altitude)/9000 * 0.5 + 0.5`. The takeoff branch sets
  it, and a grounded walker never burns fuel, so it has no engine loop — that is the "missing flying
  background".
* the ambient `turbine_01` loop (`playSFXSound_` kind `7`, loop flag `1`) plays for every fleet; its
  volume is `(9000 - altitude)/9000 * 0.9 + 0.1` written into eight floats at `ship + 0x624`, so a
  grounded fleet hears it at full volume and with pitch `speed / 14000`.
* `0x140114cf0` is the only fleet call site of `turbine_01`; the other xref is
  `Sound_UpdateCombatRocketNoises` (`0x14006b787`), so a name swap has to be gated on the call site
  and not just on the name.
* the ignition is `playSFXSound_(0xc, "engine_ignit_int", Level_m_world, 100, 1, null, null, 0, 0, 0,
  0, 0, 0)` followed by `env_horn` at `50`, both inside the takeoff branch.

`src/sound.rs` plays the configured `start_sound` with vanilla's own argument list on the frame a
walker fleet is ordered to move (once per fleet per second, so rapid orders repeat it — user decision
2026-12-05: that is the acknowledgement, and the sample is configurable rather than rate-limited).
The walking loop is a **name swap at the ambient loop's own site**, not a second sound:

```text
140114ced  MOV R8, R12                       owner = the map ship
140114cf0  LEA RDX, [0x1403562a8]            "turbine_01"   7 bytes stolen <- patched
140114cf7  LEA ECX, [RBX+0x7]                kind = 7
140114cfa  CALL playSFXSound_                loop flag 1, volume ship+0x640, pitch ship+0x644
140114cff  JMP 0x140114b7d
```

The replaced `LEA` is RIP-relative, so the trampoline cannot replay it: it always writes `RDX` from the
hook's return value (`MOV RDX, RAX`), returning the vanilla literal for every fleet that is not the
player's walker.
The gate is the site itself: this is the only *fleet* `turbine_01` call in the build, so the battle
`Sound_UpdateCombatRocketNoises` call is untouched.
Because only the name changes, the game keeps its channel, its `(9000 - altitude)/9000 * 0.9 + 0.1`
volume ramp and its `clamp(speed/14000, 0.1, 1.0)` pitch.

**Pitch and volume.** The pitch clamp is why the walking loop was almost inaudible: a grounded fleet
runs at `0.1`, i.e. a ten times slowed sample. Two sites, both register-relative and replayed:

```text
140114c9a  LEA RAX,[R12+0x644]            the live pitch scale
140114ca2  MOVSS [RAX], XMM0              8 + 4 bytes stolen <- patched, resume 0x140114ca6
140114ce9  MOVAPS XMM3, XMM14             base volume, XMM14 = [0x140354834] = 40.0
140114ced  MOV R8, R12                    4 + 3 bytes stolen <- patched, resume 0x140114cf0
```

`pitch_trampoline` replays the pair, moves `RAX` to `RCX` and calls `fix_walk_pitch`, which writes
`walk_sound_pitch` for an all-walker fleet.
`volume_trampoline` replays its pair, calls `scale_walk_volume` (returns vanilla's `40.0` read from the
constant, times `walk_sound_volume`) with `ReturnType::Xmm0`, then emits `MOVAPS XMM3, XMM0`.
**Trap paid for here:** the first pitch hook stole only the four-byte store; patchy refused it
("patch requires at least 5 source bytes") and the pitch silently stayed at `0.1`, which is why the loop
stayed barely audible through four builds. The install now logs `ERROR` for these two, and every hook
steals at least five bytes.

## The walk cycle

`walk_cycle_sound` is a repeating one-shot, not a second loop: it is ticked from the **pitch hook**
(`0x140114c9a`), which is the per-frame store of the pump.

```text
140114ca2  MOVSS [RAX], XMM0        pitch, hit every frame      <- patched
140114ca6  LEA RCX,[R12+0x640]      fade-volume pointer
140114cae  COMISS XMM9,[RCX]
140114cb2  JBE 0x140114b7b          the whole call setup below is SKIPPED here
140114ce9  MOVAPS XMM3,XMM14        base volume                 <- patched
```

The first version ticked the cycle from the volume hook and produced roughly one step per loop start:
the name/volume/call tail only runs while the fade volume is still rising.
The pitch store sits before that branch, so it runs every frame the fleet is on the map.
No extra patch site is involved.

```text
interval = walk_cycle_seconds / (max(throttle, walk_cycle_min_throttle) * speed_factor)
throttle = fleet + 0x464 (m_velocity_coef, the map speed lever, 1.0 = full)
speed_factor = 2 while the map's speed-up key is held, else 1
```

"Walking" is measured from the fleet's **map position** (`+0x150`), not from the travel speed: the
speed (`+0x158`) is `min member speed x throttle` and stays above 0 after the fleet has arrived, and
the route target can sit a waypoint ahead. Each frame the hook compares the position with the previous
frame's and remembers when it last changed; a fleet that has not moved for `1.0` simulation seconds is
parked, its schedule is pushed forward, and the next walk waits a full delay again. A single still
frame between waypoints is therefore not a stop. `walk_cycle_min_throttle` (`0.01`) keeps the divisor
away from zero, which turns a standstill into the longest gap instead of an infinite one; at the
shipped numbers the ladder is 1 s at full throttle, 2 s at half, 100 s at the clamp, and half of each
while the map is sped up.

**Clock.** The schedule runs on `GameClock` (`0x143a119c0`, a `double`), which `!FrameFunc` advances by
`time_related_global_` every frame and does not advance at all while the freeze byte is set. That is
what makes the pause silent: the HGE application timer (`HGE + 0xd68`) is wall-clock time, added up in
`HGE_System_Start` from the real frame delta, and it keeps running while the map is paused, so it
cannot drive a gameplay timer. A clock that jumps backwards (a new campaign, a battle hand-over)
restarts the schedule instead of playing immediately.

**Speed-up key.** The map's own fast-forward is not a code-visible global (the day clock and the fleet
sim both advance by the map step passed in by the caller, and `coreTimeWrap_` is only written by the
`CORE_TIMEWRAP` reset), so the mod reads the binding the manual and the input code share:
`Config.ini`'s `binding=4102|<code>` (`0x1006`, `TITLE_CTRL_BOOST` / `Input_KeyDown`'s shift timer),
polled with `GetAsyncKeyState` once per frame. The file is the game's own, so a rebound key is followed
without another config key; when the line is missing the default is `VK_SHIFT` (`0x10`).

**First step.** The schedule is created one interval in the future, so the walk starts with the rumble
and the first footstep lands one delay later. Any silent path (empty name, zero volume, unreadable
fleet, no world node, wrong `playSFXSound_` bytes) is a no-op, and those paths are what the tests cover.

## The mixed-fleet warning

The warning is **drawn by the mod and touches no game state**. The first attempt reused the game's own
`m_nomove` (`creature + 0xb74`) so the vanilla label would appear for free — it does block fleets, and
the mod's "clear only while it still equals our value" sentinel broke because the game decays the value
in real time, so ships stayed immobile forever. Removed.

What is used instead is the draw call `displayLables` makes, and nothing else:

```text
14010a980  MOV RAX,RSP / PUSH RBP / PUSH RBX      5 bytes stolen <- patched, resume 0x14010a985
           param_1 = map view (RCX), param_2 = object (RDX), param_4 = screen anchor Vec2 (R9)
```

`displayLables` is called once per labelled map object per frame by `Map_DrawMarkerAndLabels`
(`0x1401053c6`), so its entry has the object and its screen position, inside the map's render pass.
The trampoline pads the entry (`SUB RSP,8`, a function entry is 8 mod 16), calls `draw_warning` with
`(object, screen, view)` and then replays the prologue.

`draw_warning` only draws for objects `cached_fleet_kind` already knows as `Mixed`, so a city or a
missile that reaches the same function is never inspected.
The draw is the pair `hf_wish_tilt` uses in play:

```text
Font_SetupByName("dinpro_14_med", 1.0, 2, Color_SetPulsingAlpha(0xffffcc00, 10.0)) -> font
displayLableRotation_(font, x, y + view[0x1b4] + 26, 2, text, 0, 0, 0.0, 0.0)
```

`y + view+0x1b4` mirrors what the map labels themselves add; the `+26` puts the line below the marker
because the game's own labels stack upwards. The text is a leaked `CString` (config string), so the draw
allocates nothing; the pulsing colour is vanilla's warning blinker.

## The battle spawn

A battle spawn places a ship and then folds its gear; a walker is put down on the terrain instead,
with the legs already deployed.

**The choke point.** Every battle spawner ends up in `ShipLink_SnapAllBodies` (`0x1401bccb0`):

```text
1401bccb0  TEST RCX,RCX / JZ ret          creature, heavy flag
1401bcccf  CALL Node_GetRootPart          the frame part
1401bcd1e  ... walk the frame's children, ShipLink_SnapBodyToAnchor(joint, 1.0) for each leg
1401bcded  41 c7 86 48 0b 00 00 01 00 00 00   MOV dword [R14+0xb48], 1   <- patched
1401bcdf8                                     epilogue
```

`ShipLink_SnapBodyToAnchor` (`0x1401bcab0`) is the pose code: for a body with `logic == 400` it sets
`angle = frame angle + limit + m_angle_reference`, `logicState = 1`, moves the body so the joint pins
coincide, updates the strut length and sets its stiffness to `10.0` Hz, then recurses down the chain.

**The deployed pose is the same call with the other limit.** The limit it picks is
`m_cw (+0x110) ? m_angle_max (+0x100) : m_angle_min (+0xfc)`, and the state machine's deploy target
is the opposite one, so the hook flips `m_cw` on every leg revolute joint, calls the game's own snap
for each, flips them back, then writes what the deploy state machine writes on arrival:
`logicState = 3` per leg part and the strut stiffness `clamp(mass / (leg force * 1000), 3.0, 10.0)` Hz.
The replaced store then writes `3` instead of `1`, which is the creature's gear aggregate.

Reusing the game function matters: it moves the body so the joint anchors coincide
(`setXposYpos`, shiftA/shiftB through each node's transform), so the joints are consistent when the
first physics step runs; setting the angle alone would leave the pins apart and the solver would
snap them.

**Leg parts and joints.** A leg part is `logic == 400` (`+0x3c4`, `logicState` at `+0x3cc`); its
revolute joint is the `type == 1` joint in the part's own joint list (`Body + 0x230`, a `DLL<Joint>`
with `next` at `+0` and the joint at `+0x10`) whose `linkB` node (`+0x88`) is that part and whose
`state` (`+0x48`) is non-zero. The strut is the `type == 0` joint with the same B side; its b2
distance joint (`Joint + 0xc8`) carries the stiffness at `+0x80`.

**Placement.** After the pose, the ship is put down with:

* the terrain at the frame part's x from `Landscape_GroundHeightAt`
  (`0x1402ee0c0`, out `Vec2`, at `Vec2`, segment index), the same heightmap the ground spawner uses;
* the lowest point of the creature = the maximum of `world y + oriented height / 2` over every part,
  where `world` is the game's own composed point (`Body::get_world_pos`, vtable `+0xe8`, applied to
  the part's centre at `+0x210`), because **`Body + 0x128/+0x12c` is local to the master**: a mounted
  part's field is an offset inside the frame, not a world position;
* a `delta = (surface - spawn_clearance) - lowest` applied **only to parts that own a b2 body** (the
  frame and the free bodies: legs, guns, engines) with `safeSetBodyPosition` (`0x1400521f0`, which
  moves the b2 body too), plus the hull centre at `+0x1844`.

The creature's own `+0x128` is **not** its world position (`Creature_SpawnFromTemplate` sets it to
`0, 0`); the frame part carries the real one, hence `Node_GetRootPart` (`0x140048fc0`).

**Why only the b2 bodies move.** A mounted part owns no body (its fixture lives on the frame) and its
position field is relative to its master, so it already follows the frame. Adding `delta` to that
field as well displaces it a second time: 0.8.1 did exactly that and the hull blocks ended up ~200
units below the legs, with the camera chasing the average of the displaced parts.

**Which spawns.** The return address of the replaced store's caller decides. Only the battle
spawners are settled (`SCR_COMBAT_SpawnPlayerShip`, `BattleSpawner_SpawnShips`,
`Battle_DeployFromReserve`, `Reserve_SpawnShipsOnGround`, `deployFromReserve`,
`Battle_SpawnQueuedShipForSlot`); `SomethingWithLevelSerias` calls the same function four times while
it sets a level up, and those ships must keep vanilla behaviour.

**Not covered.** `BattleSpawner_SpawnShips` takes the fold path only when it found no free spawn
span; its normal path already places the enemy on a surface and deploys the gear with the animated
command 410 (`Creature_BroadcastCommand19A(creature, 3)`), so an AI walker still unfolds over three
to four seconds.

## Battle walking (parked)

Phase 2, the kinematic battle walk, was built, played once and rejected as unpleasant.
The complete experiment (source, config, hook site, crash fix and the redesign notes) is parked in
`attic/phase2-battle-walk/`.
The active mod has no in-battle movement.

**Engine fact from that experiment:** `!FrameFunc` runs `SomethingPhysicTask` `0x140286380` *before*
`SomethingInputTask` `0x14018dbf0`, so any hook that must move a body before the solver cannot live in
the input path.

## Editor designation

While a part is held in the shipyard, the designation key cycles the part's role (front/back,
left/right, thigh/calf) so the gait can phase the legs later, and the current role is drawn in the
bottom-left corner.
The role is an int, `Body.m_logic_i1` at `+0x3e4`, written as `m_logic_i1=` in the ship file.

```text
140303fb4  CALL Editor_DrawShipInfoOverlay          (qol detours this call)
140303fb9  MOV DL,1
140303fbb  MOV RCX,[0x143a13950]                   7 bytes stolen (RIP-relative)
140303fc2  CALL 0x140083b50                        resume here
```

The site is right after the editor's overlay call, the same point where qol's manual-elevation
readout draws: the editor's render target and projection are still bound.
The stolen load is RIP-relative, so the trampoline cannot replay it; it rebuilds it as
`MOV R11, 0x143a13950` + `MOV RCX, [R11]` (`R11` is caller-saved and dead after the preceding call).
The site is mid-function, where the game's own frame keeps `RSP` 16-byte aligned, so the trampoline
must **not** add `SUB RSP,8`.
The held body is `0x1403c0d88` and the editor flag is `0x1403ef368`, the pair qol reads.

The readout is two lines, `DESIGNATION:@<name>` (`@` is the game's line break, so the role sits under
the label and the line stays out of the part menus), drawn with `Font_SetupByName` `0x1401a8710`
(`fixed_16`, white, blend 2) and `displayLableRotation_` `0x14016eb40` at `(24, 1020)`, alignment 0
(left) in the editor's 1920x1080 frame.

**Why not a name suffix.** `loadShipBackups_ 0x14023cd00` (`initGame` -> `PreLoadLibraries`
`0x140233710`, only when `CORE_LAST_LOADED_VERSION` differs) rebuilds every saved design through
`DefinePart 0x14021b190`, which looks a part up by `m_oid` and returns `0` for an unknown name.
One unknown name takes the `RECREATE_SHIP_INCORRECT_OBJECT` branch and aborts the whole design, so an
oid suffix would break every ship at the next game version change.
`m_logic_i1` is read by `bodySecondaryInit` at `0x140027495` and written by `SerializeHeader`
`0x140050e9b`; nothing in the leg logic (`m_logic = 400`, which uses `logicState` `+0x3cc`) reads it.
The one other writer, `Shipworks_BuildResultCards` `0x1400dd74c`, writes it on the result-card body
it creates, not on ship parts.

## Traps

* The `0x1_XXXX_XXXX` literal grouping must keep nine hex digits: `0x1_4048_fc0` is `0x14048fc0`,
  not `0x140048fc0`. A short constant is still a plausible address inside the image, so the game
  faults *inside* it (0.8.0 crashed on every battle load at exactly the bogus `Node_GetRootPart`).
  `battle::tests::the_game_functions_are_the_documented_addresses` pins the seven addresses.
* The creature's own `+0x128/+0x12c` is not its world position; the frame part carries it.
* Both map banks are tested against `1.0` and `+0x160c` is zeroed when either is below it, so the mod
  always writes the same value into both.
* `m_category` bit `0x100` on a leg would silently disable the whole walker, and spasm codes
  `0x66`/`0x67` would make the game treat the leg as an engine bank in battle.
* `GetStats` per part per frame is the only per-part cost; the part list is walked once per ship per
  frame.
* **Never replay a RIP-relative instruction from a trampoline.** A trampoline lives at a different
  address, so the replayed displacement resolves against the trampoline, not the original site.
  The parked walk experiment crashed its first battle this way (`MOV RCX,[0x143a33c20]`; ntdll access
  violation at `A9C91598`): steal position-independent bytes instead, or write the load yourself.

## Open items

* Fuel drain on the map is data-only and not yet verified in play.
* The battle ground spawn is verified in play (0.8.2, 2026-12-05: legs down, one rigid ship).
* Phase 1.5: the ground sample is the heightmap only, so a spawn above a tower lands inside it.
  The level's bodies need a downward cast (the enemy spawner's `Bodies_FindFirstHitOnSegment` does
  that already).
* Phase 2 (kinematic walking) was built, played and rejected as unpleasant; it is parked in
  `attic/phase2-battle-walk/` with a redesign note. A future attempt needs acceleration, a gait and
  legs that drive the hull rather than a rigid per-frame teleport.
* The mixed-fleet warning is one line below the marker; a second line or an x-ray panel badge is not
  done (whether the `@00` line code works through `displayLableRotation_` is untested).
* A per-leg or per-ship walking loop (the loop is one sample for the fleet).
* AI walker fleets: an AI fleet re-sets its `m_altitude_need` from the route logic every frame, so the
  takeoff branch runs again each frame for such a fleet (one ignition sound per second at most, and
  the mod clears the need just after). Only the player's fleet plays the configured start sound.
