# Phase 4: a 3D-looking, leg-driven gait (design draft)

Status: design discussion, 2026-12-05; the lift probe (staged plan item 3) is built and awaiting its
play check.
The active release is phase 1 only (ground spawn).
This page is the authority for the phase-4 design until code exists.

## The brief

A full 3D-looking gait.
Every leg is a "Г" (thigh + calf at ninety degrees), and the right-side legs mirror the left.
The ship should look like it has **four legs in 3D and two in 2D**: every visible leg is duplicated
on a lower visual layer, so each leg part exists twice.
The duplicates are designated manually (right/left, front/back, thigh/calf).
The ship must move **through the legs' motion and their contact with the ground**, not through a
separate force or a teleport.

## What the engine already gives us

The battle ship part and joint model is documented in
`hf_notes/docs/findings/physics/landing-legs.md`; the short version:

* A leg is two parts (thigh + calf), each a free `Body` with its own b2 body, master `GlobalNode_`.
* A leg has, per articulation, a **revolute** joint (`Joint.m_type = 1`) and a **distance strut**
  (`m_type = 0`, b2 distance joint, frequency 10, damping 10), both serialized in the ship design.
  The walker design has exactly this: hip revolute + hip strut, knee revolute + knee strut.
* The revolute motors are **passive until commanded**.
  The gear state machine (`creatureLogic`, leg case) drives them with `Joint_SetMotor(joint, ±0.5,
  m_mdl_leg_force)` and stops them within 0.1 rad of the target; the strut frequency/length is
  written on arrival.
  That is the model a gait controller should reuse.
* **A ship's own parts never collide with each other** (`ShouldCollide`: same owner group, and
  parent/child/grandparent pairs, are rejected).
  Two legs can therefore occupy the same 2D position without fighting; they only see the ground,
  the enemy and shell contacts.
  This is what makes a real four-leg rig possible in a 2D physics world.
* **Depth is a render field, not collision.** `Body.m_z` (`+0x90c`) is inherited and multiplied
  down the master chain; `Body_ProjectPointToScreen` divides by it and `Body_UpdateRenderTransform`
  scales by it, so a larger z draws the part smaller and closer to the screen centre (behind).
  Vanilla background art already uses it (`m_z=1.1` crowd, `m_z=1.2` rock walls).
  `m_stage` (`+0x8d8`) is *not* depth; it is a sprite/stage condition.
* Mounting is data: a leg pin is a `Slot` (`m_type` 274 on the leg's hip, 282 on the knee), the
  block provides grid slots, and the joint set (`shiftA/shiftB`, limits, reference, motor) lives in
  the design's `Joint` objects.
  A second leg per hip is a second set of joints, not a new physics feature.

## The rig

Four physical legs, two per visible position:

| role | segments | depth | gait phase |
|---|---|---|---|
| front near | thigh + calf | `z = 1.0` | 0.0 |
| front far | thigh + calf | `z = 1.06` | 0.5 |
| rear near | thigh + calf | `z = 1.0` | 0.5 |
| rear far | thigh + calf | `z = 1.06` | 1.0 (wraps to 0.0) |

That is eight leg parts.
Both copies are **real legs**: the same exact leg pieces, the same 2D hip and foot positions as
their twin, their own b2 bodies, revolute motors and struts, and both push the hull through the
ground.
"Physical" here means nothing more than that; the far copy is not offset in the plane.
Their only differences are the render depth (`m_z`, purely visual: it is read by the projection and
scale in `Body_UpdateRenderTransform`, never by collision) and their gait timers.
Because own parts do not collide, the coincident bodies are free to be in different gait phases;
the gait, not the solver, separates them in time and in the image.

Recommended gait: a **diagonal trot**.
Divide one step cycle into phases 0..1.
Front-near and rear-far get phase 0; front-far and rear-near get phase 0.5.
Each leg is in stance for the first ~55-60 % of its phase (foot planted) and in swing for the rest.

```text
phase   0.0        0.1        0.5        0.6        1.0
FN      |==== stance ====|---- swing ----|
FF      |---- swing ----|==== stance ====|
RN      |---- swing ----|==== stance ====|
RF      |==== stance ====|---- swing ----|
```

At every moment the body is carried by a **diagonal pair**, one foot at the front and one at the
rear (FN+RF, then FF+RN), which is what keeps a four-legged animal stable.
Because the duty factor is above 0.5 there is a short double-support overlap when the pairs swap,
so the hull never balances on one foot.
In a side view the two visible (near) legs, FN and RN, are half a cycle apart and alternate; the far
pair does the same, half a cycle out of phase, so the silhouette reads as four legs in a trot.
The body rises slightly as a pair takes the load and falls as it pushes off, twice per cycle; that
bob can be tuned with the stance knee.
A four-beat walk (always three feet down, slower, more code) and a bound (front pair together) are
possible later; the trot is the cheapest convincing pattern.

Depth is authored as `m_z` on the far thigh and calf prototypes (or written by the mod at battle
start, since the design save does not carry `m_z`).
Do **not** move the far legs' 2D position to fake depth: it would change their contacts.

## Mounting two legs per hip

The current walker mounts one leg per `MDL_FERMA2X2_01` block.
The block already carries several grid slots; a leg pins by its hip slot (274) and the editor
creates the revolute + strut set.
First data experiment: place two legs on one block in the editor and inspect the saved `Joint`
list.
If both attach, no new part is needed.
If the editor refuses the second leg, add a mount block: clone the ferma, give it two hip pins (a
second 274/282 slot pair at a small offset), and let each pin take one leg.
This is `parts.seria` authoring, not code.

### What the data says (2026-12-05)

**The rig is legal at the data level, and the engine does not care how many legs share a block.**
Three facts settle it:

* Mounting is **pin pairing, not a slot index**.
  `Body_LinkAdjacentParts` (`0x140053110`) walks the two bodies' pin vectors (`Body + 0x350`), skips
  pins that are already paired, and pairs one pin of each body when their mount masks intersect,
  their connector flags at `+0x84`/`+0x85` are complementary, and the two pin positions are less
  than one unit apart (it then calls `Body_TryPairWith`).
* A leg's hip pin is type **274** (`0x112`, the slot in its own prototype at `(0, -5.714)`), and the
  only pin on a ferma block whose mask intersects it is the block's **master pin**, type **2003**
  (`0x7DF`, emitted at the block's origin by `Editor_GenerateSlots` `0x14020c010` for the block
  categories).
  The block's border plugs (5) and cell pins (`1609`) do not intersect `274`, so the leg can only
  bind to that one point.
* In a **saved** design only the leg side records the pair (`Slot.m_block.id` = the ferma body,
  `m_bind = 274`); the block's master pin is written with no `m_block.id` at all
  (`Ships\walkersmall.seria`).
  Nothing is consumed on the block side, so a second leg's pin has the same free target.

So two legs both snap onto the block's single master pin, i.e. they end up **coincident**, which is
exactly what the rig wants, and their joints are ordinary revolute + strut sets.
The editor behaviour is still the thing to confirm by hand; the data only says it has no reason to
refuse.

**The offline half of the experiment is done**: `Ships\walkersmall2.seria` is `walkersmall` with the
left leg assembly duplicated (two Bodies, four Joints) onto the same ferma block
(`4000037892955798208`).
Its saved joint list on that block is

```text
revolute  ferma -> thigh A   shiftB (0, -5.714)   ref +1.5708  max 1.57079
strut     ferma -> thigh A   shiftA (3.571, -16.843)  shiftB (0, 6.788)   length 23.28
revolute  ferma -> thigh B   (identical to A)
strut     ferma -> thigh B   (identical to A)
revolute  thigh A -> calf A  ref -1.5708  min -1.58249
strut     thigh A -> calf A  length 23.36
revolute  thigh B -> calf B  (identical to A)
strut     thigh B -> calf B  (identical to A)
```

i.e. two full four-joint sets on one block, with the two assemblies at identical positions.
The file parses as 6 leg parts and 14 joints, and `walkersmall` itself is untouched.
Loading it in a battle is the in-game half of the experiment; the mod's leg walk already counts all
six parts.

The editor test is still worth 30 seconds: drop a second leg on a leg-carrying ferma, save, and look
for the second revolute + strut pair in the design.
If the editor instead attaches the leg to the *first leg* (mask `282` intersects `274`) or refuses
the drop, the fallback is the two-pin mount block above.

### Play check 2026-12-05: the clone stands but is unpowered

Loading `walkersmall2` in a battle showed the duplicated pair **deployed** (the mod snaps every leg
part, so they stand) but **without power**: only one joint body per hull block/ferma actually works
in the vanilla build, which is the mount limit the user described.
So the engine accepts the duplicate *data* and the mod finds three assemblies, but the ship builder
only wires one joint set per block; the clone cannot be driven by the vanilla gear logic or by a
gait controller.

The workaround is on the design side, and the user owns it: two ferma blocks nested through child
parts, or a leg mount on the outer slot of a 2x1 hull, so that a correctly mounted block carries two
leg pairs at (essentially) the same 2D point.
What the mod needs from that rig is only this: **each thigh must have its own revolute whose A side is
a hull-side body and its own strut**; the mod walks the part list and the joints, so it does not care
which block or slot they came from.
A small hip offset between the twins is harmless — every leg gets its own IK target — it only makes
the two silhouettes overlap imperfectly.

This is required from **staged plan item 6 (the far pair)**, not before: the IK probe and the near-pair
trot use the two legs on the two existing blocks, one assembly each.


The duplicate legs should be **designated manually**, because the engine cannot classify a leg
reliably once legs may have a different number of joints (a two-joint Г leg, a three-joint leg with a
claw) and because both copies use the same prototypes.
The unit of designation is the **leg assembly**, not the part.

Proposed editor interaction: in the shipyard, right-click a leg assembly (any joint body) and the mod
cycles that assembly through its available behaviors instead of the vanilla part pick.
Four behaviors: front-near, front-far, rear-near, rear-far.
The segment roles follow from the chain, from the hip outward: thigh, calf, claw.
That handles two- and three-joint legs with no per-part tagging.
The far behaviors are the same leg pieces with `m_z` applied at battle start; nothing about their
data differs except the tag and the gait phase.

Persistence: the tag should live in a serialized Body field the leg logic does not use.
`logicI1..I4` (`+0x3e0..+0x3ec`) are written by the design serializer (`m_logic_i1..i4`) and the leg
state machine only reads `logicState` (`+0x3cc`), so `logicI1` is the candidate.
First data test: set it in the shipyard, save the design, and confirm the value is written to the
`.seria` and survives a reload.
If the editor does not preserve it, fall back to a sidecar keyed by the design name and part id.

Right-click currently picks up the whole assembly (or the ship, when the leg is mounted), so the
cycle should either use a modifier (for example Alt+right-click) or only replace the pick when the
cursor is over a leg and leave vanilla selection everywhere else.
Which one is preferable is an open decision.

## The gait controller (mod side)

Per physics frame, for each leg chain of the player's ship:

1. Read the hip world position and the two body angles, and the current joint angles
   (`b2RevoluteJoint_GetJointAngle`, or the body angles minus the joint reference).
2. Run the gait clock: phase per leg, stance or swing.
3. Build the foot target:
   * stance: the planted world point, fixed; the hip rides over it;
   * swing: interpolation from the old plant to the new plant with a lift arc.
4. Solve the two-link IK for the hip and knee angles (knee-up branch), then convert to joint angles
   with each joint's `m_angle_reference`.
5. Drive each revolute with `Joint_SetMotor(joint, clamp(kp * error, ±max_speed), torque)`, where
   torque is the leg's `m_mdl_leg_force` times a configurable scale.
   Stop the motor at the target (like the gear logic).
6. Servo the strut: set its b2 length (`b2DistanceJoint +0xa4`) and `Joint.m_length` to the IK's
   hip-calf distance, or soften its frequency, so it assists the pose instead of fighting the
   motors.
7. Speed comes from A/D through the stride and cadence, not from a velocity write.
   The hull accelerates only because the stance feet push against the ground.
   A/D held sets the target speed (the easier of the two options); releasing it runs the gait down to
   a stand by finishing the current step, not by freezing the legs mid-air.

Body height and pitch are held by the stance legs: the foot targets are placed so the hull settles
at `spawn_clearance`; the stance knee absorbs the difference.
No body position, velocity or impulse is written by the controller once the gait runs; the phase-1
spawn still places the ship once.

Gates, as before: player ship only (`+0xbd4 == 0`), gear aggregate `+0xb48 == 3`, battle active.
Toggling the gear hands the legs back to the game's state machine and stops the gait.
AI walkers stay vanilla.

## The lift probe (built 2026-12-05, `src/gait.rs`)

The first code of phase 4 drives **one** hip and nothing else.
It is a diagnostic, so it is inert until `walkers.json` has `lift_probe.enabled: true`; a disabled
probe does not even install its hook.

* **Hook:** `SomethingPhysicTask` (`0x140286380`), the eight-byte argument-save pair at
  `0x14028639b` (`MOV [RAX+0x10],RBX`; `MOV [RAX+0x18],RBP`, continuation `0x1402863a3`).
  That is right before `b2World_Step`, so a motor written there is solved in the same frame.
  `RSP` is `0 mod 16` at the site, so the trampoline adds no padding.
  The instruction at `0x140286394` is RIP-relative and stays untouched.
* **Leg picking:** a leg part is a thigh when its revolute's B side is the part and its A side is
  *not* a leg; the knee is the revolute whose A side is that thigh. So a two- or three-part chain
  works without any tagging, which is the same rule the designation UI will use.
* **Drive:** one up-hold-down cycle per battle: the hip is driven from where it started to
  `lift_degrees` in `seconds`, held for `hold_seconds`, then driven back to the start, with
  `Joint_SetMotor(hip, ±speed, m_mdl_leg_force * torque_scale)` and `speed = lift / seconds`.
  The direction is the **retract** one (the direction the gear state machine folds the leg with,
  `m_cw`-dependent), which is the direction that lifts the foot.
  No limit is rewritten: the deployed pose sits on the deployed limit and the retract limit is
  1.57 rad away.
* **Struts:** `Link_UpdateDistance` (`Joint_UpdateLength`) on the hip and knee struts every frame, so
  the springs follow the current anchor distance instead of holding the deployed pose; the hip
  strut's frequency is lowered to `strut_hz` (vanilla's in-motion `1 Hz`) while the probe runs and
  restored when it stops.
* **Log:** one setup line, then
  `lift probe <t> s <phase>: hip <rad> (<deg>, moved <deg> of <target>), knee <rad> (<deg>),
  foot <y>, ground <y>, clearance <y>, hull <y>, strut <len> at <Hz>, motor <speed>` every
  `log_interval`, then a summary (travelled/target, max clearance, hull delta, strut frequency).
  Clearance is `ground - foot` with y growing downwards.
* **Gates:** the player's own walker (`+0xbd4 == 0`), gear deployed (`+0xb48 == 3`), the newest
  creature this hook settled; a new battle or a gear toggle ends the run without touching a stale
  joint.
* **Config:** `enabled`, `leg` (zero-based assembly index), `mode` (`hip` or `ik`),
  `lift_degrees` (hip mode, negative lowers), `foot_lift` (ik mode, game units), `seconds`
  (one stroke, both ways), `hold_seconds`, `torque_scale` (x `m_mdl_leg_force`), `strut_hz`,
  `log_interval`.

### IK mode (`mode: "ik"`)

Both joints are driven so the calf's **foot point** follows a straight lift and comes back to the
same world point; the hull is never touched.

* **The model** is measured from the live pose after the settle:
  * the hip pin = `Body::get_world_pos(thigh, hip.shiftB)` (vtable `+0xe8`, the function that
    accumulates the master chain; `+0xf8` is the *world→local* direction, do not use it),
  * the knee pin = `get_world_pos(thigh, knee.shiftA)`, so `l1` and `theta0` are exact and follow
    the hull,
  * the foot = the calf's lowest world point at that moment, kept as `l2` + `phi0` in the calf's
    frame,
  * the body angles are `b2Body::sweep.a` (`b2Body + 0x38`), the same value
    `b2RevoluteJoint_GetJointAngle` reads.
* **The solver** is the law of cosines: the target is clamped just inside `[|l1-l2|, l1+l2]`, the
  knee gets the `line ± acos(...)` branch **nearest the current thigh angle** (so it never flips
  sides mid-stroke), and the calf angle aims the foot offset at the target.
* **The drive** is a P servo per revolute: `speed = clamp(8 * error, ±3)`, motor off inside 0.01
  rad. The joint error is the world-angle delta; the knee's is `Δcalf - Δthigh` (the parent's angle
  and the joint reference cancel).
* **The phases** are the stopwatch's: settle (model re-taken), lift over `seconds`, hold, lower over
  `seconds`. The target is a straight lerp of the foot point, so the foot path is a vertical line
  until the trot adds a forward component.
* **The log** prints the controlled foot point, the target, the error, both joint angles, the
  clearance, the hull and the strut — so a wrong model shows up as a growing `err` immediately.

What the play check has to answer:

1. Does the hip angle actually travel `lift_degrees`, or does the motor stall? (Torque vs the strut.)
2. Does the foot rise (clearance grows) by roughly `L_thigh * sin(lift)` plus the knee fold?
3. Does the hull sag or lift while one leg is held up (the other leg holds it)?
4. Is there any limit or joint-iterator complaint in the log?

### Play check 2026-12-05 (first run, `walkersmall2`)

`lift probe on leg 0 of 3, MDL_LEG_WALKER_FAST: start 0.000 rad, limits [0.000, 1.571], cw 1,
direction +1` — then:

| t | hip | knee | foot | ground | clearance | hull | hip strut |
|---|---|---|---|---|---|---|---|
| 0.25 s | 3.9° | 0.1° | 611.7 | 638.8 | 27.1 | 595.4 | 22.7 |
| 0.51 s | 11.3° | 0.1° | 610.1 | 639.0 | 28.9 | 595.4 | 21.4 |
| 0.77 s | 18.8° | 0.1° | 608.4 | 639.1 | 30.8 | 595.4 | 20.0 |
| 0.99 s | 25.1° | — | — | — | max 32.4 | 595.4 | 18.9 |

* The hip travelled the **full 25.1°** in 0.99 s at 0.5 rad/s: `torque_scale 4` (1600) does not stall.
* The calf followed **passively** (knee 0.1°, no knee motor): exactly what the probe drives.
* The foot rose ~5 units and the **hull rose 5.5** (`600.9 -> 595.4`): the deployed hip strut is stiff
  and the length servo lags one frame, so the spring dragged the hull up with the leg.
  Vanilla softens a moving leg's strut to **1 Hz**; the probe now writes `strut_hz` (default `1.0`,
  `0` = leave vanilla) on the hip strut and restores the deployed frequency when it stops.
  That is the next thing to check.

**Second build (same day): one stroke is now `seconds` long, and the leg comes back down.**
The run is up (`seconds`, motor speed derived as `lift_degrees/seconds`) → hold (`hold_seconds`,
motor off) → down (same time, opposite speed) → summary.
`motor_speed` is gone from the config; the test install now runs `25 deg in 5 s, hold 1 s`.
That makes the leg's job visible: the thigh swings up around the hip over five seconds, the calf
hangs from it, then the same motion returns it to exactly where it started.
Nothing else on the ship moves by design.

**Third build (same day, `bcd05e7`): the run reached the top but never came down.** The log of the
5 s build showed
`lift probe done after 4.99 s (stopped before the target): ... travelled 22.1 of 25.0 deg`:
the stroke guard was the same number as the nominal stroke time, so a healthy lift hit the timeout
one or two degrees short and never entered the hold or the lowering; the leg was left up with the
motor off, which is why it only slumped later.
Three fixes:

* a stroke gets **twice** its nominal time plus a margin before it counts as stuck;
* arrival now has a **one-degree tolerance** (`REACH_RADIANS`), and the lowering ends the same way;
* a **stall test** (less than 0.002 rad of movement in 0.4 s) ends a stroke early — a leg whose start
  angle sits outside the joint limits comes back onto the limit, not onto the start angle;
* a **0.5 s settle phase** before the lift takes the start angle, because a freshly spawned ship's
  joints are still being pulled onto their limits (one log showed a start angle of `-0.243` against
  limits `[0.000, 1.571]`).

The first log's "hull rose 5.5" is probably the **spawn settle**, not the strut: a later run showed
the hull sinking 5.7 units in the first 1.5 s and then staying perfectly still for the rest of the
cycle. With the settle phase in front of the lift, the next run measures a stationary hull.

**Fourth build (`9603bbb`): a slow stroke was misread as a stall.** On the strut design
(`walkersmall2onstruts`, joints identical to the old one — revolute + strut per articulation, no
weld) the run ended after 0.92 s with `moved 0.0` and `travelled 2.0 of 25.0`.
The leg was moving at exactly the commanded `0.087 rad/s` — about 0.0015 rad per frame at 60 fps —
which the stall test's absolute `0.002 rad per frame` threshold read as "stuck" after 0.4 s.
The test is now a **rate**: slower than 10 % of the commanded motor speed for 0.4 s
(`STALL_SPEED_FRACTION`), which a deliberately slow stroke can never trip.

## The trot (built 2026-12-05, `src/walk.rs`)

The first build that moves the hull. Two legs, half a cycle apart, and **A/D** for the direction.

* **Which legs:** a **designated** leg (its part carries an editor tag in `m_logic_i1`) walks, and
  its corner sets the phase; an untagged leg is picked and phased by hip position (the two legs at
  one hip are the near and far copy of one visible leg, the diagonal pairs share a phase, and a
  two-leg walker gets one leg per hip, half a cycle apart). The clones are recognised by sharing a hip position within 2 units.
  At arming the log lists every thigh it found (`trot found <oid> at hip (x, y)`) so the names for
  the designation map are right there.
* **The cycle:** `period` seconds per full cycle; a leg is planted for `duty` of it (0.55 by default,
  so the legs overlap and the hull is never on one foot) and swings for the rest.
* **Stance:** the foot point is pinned to a world point — the servo holds it there and the hull rides
  over it. This is what pushes the hull: no position, velocity or impulse is ever written.
* **Swing:** the foot arcs from the old plant to the new one, `lift` units high. The new plant is
  `hip.x + direction * stride/2` and on the **terrain height** under that x, so the body advances one
  stride per cycle at the cadence the period sets (`speed = stride / period`).

### The joints are already solved, not ordered

The gait never tells a joint what angle to take. Every frame it gives the leg a **foot point in world
space** and solves the two-link IK (law of cosines + the branch nearest the current pose); the two
revolute motors are then driven by the angle error. The only "predetermined" part is the *foot target
trajectory* — the arc and the stride — which is the standard way to steer a procedural IK walker.
Nothing animates the joints along a recorded path, and the hull is never moved except by the feet
pushing the ground.
* **Input:** `left_key`/`right_key` (A/D) set the direction and keep the cycle running. Releasing
  them finishes the cycle and stands, because the cycle boundary (clock 0) is the one moment both
  legs are planted.
* **Gates:** player ship only, gear deployed, the newest walked creature; `gait.enabled` also
  disables the lift probe (the two would fight).
* **Log:** one line per `log_interval` with, per leg, stance or swing progress, the controlled foot
  point, the target and the error, then the hull position, the ground under it and how far it has
  moved since the trot armed.

What the first check has to tell us:

1. Do both legs cycle, half a cycle apart, without fighting each other?
2. Can a foot **reach the ground**? In the 2026-12-05 logs the deployed feet hung 22.8 units above
   the terrain while the hull rested 10 above it, so the first plant may be out of reach — the
   `err` column says exactly how short the leg is. That is a design measurement, not a bug.
3. Once a stance foot does reach, does the hull move by `stride` per cycle, or does the servo stall
   (raise `torque_scale`) or slip (the foot drags)?
4. Does the hull stay upright, or does the planted leg pull it down/over?

### First results (2026-12-05): the backflip

Two separate causes, both visible in `Modloader\logs\Highfleetcracked_2026-12-05_14-36-26.log`:

* **The swing stomped.** The lift arc used `lift * sin(pi * u)` with `u` linear in time, so the foot
  arrived at the plant with its **maximum vertical speed** — 58 units/s for `lift 10` over a
  0.54 s swing. That impulse at contact is what threw the hull over.
  Fix: the swing now eases in time as well as space (`smooth(u)` for both the lerp and the arc), so
  the foot leaves and meets the ground at zero speed.
* **The plants were stale.** A battle restart moved the world by ~1100 units while the old creature
  still read as the player's walker, so the legs were asked to reach plants in the previous scene
  (`err 1700`) and yanked the hull. Fix: a guard stands the trot down (motors off) when any foot is
  more than 200 units from its plant, and another does the same when the hull has tipped more than
  0.6 rad from the angle it started at.

Also: plants are now pulled inside **90 % of the leg's reach**, because a fully extended leg has no
leverage and the servo throws the hull instead of walking it, and `servo_gain` (4) / `servo_speed`
(1 rad/s) are config — the first build's 8 / 3 rad/s was far faster than a heavy hull needs.

### Second rig (`walkerwide`, four legs, 2026-12-05)

With the multi-joint patch the wide rig has **four working legs** (two per `MDL_FERMA2X2_WALKER`
block) and the log confirms the diagonal pairing: phases `0.00, 0.50, 0.50, 0.00`.
What still went wrong:

* The hull **bounced in place**: the stance servo pulls the feet to the ground, the reaction lifts the
  hull (15 units in the log), the lifted hull puts the plants out of reach, the servos strain
  (`err` 6–10) and it drops again. A position servo with no damping on a heavy mass does exactly
  that.
  Fix: the trot's joint command is now a **PD** (`servo_damping`, default 0.5: motor speed loses
  `damping x joint speed`), and a **stance** leg keeps its deployed strut stiffness (a stiff spring
  damps the stand-up) while only the swing leg goes soft.
* The right-hand pair started **2.8 units short** of the ground (`hip 26.9 above the ground, reach
  24.1`), so those two legs could never take load. That is a design number, not a controller bug.
* One leg's foot read `(0.0, 0.0)` for a frame — its pose read failed and `drive` skipped it that
  frame (no motor write). If it recurs, log `ik_pose`'s failure reason.

The design's thigh names are all `MDL_LEG_WALKER_FAST`, so the designation map cannot tell the four
apart yet; that is why the user is making the thighs distinct parts.

### Third check (`walkersmall2`, A/B thighs, 2026-12-05 19:44)

`Modloader\logs\Highfleetcracked_2026-12-05_19-44-57.log`, four battles on the multi-joint rig.
The design now carries distinct `MDL_LEG_WALKER_FAST_A` / `_B` thighs, so the designation map tells
all four legs apart. What the log shows:

* The trot finds all four legs on two hips (35.7 units apart) and the diagonal groups come out as
  written: `0.00, 0.50, 0.50, 0.00`.
* The four legs cycle; each pair alternates stance and swing.
* Reach is still the design number: the +x pair starts **3.8 short** (hip 27.8 above the terrain,
  reach 24.1), the -x pair 2.8 short, and the plants the swing asks for land near the terrain.
* Movement is **not one stride per cycle**. The hull changed x by 1–6 units per 2 s cycle, and while
  `standing` with `err 0.00` it still crept 2–6 units/s: the terrain under it fell 15 units over
  74 (11°), and a stance servo only holds the *foot* at its plant — the hull drifts over the feet and
  the servo follows. That is the traction problem the user described, now measured.
* Two arming bugs: the trot armed **on the squad card and in the parachute drop**. The last battle
  took its model at hull y `-954` with the terrain at `199` (860 above it), `err` grew to 182, the
  stale guard fired, and the next arm repeated the cycle.

Fixes in this build:

* **`on_ground()` gate.** No arming and no settle until the hull and every leg hip are within
  `AIRBORNE_GAP` (100 units) of the terrain under them; one `trot waiting for ...` line per creature.
* **`gait.stance_grip`** (default `true`). While a leg is in stance and its foot is within
  `stance_grip_gap` (2.0 units) of its plant, the calf's b2 velocity is zeroed every frame (linear
  `+0x40/+0x44`, angular `+0x48`). The servo then no longer absorbs the hull's drift, so the hull has
  to rotate over a held foot — the user's sticky-feet idea, as a config switch.
* **Diagnostics.** The per-leg setup line prints `foot N above the ground`, and every frame line
  prints `clr N` = terrain minus the controlled foot's y, so the next log answers whether a stance
  foot touches the terrain at all.
  The setup line also prints the grip state.

What the next check has to answer:

1. Is `clr` near 0 on a stance leg, or do the feet hang?
2. Does a held key advance the hull by one stride per `period` (5 units/s at 10 / 2.0)?
3. Does the hull stop creeping downhill while `standing` with the grip on?
4. Does the grip make the stance joints fight the servo (`err` growing) or hold?

### Designation drives the trot (2026-12-06)

`m_logic_i1` on each leg part (the editor `TAB` role, see the README) is now the trot's leg source.

* `walk::designated_by_field` reads a leg's tag from its thigh, or from its calf when only the calfs
  are tagged; both parts of one leg are expected to carry the same corner.
  `FRONT_RIGHT` and `BACK_LEFT` get phase 0, `FRONT_LEFT` and `BACK_RIGHT` 0.5.
  An untagged walker is picked and phased by hip position; the old `gait.legs` name map is gone.
* **The corner also sets the plant.** The leg on the leading side of the hull for the walk direction
  plants `leading_step` strides ahead of its own hip, the trailing leg `trailing_step` (defaults
  `1.0` / `0.0`: the front foot reaches out past the nose, the rear foot comes down under its hip).
  An untagged leg keeps the old neutral half stride.
* **The stance works with a sliding foot target and a pinned foot.** `stance_pull` (default 5 units)
  is how far the stance target slides behind the plant over one stance; the usual two-link IK servo
  drives it. With the foot pinned to the plant by `stance_pin` (a teleport back every frame), the
  leg cannot satisfy the servo by moving the foot, so the hull is what moves: a front leg (foot
  ahead of its hip) shortens and pulls, a rear leg (foot under its hip) extends and pushes, and both
  carry the hull toward the walk direction, which is exactly the split the user described.
  `stance_pull: 0` gives the old foot-at-the-plant stance.
  The lesson from the 12-06 build: a *thigh-angle* servo cannot do this, because with the knee free
  the leg simply reconfigures (2 joints, 2 DOF, foot fixed = the hull does not have to move), and
  with the foot left to a foot servo there is no error at all once the foot sits on its target.
  The pin is what makes the leg's error become a force on the hull.

Play check:

* `trot found <oid> at hip (...); thigh <corner>, calf <corner>` prints the tags the mod reads.
* `trot legs come from the editor designation` confirms the source.
* `trot armed ...` prints the steps, `pin`, `stance pull` and the grip.
* `trot leg N (<corner> phase ...)` confirms the phase the corner produced.
* Each frame, `err` is now the **real** foot's distance to its target (not the commanded point):
  in stance it should sit around `stance_pull` early and grow through the stance; `clr` should stay
  near 0 while pinned.
* Measure the hull's x over a full 2 s cycle: target one `stride` (10 units, 5 u/s).
* If the hull still slides instead of moving, the pin is the first suspect; if it moves but not
  enough, raise `stance_pull` (it is the stroke) and check `leading_step` is reachable.
* `stance_pull: 0` and `stance_pin: false` are the A/B (old stance).

### Sweep probe (`lift_probe.mode = "sweep"`)

Turns **every leg joint** 45 degrees and back, one at a time (hip then knee, assembly by assembly),
so a joint whose motor order is inverted shows up as a negative measured stroke.

* Uses the lift probe's config: `enabled` (the gait must be disabled; the gait wins when both are
  on), `seconds` (nominal time of one 45-degree stroke, so the whole run is about
  `8 joints x 2 x seconds`), `torque_scale`.
* Lines: `sweep <i>/<n> <role> <hip|knee>: start <angle> deg, turning +45 deg`, then
  `+ commanded, moved <delta> deg (INVERTED)` when the joint went the other way; a final line lists
  every joint that turned against a positive command. A joint at a limit reports `moved +0.0`.
  `<role>` is the editor designation (`THIGH_FRONT_RIGHT`, `CALF_BACK_LEFT`, ...), because every leg
  part of one design usually shares the same `m_oid`; the steps are sorted into the designation
  table's own order, so the eight roles are walked one by one.
* It never touches the hull: the motors and the joint angles only.
* It **waits for the battle ground** (`walk::on_ground`, the same gate as the trot) when
  `lift_probe.wait_for_ground` is true (the default), and drops the run the moment the walker changes
  or the ship is not standing, so it cannot drive the squad card or a parachute drop. Set
  `wait_for_ground: false` to probe a free-hanging leg on a rig on stilts (the hips of such a rig
  stand too high for the ground check); the run can then start and finish before the battle.
  Before every write it re-checks that the joint is still one of the creature's assemblies; a joint
  that a re-spawn replaced is never touched again (the 12-06 crash).

### Leg limits are cleared at spawn (2026-12-06)

The design's revolute limits are the deploy/retract ends (the knee's is about -90 degrees), and a
gait needs the joint to swing past them. `Joint.angleEnable` (`+0xf4`) is what `Joint_CreateB2Joint`
copies into the revolute def; the live solver tests `b2RevoluteJoint.m_enableLimit` (`+0xac`).
`battle::deploy_legs` (the battle spawn hook) writes 0 to both for every leg part's revolute when
`free_leg_limits` is on (default `true`). The min/max values (`+0xfc`/`+0x100`) are left as the
design wrote them, because the vanilla gear snap picked its deployed pose from them.

### Sweep result (2026-12-06)

First run: hip phase = the thigh lifts 45 degrees and the calf does not move; knee phase = the calf
folds 45 degrees and the thigh does not move. That is the expected one-joint-at-a-time behaviour and
it means no joint was blocked or inverted at 45 degrees. The limits were then freed for the gait's
larger swing.

### Movement cones (2026-12-06)

Freeing the design limits was necessary but not sufficient: the IK could solve to a backwards knee,
and a stance whose feet hung in the air pulled the hull over with nothing to push against (the
"possessed" tumble). Three rules now bound the gait:

* **`thigh_cone_degrees` (45)**: the solved thigh angle is clamped to that many degrees either side
  of the thigh's arming angle.
* **`calf_in_degrees` (90) / `calf_out_degrees` (45)**: the knee's relative angle is clamped 90
  degrees in the folding direction and 45 the other way (the 2:1 cone). The folding direction is
  measured at arming (`knee_inward`: the calf-angle direction that brings the foot toward the hip),
  so the same numbers work on the mirrored front and back legs.
* **The stance pull only runs on a plant that sits on the terrain** (`ground - plant.y <=
  stance_grip_gap`). A foot in the air is held, not pulled; the pull and the pin are skipped, so a
  stilt rig or a leg out of reach cannot tumble the hull.

`limbed()` in `walk.rs` does the clamping on the solved world angles, before the PD servo; the
`(command angles)` are what the motors chase, so the leg never aims outside the cone.

### A trot stops with its scene (2026-12-06)

The ground gate only guarded arming: an armed trot kept driving every physics frame, and the physics
hook also runs on the map and across battles. After a battle the ship's joints are freed, so the next
write reached `Link_UpdateDistance` with a dead link — the 2026-12-06 crash, faulting at +0x7c, the
B-side virtual call — and the scene then crashed when the next battle loaded.

Every armed frame now re-checks `walk::on_ground` **and** that each leg is still one of the
creature's live `gait::assemblies`; otherwise it logs `trot standing down: …`, zeroes only the legs
that are still live and drops the run. The next battle then arms a fresh run. The sweep had the same
class of bug and already had its guard (`owns_joint`).

### The plant starts on the terrain and the cone lives on the hull (2026-12-06, later)

The 16:21 log (`Highfleetcracked_2026-12-06_16-21-26.log`, build `794cc0b`) shows why a trot stepped
in place. Every leg was planted at the foot's **hanging** pose (`ik.start`), 6–18 units above the
terrain, so no stance ever had ground under it and the pin held the foot in the air. The hull was then
winched 7 units **up** over ten seconds while the command was `dir -1`, and it drifted +7 in x.

Two changes and one diagnostic:

* **The first plant is taken on the terrain** under the foot's own x (`walk::first_plant`), clamped to
  the same 90 % reach margin as a swing plant. `take_models` uses it instead of `ik.start`; the setup
  line now prints the plant and its own gap to the ground next to the foot's original gap. A leg that
  cannot reach the terrain gets a plant on the reach circle, keeps the ground-gated pull off, and the
  setup line's `hip … above the ground, reach …` says how short it is.
* **The thigh cone is measured in the hull's frame.** `limbed` subtracts the hull's angle delta since
  arming (the same delta the tip guard uses) from the thigh request before clamping it, and its return
  value carries the delta back. Before this a sinking or pitching hull moved every thigh's world angle
  and the joint was clamped while the joint itself was fine. The knee is already a relative angle.
* **The vent line.** Each per-leg frame entry now ends with
  `thigh <raw>-><clamped> calf <raw>-><clamped> hull <delta> reach <ratio>` in degrees
  (`reach` = `distance(hip, target)` / `(l1 + l2)`). The thigh numbers are joint-space (hull delta
  removed). This answers the open question directly:
  * `calf +90->+45` on a stance leg = the **calf cone** is the limiter (`calf_out_degrees`);
  * `thigh +60->+45` = the **thigh cone** is the limiter (`thigh_cone_degrees`);
  * `hull +8` with `thigh` unchanged = the hull pitched, and the old world-space cone would have
    eaten 8 degrees of it (the fix's own A/B);
  * `reach > 1.0` = the target is genuinely outside the leg's reach.

What the 16:21 log measured on the `1.seria` rig (all four assemblies, three battles):

| battle | back hip / reach | front hip / reach | back foot | front foot |
|---|---|---|---|---|
| 16:22:11 | 19.3 / 24.0 | 26.5 / 24.1 | 10.1 above | 17.6 above |
| 16:22:14 | 27.5 / 24.1 | 17.6 / 23.2 | 18.4 above | 6.1 above |
| 16:22:44 | 21.1 / 23.7 | 23.5 / 24.1 | 11.6 above | 12.2 above |

So the rig is **not level** (the hull pitches with the slope) and its slack is 2.6 units at best,
while one battle put a pair 3.4 short. With `spawn_clearance 10` and this leg length the ship cannot
put all four feet on the terrain; the body must come down (clearance 0) or the legs must grow. Even
where a leg can reach, the deployed pose is folded and the 45-degree thigh / 45-degree calf-out cones
are what stop it from unfolding to the ground, which the vent line names per leg.

### The stance strut was dragging the hull up (2026-12-06, later still)

`Highfleetcracked_2026-12-06_16-44-20.log` (the build above, `walkersmall2`) is the vent line's first
run, and it names the real culprit. In every battle:

* The hull **rose 12 units in the first 2 s** of the trot (`538.3 -> 526.1`), with no foot on the
  terrain. The vent's `reach` grew straight past 1.0 (`0.74 -> 1.28` on the front) as the plants were
  left behind, and the thighs then sat on `±45` because the *target* had moved out of reach, not
  because the joint wanted to go there.
* The deployed pose's request was **inside** the cone at 0.5 s (front `thigh +29 calf -34`, plant
  `0.0 above the ground`, `reach 0.74`). The cone was never the primary limit on that rig.

Cause: the stance kept the deployed strut stiffness (3–10 Hz) **and** `Joint_UpdateLength` ran every
frame. Vanilla only length-servos a strut at the low, in-motion frequency (1 Hz); at the deployed
stiffness the per-frame length update turns the strut into a stiff lock that fights the motor and
drags the hull up with the leg. The lift probe hit exactly this on 2026-12-05 (the "hull rose 5.5"
row) and fixed it by softening the strut; the trot's *"a stance leg keeps its deployed strut
stiffness (a stiff spring damps the stand-up)"* (the 2026-12-05 bounce fix) re-introduced it. The PD
servo is what damps the stand-up; the stiff strut was the wrong half.

Changes:

* **A driven leg's struts are soft for every phase** (`settings.strut_hz`, the 1 Hz vanilla uses
  while a leg moves), with the length still servoed every frame. A driven leg is in vanilla's
  "moving" state, wherever its foot is.
* **A stance whose plant is not on the terrain is passive**: motors set to 0, no pull, no pin, and
  the leg just hangs (`passive` in the frame line). Driving it toward an in-the-air plant only torques
  the hull around, which is what lifted it in the 16:44 log. A rear leg that is short (hip 24.9,
  reach 24.1) now hangs instead of fighting.

What the next log decides: does the hull now **sink onto its front feet** (front `clr` to ~0, the pin
engaging, `reach <= 1.0`) instead of rising, and does the rear pair reach the terrain once the hull
has dropped/leveled? If the hull instead collapses onto its belly, the motors are too weak to carry
it with soft struts and the strut stiffness has to be an intermediate value (or the stance must be
held by the pin alone).

### The cone was the ground-reaching request's limit (2026-12-06, 16:51 log)

`Highfleetcracked_2026-12-06_16-51-33.log` (the soft-strut build, `walkersmall2`):

* The rear pair's plant is on the terrain (`0.3 above the ground`, hip 20.6, reach 22.6, i.e. it can
  reach), but reaching it needs **`thigh -68` and `calf +116`**, and the 45/45 cone clipped both. The
  feet stayed 6–15 units up. The log has **78 clipped calf lines** (`+122 -> +45`, `-117 -> -45`, …).
* With no foot on the ground, the hull does not walk: it **slides on the slope** of its own accord.
  Battles in the same log drift +53, -44, +21 units with the same `dir -1`, which is the slope, not
  the gait; `hull` also pitches ±10–26 degrees and the tip guard fires, then the trot re-arms.
* With soft struts the hull is no longer winched up; it now stays put or **tips** instead, and one
  re-arm happened with the hull 40–67 above the ground (`on_ground` accepts 100), i.e. in mid-air.

The deployed pose is **folded** (foot 6.9 below the hip at rest) and the ground point needs a large
unfold, so the cone's unfold side (45 degrees) was far too small for this rig. Config change, no
rebuild: `thigh_cone_degrees 105`, `calf_out_degrees 130` in the installed `walkers.json`. The knee
still cannot pass the IK's straight limit (the target distance is clamped to `l1 + l2`), so this only
removes the artificial stop.

Next: does `clr` reach ~0 with the pin engaging and `reach <= 1.0`? If the legs now reach but the hull
is thrown, the next lever is `servo_gain`/`servo_speed`/`torque_scale` and the stance pull, not the
cone.

### The single-leg diagnosis (`gait.active_leg`, 2026-12-06)

`gait.active_leg` (default `-1`) drives **one** leg, by its index in the designation table's order
(the `trot leg N (...)` setup lines), and leaves every other leg exactly as the gear deployed it:
motors off, deployed struts, no pin, no length servo. The idle legs therefore hold the hull the way
vanilla does, while the one active leg runs the full gait (plant, cone, IK, pin, swing on A/D).

The index is the row number the setup line prints; e.g. `active_leg: 0` drives the first row (on
`walkersmall2` that is the back-right leg). A leg index past the end simply idles every leg.

This separates the two remaining failure classes:

* if the single leg still cannot put its foot down (`passive`, `clr` stays high, `reach > 1`), the
  problem is that leg's geometry/cone, not the four-leg interaction;
* if the single leg plants and the hull does not get thrown, then the multi-leg gait's coupling
  (several pins + pulls at once) is what is destabilizing it, and the fix is in the stance logic or
  the gains, not the leg model.

### The frame probe (0.1 s)

The frame line is now a trace, meant to be read as a sequence rather than a snapshot
(`gait.log_interval: 0.1` in the test config). Per driven leg:

```text
hip (x, y)  a1 <world thigh deg>  a2 <world calf deg>  j1 <revolute deg>  j2 <revolute deg>
aim <commanded world thigh/calf deg>  foot (x, y)  v (vx, vy)  -> <target>  err  clr
thigh <raw>-><clamped>  calf <raw>-><clamped>  hull <delta>  reach
```

and the hull tail:

```text
hull (x, y)  v (vx, vy)  angle <frame deg>  ground <y>  moved <x since arming>
```

Idle legs (see `gait.active_leg`) print `| N idle` only.

How to read it: `a1/a2` are where the leg **is**, `aim` is where the servo is **told** to put it,
`j1/j2` are the two revolute angles the physics sees (they should follow `a1 - hull` and
`a2 - a1`). A leg whose thigh runs 90 degrees down "under the ship" shows up as `a1` and `aim`
near -90/+90 with `j1` following; if `aim` is down but `a1` is not, the motor is not moving the
leg; if both are down while the target is below the hip, the leg is simply obeying a bad plant.
The hull `v`/`angle` columns say whether the leg's motion moved the ship or only itself.

### "The thigh goes 90 degrees down" is the leg unfolding (2026-12-06, 17:14 log)

`Highfleetcracked_2026-12-06_17-14-39.log`, single-leg build. The deployed leg is an **L**: at rest
the thigh link is horizontal and the calf hangs vertical (`a1 90, a2 0`, `theta0 ~ +90`). To put the
foot on the ground the thigh must rotate ~87 degrees, so the thigh sprite goes from horizontal to
vertical — the observed "90 down". It is the IK's way to stand the leg up, not a chosen pose. The
user's wanted pose (thigh 45 down, calf 45 out) is **shorter**: its vertical reach is about
`l1*cos45 + l2` ~ 20.6 against a straight leg's 24.1, and the plant in that battle was **25.2 below
the hip** (`reach 1.05 -> 1.33`), so the diagonal could not have touched either.

What actually went wrong in that stance: the plant was out of reach (the hull had risen ~2 units
after the plant was taken), the servo kept driving toward it, the leg straightened and the **hull
rose 4 units and pitched 16 degrees**. Same class as the 16:44 strut lift.

Fix: a stance is now **passive when its plant is farther than `l1 + l2` from the current hip** as
well as when it is off the terrain; the frame line says `passive (plant out of reach)`. A
near-straight leg has no business pushing an unreachable point.

Diagnostic config for the next run: `spawn_clearance 5` (lowers the body 5, so the ground plant is
inside the reach) and `trailing_step -0.5` (a trailing leg plants half a stride **behind** its hip,
making the stance diagonal like the one the user described, instead of straight under the hip).

Model weakness noticed at the same time: `l2` is measured from the knee pin to the calf's **lowest
point**, so an L-deployed calf gives `l2 5.9` while a vertical one gives `12.3` for the same part.
The IK model therefore changes with the deployed pose. A later fix is to put the foot at the calf's
distal tip (fixed in the calf frame) instead of its lowest point.

### Ground contact clamp + the target overlay (2026-12-07)

The 07:27 log (`spawn_clearance 5`, `trailing_step -0.5`, single leg) showed the leg starting with
`reach 0.95` and a plant on the ground, then the **hull pitching to +15..18 degrees** within 2 s while
the foot stayed 7.7–10 units above the terrain (`clr`); by then the plant was out of reach
(`passive (plant out of reach)`, `reach 1.18 -> 1.24`). So no, the foot was not clamping to the ground
— it was hanging 8 units up while the leg extension torqued the hull.

Two additions, both opt-in/config:

* **`gait.foot_capture` (default 3.5)**: a stance foot whose lowest point is within that many units of
  the heightmap under it is **teleported onto the terrain** and its velocity zeroed — the
  From-the-Depths-style contact clamp. It is independent of the plant: the plant pin still wins when
  the foot is on its plant, otherwise the ground capture applies. The frame line marks the frame with
  `CLAMP`. `0` disables it. At a `clr` of 8 this cannot fire; the overlay is there to show whether the
  *visual* foot is really that far away.
* **`gait.draw_targets` (default false)**: a battle-world overlay, drawn from
  `BattleHud_DrawCombatMarkers`'s entry (`0x14029c5c0`) with `Gfx_DrawWorldLine` (`0x140248ba0`):
  **white** = the IK wish position, **amber** = the plant, **green** = the live foot point, **cyan
  cross** = the terrain point under the foot. Each square is 4 units across. New `src/overlay.rs`;
  installs only when both `gait.enabled` and `draw_targets` are true.

What the overlay and the next log have to settle: whether the foot the game draws is where the model's
`foot` is (then `clr 8` is true and the leg cannot reach), or the model's foot point is simply above
the visible calf tip (then the capture radius is measured against the wrong point).

### The foot point was wrong at any angle but 0/90 (2026-12-07)

The user reported the calf tip only **sometimes** lining up with the green square. Cause:
`Frame_GetOrientedSize` (`0x140045700`) is not an oriented AABB — it reads the part's mesh box
(`Body +0x218/+0x21c` W/H) and only **swaps** W/H when the angle is within 0.1 rad of 90 degrees mod
pi. The old `foot_point` added half of that to the body centre, so at any other calf angle it returned
a point that was not the calf's lowest point at all; the green square drifted, and the IK, the pin and
`clr` all used that drifting point.

Fix: the foot is the **middle of the calf's distal edge**, taken from the part's own mesh box
(`Body +0x210/+0x214` centre, `+0x218/+0x21c` size — written by `Body_ComputeMeshBounds 0x140054720`
for every part) and the knee pin (`Joint.shiftB` of the knee): the two bbox corners farthest from the
knee, averaged. It is stored as `Ik.foot_shift` (calf-local) and the live foot, the IK target and
`pin_foot` all use it, so the point is the same at every calf angle. `src/overlay.rs`'s green square
is that point.

The user's rig is now `Objects/Designs/Test/TestProject.seria`: 8 leg parts, all
`MDL_LEG_WALKER_HEAVY`, on **two hips** (x ≈ ±28.6) with a duplicate twin each (thigh at ±90 body
angle, calf at ±33); i.e. two huge legs drawn twice, not four legs.

Still open on that rig: the thigh reaches 90 degrees down and past it. That is the IK unfolding the
deployed pose toward a plant 20+ units below the hip; whether it is *necessary* or a wrong IK branch
shows in the 0.1 s `aim`/`a1` columns now that the foot point is the real tip.

### The sampled ground is not the walkable ground (2026-12-07)

The user's cyan cross sat far below the visible ground. Cause, from `battle-terrain.md` §8 (the
`lnd_brick` row): `Landscape_GroundHeightAt` returns the generator's **polyline**, but the collision
bricks are rectangles centred on it — the origin is the chord midpoint **+6.43** and the rectangle is
`H` tall (H = 40.4..50.2), so a flat brick's **top face is `H/2 - 6.43` = 13.7..18.7 game units above
the chord**. Every consumer of the raw sample (spawn placement, first plant, swing plant, `planted`,
`foot_capture`, `on_ground`, the log's `clr`) was therefore 14–19 units inside the terrain.

Fix: top-level `ground_height_offset` (default **16.0**) is subtracted from the sample in
`gait::ground_under` and in the battle spawn's `place_on_ground`. The overlay now draws the corrected
height as a **blue line** (40 units either side, plus a drop from the foot to it) so the offset can be
calibrated against the visible ground; the cyan cross stays at the same point.

Caveat: the exact offset is per-brick (`H` varies) and the layer-7 polyline the bricks are built from
may differ from the main one the query returns by 5–10 units, so 16 is a starting value. Tune
`ground_height_offset` until the blue line sits on the drawn surface.

### The overlay draws the real terrain now (2026-12-07, later)

The single sampled point drawn as a horizontal blue line was useless (a horizontal line cannot show a
slope). The overlay now draws, every battle-HUD frame:

* **blue** — each `lnd_brick`'s **own mesh polygon** near the foot (±500 units), i.e. the same
  outline the editor draws for a selected part: mesh `Body+0x1b8`, vertices `mesh+0x48` (x,y floats),
  count `mesh+0x50`, every vertex transformed through the body's master chain and the outline closed.
  If the mesh is unreadable it falls back to the collision rectangle (`+0x218/+0x21c`, b2 transform).
* **magenta** — the sampled `Landscape_GroundHeightAt` polyline, every 5 units, i.e. what the model
  believes the ground is. The gap between the magenta and blue lines is the ground bug, visible.
* white/amber/green squares for the IK target, plant and foot, plus the cyan cross.

The body walk is ~300 bodies per frame, fine for a debug overlay.

### Direction: plant ahead, and the bow sign (2026-12-07)

Two findings from the "pressing A makes the left leg go under me, as if trying to move right" report:

* **`trailing_step -0.5` planted a trailing leg *behind* its hip in the walk direction**, i.e. under
  and behind the body — exactly the observed tuck. Set `trailing_step 0.5` (same as the leading leg:
  every leg plants *ahead* of its hip, and the stance then carries the hull over it). The leading and
  trailing roles differ by **phase**, not by planting behind.
* The stance target slides **opposite** the walk direction on purpose: with the foot pinned, the
  servo cannot move the foot, so it moves the hull the other way. Without ground contact, the leg
  just reaches backwards and it *looks* like it is trying to walk the other way; with the pin it
  moves the hull toward the key.
* The hull's **bow sign** is now inferred from the designated front/back hips' mean x
  (`walk::front_direction`); `Corner::leads` receives `direction * forward`, so the front legs lead
  when walking toward the bow even if the bow points -x. Logged once: `trot front is +x/-x`.

The user's axis vocabulary: **left/right is X** (the walking axis), **far/close is Z** (the twin
copies); the code's designation labels still say FRONT/BACK for X and RIGHT/LEFT for Z, and the
stored values are unchanged.

### The stance shortens the leg; distances scale with the leg (2026-12-07, evening)

The user's "holding A, the white square moves under the hull" was the old stance pull: the foot wish
slid *backwards* over the stance. Replaced with the mechanism he described:

* **The wish stays at the far plant and rises.** Once the foot has reached the plant
  (`leg.gap <= stance_grip_gap`), the foot target rises by `stance_lift x (l1 + l2) x progress`
  (default 0.2 of the reach). With the foot pinned, that shortens the leg: the **calf folds inwards
  and the thigh lifts**, and the hull is pulled toward the planted foot. Before contact the wish
  stays on the plant, so the swing is not chased upwards.
* `stance_pull` (the old horizontal backward slide) is kept but set to `0` — it is still available
  as a horizontal component if a rig wants it.
* **Distances scale with the leg**: the swing plant is `stride x step x (reach / 24)` (clamped
  0.5..3), and the stance lift is a fraction of the reach. The huge and small rigs now plant
  comparably far instead of using the same absolute 10 units.
* The terrain overlay only draws bodies whose oid starts with `lnd_close` (the ground copies; the
  user reports the battle ground's oid is `lnd_close_01..06`) or is `lnd_brick`, on top of the
  layer/stage filter, so stray mid-air rectangles should be gone.
* `ground_height_offset` lowered to **13** (the magenta sampled line was slightly above the bricks).

### What the magenta line is, and flat ground (2026-12-07)

The magenta line is **not** sampled from the collision bricks. It is `gait::ground_under(x)` at
every 5 units, which is `Landscape_GroundHeightAt` (the generator's polyline) **minus**
`ground_height_offset`. The blue rectangles are the only mesh-derived ground; the magenta is the
model's own idea of the ground. With flat ground the polyline is a level strip and the two should
coincide apart from the offset.

New top-level `flat_ground` (default **true**) installs the `hf_wrap` recipe at
`generateCityLandscape`'s entry (`0x1402eeb90`, stolen `MOV [RSP+8],RBX`, continuation
`0x1402eeb95`): the trampoline zeroes `LVL_LANDSCAPE_L1` (`0x1403c2b70`, noise 200..800) and
`LVL_LANDSCAPE_HILL` (`0x147fc6fa0`, 0..1) before replaying the entry. The scene writes those two
globals in code, so no level file can flatten the ground; `L1 = HILL = 0` leaves the generator's own
~±20 wobble, i.e. a straight, level strip, not a pixel-perfect edge. New `src/terrain.rs`, 2 tests.

### The 11:14 play check: the lift lowers the hull, and one leg cannot walk (2026-12-07)

`Modloader\logs\Highfleetcracked_2026-12-07_11-14-01.log` (build `2C1C6E77…`, 877 walker lines,
5 battles, no `WARN`/panic). Battles 1-2 are the small `FAST_A` rig (reach 24.1), 3-5 the heavy
`TestProject`/`HEAVY` rig (reach 47.5). `flat ground hooked` and `target overlay hooked` are in the
log, and `trot front is +x` is inferred correctly. What it measured:

* **Flat ground works.** While a hull drifted 10-90 units the sampled ground under it stayed within
  0.1-0.2 units (`ground 193.0`, `193.1`, `193.2`), so the generator now makes a level strip. The
  blue/magenta overlay itself still needs a human eye.
* **The stance lift lowers the hull.** When the wish rose, the hull sank: battle 1 the target went
  4.4 up and the hull 12 **down** (hip-foot 19.2 -> 11.8), battle 4 the target 8.45 up and the hull
  6-7 down. Raising a foot wish shortens the leg, and with the foot pinned the hull has to come
  down; there is no horizontal component worth speaking of. Second bug: `progress` was the *stance
  phase*, so a trot that arms in the middle of a stance applied 91 % of the lift in its first frame
  (battle 1: the target jumped 4.4 in one frame at 0.6 s).
* **The small rig collapses.** `free_leg_limits` clears the limits of *every* leg at spawn, and the
  deployed pose stands **on** those limits, so the three idle legs could not hold: the hips ended
  3-6 units above the terrain (spawn 15.4) and the ship lay on its belly with the active leg
  cycling in place. `moved` never left 0-0.9.
* **One pinned leg cannot translate the hull.** Battle 3, no key held: the heavy leg plants and
  holds (`err 0.29`, `clr 0.1`) for 13 s and the hull still rotates **+11.6 degrees** and drifts
  **+3.8** before slowly recovering. The stance servo is satisfied; the hull is rocking on three
  idle legs and one pin.
* **Pressing A/D does not walk, it topples.** The hull lurches 10-14 u/s (2-3x the 5 u/s the gait
  asks for), tips 12-30 degrees, and then slides 40-90 units with the leg `passive`. The lurch is
  the **pin reeling the hull to an unreached plant**: the swing undershoots (battle 4: the foot
  lands at 1366.3 while the plant is at 1373.8, `err 7.5`), the stance pins a point 7.5 away, and
  the servo drags the hull to it. `foot_capture` then holds the foot wherever it landed, so `err`
  grew 7.5 -> 19.9 through that stance instead of recovering.
* **Why the swing undershoots.** The swing's eased path needs 57-80 deg/s of joint speed and
  `servo_speed` was 1.0 rad/s, so the leg spent the whole swing at its cap and still arrived short.

Changes in this build (`3D5D4672…`, 122 tests):

* **The stroke is the horizontal slide again.** `stance_pull` (`duty * stride`, `13.2` by default)
  is how far the foot wish slides behind its plant over one stance; it scales with the leg's reach
  like the step does. A leading foot then makes the leg shorten and pull, a trailing one makes it
  extend and push, and both advance the hull — a vertical lift instead pulls toward the foot
  (forward for a leading leg, backward for a trailing one) and drops the hull.
  `stance_lift` stays as an optional squat and is `0` by default.
* **The stroke ramps from contact, not from the stance phase** (`Leg.stroke`), so arming mid-stance
  can no longer yank the hull.
* **A stance holds the foot where it actually landed** (`landed_plant`): the planned plant is only
  used as the plan, so an undershot swing cannot reel the hull. One log line per leg per run when
  the foot lands more than `stance_grip_gap` short.
* **`servo_speed` 2.0** so the swing tracks its own target.
* **Idle legs keep their joint limits** (`battle::set_angle_limit`), restored at arming for every
  leg the gait does not drive; only driven legs need the freed range.
* Test config: `active_leg -1` (the single-leg diagnostic has answered its question), `stance_pull
  5.5` (= `duty * stride` for `stride 10`), `stance_lift 0`, `servo_speed 2.0`.

What the next check must answer:

1. Does the hull advance about 5 u/s (one stride per 2 s cycle) with the tilt staying under a few
   degrees? `moved` over one full cycle is the number.
2. Does `err` stay small through the stance (the stroke is 5.5 units, so it starts near 0 and ends
   near 5.5 by design)?
3. Which legs log `landed N short` and by how much — that is the servo lag left; raise `servo_gain`
   or lower `period` if it is more than a couple of units.
4. Does the hull ever look like it is being *dragged* (velocity > 2x the gait speed) or sliding
   while `passive`? That would be the idle legs again, or the pin.

### The 00:30 play check: the stroke ran while standing, and the drive rears the hull (2026-12-08)

`Modloader\logs\Highfleetcracked_2026-12-08_00-30-20.log` (build `3D5D4672…`, 4 battles, 224 walker
lines, no crash). The user: the legs lift the whole hull too much, and it tilts *against* the walk
direction (A tips it clockwise and the left/back legs cannot reach the ground; D the other way), but
"much better than before". The log agrees on both counts:

* Battle with the heavy rig, level start (`angle 0.0` at 0.5 s): in the **first walking second the hull
  rises 7.6 units** (`hull y 143.2 -> 135.6`) with all four feet on the ground, then **pitches
  0.3 -> 3.1 -> 23.1 degrees** over the next two seconds while the trailing legs fall behind
  (`passive (plant out of reach)`, `clr` 5 -> 14). The trot then stands down on the 35-degree tip
  limit, and the *next* battle arms at **58 degrees** because `angle_start` is whatever pose the hull
  is in when `take_models` runs.
* The rise is the stroke: the slide pushes every target *away* from its hip. A trailing leg is already
  extended, so the same horizontal slide demands far more length than a leading leg gives back, and the
  net is more leg length -> the hull goes up; once up, the trailing plants are out of reach and only
  the leading legs drive -> the rear lifts (the observed tilt).
* The stroke also ran while the trot **stood still**. `leg.stroke` ramped with `dt` whenever a foot was
  planted, so with no key held the targets slid 4-5 units and the hull was dragged 5 units and rolled
  34 degrees (battle 1: `tgt0x -1429.2 -> -1434.7` from 0.5 s to 2.0 s, `moved -5.2`).
* The tilt the user asked to keep: the hull should stay on the **terrain's** tilt. Nothing in the mod
  levels it to the world; the reference is `angle_start`, i.e. the deployed pose on that slope.

Changes in this build (`07EE6987…`, 123 tests):

* **The stance slide is a rate, and only runs while the cycle clock runs** (`drive`'s `advance` is 0
  while the trot stands). It resets when the leg lifts. One stance still advances the hull one
  `stance_pull`, so the speed is unchanged.
* **The stance legs hold the hull's height and pitch** (`stance_correction`): both errors are measured
  from the arming pose, so the terrain's tilt is the zero, and the height is the hull's gap **above the
  ground under it** (not an absolute altitude), so a slope is followed instead of fought. A risen hull
  gets a wish above its plants (the legs shorten and pull it back down); a pitched hull gets a wish
  *below* the plant on the low end and above it on the high end (the low end is lengthened and pushed
  up, the high end pulled down). New keys `height_gain` (0.6) and `pitch_gain` (0.30, per radian per
  unit of the hip's x offset).
* The frame line's hull tail gained `pitch <degrees since arming>` and `rise <units>`, so the next log
  says whether the holds are working or fighting.

What the next check must answer:

1. Does `rise` stay within a unit or two through a walk, and `pitch` within a few degrees?
2. Does `moved` still reach one stride per cycle (5 u/s small rig, ~10 u/s heavy), or do the holds
   stall the stroke?
3. If the hull still rears: raise `pitch_gain`; if it oscillates or sinks: lower `height_gain`.
4. Does the hull keep the slope's tilt on uneven ground (the holds must not flatten it)?

### The 00:54 play check: the height hold's sign was inverted, and the ground is the bricks (2026-12-08)

`Modloader\logs\Highfleetcracked_2026-12-08_00-54-43.log` (build `07EE6987…`, the small `FAST_A` rig,
one battle, 124 lines). The user: **"now the ship crawls along the ground"**, and the legs should clamp
to the terrain mesh rather than the magenta line.

* **The height hold's sign was inverted.** `rise` printed **+15.9** while the hull was sinking:
  `hull y 169.5 -> 185.4` (15.9 *down*, the hull ends 3.7 above the ground with its hips on it).
  The gap form was `arming_gap - current_gap`, which is positive when the hull has **sunk**, while
  `stance_correction` treats positive as "higher than it armed" and answers it with a wish above the
  plants, i.e. another pull down: a runaway. It is now `current_gap - arming_gap`. (The pitch term was
  fine: `pitch -0.6 .. +8.8` for the whole battle, so it did hold the attitude.)
* **The ground was the generator's polyline, not the terrain.** `gait::ground_under` sampled
  `Landscape_GroundHeightAt` and subtracted the `ground_height_offset` average, which is why the feet
  were a few units off the visible bricks and the offset needed a new value per arena.

Changes in this build (`A617B2CB…`, 125 tests):

* **`terrain::surface_at(x)` answers with the ground bricks' own top faces.** The filter is the one the
  overlay already used: layer mask `0x1f`, stage `0x2a`, oid `lnd_close*`/`lnd_brick`. The walkable
  face is the collision rectangle's local `-y` edge (`+-W/2, +-H/2` about the body origin), so a
  sloped brick gives a sloped surface instead of a level guess. The query returns the highest brick
  top at `x`, or the nearest brick's within 20 units (brick seams), and is cached per frame: the body
  walk and its oid strings are far too expensive to run per leg.
* **`gait::ground_under` prefers it** and only falls back to `Landscape_GroundHeightAt` +
  `ground_height_offset` where no brick is near (the map, the squad card, a gap). `battle::place_on_ground`
  now uses the same query, so the battle spawn puts the ship on the real surface.
* **The overlay's magenta polyline is gone.** The blue brick outlines *are* the surface the model uses
  now, so the cyan cross must sit on them; a second line would only be a duplicate.
* `ground_height_offset` stays as the fallback's correction and its doc says so.

What the next check must answer:

1. Does the hull stop crawling? `rise` near 0 and the hull's gap above the ground back at its arming
   value (the setup line prints it as `hip N above the ground`).
2. Does the cyan cross sit on the blue brick top (and on the visible ground)?
3. Does the ship spawn just above the visible ground (the spawn now uses the brick top too)?
4. Does the walk still move, or do the holds stall the stroke (`moved` per cycle)?

### The leader was planted under the hip (2026-12-08, 01:02 log)

`Modloader\logs\Highfleetcracked_2026-12-08_01-02-17.log` (build `A617B2CB…`, small `FAST_A` rig).
The user: the leading legs are "a bit too shy, they're not leading enough and thus they are slowing
down the ship". **Confirmed by the log:**

* Every leg logs `landed 4.8-5.8 short of its plant`. The plan is `hip_at_swing_start + leading_step`
  (0.5 stride = 5 units), but a swing takes `1 - duty` = 0.9 s of the 2 s cycle and the hull is
  already walking, so the hip moves ~4.5 units while the foot is in the air. The foot therefore lands
  **at or behind its own hip** (at 2.5 s: foot 1417.6 against hip 1415.6 with the walk toward -x).
  A stance that starts under the hip has no forward reach, so the stroke's pull is mostly vertical.
* The measured speed is **3.4-3.9 u/s against the 5 u/s** `stride / period` asks for — so the ship is
  slower than its own gait, as the user said.

Changes in this build (`2219B6E5…`, 125 tests):

* **The plant includes the swing's share of the cycle**: `stride * (step + 1 - duty) * scale` ahead of
  the hip, so the foot lands where the hip *will* be, not where it was. Every leg gets it (a trailing
  foot planted behind the hip lifts the hull for the same reason).
* `leading_step` 0.5 -> **0.8** (a visibly longer lead), `trailing_step` stays 0.5.

What the next check must answer:

1. At the start of a stance the `foot` column must be *ahead* of its `hip` column in the walk
   direction (both are printed per leg).
2. `landed N short` should be smaller, and even when it fires the foot must end up ahead.
3. `moved` should climb toward one stride per cycle (5 u/s small / ~10 heavy). If it plateaus below,
   raise `stance_pull`: the stroke *is* the speed (`stance_pull` units per stance, and one stride per
   cycle is the target).
4. The pitch: the first battle still ramped `pitch 0 -> 12` degrees in 3.5 s before standing down, so
   if it still rears, `pitch_gain` up (the plant fix should also help, since a longer forward reach
   makes the stroke more horizontal).

### The 01:21 play check: a foreign brick tipped the first fight, and the lead is still short (2026-12-08)

`Modloader\logs\Highfleetcracked_2026-12-08_01-21-23.log` (build `2219B6E5…`, small `FAST_A` rig).
The user: the leading leg is still "too cowardly" and the trailing leg's distance could come down a
little; and **the first fight of the session tilted clockwise "for very little reason"**, which he
fears will happen on irregular terrain.

* **The first fight's tilt is an arming artifact, not walking.** With **no key held** (`standing`), the
  hull pitched `0 -> 34` degrees in 4 s and the run stood down on the tip guard. Legs 0/1 were `stance`
  with their feet pinned (`clr 0.1`); legs 2/3 were **`passive` from the first frame** with their plants
  `36.9 above the ground` while the ground under the hull was `193.5`. So the hull had no front
  support and fell forward on its own.
* The bad plant came from `first_plant`: `ground_under(foot.x)` returned a brick **212 units above the
  terrain**, `clamp_reach` then put the plant at the reach limit *above* the hip, and the leg was
  passive. That brick was picked because `surface_at` took the **highest** qualifying top at that `x`
  (`lnd_brick`, layer `0x1f`, stage `0x2a` also names bodies that are not the floor the ship stands
  on — a stale arena body is the likely one, since this was the session's first battle).
* The good battle (3): the leading legs (the back pair, walking toward -x) land **10-11 units ahead of
  their hip**, the trailing pair 13.6 behind, and `moved` ran **3.2-3.5 u/s against the 5** the config
  asks for; `landed 3.3-3.6 short` on the leading pair, `6.3-6.6` on the trailing.

Changes in this build (`D93ECD3A…`, 125 tests):

* **`terrain::surface_at(x, prior)` picks the brick closest to the polyline sample**, not the highest,
  and ignores any brick whose top is more than 60 units from it (`VERTICAL_REACH`). A stale or foreign
  body can no longer become "the ground"; a real ledge still can. `gait::ground_under` now computes the
  polyline sample first and passes it in as the prior.
* **`first_plant` refuses a "ground" above the hip** (a deployed leg hangs below the hull, so such a
  value is a bad sample) and plants under the foot instead, so one bad value cannot make a leg passive.
* `leading_step` 0.8 -> **1.0**, `trailing_step` 0.5 -> **0.4**: the leading plant now sits at ~98 % of
  the reach margin (the clamp binds first if it is raised further), the trailing one 8.5 units ahead of
  its hip instead of 9.5.

What the next check must answer:

1. Does the first fight arm with all four legs on the ground (no `passive` in the setup lines, `plant N
   above the ground` near 0)?
2. Are the leading feet further ahead of their hips than before (the `foot` vs `hip` columns), and does
   the trailing pair sit closer under the hip?
3. `moved` per cycle: if it is still ~3.5 u/s, the servo is the limit, not the plant — then raise
   `servo_speed` (2.0) or `torque_scale` (4.0), or reduce `stance_pull` so the stroke rate is easier to
   follow.
4. Does the pitch still ramp while walking (~12 degrees in 3.5 s at `pitch_gain 0.30`)?

### The swing lands short and folds the knee; the big rig rolls (2026-12-08, 01:30 log)

`Modloader\logs\Highfleetcracked_2026-12-08_01-30-47.log` (build `D93ECD3A…`). The user: on
`walkersmall2` the leading leg still "extends too little" — he wants it **nearly straight**, calf 15-45
degrees from the thigh instead of 75-90; and on `walkersmall2biglegs` pressing A "rolls clockwise
god-knows-how".

* **The leading leg is folded because the swing does not reach the plant.** `landed 3-6 short` on the
  small rig and 4-9 on the big one. A 5-unit shortfall on a 24-unit leg is a 0.88 reach, i.e. a ~50
  degree calf; the log also shows the big rig's leading feet hanging **8-10 units above the ground**
  (`clr`) in stance, so its leading pair never carried at all.
* **The big rig then rolls**: level start, `pitch -4 -> 0 -> 12 -> 23 -> 31` degrees between 2 s and
  5.7 s while `moved` stalls at -20, and it stands down on the 34-degree tip guard. The trailing
  (front) pair is the only one on the ground, so the hull has nothing at the back and drops into a
  runaway that the pitch hold at `0.30` cannot stop. The thighs are **not** clipped (`-57 -> -57`) and
  `reach` is 0.87-0.90, so the cone and the margin are not the limit — the servo is: with
  `servo_gain 4` / `servo_damping 0.5` the steady-state tracking error is `0.375 x` the joint rate,
  which is tens of degrees at a swing's speed.

Changes in this build (`792277EC…`, 126 tests):

* **The swing arrives at the plant at 80 % of its time and holds there** (`SWING_ARRIVE`), in both time
  and space (the lift arc is over too). The last fifth of the swing is the servo's time to extend into
  the plant, so the foot lands *on* the plan instead of 5-8 short and the knee is as straight as the
  plant asks for.
* **`REACH_MARGIN` 0.90 -> 0.95**, so a plant at the plan is genuinely near full extension (0.94 of
  `l1 + l2` gives a 137-degree knee, i.e. the calf ~43 degrees from the thigh — the top of the user's
  15-45 band).
* `leading_step` 1.0 -> **1.15** (small rig: 16 units ahead of the hip, 0.94 reach), `pitch_gain`
  0.30 -> **0.45** (the big rig rolled at 0.30).

What the next check must answer:

1. Small rig: is the leading leg nearly straight at the plant (the calf 15-45 degrees from the thigh)?
   If it is still folded, `landed N short` will say how much the swing missed.
2. Big rig: does it walk without rolling? If the roll starts again, `pitch_gain` is the lever first,
   then `servo_gain` (the tracking lag).
3. `moved` per cycle on both rigs.

### The holds were working through airborne feet (2026-12-08, 01:38 log)

`Modloader\logs\Highfleetcracked_2026-12-08_01-38-54.log` (build `792277EC…`). The user: pressing D on
`walkersmall2` now rolls the ship **counter-clockwise** (A before rolled clockwise), and the front legs
**bounce, even when idle**; the screenshot shows the ship at ~40 degrees with every leg splayed off the
ground.

* **The arming frame throws the hull.** At arming the feet hang 2.8 (front) and 8.8 (back) units above
  their plants — the spawn places the ship `spawn_clearance` above the surface — and the *height and
  pitch holds* were applied from that first frame. A wish above/below the plant is a **length** command:
  with the foot in the air it folds or straightens the leg (lifting the foot away from its plant)
  instead of moving the hull. The log: at 0.5 s the hull is level and the front feet are on their plants;
  by 0.7 s all four feet are 0.1-1.2 up with `err 6.6`, `rise -1.1`; by 2.0 s `rise +10.7`, `pitch
  -34.5`, and the trot stands down. The hull was lifted and rolled by its own "corrections".
* **The first step also started with two feet in the air.** The key arrives at 1.1 s while the back
  feet are still 1-5 units up, so the stroke drove the hull on the front pair alone, which is the roll
  direction being reported. Every later battle then armed with the hull already tilted (plants
  `15-18 above the ground`, two legs `passive`), so the whole session cascaded.

Changes in this build (`7111CF5C…`, 126 tests):

* **The height/pitch hold only acts through a foot that is on its plant** (`engaged`, i.e. within
  `stance_grip_gap`). Before that the leg's only job is to reach the plant.
* **The cycle and the stroke wait for every foot** (`Walk::ready`): the clock does not advance until
  each driven leg is within `stance_grip_gap` of its plant (or is idle/passive), and one log line
  `trot walking: every foot is on its plant` marks the moment. A step can no longer start with half the
  hull unsupported.

What the next check must answer:

1. First fight: does the ship settle (all four feet down, `trot walking: every foot is on its plant`)
   before it moves, and does it stay level while settling?
2. Pressing D (and A): does it still roll, and in which direction? If it rolls *while walking*, the
   remaining lever is `pitch_gain` (0.45) and then `servo_gain`/`servo_damping`; if it rolls *before*
   walking, the log will now name the state (`waiting` vs `walking`).
3. Is the front-leg bounce gone once the holds only act on planted feet?

### The IK was aiming at a straight knee, so a held leg inverted (2026-12-08, 01:47-ish)

Play check of `7111CF5C…` (`walkersmall2` only): **"much better"**, but the legs now try to keep the hull
level and "over-extend their knees and painfully break them".

* The height/pitch hold commands a wish above or below the plant, and `solve_ik` clamped the target to
  `l1 + l2 - 0.001` — **exactly the straight-knee singularity**. There the calf's direction is
  ill-conditioned, so the returned aim is straight or past straight; the revolute limits are freed for
  the gait, so the joint follows it and the knee inverts (the leg "breaks").
* The hold is the part that pushes the wish that far: at `pitch_gain 0.45` a 34-degree pitch on a
  35-unit hip offset asks for ~9 units, more than the reach left by a plant at 0.94.

Change in this build (`BDD1EFA2…`, 126 tests):

* **`solve_ik` stops at `KNEE_EXTEND = 0.97` of `l1 + l2`**, which leaves the knee about 28 degrees off
  straight — inside the 15-45 degree "nearly straight" band the leading plant wants, and far from the
  singularity. Pinned by the rewritten test `an_unreachable_target_stops_short_of_a_straight_knee`
  (the solved foot lands at 0.97 of the length and the knee stays well off straight).

What the next check must answer:

1. Do the knees stay whole (no inversion) while the holds work? The `reach` column should now stop at
   0.97 instead of 1.00.
2. Does the hull still hold its height/tilt, or is `pitch_gain 0.45` too strong now? Lower it if the legs
   look permanently maxed out; raise it if the roll returns.
3. The big rig (`walkersmall2biglegs`) is untested on these last two builds.

### The knee was pushed past straight by a pinned foot (2026-12-08, 01:53 log)

`Modloader\logs\Highfleetcracked_2026-12-08_01-53-03.log` (build `BDD1EFA2…`, `walkersmall2`): the ship
settled (`trot walking: every foot is on its plant`), sat idle, **then a knee hyperextended and
snapped**.

* The log's last frames: legs 2/3 `passive`, `reach 1.13`, and the calf at **`-133` degrees from its
  arming pose** while the movement cone clipped it at `-130` (`calf_out_degrees`). The deployed pose is
  the **L** (the calf is 90 degrees from the thigh), so `-133` is **43 degrees past straight** — the
  knee inverted. The IK clamp (0.97) only bounds the *aim*; the physical joint is moved by the **pin**
  (and `foot_capture`) when the hull sags or rotates away from a planted foot, and with the design's
  limits freed nothing stopped it.
* Why the hold does it: while idling, the pitch hold commands a wish that stretches the leg to hold the
  attitude, the foot stays pinned, and the leg has no length left — so the only free way to gain length
  is to straighten through and past straight.

Changes in this build (`ADCC45FE…`, 126 tests):

* **The knee gets its own revolute range at arming** (`battle::limit_joint`): `KNEE_FOLD` 140 degrees
  one way, `KNEE_UNFOLD` **70** the other (20 short of straight, which is the "nearly straight" look the
  leading plant wants). Written into the game joint (`+0xfc/+0x100`, `angleEnable`) and the live b2
  revolute (`m_lowerAngle/m_upperAngle`, `m_enableLimit`), sourced from the arming pose and `knee_in`.
  The knee can no longer invert, whatever the pin asks for.
* `calf_out_degrees` 130 -> **70** in the config, so the movement cone stops at the same place as the
  joint instead of asking for 40 degrees past straight.

What the next check must answer:

1. Does the knee stay whole while idling now? The `calf` column should clip at 70 on the unfold side.
2. If a leading leg now cannot reach its plant because 70 is too little, the `landed N short` line and
   the `reach` column will say so; `KNEE_UNFOLD` is the number to raise (to at most 85).
3. The big rig is still untested on these builds.

### Why it moved while idle (2026-12-08, after the 01:53 check)

The user: "why was it moving in the first place? i was idling, it should've stayed the way it was until
i started moving." The 01:53 log answers it: **nothing was driving it, and nothing was holding it.**

* While `standing` (no key) `moved` ran -0.7 -> -5.5 over 5 s and then -11.9, while the four **foot
  targets stayed exactly on their plants** (their x never changed) and the feet themselves moved less
  than a unit (`err 0.14 -> 1.15`). The hull was creeping *over* its planted feet: the legs articulate
  and the hull rides through that freedom.
* Why nothing holds it: the struts are re-lengthed from their **current** anchor distance every frame
  (`Link_UpdateDistance`, `gait::servo`), so they never resist, and `servo_joint` switches the motors
  **off** inside `SERVO_DEADBAND` (0.01 rad). A loaded hull has nothing but the pins' geometry against
  it and drifts. The arena's ground is also not level (front plants 209.0, back 207.1), which gives the
  drift a direction.
* The height/pitch holds were running and *fighting* the drift (their corrections push the other way),
  which is why the pitch grew slowly to -7.6 degrees as the hull slid out from under them and the front
  legs ended `passive`.

Change in this build (`5DA5A562…`, 126 tests):

* **`hold_gain` (1.0): while the trot stands still the stance wishes offset by
  `-hold_gain * (hull.x - anchor_x)`**, where `anchor_x` is the last place the gait left the hull
  (updated every walking frame, set at arming). It is the stroke's lever used as a position hold and is
  only applied while `advance == 0`, so it never fights the gait. `0` turns it off.

What the next check must answer:

1. Idle after arming and after a stop: does `moved` stay within a unit or so instead of climbing?
2. Any visible pull-back at the moment the key is released (the hold engaging)? `hold_gain` down if so.

### The idle creep was the servo deadband coasting (2026-12-08, 02:03 log)

`Modloader\logs\Highfleetcracked_2026-12-08_02-03-38.log` (build `5DA5A562…`, `walkersmall2`): the user
reports the ship **still drifts while idle** and the knee **still snaps backwards**.

* The `hold_gain` build did not stop it: `moved` ran 0 -> +3.3 -> +5.6 -> **+14.7** while `standing`
  (no key), the pitch went to **-34** (tip guard) and the leading pair ended `passive` with `reach
  1.14`. The x hold asked for a -14-unit wish offset, but the legs were already at 0.91-1.03 of their
  reach, so it had no authority left — it was fighting a drift it could not reverse.
* **The hole is the deadband.** `drive_joint`/`servo_joint` answered an error inside `SERVO_DEADBAND`
  (0.01 rad) with `set_motor(joint, 0.0, 0.0)` — motor speed 0 **and torque 0**, i.e. coast, not brake.
  Combined with the struts being re-lengthed from the current anchors every frame, a loaded leg has
  nothing holding its angle, so the hull walks through the deadband a little at a time.
* The earlier `-133` degree knee was the same story (the leg being stretched by a hull that was
  creeping); the joint range added in the previous build is in place (the log now peaks at -63 degrees,
  inside the 70 limit), but the hull was still moving.

Changes in this build (`BCA821CF…`, 126 tests):

* **A deadband command brakes instead of coasting**: `set_motor(joint, 0.0, torque)` asks for zero
  relative speed with the leg's own torque, so the joint holds instead of going free. Fixed in both
  `drive_joint` and `servo_joint`.
* **Standing still is nothing but a brake**: while `advance == 0` a stance leg commands no servo, no
  stroke and no hold corrections — the joints are braked with the leg torque and the pose is kept. The
  `hold_gain` key is removed again (it was a workaround for exactly this and had no authority).

What the next check must answer:

1. Idle after arming and after a stop: does `moved` stay put (within a unit) and `pitch` stay flat?
2. Does the knee stay whole while idle? The `calf` column should never pass 70 on the unfold side.
3. Does walking still start cleanly from the brake (the first step is not stiff)?

### Standing is now a joint limit, and the pin is bounded (2026-12-08, 02:08 log)

`Modloader\logs\Highfleetcracked_2026-12-08_02-08-55.log` (build `BCA821CF…`, `walkersmall2`). The user:
"you slightly overtuned it. now, the hull sinks while staying still. walking after sinking for ~3 s
makes the back legs freak out"; and on the second engagement, holding A, the hull pitched 25-35 degrees,
a leg stepped into nothing "because of the hull's roll offsetting the leg's reach" and **flung the hull
into the air** (screenshot: hull mid-air, 90 degrees).

* A **brake cannot hold a hull**: a motor at speed 0 only has the leg's torque, and the hull's weight
  wins slowly, so the pose sags while standing. Worse, the sag then arrives as a large `rise` error at
  the first step, and the holds answer it with a huge wish offset — the "back legs freak out".
* A foot that lands with no ground under it was accepted as the plant, and `landed_plant` then snapped
  the plant's y down onto the terrain under the foot's x. The **pin** then teleported the foot to that
  point, and a multi-unit teleport is a velocity impulse — the fling.

Changes in this build (`C86A22F9…`, 126 tests):

* **Standing is held by the joints' own revolute limits.** Once the trot is settled and idle, each
  joint's range is narrowed to `IDLE_LOCK` (about 2.9 degrees) around its current angle, and the motors
  are switched off: a limit is a hard constraint with no torque budget, so the hull cannot sink. The
  gait range is restored the frame the cycle starts, and the pose is inside both ranges, so neither
  transition snaps. The pin and the capture are skipped while locked (they would fight the limits).
* **`landed_plant` refuses a foot that is not on the ground** (clearance > `stance_grip_gap`): it keeps
  the planned plant instead of snapping a plant onto terrain the foot never reached.
* **The pin's correction is bounded to `PIN_MAX_STEP` (1 unit/frame)**, so no teleport can be a large
  impulse; a foot two units off is reeled in over a few frames.

What the next check must answer:

1. Idle: does the hull stay exactly where it is (`rise`, `pitch`, `moved` flat) instead of sinking?
2. The first step after idling: no more "freak out" (the holds have nothing to correct now)?
3. The fling: does a swing that lands in the air now leave the hull alone (the leg goes `passive` /
   `plant out of reach` instead)?
4. Still open: the 25-35 degree pitch while walking. If it still rears, the lever is `pitch_gain` (0.45)
   and, if the legs are the limit rather than the hold, `leading_step` (1.15 puts the plant at ~0.94 of
   the reach, which leaves the legs little authority).

### The leading plants were struts in the air, and the hold had no D (2026-12-08, 02:25 log)

`Highfleetcracked_2026-12-08_02-25-47.log` (build `C86A22F9…`, `walkersmall2`, D held from 4.5 s).

Idle is genuinely frozen now: `pitch -1.4`, `rise -1.3`, `moved -0.5` for four seconds, and the knee
peaks at `-63` (inside the 70 limit), so the joint-limit lock and the knee range both do their job.
Walking still tips the hull over, but the log names **two separate faults** and neither is "the gain is
too low":

1. **A leading plant was clamped into the air.** `clamp_reach` pulls an over-long plant *radially*
   toward the hip, so the leading plan 16 units ahead (at 10.3-10.6 s) ended up **1.4-1.8 units above
   the bricks**. `landed_plant` accepted it (inside `stance_grip_gap` 2.0), the pin held the foot
   there, and the leg at 0.93-0.95 of its length became a straight strut that the front of the hull
   *hung from*: `moved` stuck at 14 while `rise` climbed 0 -> +8.6 and the pitch went -11 -> -33.7,
   with the front hips ending 24 units above the ground (longer than the leg), which is why leg 2 then
   read `passive (plant out of reach)` with `reach 1.08..1.45`.
2. **The pitch hold is a pure P**, so it can only answer an angle that has already grown, and the one
   recovery in the log (`-16.6` at 8.5 s -> `-8.7` at 9.4 s, then down again) shows a lightly damped
   loop rather than a stable one.

Changes in this build (`130 tests`):

* **`plant_at` keeps a plant on the ground.** An over-long step is shortened *along the terrain* (to
  the horizontal span the reach still allows at the hip's height) instead of being lifted off it; only
  a hip already higher than the leg is long falls back to the reach line. Used for the first plant and
  for every swing plan.
* **`kept_plant` re-plans a stance whose live hip has stretched the leg onto its limit** onto the
  terrain under the plant, logged once per leg (`re-planted N nearer`), so the hull cannot hang from a
  straight strut any more.
* **`pitch_rate_gain`** (new key, `1.0` in play): the hull's own angular velocity (`b2Body+0x48` of the
  frame part, so it is measured, not differenced) is added to the pitch hold's couple. It is the D
  term that lets the P be raised.
* **`pitch_bias`** (new key, radians, `0.0` in play): the lean into the walk that the hold aims at
  instead of the arming angle. It ships off and is the lever if a steady nose-up offset is left once
  the loop is stable.
* `pitch_gain` 0.45 -> **1.0** in the play config.
* The per-leg vent line gained **`hold <units>`**: the hold's own wish offset this frame, `+` meaning
  the wish sits above the plant, i.e. that end of the hull is being pulled down. The `trot armed` line
  prints both gains and the bias.

What the next check must answer:

1. Walking: does the pitch stay within a few degrees instead of ramping? The `hold` column says how
   hard the loop works: a steady `+4..+6` on the leading leg is it winning, a `hold` that grows with
   `pitch` is not.
2. Does the hull stay low as well as level (`rise` near 0)? A `rise` that climbs again means the front
   is still being held up.
3. Where does `re-planted N nearer` fire, and with what N? A large N every step means the step itself
   is too long for the look: `leading_step` 1.15 puts the plant at the reach margin on level ground,
   and `0.9` is the lever (at the cost of the nearly straight leading leg the design asks for).
4. Does the leading pair keep contact for the whole stance (`clr` near 0) instead of ending
   `passive (plant out of reach)`?

### The plants paired one x with another x's height (2026-12-08, 02:43 log)

`Highfleetcracked_2026-12-08_02-43-18.log` (build `23C770C6…`, `walkersmall2`, 478 frames, two walking
episodes). **The pitch is fixed**: `pitch` never left `-5.1 .. +6.8` (it was -33.7 before), `rise`
stayed inside `-6.2 .. +1.4`, no `standing down`, no `re-planted` line, and idle is dead still after a
1-2 s settle (identical `moved`/`pitch`/`rise` to the decimal for 11 s). Walking is 2.5 u/s on the
first episode and **5.3 u/s** (the config's own 5) on the second.

Two faults, both found in this log:

1. **A plant's height came from a different x than its own.** `plant_at` clamps a step *along the
   ground* but keeps the height it sampled at the **far** x, so on this stepped arena (the feet measure
   brick tops 2-3 units apart, and 174.6 at x1320 up to 188.5 at x1420) a shortened step landed on the
   wrong brick. At 40.0-41.0 s the front-left plant sat 4.3 above the terrain under its own x, so
   `landed_plant` refused the landing, `on_terrain` failed and the leg spent a whole stance
   `passive (plant off the ground)` with its foot 4 -> 16 units up (`err` 16) while the hull walked on
   three legs and pitched 3 degrees. This is the user's "one leg tried to plant in the air".
2. **The new D term was unbounded.** At 36.8 s one frame's angular velocity (about 0.5 rad/s) took
   `hold` to **-10.0 on one leg and +9.5 on the other** - a one-frame kick that lifted a planted foot
   at 2 u/s and rocked the pitch 1.6 -> 4.9 degrees. Normal work in the same log is `hold` +-1..5.

Changes in this build (134 tests):

* **`plant_toward`** plans a step by walking it from near to far, reading the ground **at each
  candidate's own x** and checking it against the reach at that height; the first point that cannot be
  stood on ends the step (a foot never skips ground it cannot stand on). It replaces the swing plan's
  `plant_at` call and the `kept_plant` repair, so neither can pair a clamped x with a far height, and a
  step down that the leg cannot span is shortened instead of being planted on the reach line.
* **`grounded_plant`** puts a plant that reads above its own terrain (by more than the grip gap, at
  most `foot_capture`) back onto it, so a brick boundary cannot cost a leg a whole stance. It logs with
  the re-plant line.
* **`HOLD_PITCH_LIMIT`** (0.35 rad, about 20 degrees) bounds the pitch hold's P + D together: at an
  18-unit hip offset that is already ~6 units of wish, and a tip the gait cannot answer is the tip
  guard's business (34 degrees), not the hold's.

What the next check must answer:

1. Any `plant ... re-planted nearer` / `put back on the ground` line, and where. A `re-planted` on a
   level stretch means `leading_step` is asking for more than the terrain there allows.
2. A leg going `passive (plant off the ground)` again, or a `clr` in the stance that is not ~0.
3. `hold` staying inside +-5 while walking (the clamp should only show on a real jolt).
4. Speed: the second episode already ran at the configured 5 u/s, so the remaining slowness is the
   first-episode case - the trailing pair lands 7.7-9.4 units short of its plant (under its own hip,
   `landed N short`), so its stance starts with no forward reach. That is the next lever
   (`trailing_step`, or refusing a landing that short), not the servo.

### The holds let go when a foot slid off its plant (2026-12-08, 02:56 log)

`Highfleetcracked_2026-12-08_02-56-27.log` (build `00481224…`, `walkersmall2`, one 19.5 s episode with
**A** held, downhill: the ground under the hull went 175.0 -> 178.8 while the hull itself went 151.2 ->
144.2). The user: *"the hull still rolls clockwise when holding A. at some point it reaches critical
mass and the legs bend extremely unnaturally, and thus cannot plant their foot at the wish position
(white square)."*

The log says exactly that, and the cause is one gate:

* `pitch` rampmed `+2 -> +11` and `rise` `-5 -> +10.5`; the leading (back) pair first hit `reach 0.95 ->
  0.99`, then went `passive (plant out of reach)` at 17.4 s and 17.9 s, and the hull hung from the
  front pair with `pitch` swinging `+11 -> -9 -> +11`.
* **Before** that, while all four feet were still down, the per-leg log already showed the hole:
  `clr 0.1` (**the foot is on the bricks**), `err 4.9 -> 6.6` and `hold +0.0` (**the holds are off**),
  with `CLAMP` on almost every frame and `reach` climbing `0.91 -> 0.95 -> 0.99`.
  `engaged` was `leg.gap <= stance_grip_gap`, i.e. "near its **plant**", and the same test gated the
  pin and the stroke, so a foot that slid behind its anchor lost the pin, the stroke and both holds at
  once. Nothing was left that could pull the hull back down, and the hull rode up over its stance legs
  (the compass effect) until no leg could reach the ground.
* With no contact the passive legs hung limp: `calf +143 -> +70` clamped, the knee at `a2 -186`, and
  the feet 15-34 units from their targets - the "unnatural bend" and the empty white squares.

Changes in this build (135 tests):

* **The holds are gated on contact, not on the anchor** (`in_contact` = the foot is within
  `stance_grip_gap` of the ground). The stroke keeps the anchor gate (`on_anchor`), because a target
  sliding away from a foot that has already drifted would yank the hull.
* **`drifted_plant` re-takes the anchor at the foot** when a stance foot is on the ground and more than
  `foot_capture` from its plant, and the stroke restarts from there, so a drifting foot is pinned,
  stroked and held again instead of being abandoned. Logged with the other two repairs
  (`plant re-anchored at its foot ...`).
* No config change. `height_gain` stays 0.6: with the holds now reaching every grounded foot the
  authority is what it was meant to be.

What the next check must answer:

1. Holding A on a slope: does the pitch stay inside a few degrees, and does `rise` come back to 0
   instead of climbing to +10?
2. Any `plant re-anchored at its foot` line, and whether the leg keeps `clr ~0` afterwards instead of
   going `passive`.
3. Do the knees stay out of their fold limit (`calf +70` clipping with the foot in the air)?

### The roll is now a slow, undamped sway (2026-12-08, 03:10 log)

`Highfleetcracked_2026-12-08_03-10-43.log` (build `50927874…`). The user: *"it lessened the roll
problem, but it's still present."*

**The contact gate worked**: two walking episodes, 4.4 and 4.0 u/s, **no `passive` leg in a single
frame** (326 frames), no knee against its fold limit, `reach >= 0.95` on 13 samples out of the whole
run, and `re-anchored at its foot` fired only twice. What is left is a slow sway on **flat** ground
(the ground under the hull moves 168.5 -> 169.5 over the whole walk):

| t | hull y | gap above the ground | pitch | rise |
|---|---|---|---|---|
| 3 | 147.4 | 21.1 | +1.7 | -3.9 |
| 9 | 138.5 | 30.4 | +6.3 | +5.3 |
| 18 | 147.8 | 21.7 | -5.2 | -3.4 |

Nine units up, nine again down, with the pitch in phase: a ~10 s half-period, **not growing and not
decaying**. Both holds are pure P, and on a 1.78 M hull the servo is a soft spring, so a step that
lifts the hull is answered at ~0.5 u/s. The pitch rate term does nothing at this rate: 0.02 rad/s x
`pitch_rate_gain` 1.0 is 0.4 units against the P's 2.

Changes in this build (136 tests):

* **`height_rate_gain`** (new key, `1.0` in play): the hull's own `vy` (frame part, y points down, so
  the rate of rise is `-vy`) is added to the height hold. The P was answering a 9-unit error with a
  3-unit wish; the D now works on the rate that got it there.
* `pitch_rate_gain` 1.0 -> **3.0** in the play config, for the same reason: it is a PD, and 1.0 was a
  one-second time constant against a ten-second mode.

What the next check must answer:

1. Does the hull stop pumping (gap and pitch flat within a couple of degrees over a 20 s walk)?
2. Any overshoot now: a `rise` that oscillates the *other* way, or a hull that shudders at the cycle
   boundary (the D terms react to the step's impulse)? `height_rate_gain` down first, then
   `pitch_rate_gain`.
3. Whether the remaining lean has a *direction* (it would then be the drive couple, not the loop).

### The anchors fought over a foot that was already at the limit (2026-12-08, 03:17 log)

`Highfleetcracked_2026-12-08_03-17-07.log` (build `AE4C5FD…`). The user: *"the squares are all over the
place and barely agree with each other. i think the hull roll is caused by the leading leg not extending
enough, but the thigh not realizing that."* The log agrees with him, and the fault is in the repair
chain:

* leg 0 at 5.8 s: `stance ... reach 0.98 ... hold -1.3 CLAMP`, its foot 1.6 above the bricks and its
  knee at `j2 71.9` (both the reach margin and the cone are at their end);
* at 5.9 s the same leg: `passive (plant out of reach) ... reach 1.04`, the plant 25.1 units from a
  24.1-unit leg, and it stays passive for the whole stance - the hull walks on three legs, which is the
  roll the user sees.

**Why**: two repairs fight over the anchor. `drifted_plant` (added last build) re-anchors the plant
where the foot stands - but a leg that is stretched onto its limit has its foot *on* the reach line and
1.6 units above the ground, so the re-anchor put the anchor 25.1 units away from the hip, out of reach,
and it ran *first* in the chain, every frame. `kept_plant`, which would have pulled the anchor in, never
got its turn.

Changes in this build (136 tests):

* **`drifted_plant` only sees a foot the leg could stand on** (`inside REACH_MARGIN`), so a leg at its
  limit is left to `kept_plant`.
* **Plants are planned to `PLANT_MARGIN` (0.90)**, not the 0.95 hard limit. At 0.95 a stance starts
  with nothing left: the height/pitch couple needs one end to lengthen while the other shortens, and
  the log shows both ends already at the cone (`calf +61` clipped) and the reach line.
* `REACH_MARGIN` (0.95) stays the hard limit for the IK and the repair gates.

What the next check must answer:

1. The markers: the green foot square and the white wish square should now stay together. (The white
   square *legitimately* trails the amber plant by up to `stance_pull` during a stance - the stroke
   slides the wish backwards - so white-vs-amber apart is not a fault; green-vs-white apart is.)
2. Any `passive (plant out of reach)` line at all.
3. The pitch: `leading_step` 1.15 now clamps to the plant margin on its own, so the stride becomes
   whatever the leg can reach - does the hull still roll?

### The knee's joint limit capped the aim cone (2026-12-08, after the 03:28 check)

The user, watching the planted legs: *"when the legs clamp, their white square is still sliding
backwards, yet they cannot move because of said clamp"*, then, after reading the 03:17 entry: *"make the
angle clamp for calves 45deg inwards, and 90deg (or 75) outwards"*, and *"the calf is supposed to fold
inwards; the higher the degree, the more the calf folds inwards"*.

That is right about the ceiling, with one trap: the **config cone is not the only clamp**. At arming
`battle::limit_joint` writes `KNEE_FOLD` / `KNEE_UNFOLD` into the revolute itself, so the joint stops the
leg whatever `calf_out_degrees` says. `KNEE_UNFOLD` was 70 (20 degrees off straight), so widening only
the cone would have changed nothing.

Changes in this build (136 tests):

* `KNEE_UNFOLD` 70 -> **75** (15 degrees off straight, still impossible to invert - the old
  `calf_out 130` bug was 40 degrees *past* straight).
* Play and shipped config: `calf_in_degrees` 90 -> **45**, `calf_out_degrees` 70 -> **75**.

What the 03:28 log says about the sizes: with the plant margin at 0.90 nothing clipped outward at all
(the calf's raw outward peaked at +62 against a 70 limit) and the calf's raw inward peaked at **-54**,
so the new 45 inward cone *will* clip the swing's deepest tuck. If the swinging foot starts dragging or
landing short, `calf_in_degrees` 45 -> 60 is the knob (the inward cone is what tucks the foot under the
hull during a swing).

What the next check must answer:

1. Do the white wish squares now sit with their feet (green) instead of drifting away?
2. Does a swinging foot still clear the ground (`clr` peaking near `lift`), or does the 45-degree tuck
   clip it and drag?

### An airborne stance leg was lifting the hull (2026-12-08, 03:43 log)

`Highfleetcracked_2026-12-08_03-43-23.log` (build `3AD55E8…`, four battles). The user: *"in one of the
battles, i still had one of the walker's halves go up into the air, no clue why"* and *"it's still a very
slow crawl"*.

**The half in the air** is the arming settle of one battle: at t=0.5 the front pair were `stance` with
their feet 4.2 above the ground and their plants on it, so each leg was *lengthening* toward a plant it
had not reached; the reaction lifted the front half of the hull while the back pair held — `pitch 0 ->
-28`, the front feet `clr 4 -> 14`, `reach 1.35`, both front legs `passive (plant out of reach)`, the
hull hanging off the back pair. Gravity would have brought those feet down; the motors carried the hull
up instead.

Change: **a stance whose foot is not in contact never pushes** (`pushing` in `drive`): if the wish is
*below* an airborne foot, the leg coasts and only takes over once the foot touches the bricks.

**The speed** measured 2.47 / 2.86 / 3.0 / 3.7 u/s against the 5 u/s `stride/period` asks for, and the
stance `err` grows to 5-11 by the end of a stance: the wish slides away and the hull does not follow.
The stroke's force is the *motor torque* (`leg_torque x torque_scale` = 400 x 4), not the pin (the pin
holds the foot at the plant; it is the servo that drags the hull), so the play config now runs
`torque_scale` **10.0** - 2.5x the drive authority, the one lever the docs had already named
(`stance_pull` is the asked rate, not the authority; `servo_speed` 2.0 may be the next one).

What the next check must answer:

1. Speed: does `moved`/second climb toward 5 in a 10 s straight walk?
2. Anything violent at 10x: a hull thrown at a cycle boundary, or the holds overshooting (they use the
   same motors).

### The rest pose: a leg with no footing stands on the ground's normal (2026-12-08, later)

The user, twice: the calves should level themselves to the ground when "clamped", and the thigh should
be square to the calf "so we avoid times where the calf is level and the thigh is 45 degrees downwards,
which leads to inability to reach the wish position". He is right about the geometry, and the second half
is the important one: a vertical calf under a 45-degree thigh puts the hip ~20 units over the foot (the
leg stretched, no room), while a square thigh puts it at `l2` (12.3) over the foot - the compact pose.

**What is and is not possible:** with the foot *planted* the calf's world angle is not free - hip fixed to
the hull, foot fixed to the ground, two links, two joints - so the shin's direction is already determined
by where the hip and the foot are. Forcing it vertical would have to move the hull or the foot. What *is*
free is a leg whose foot is **in the air**, which is exactly the "clamped" look (shin sticking out
sideways, foot 10-30 units up).

Change (137 tests): such a leg holds a **rest pose** - calf down the terrain's normal
(`ground_normal_angle`: two probes either side of the foot give the local slope) and the thigh square to
it on the side it is already on (`rest_aim`, expressed through `theta0`/`phi0`). It is driven at
`REST_SPEED` 0.6 rad/s with `REST_TORQUE_SHARE` 0.25 of the leg torque, so the hull feels a quarter of
the reaction, and it is logged as `REST`. The cone still applies to it.

Trap paid for in this build: `ground_normal_angle` and the old `rest_aim` read the game's terrain, so a
unit test calling them took the test process down with `STATUS_ACCESS_VIOLATION`. The normal is now
computed by the caller and `rest_aim` takes it as an argument - keep engine reads out of pure functions.

### The rest pose stopped the walk (2026-12-08, 04:31 log)

`Highfleetcracked_2026-12-08_04-31-50.log`, build `5859c54` + the 45-degree thigh cone. User: *"the
walker now plainly doesn't move. the leading leg, although it extends to be almost straight, doesn't
clamp properly when it IS straight (making the straightening useless)."*

Measured 0.33 u/s (7.7 units in 23 s). The back pair read
`stance ... clr 2.6 .. 3.0 ... reach 0.79 hold +0.0 REST`: feet ~2.7 above the bricks, the **rest pose**
on, no pin, no stroke, no hold. The rest pose was gated on `stance && !in_contact`, and `in_contact` is
`clearance <= stance_grip_gap` (**2.0**) - a servo lagging 2-3 units is normal, so those legs were handed
the **compact** pose, which folds them up and keeps them off the ground for good: they could never
re-plant, so the hull had no drive and no holds.

Fix: `rest = stance && passive`. `passive` already means the plant is off the terrain or out of reach, i.e.
the only legs that genuinely cannot carry the hull. 138 tests.

Lesson for the traps list: **a gate on "in contact" is not a gate on "cannot stand"** - feet hover in and
out of that band every other frame.


User: a back leg got stuck with *"its thigh … stuck at 90deg, facing downwards"* when switching D -> A,
and the trailing leg's thigh *"angled downwards way too much"* (possibly the cause of the slow walk, or a
symptom). The clamp already existed - `limbed` keeps every solved pose inside `thigh_cone_degrees` either
side of the **arming** angle, measured in the hull's frame - but the play config still carried **105**
from the early tuning.

Change: `thigh_cone_degrees` **105 -> 45** in the play config (the code default was already 45). The
trailing thigh pointing far down is the same fault as the lift: a leg pushing along its own axis from
below pushes the hull *up*, not forward, which is consistent with both the 2.2 u/s and the climbing.

Cost to watch: the swing used up to ~67 degrees of thigh delta, so some swings will clip. `lift` 8.0
first, cone 50-55 second.



### `torque_scale` 10 does not buy speed, it buys lift (2026-12-08, 03:52 log)

`Highfleetcracked_2026-12-08_03-52-02.log` (build `E114F0C…`, play config `torque_scale 10`). The user:
*"after a dozen seconds of walking to the right, the legs suddenly started lifting my ship up"*.

Measured: `moved` 2.4 -> 31.6 over 13 s = **2.2 u/s**, i.e. no faster than at `torque_scale 4`; the stance
`err` sat at 6-8 for the whole walk (the wish slides at 5 u/s, the hull does 2.2), and from t=15 the
`rise` climbed -1.9 -> +6.9 in 5 s until the front pair could not reach the ground any more
(`clr` 4-7, `reach 1.00 -> 1.05`, both `passive`), the hull hanging off the back pair. The pitch also
crept -4 -> -9.3 over the same 12 s.

So the stroke's force does not go into forward motion at the rate the wish asks for: the surplus becomes
a **vertical** push (a trailing leg pushing along its own axis) that the height hold cannot absorb, and
the stronger the motors the faster the hull climbs. `torque_scale` is back to 4.0 in the play config.

The same answer applies to `m_mdl_leg_force` in `Libraries/OL.seria`: the mod's motor torque *is*
`leg_torque(thigh) x torque_scale`, so raising the data is equivalent - and would lift the hull the same
way. The speed has to come from somewhere else (a shorter `stance_pull` so the wish only asks what the
hull can deliver, a higher `duty`, or a lighter hull); the stroke as it stands converts extra authority
into lift.


Also confirmed by the user on this build: **switching directions while walking works** - A to D and back
mid-stride, `landed_plant` taking each swing where it really lands, and no knee ever against its limit
(no inversion). The two things that carry it are the knee's own revolute range (15 degrees off straight)
and the fact that a leg only ever pushes through a foot that is on the ground.








### It walks: 5.6 u/s once the hull stops climbing (2026-12-08, 04:48 log)

`Highfleetcracked_2026-12-08_04-48-29.log`, build `32D3391...` (`rest = stance && passive`), 330
frames, 34.5 s, dir +1 only, 116 units of hull travel. The rest-pose gate is fixed and the gait is
sound: this is the first log with a sustained 5 u/s.

`moved` 0 -> 116 (100.7 units in the first 30 s). Five-second windows: 0.75 / 2.6 / 3.74 / **2.46** /
4.82 / **5.86** u/s, and 24-29 s sampled every 0.5 s is a steady 4.4-6.2 (mean 5.5) at `rise` 0.4-2.2.
The 15-20 s dip is not the stroke (below).

`REST` appears on 15 of 1320 leg-frames and **every one of them is a `passive (plant out of reach)`
leg** (`reach` 1.00-1.05, foot `clr` 2.0-4.1). A leg that is merely lagging never gets it now.

**The climb is the whole story of the dip.** `rise` runs -8 .. +5.3 and `pitch` -9.1 .. +3.6 over the
run, and the rear pair goes passive only while `rise` is above about +3.5 (18.0-18.3 s at +5.2,
20.5-21.4 s at +4.6). The repairs cannot save that plant: `plant_toward` refuses **every** sample once
the vertical hip-to-ground drop reaches `PLANT_MARGIN * reach` (0.90 x 24.1 = 21.7), and in the passive
frames the drop is 22.4 (hip 169.9, bricks 192.3, 0.93 of a 24.1 leg), so `kept_plant` returns `None`
and the leg spends the rest of its stance passive. The hull then loses one diagonal: `moved` 56.4 ->
57.3 over 0.6 s (1.5 u/s) at 21.7-22.3 s, it sinks back to `rise` 1.3, re-plants, and
re-accelerates. So the open "hull climbing out of its stance" and "2-4 u/s" items are one loop, and it
is **transient**: under `rise` 2 the walk is smooth and fast. The 0.90 margin is deliberate (the holds
need reach to lengthen a leg), so the lever is the climb, not the margin.

Secondary, measured and not changed:

* **The thigh cone clips 237 leg-frames (18 %)**: `thigh -69->-45`, `-67->-45`, `-63->-45` on swings,
  up to 24 degrees thrown away. That is the contingency the previous section named, now with evidence:
  `landed 9.3 short` and `8.4 short` on the first two swings, then 2.2 / 2.1, with a swing `err` up to
  9.2. `thigh_cone_degrees 45 -> 50-55` is the next thing to try.
* `calf` clips 24 leg-frames, `CLAMP` (`foot_capture`) 36, `reach` peaks at 1.06.
* `re-planted nearer` logs at most **once per leg per battle** (`replant_logged`), so its 3 lines
  under-report the repairs; do not read the count as the repair rate.
* After the key is released the hull keeps drifting (114.1 -> 116.0 over 1.5 s) while the cycle
  finishes. By design.

Nothing in the log is a fault in the walker: no `WARN`/`ERROR`/panic from `hf_walkers`, no
`standing down`, no `idle` leg, no tip. (`hf_multi_joint` logs one `ERROR` per launch - its power site
"differs from the recorded vanilla build" - which belongs to that mod, not this one.)

### Walking backwards ended in a somersault (2026-12-08, 04:55 log)

`Highfleetcracked_2026-12-08_04-55-44.log`, same build. User: *"my walker suddenly started lifting up,
then jumped."* It did, and then it went over: the hull climbed until the ground was **outside the legs'
reach**, both front legs lost it, the nose-up pitch ran away, the trot stood down (`the hull tipped past
the limit`) and the hull ended inverted (angle -139 to -169). The 161 walk frames are all `dir -1`: the
user pressed A at 2.7 s and it walked backwards for 13 s.

* **Arming** (04:55:57): back hip 17.2, front 15.0 above the ground (the 04:48 log armed at 14.1/15.0 on
  ground ~7 units higher), feet 5.5 and 2.1 above it, front-left plant 2.1 below its own ground.
* **0.5-2.7 s it sinks**: `rise` -5.4 and the front feet `clr -5.2`, i.e. **5 units inside the bricks**;
  box2d then has to push them back out. The recovery **overshoots**: `rise` 0 -> +5.4 by 11 s.
* **11-14.7 s**: `rise` +4.4..+5.5, `pitch` -5.7 -> -8.9, and the front pair is **cone-clipped every
  frame**: `thigh +73->+45`, `+79->+45`, `+83->+45`, `+105->+45` (front-left), 30 to 60 degrees of the
  solved pose thrown away, `reach` 0.94 -> 0.96.
* **15.0-15.1 s**: the front-right hip rises from 23.7 to 25.5 units over a **24.1-unit leg** (`clr` 1.8
  -> 2.3, `reach` 1.01) and the leg goes `passive (plant out of reach)` + REST. This is not a margin
  effect: at that hip height the ground is beyond the leg itself, so `plant_toward` has nothing standable
  to offer at any x and no repair can help.
* **15.7 s**: both front legs passive, feet 19-24 above the bricks, `reach` 1.53-1.67.
* **15.1-15.9 s, the visible "jump"**: `rise` 6.8 -> 13.5, `angle` -10.6 -> -33.7 (26 deg/s).
* **Then three re-arms with the hull airborne and inverted** (04:56:13/15/17): hips 20.6, 45.4 and 66.4
  above the ground, plants 24.8 and 45.0 above the bricks, `reach 24.1 -> s`. Arming checks neither that
  the hull is upright nor that the feet are near the ground.

Why the pitch could not be recovered once the front went: the holds act only through a foot **on the
ground**, and the two holds **fight** at the back end. Measured at 15.1 s on the back-left leg: `rise`
+6.8 asks `+4.1` of hold, the saturated pitch term contributes `-5.7` (`-0.35 rad` clamp x its 16-unit
hip offset), and the logged hold is `-1.0` - a *below-the-plant* wish, which pushes that end of the hull
**up**. Both terms are individually right; together they let the hull keep climbing while the nose went
up, because at that point only the back pair had a foot at all.

So the sequence is: arming a little high -> sink into the bricks -> overshoot upward -> slow unopposed
climb while cone-clipped -> the ground leaves the legs' reach -> the front pair dies -> the pitch runs
away -> tip.

### The climb is bounded, and the trot gives up instead of going over (2026-12-08, build after the 04:55 log)

Two changes, both aimed at the somersault above. 140 tests, DLL `362DCC34...E0E3F14D` (609 280 B).

* **`gait.max_rise` (default 3.0).** Above it a stance's correction is never allowed to be negative,
  i.e. the pitch couple keeps its downward half and loses its lifting half. The failing frame had
  `rise +6.8`, the height term asking `+4.1` and the saturated pitch term taking `5.7` back, so the wish
  landed *below* the plant and pushed that end of the hull **up** while the whole hull was already out
  of its stance. It is not a clamp on the hull - the stroke and the pin still work - it only stops the
  holds from adding lift to a hull that is already high. Below the ceiling the couple is untouched, so
  a hull that is low or level still gets both halves.
* **`GROUND_LOST_LEGS` = 2.** A leg whose own ground is further below its hip than `l1 + l2` cannot
  stand anywhere on it, so every repair is guaranteed to fail. Two such legs and the trot stands down
  with `the hull climbed out of its legs' reach` while it is still upright, instead of running the pitch
  to the 34-degree guard and over. One is routine (the 04:48 walk had 15 such leg-frames in 34 s and
  carried on).

Fixed in passing: the `stance_correction` doc had the two wish directions swapped ("below the plant
shortens the leg"); the code, the log legend and the `height_gain` doc all say the opposite - a wish
**above** the plant shortens the leg and pulls that end down.

To look for in the next log: no `standing down: the hull tipped past the limit`; if the climb happens
again it must stop as `the hull climbed out of its legs' reach`, and `rise` should sit under ~+3 for the
whole walk. A `rise` above 3 with the holds still at `hold +0` on the high legs is the ceiling doing its
job, not a fault. If the hull now walks *nose up while pinned high* (the couple half missing), the next
lever is the climb itself, not the ceiling.

### The hull rides sunk, and the cone is what stops the legs (2026-12-08, 06:11 log)

`Highfleetcracked_2026-12-08_06-11-55.log`, the `max_rise` build, 389 walk frames, 23 s backwards then
25 s forwards on **upward-sloping ground** (the front plants armed 10.6 units above the back ones, and the
terrain ahead of a front hip rose 7.6 units over 13). User: *"the hull gets rotated, but not to a fatal
degree. When I was holding D, the front legs were barely moving... the trailing legs' wish position
should be further back, right now it's too far forward, and thus it makes them constantly bent under the
ship. My recommendation: when a hull is rotated clockwise, order the back legs' thighs to angle
downwards."*

What the log says, in the order that matters:

* **`rise` is negative for the whole run**: -1.0 down to **-7.6**, never positive. The hull is **sunk**
  the entire session, so the `max_rise` ceiling never fired and neither did the reach backstop (0
  stand-downs). The front hips armed only **12.9 units above the ground on a 24.1-unit leg** (0.53 of
  reach) because the hull arms level, `spawn_clearance` above the terrain under its *centre*, and the
  ground then rises under the front.
* **The cones clip nearly half the pose requests**: 740 thigh leg-frames and 223 calf leg-frames of 1556,
  worst calf request **134 degrees** outside the limit (`calf +159->+45`). A hip 4-13 units above the
  ground can only be stood on by a folded leg, and `thigh_cone 45` / `calf_in 45` refuse that pose, so the
  servo cannot track: `err` up to 16.8 with the foot dragging.
* Stance extension separates the pairs: during D the back pair sits at `reach` 0.82 and the front pair at
  **0.62 (min 0.49)** - the "bent under the ship" the user sees. The plants do collapse: the front pair's
  plant sits 5.2 units *behind* the hip in the travel direction on average, against **+5.2 ahead** in the
  04:48 walk, because a short landing is taken as the plant (`landed 9.1 short`, `landed 8.1 short` on the
  first two front swings) and every later step starts from the fold.
* **The tilt is a symptom, not a control fault.** At 23.9 s `pitch +5.9` (the `+x` end down) and the holds
  were already commanding the correction the user asks for: front legs `hold -2.5..-6.8` (wish below the
  plant = lengthen = push the front end up), back legs `hold +1.7..+5.6` (above the plant = shorten = pull
  the back end down). That couple turns the hull *against* `+5.9`. It cannot be delivered because the legs
  it must go through are cone-clipped. Note the sign: "order the back thighs down" would lift the back end
  in the game's convention, i.e. it is the opposite half of the same couple.
* Speed: 2.3 u/s backwards, **1.1 u/s forwards** (uphill, sunken), against the 5 asked.

Next test, **config only** (no rebuild): the installed play config got `spawn_clearance` **5.0 -> 11.0**,
so the front hips arm at ~18.9 instead of 12.9 (0.78 of reach) and the whole run sits ~6 units higher in
its legs' range. Look for: `rise` starting near 0 and going *both* ways instead of pinned negative; the
front pair's stance `reach` above ~0.7; the calf clip count falling; and D being as fast as A. If it
works, the real fix is a code rule (arm relative to the highest ground under the feet, or choose plants
inside the cone rather than only inside the reach), not a bigger number.

### The plant has to leave the leg extended (2026-12-08, after the 06:11 log)

User, correcting my reading of *"the trailing wish should be further back"*: *"i meant that trailing wish
should be further away from the ship, not closer."* So the measure is the **hip-to-plant distance**, not
which side of the hip the plant is on - and the log backs that reading: the folded band is where the legs
stop working.

`PLANT_MIN_EXTENSION` = 0.70 of the leg, and it now applies on both paths that produce a plant:

* **A fold guard on landings** (`landing_extends`): a foot that comes down closer to the hip than that is
  not a step and the planned plant is kept instead. In the 06:11 log the first two front swings landed
  9.1 and 8.1 short, one landing sat 5.2 units from the hip (0.21 of a 24.1-unit leg), and that pair then
  held `reach` 0.62 for the whole walk with the calf clipped 134 degrees - the "constantly bent under the
  ship" pose. Same fallback the code already used for a landing further than a stride away.
* **A fold guard on planning** (`plant_toward`): of the points the leg can stand on, the farthest one
  that also leaves it extended wins; only when the whole step is folded is the farthest point taken, so a
  leg on broken ground still gets a plant instead of none. This matters because on a shelf or a rising
  step the far end of the step can be the folded end, which is why "farthest point of the step" and
  "farthest point the leg can work at" are not the same point.

142 tests, DLL `D889D1F4...E7C9222` (610 304 B). Shipped with `spawn_clearance 11.0` in the installed
config (the previous entry's other change, unplayed): together they are one hypothesis - the legs must be
given a pose they can hold, from the arming height down to the plant.

Watch in the next log: the front pair's stance `reach` should sit above ~0.7 (it was 0.49-0.62), the calf
clips should mostly disappear (223 leg-frames, worst 134 degrees), and D should approach A's speed. The
new risk is the one the `landed_plant` comment has always named: keeping a plan the foot missed means the
pin pulls the hull toward it, so if the hull gets **yanked forward on a short landing**, the fold guard is
the culprit and the fix is to shorten the plan instead of keeping it.

### It is slow because it is walking on stilts (2026-12-08, 07:21 log)

`Highfleetcracked_2026-12-08_07-21-30.log`, the fold-guard build with `spawn_clearance 11`. User: the
clamp works, the trailing legs are no longer bent under the ship, *"the only complaint left is that it's
fucking SLOOOW"*.

The fold guard did what it was for: **0 passive leg-frames**, the front pair's stance `reach` 0.83-0.87
instead of 0.49-0.62, `err` 4-6.5 (which on a stance is the stroke's own 5.5, not a collapse), the servo
tracking its aim within 2-3 degrees, feet not slipping (`v` ~0 on every stance), and the hull no longer
folds. Speed went from 1.1-2.3 to **3.0 u/s average, 3.6-3.8 in the later windows**.

Why not 5, measured:

* the stroke commands exactly `stance_pull / (duty * period)` = 5.5 / 1.1 = **5.0 u/s**, so the command was
  never the problem - the hull simply does not deliver it;
* **it is walking on stilts.** `spawn_clearance 11` arms the hips **21.8 and 20.9 units above the ground
  on a 24.1-unit leg** (0.90 and 0.87). At that height the horizontal room is `sqrt(24.1^2 - 21.8^2)` =
  10.3 units and the plant margin (`0.90 * reach`) allows less, so the arming plants sit **2.3 and 2.9
  units from the hip** (the `-> 2` / `-> 3` candidate index says they were clamped) and a 10-unit stride
  cannot be placed at all;
* the corresponding evidence is that **the hull got faster the lower it sat**: it sank from `rise -6.7` to
  `+1.8` over the run, and the 4-second windows rose 2.3 -> 3.8 u/s as it did. The previous log, armed at
  0.53 (too low), had the opposite failure. The useful band is in between, which is exactly
  `PLANT_MIN_EXTENSION` = 0.70-0.78.

So the installed play config now has **`spawn_clearance` 8.0** (11.0 was this build's arming, 5.0 the
log before it). Config only, no rebuild: DLL stays `D889D1F4...E7C9222`.

Watch in the next log: the arming line should read **"hip 16-18 above the ground"** on a 24.1-unit leg and
the arming plants should sit **8-11 units ahead** of the hip instead of 2-3; the speed should climb toward
the commanded 5.0 u/s; and `reach` at the end of a stance should sit under ~0.9 without `kept_plant`
firing. If it is still short of 5 after that, the next lever is the stride itself, raised together with
`stance_pull` (`stride 12` with `stance_pull 6.6` keeps the design's `stance_pull = duty * stride`), and
`pitch_bias 0.10` is still untouched for the 5-11 degree lean the stroke produces.

### Slowed to a 3-second cycle, to watch it (2026-12-08, diagnostic)

Config only: installed `gait.period` **2.0 -> 3.0**, everything else untouched (`stride 10`, `duty 0.55`,
`stance_pull 5.5`, `spawn_clearance 8`). The stance becomes 1.65 s and the swing 1.35 s, so the stroke
now asks `5.5 / 1.65` = **3.33 u/s** (it was 5.0), and a cycle covers one stride in 3 s.

That is deliberately *below* the 3.9 u/s the hull demonstrated in the 07:26 log, so this build should
follow the stroke completely: `err` on a stance should stay small instead of climbing to the full 5.5,
which is the cleanest test we have of whether the mechanics themselves are right, with the speed question
parked.

Also recorded for the next code change (user, 2026-12-08): the calf's "+-15" is **not** a tighter cone -
it is a deadband on the parked aim. Inside 15 degrees of perpendicular the leg is not corrected toward
perpendicular at all, so a placement that is a little short or long is free. The calf cone stays
`calf_in 45` / `calf_out 75`.

Watch in the next log: stance `err` small; `moved` climbing ~10 units per 3 s; whether the leg clipping
drops at the slower cycle; and whether **A still steps in place** - the back pair is still armed at 0.87
against the front pair's 0.71, which is the arming tilt, not the cycle.

### The pair armed 4 units in the air, then the hull tumbled (2026-12-08, 07:37 log)

`Highfleetcracked_2026-12-08_07-37-19.log`, the 3-second cycle. User: *"i was holding A, and after 1s of
trying to move, the leg started spinning wildly."* It was not one leg: the **hull** was tumbling -
`angle 401 -> 759 -> 1183` degrees in a second, every leg `passive (plant off the ground)`, feet moving at
25-40 u/s.

The chain, in order:

1. **The arming plants hung in the air.** Back pair: hip **21.8** above the ground on a 24.1-unit leg,
   plant **4.0 units above the bricks**, `passive (plant off the ground)` from the first frame, feet 11.3
   up. `first_plant` pulled a plant that was beyond `PLANT_MARGIN * reach` (21.7) onto the reach line, and
   a point pulled along that line sits *above* the ground it was sampled from. The pair never made
   contact, so two legs carried the hull from the first frame.
2. The remaining pair could not hold it, and the hull drifted up until the new backstop fired:
   **`standing down: the hull climbed out of its legs' reach`** - correct behaviour, 4 s in.
3. **Then it re-armed five times in two seconds** into a hull that was already going over, because the
   arming gate only asked for "on the ground" and a tumbling hull is on the ground. Each arming planted
   more feet against a moving hull; that is where the spin came from.

Two fixes, 142 tests, DLL `309E3B62...8808F8B` (610 816 B):

* **A plant may never hang above its terrain.** When the ground under a foot is further below the hip
  than `PLANT_MARGIN * reach`, `first_plant` now stands the leg **under the hip on the ground read
  there** - worse for the stride, and not a foot in the air. The log's back pair would have armed
  standing straight down at 21.8 (0.90 of its reach, in reach, `on_terrain`) instead of hanging.
* **`at_rest` gates the arming** (`ARM_SPEED_LIMIT` 1.0 u/s, `ARM_RATE_LIMIT` 0.5 rad/s, held for the
  0.5 s settle). A hull that is sliding or turning is never armed, so a bad arming can no longer escalate
  into a tumble by re-arming.

Still open, and the next build if this one is clean: the arming is **level while the ground is not**, so
on sloped ground one pair always arms near the extremes (0.90 back against 0.68 front here) - that is why
A and D behave so differently. Tilting the arming pose to the terrain under the feet is the fix.

### The stall was one pair planting behind its hip (2026-12-08, 07:43 log)

`Highfleetcracked_2026-12-08_07-43-16.log`, the arming-gate build, 3-second cycle. User: *"holding A made
the walker walk properly for once, but upon encountering a slight corner of the terrain mesh, it started
ever-so-slightly bouncing back and walking in place."*

Measured: it advanced to `moved -16.1` by 16.3 s (about 1 u/s) and then **rocked between -13.6 and -14.6
for the next eighteen seconds** without advancing, hull velocity ~0. The cause is one column of the frame
log:

| time | back pair's wish vs its hip | front pair's wish vs its hip |
|---|---|---|
| 22.0 s | +4.7 ahead | **-0.4 behind** |
| 26.6 s | +4.2 ahead | **-0.9 behind** |
| 32.6 s | +4.4 ahead | **-0.8 behind** |

A stance only ever slides its wish **further back**, so a plant that landed behind the hip has no stroke
left: that pair pulls the hull the wrong way and cancels the pair planted ahead. Repeating, it is a
standing oscillation, which is exactly "bouncing back and walking in place". The 4.0-4.7 ahead on the
back pair is also only half of what the config asks (0.85 x 10), because at 0.88 of reach the horizontal
room is `sqrt(21.7^2 - 21.3^2)` = 4.2 units - the same too-high arming as before, seen from another side.

Two changes, 143 tests, DLL `6252D3F9...18773C` (612 864 B):

* **`landing_leads`**: a landing behind its hip is not a step; the planned plant (ahead by construction)
  wins, exactly as the fold guard already handled a landing that was too close.
* **A temporary hard height clamp** (`ARM_EXTENSION` 0.74, user request): at arming the hull is lowered
  until its hips average 0.74 of the legs' reach, by `shift_creature`, then the model is re-taken so the
  plants come off the corrected pose. It never lifts a hull, and it logs
  `hull armed N over the ground (0.88 of its legs); lowered M to T`. This is the blunt version, so the
  gait can be judged while the proper fix (place and tilt the arming pose from the legs' geometry) waits.

Correction to an earlier note in this log: folding the knees **can** drive a stretched hull down - at 0.88
of reach there is fold down to about 0.5 left. The height hold cannot, but only because its reference is
the *arming* pose, not the leg geometry. That is why the clamp is a placement change and not a gain.

### The clamp was doing 1.4 units of real work, and the leading-knee lever (2026-12-08, 07:59 log)

`Highfleetcracked_2026-12-08_07-59-03.log`, stride 14 / stance_pull 7.7 / period 3. User: the stride "feels
pretty awesome" now, it still gains "like 2 units of distance per stride", and *"check the logs and report
whether the hard clamp was doing anything"*.

**The clamp was doing real work, and it was compensating the spawn placement.** It fired on both armings:

```
hull armed 19.3 over the ground (0.80 of its legs); lowered 1.4 to 17.8 (0.74) on 11 bodies
hull armed 19.1 over the ground (0.79 of its legs); lowered 1.3 to 17.8 (0.74) on 11 bodies
```

So `spawn_clearance 8.0` put the hips at 0.79-0.80 of the legs and the clamp took them to 0.74, every single
time - the band-aid was doing the job the clearance should have done. Fix: **`spawn_clearance` 8.0 -> 6.5**,
so the placement itself lands near 0.74 and the clamp only catches edge cases, which is what it is for. (The
proper version is to compute the spawn height from the legs' geometry in the spawn placement itself, where
there is no IK yet; the clearance is the cheap stand-in until then.)

New, and **inert by default**: `gait.lead_sink` (0.0). The user's "bend the walking direction's knee about
10 degrees more by lifting the thigh" is the same thing as raising the **leading** stance leg's wish above
its plant - a wish above the plant shortens the leg, which sinks that end of the hull and leaves the leg
room to extend into the stride. 10 degrees of thigh on an 11.8-unit thigh is about **2.0 units of sink**, so
`lead_sink: 2.0` is the value to try. It ships at 0 because the walk was working when it was added; the two
effects it is meant to give (less rear-up, more stride room) are what to judge.

143 tests, DLL `204841BA...FDEC11A` (613 376 B).

### The big-leg rig walked in half-size clothing (2026-12-08, 12:51 log)

`Highfleetcracked_2026-12-08_12-51-27.log`, ship `walkersmall2biglegs`. User: *"huge legs are completely
fucked"*, then *"i held D, the ship almost instantly tilted and put the front legs out of reach"*.

The rig's legs are `thigh 23.4 + calf 24.1` = **reach 47.5**, so `scale = 47.5 / 24 = 1.98`. `stride`,
`stance_pull` and `stance_lift` were already multiplied by that; **`lift`, `stance_grip_gap` and
`foot_capture` were not**, so on this rig:

* the swing lift was 8 units for a 37-unit stride (17 % of the leg, against 33 % on the reference rig);
* the contact band was 2.0 units = **0.04 of the leg** (0.08 on the reference), and the plant snap 3.5 =
  0.07 (0.15). The holds and the stroke are gated on that band, so on this rig they almost never engaged:
  no height or pitch authority, the hull tilted, and the front plants left the legs' reach - which is
  exactly what the user saw, in about one step;
* the log shows the consequences: `front-left plant re-anchored at its foot, 18.8 units`, then
  `standing down: the hull climbed out of its legs' reach` after six seconds, then an arming at
  `hip 52.7 above the ground` (`-> s`, no standable plant at all) and the clamp lowering 8.0 units.

Fix: `leg_scale(reach)` (`reach / REFERENCE_REACH`, clamped 0.5-3.0, exactly the factor `stride` already
used) is now applied to `stance_grip_gap`, `foot_capture` and `lift` too, at every use in `drive`, in
`landed_plant`, and in the walk-ready latch. The reference rig is unchanged (scale 1.0); the big rig gets a
4.0-unit contact band, a 6.9-unit plant snap and a 15.8-unit swing lift.

143 tests, DLL `C2AE1A39...52D35B` (613 888 B).

### The tilt: the wish was out of reach, and the reference was the tilt itself (2026-12-08, build after the 12:55 log)

The user's report on the big-leg rig (12:51 and 12:55 logs, the pre-scale build): *"i held D, the ship
almost instantly tilted and put the front legs out of reach"*, and the correction to the handoff: **the
pair that loses the ground is the leading one** - A tilts clockwise, D counter-clockwise, so the leading
end rises and its pair is the one that runs out of reach.

Two things in the logs, both of them in the numbers rather than in the mechanism the holds use:

* **`reach 1.16` on a stance, `err` 14.8.** The stance wish (plant x minus the stroke's slide, plus the
  lift and the holds) was never checked against `l1 + l2`. Once it is beyond the leg, it is not a
  command: the servo straightens the leg onto its knee limit, `pin_foot` holds a foot the hull has
  already left, and the hold's half of the couple is spent asking for a length the leg does not have.
  The stroke is the part that does it - `stance_pull` is applied on top of a plant that may already sit
  at `PLANT_MARGIN` - and it is also the part that can always be shorter.
* **the arming bakes in a tilt.** The spawn places the hull *level* from its lowest point, so the arming
  attitude is not a statement about the terrain. On the 12:51 rig the two pairs armed at `hip 44.7` and
  `hip 25.6` over the ground on a 47.5-unit leg, and after a stand-down the *re-arm* took the hull at
  `50.8`/`25.1` - one pair beyond its own leg, `short by 3.3`, passive from the first frame, then
  `standing down: the hull climbed out of its legs' reach` and another arming two seconds later. The
  pitch hold cannot correct any of that, because `pitch` is measured **from the arming angle**: the
  tilt *is* the reference, so the couple asks for nothing and the rear-up is only ever the stroke's.

Four changes, 146 tests:

* **`pitch_reference` (`terrain`, the default / `arming`, the old behaviour).** The couple now measures
  the hull against the line through its own **feet** (a least-squares fit over the four plants, taken
  once at arming), so a hull that armed tilted has an error to correct instead of a pose to keep. On
  flat ground with a level arming the two references are the same number, which is why this cannot
  change the walks that already worked. The setup line prints both angles: `trot hull armed at -0.4
  deg, the feet stand on a 2.7 deg line`, and the frame line prints `pitch` (the hold's error) next to
  `tilt` (the raw angle since arming).
* **`stance_wish`.** The wish is kept inside `REACH_MARGIN` of the hip: the hold's y offset gets its
  length first, then the stroke gets what is left of the horizontal room at that height. The applied
  hold is what the log prints, and ` REACH` marks the frames where something had to be taken back.
* **the arming fits every leg.** `lower_hull_to_its_legs` still aims the *mean* at `ARM_EXTENSION`,
  but it now also lowers until the **highest** hip is inside `PLANT_MARGIN` of its own leg - the only
  lever a translation has on a tilted arming. The line now reports the spread and the highest hip, so
  a hard drop at arming is explained rather than mysterious.
* **`lead_sink` scales with the leg** like `lift`, `stance_grip_gap` and `foot_capture` (it is a
  distance; on the 47.5-unit rig it was being applied at half size). `0` by default, so nothing moves.

Logging, answering the handoff's diagnostic questions in the existing frame line rather than in a
separate build: the hull tail gained `tilt` (angle since arming) and **`couple`** = the sum over the
grounded stance legs of `hold x (hip_x - hull_x)`. The couple is meant to be a pure rotation, so a sum
that does not cancel is a hold that is *translating* the hull - which is what "the two ends fight and
the hull climbs" looks like in numbers.

Watch in the next log:

1. `trot hull armed at ... the feet stand on a ... deg line` - if the two differ by more than a couple of
   degrees, that spawn was tilted and `pitch` should start at that difference and shrink as the couple
   works. `pitch` wandering while `tilt` follows the terrain means the reference is doing its job.
2. ` standing down: the hull tipped past the limit` should be gone; if the tilt still runs away, the log
   will now say whether it ran away **while the couple was cancelling** (`couple` near 0 and `pitch`
   growing = the stroke is winning) or **with the couple saturated** (` REACH` on the high legs = the
   legs have no length left to give).
3. ` REACH` on a normal walking stance means the stroke is over-driven for that rig: `stance_pull` (or
   `stride`) is asking for more than the leg sweeps, which is also the "it is slow" item.

Not changed, on purpose: `pitch_bias` (still `0`) is the intended lever for the *stroke's* steady rear-up
once the couple can actually be delivered - the value to try is `0.10` (5.7 degrees nose-down into the
walk, the sign that cancels a leading-end rear-up), and it is now worth trying because the hold is no
longer spent on an unreachable wish. `pitch_gain`/`pitch_rate_gain` stay at the play values (1.0/3.0).

146 tests, DLL `C83016CA...52CBD3E0` (618 496 B).

### The hip is a motor, and its reaction is the rear-up (2026-12-08, play check of the build above)

User on the pre-release build, after walking A and D on the big-leg rig: *"towards the end of the
engagement, the ship was tilting clockwise (i held A). it seems to reach critical mass much less."*
Then the question that names the mechanism: **"does the hip joint have a servo/motor? ... i recommend you
make it release tension gradually (but quickly) when the other side's legs can't reach the ground."**

The actuator chain, read from the code: a leg is **four** actuators. `gait::drive_joint` sets a b2
revolute motor on the **hip** (`Joint_SetMotor`, speed + max torque) and one on the **knee**; the two
struts are distance joints whose b2 `frequency` is written (`set_strut_frequency`) and whose length is
re-synced every frame (`Link_UpdateDistance`). The **foot has no motor at all**: `pin_foot` is a position
write on the calf body plus a velocity freeze.

That settles the sign question: the hip's motor torque is applied between the **hull and the thigh**, so
it is the only actuator whose reaction goes straight into the hull (the knee's dies in the thigh/calf
pair, and the pin drags the hull only through whatever the joints allow). While both ends have feet, the
stroke's reaction is a drive force and the opposite pair takes its share up through the pitch couple.
With one end airborne there is no second half: the very same torque is a pure rotation on the hull over
the pair that is left. That is the 04:55 chain (front pair passive at `reach 1.53`, then `angle` -10.6 ->
-33.7 in 0.8 s) and it is what "clockwise while holding A" is, seen from the other side.

`support_release_seconds` (0.25 s, `0` = never): a stance leg whose **opposite end** has no carried leg
ramps its hip torque down to zero over that time, and back up the same way when the end regains a foot.
The knee keeps its torque (the leg has to keep its shape and finish its swing), and only stance legs are
released. The test is `stance && !passive && (in_contact || plant_grip || capture)` remembered per leg
with the side of the hull it stands on, so it is one frame behind and cannot chatter into a release.

Also shipped in the play config, this time as a **tuning pair** with the release: **`pitch_bias 0.1`**
(5.7 degrees leading-end-down into the walk), the documented lever for the *steady* rear-up that the
release cannot answer - the release only acts once an end is already off the ground, and the user's
"it still creeps clockwise" is the stroke winning while both pairs are down.

147 tests, DLL `301598DD...414361` (620 032 B).

Watch in the next log: ` FREE` on a leg means its hip is being released (the other end reported nothing
carried on the last frame); the release line in the setup line says the time constant. If the ship goes
**limp** at every hiccup, raise `support_release_seconds` (a longer ramp means the condition must persist
before the torque is gone) or set `0`; if it still goes over, `pitch_bias 0.15` before any gain.

### "The legs were completely inactive": a trot that never latched, and the release made it silent (2026-12-08, 13:31 + 13:44 logs)

User: *"the last battle had its legs completely inactive. was it because of a bad spawn?"* **No - the
arming was fine in both battles**, and the same stall is in the log that predates the release.

What the two logs share: **four armings each, and only two (13:31) / one (13:44) of them ever printed
`trot walking: every foot is on its plant`.** That latch is what starts the cycle *and* the holds
(`advance = running && ready`), so every other arming gave a walker that stood on its plants with its
motors reaching and **no stroke and no holds at all** - exactly "the legs did nothing". The last four
seconds of the 13:44 log print `hold +0.0` and `couple 0.0` on all four legs while `rise` sinks to -10.7
and the hull does not advance (`moved` -4.7 over 10 s).

Why the latch never came: one pair's feet sat **4-20 units above their plants** (`clr` 4.4 / 9.9 / 12.2 /
20.6) for the whole walk, and the reason they could not come down is the old `pushing` branch: a stance
whose wish is *below* its foot has both motors turned off (correctly - driving it lengthens the leg and
lifts the hull, the 14-unit arming lift), but `gait::servo` re-syncs each strut's length **every frame**,
so the leg cannot droop under its own weight either. The foot hangs, `gap > grip` for ever, `ready` never
latches, and nothing else runs. The same signature is in the 13:31 log (back feet 4.4-20.6 up, `moved`
stalled at -3.5) **without** the release, so it is older than the release; it has never been diagnosed
because a trot that does not latch logs nothing.

The release then stacked on top of it: `held` required **contact**, so a pair that was merely late (plants
fine, feet 4 units up) counted as "the other side cannot reach the ground" and the pair that *was* standing
had its hips released. 38 of 74 frames in the 13:44 log are ` FREE`, and both pairs are motor-less.

Two fixes, 147 tests:

* **A late foot is not a missing foot.** The support test is `stance && !passive && !idle` - "this end has
  a leg whose plant is on the terrain and inside its reach" - instead of requiring the foot to be on that
  plant this frame. The release now only fires when the other end has genuinely nothing that can stand
  (every leg `passive`: plant off the ground or out of reach), which is the somersault case it was built
  for, and it cannot cascade (a released end still counts as present, so the release stops).
* **A stance that has to lower its foot is driven, with the hip free.** `pushing` no longer turns both
  motors off: the hip is released outright (nothing is carried, so there is no jolt to ramp) and the
  **knee** drives the leg toward its plant, which unfolds the leg downward with no reaction on the hull.
  The foot lands, `gap` closes, the latch fires, and the trot starts. Same reasoning as
  `support_release_seconds`, applied to the other case where the hip's reaction works against the gait.

Plus the diagnostic that would have named this in one read: **`trot armed for N s but not walking: K of 4
feet are still off their plants (worst M units away)`**, once per arming.

147 tests, DLL `BDABE99C...AD20D0F8F` (621 568 B).

Watch in the next log: `trot walking` after **every** arming; ` FREE` only when a pair has really lost its
ground (a `passive` leg), not on a pair that is still lowering its feet. If `trot armed ... but not
walking` appears, it names the feet and the distance - send that with the frames around it.

### The tilt spiral: `max_rise` was cutting the couple, and the trot kept re-arming into its own tilt (2026-12-08, 13:57 log)

`Highfleetcracked_2026-12-08_13-57-10.log`, `walkersmall2`, the patch #3 build. User: *"it was stepping in
place for a solid 5 seconds before deciding that it should, again, lift its nose up (holding D, it tilted
counter-clockwise), and put the leading (front) legs out of reach."*

The sequence, straight out of the arming lines:

```
hull armed at  -0.0 deg, the feet stand on a  2.4 deg line   -> walked, then "climbed out of its legs' reach"
hull armed at -10.3 deg, the feet stand on a -5.1 deg line
hull armed at -21.5 deg, ...
hull armed at -29.2, -37.2, -39.7, -40.2, -39.0  (seven re-armings)
```

`pitch` (the hold's own error) was already -5.2 at the second arming, -16.4 at the third, -24 at the
fourth: the hull was re-armed **into its own tilt**, eight times, until it was 40 degrees nose-up. Three
things let that happen, and all three are in the frame lines:

* **`max_rise` was cutting the couple, not just the height hold.** The first walk ran `pitch` -4 -> -12.5
  in 5 s with `rise` +1 -> +5, and from `rise` ~3 every hold in the frame line is `+0.0` - including the
  back legs' `-4.0`, which is the half that *lowers the nose*. Above the ceiling `correction.max(0.0)`
  dropped the whole correction, so a hull that was nose-up **and** high had no way down. The ceiling was
  written for a **half** couple (04:55: one grounded pair, where the pitch term is a lift); with a foot
  at both ends the term is a rotation and should survive it. Now the ceiling applies to the height half
  always, and to the pitch term only when the other end has no contact (`Balance::half_couple`).
* **The holds only ran while the cycle did** (`in_contact && advance > 0.0`), so a trot that stood still
  could not level itself - and the log shows 12 degrees of nose-up appearing *while standing* between the
  armings (`pitch` -16.6 -> -24.2 -> -28.8 with `hold +0.0` and the joints locked). Now the holds run
  whenever the foot is on the ground and the leg is not idle-locked, and the idle lock itself waits for
  the hull to be level (`IDLE_LEVEL_LIMIT` 2 deg, `IDLE_RISE_LIMIT` 1 unit) instead of freezing a bad
  pose.
* **The cycle started from whatever pose the arming caught.** `ready` now also needs the hull level to
  within `READY_LEVEL_LIMIT` (6 deg), so an arming that catches a tilt stands and levels first, and only
  then walks. The "armed but not walking" line now prints the tilt it is waiting on.

"Stepping in place" is separate and is geometry: `stride 19` with `leading_step 1.15` is 22 units of
reach-out on a 24-unit leg, and `stance_pull 10.5` on top of it is past `REACH_MARGIN`, so the ` REACH`
marker fires at the end of nearly every stance (t=2.6, 3.1, 5.1, 9.1, 11.1, 13.1, 15.1) and the stroke
delivers about half of what it asks. `moved` advances ~1.2 and falls back ~2 every cycle. The installed
play config goes back to the values the user liked on 2026-12-08 07:59 - **`stride` 19 -> 14,
`stance_pull` 10.5 -> 7.7** (still `duty * stride`) - which is what the plant planner can actually place.

147 tests, DLL `1AB83107...FA888DF` (622 080 B).

Watch in the next log: the arming angles should not walk away (-10, -21, -29, -40); a tilted arming should
sit at `trot armed ... but not walking` with `pitch` shrinking until it latches and walks. ` REACH` should
stop being routine. If the nose still creeps while both pairs are down, the numbers to send are `pitch`,
`rise` and `hold` on the two ends - `hold` near +-5 with a small `pitch` means the **rate** term is doing
it (`pitch_rate_gain 3.0`), and that is the next thing to cut.

### The wide rig: the pitch couple was asking for half a leg (2026-12-08, 14:21 log)

`Highfleetcracked_2026-12-08_14-21-20.log`. User: *"first battle was a great success, the medium legs work
perfectly fine. the last battle was quite bad, the leading legs still get put out of reach. i am using
walkersmall2biglegs2. it's got quite a sizeable span between the legs."*

The medium rig is fine in the log - `trot walking: every foot is on its plant and the hull is level` two
seconds after arming, feet tracking (stance `err` 0.5-1.6), holds +-1-2 units, `moved` climbing - and the
wide rig is not. The geometry, from the arming and frame lines:

| rig | hip span | leg | ratio |
|---|---|---|---|
| medium (`FAST_A`) | 35 units | 24.1 | 1.46 |
| `walkersmall2biglegs2` (`HEAVY`) | **107 units** | 47.5 | **2.25** |

So a 1 degree pitch moves each hip **0.93 units** vertically, and the arming left the high pair at
`hip 42.7 (0.90 of its legs)` after the reachability clamp - about 4.7 units of articulation at that end.
The pitch term scales with `hip_x - hull_x`, which on this rig is **54 units**, so 5 degrees of error asked
for a **23-unit** wish offset - half the leg. The frame lines show exactly that:
`reach 0.95 hold -22.9 REACH`, `err 35.9`, and a wish 22 units below the plant. The wish was clamped onto
the reach circle, the servo held the leg **straight**, and a straight pinned leg is a strut: the pin drags
the hull wherever the leg points, which is how the leading pair ends beyond reach and the trot stands down.

Fix: `stance_wish` now caps the **hold** by the room the leg has at its **plant's own x** (the working
range is `PLANT_MARGIN`, 0.90 of the leg), instead of capping the wish by the reach afterwards. Lengthening
is what runs out first (shortening is cheap - a leg can fold), so the couple keeps its downward half and
loses the half the leg cannot give, and the leg stays articulated instead of becoming a strut. On the
medium rig the holds are +-1-2 units, far inside the room, so nothing changes there.

147 tests, DLL `D24AB929...C266D901D` (622 080 B). Shipped config unchanged from patch #4.

**This rig is at the edge of what the controller can walk**: hips 2.25 leg lengths apart means 10 degrees of
pitch is 9.3 units of leg travel per end, which is more than the articulation an arming at 0.90 leaves. If
the next log still loses the pair, the levers are, in order: `spawn_clearance` **down** (6.5 -> 4.0 arms
both pairs lower, giving the couple room), `pitch_gain`/`pitch_rate_gain` **down** (0.6/1.5 - the couple is
over-geared for a long beam), or longer legs. The medium rig needs none of it.

### The legs shook while clamped, and the overlay was eating the frame (2026-12-09, 06:56 log)

User: *"I'm getting an extreme amount of lag, presumably from logging. Second, `walkersmall2biglegs2`'s
heavy legs are constantly shaking while they're supposed to be clamped, and thus they constantly shake the
ship, which leads to g-force blackout."*

**The lag is the overlay, and it is frame-scale.** `overlay::terrain` walked **every body in the world**
(`battle::for_each_body`) and then did four to five `mem::readable` guards per body, every HUD frame, to
find the ground bricks - and `mem::readable` is a `VirtualQuery` syscall. On a landscape with thousands of
bodies that is tens of thousands of syscalls per frame. The bricks do not move inside a battle, so the list
is now **taken once per battle** (the markers stop with the trot, which is what re-arms it) and the
per-frame pass is a filter over a cached `Vec<Brick>` plus the handful of bricks in range.

**The shaking is the pitch hold throwing a limb.** The frame lines show it in two numbers:

```
t=1.0  standing  pitch 1.3  rise -2.0  | front legs: hold +18.0  wish 18 units above the foot  err 17.9
t=1.5  standing  pitch 1.4  rise -1.2  | front legs: hold -11.6  REACH
t=2.0  standing  pitch 1.3  rise -1.3  | front legs: hold +17.8
t=2.6  standing  pitch 1.5  rise -1.1  | front legs: hold -12.0  REACH
```

The hull is barely pitching (1.3-1.5 degrees) and the front pair's wish is slammed 18 units above its
foot one half-second and 12 below the next. The lever is `hip_x - hull_x` = **54 units** on this rig, so
the D term (`pitch_rate_gain 3.0`) on a 5 deg/s rock asks for `0.33 rad x 54` = 18 units of *offset* - and
a hold offset is a **displacement**: the pin turns it into hull motion, so the hull is being told to move
18 units at that end, twice a second. That is the shake, and the game reads it as g-force.

Two fixes:

* **`HOLD_OFFSET_LIMIT` (0.15 of the leg)**: the holds may not throw a stance's foot wish further than
  15 % of the leg from its plant. A wider lever just means a smaller angular correction on that rig, which
  is the truth of it: a 54-unit lever on a 47.5-unit leg cannot deliver a 20-degree rotation.
* **The idle lock has hysteresis and engages on stillness, not on a pose.** It used to require the pose to
  be *inside* 2 degrees and 1 unit, and require that continuously - and this rig sat at `rise -1.1..-1.3`,
  so it **never locked at all**: the servos kept driving a rocking hull, and the lock/motor change added
  its own chatter each time the pose crossed a threshold. It now latches after 0.5 s of the hull being
  **still** (0.5 u/s, 0.1 rad/s - a trot that has stopped moving is a trot to clamp, whatever angle it
  stopped at) and releases only when the pose is 8 degrees / 3 units out or the key is pressed.

147 tests, DLL `DD309222...F518F421A` (624 128 B). Shipped config unchanged from patch #5.

Watch in the next log: the frame rate with `draw_targets: true` (it should be normal again - if it is
not, set `verbose_logging: false` and say so, the frame line is the only other per-second cost), and a
standing trot should show `hold +0.0` on every leg with `j1`/`j2` *not moving* for seconds at a time once
the lock latches. If the shake persists while standing, the numbers to send are `hold`, `rise` and `pitch`
over four consecutive frames.

### The blackout is not this mod's, and the pin was sitting on its threshold (2026-12-09, after the 07:08 log)

User: *"it's still presumably shaking, it's just extremely subtle at 100 fps. the blackout effect is still
there."*

**The blackout is `highfleet-qol`'s `enable_g_force_blackout`, and the installed `qol.json` has it `true`.**
qol's `frame_time/blackout.rs` documents the mechanic it scales: *the game raises the blackout overlay once
per frame from the distance the player's hull moved since the previous frame, divided by the frame length*
- hull speed - and adds `min(speed² / 800000, 0.02)` per vanilla frame against a 0.5/s decay. So the gain
saturates at `speed² >= 16000` = **126 u/s**, and anything above **~89 u/s** accumulates. It is a
**per-frame velocity spike**, not sustained motion: one frame where the hull's position jumps 1 unit at
100 fps is exactly 100 u/s.

And the mod's own actuator sat on that number: **`PIN_MAX_STEP` was `1.0`** - one unit per frame, the pin's
correction cap, which at 100 fps is exactly 100 u/s, above the accumulation threshold. The pin is the thing
that drives the hull (it teleports the calf and box2d drags the frame), so a stance that has to pull a
drifting foot home **every** frame feeds the blackout by itself, whatever the module is doing.

Two changes:

* **`PIN_MAX_STEP` 1.0 -> 0.5**: 50 u/s at 100 fps, still fourteen times the fastest gait, and the hull's
  per-frame jerk from the pin is halved (the gain is quadratic in it, so a quarter of the fill).
* **the frame line ends with `peak N u/s`**: the largest single-frame hull speed since the last line -
  exactly the quantity the blackout is fed. A shake that darkens the screen has to show up there.

The installed `qol.json` was switched to `enable_g_force_blackout: false` (the previous file is kept as
`qol.json.before-walker-blackout`). A walker standing in a field has no manoeuvre to warn about, and that
key only removes the gain, leaving the game's own decay - flip it back if the breathing sounds are wanted.

147 tests, DLL `F0452F67...CF70BEE6` (624 640 B). Shipped config unchanged.

Watch in the next log: **`peak`** on a standing trot. Above ~90 the game would darken (with the walker's
blackout off it will not, but it says the hull is being kicked); 5-20 means the "shake" is at the frame's
noise floor and nothing in the game can read it as g. If `peak` is high while standing, the next job is
finding which actuator does it - pin, strut sync, or the idle lock's limit stops - and the numbers to send
are `peak` together with `hold`, `rise` and `clr` on all four legs.

### The clamp had no torque at all, and the damping was differenced noise (2026-12-09, after the 07:15 log)

User: *"i turned the blackout on for a reason. revert the config back ... large leg blackout is still
present. both while idling, and while moving."* and *"i think you'd be best with querying the legs every
frame. if it means fixing the shaking, then I'm happy."*

**The qol edit was mine and it was wrong: restored, byte for byte.** `Set-Content -Encoding UTF8` in
PowerShell 5.1 writes a **BOM**, qol's parser rejected the whole file, qol fell back to its defaults -
which have `enable_g_force_blackout: true` - so the key looked inert and the rest of the file was ignored
too. `qol.json` is back from `qol.json.before-walker-blackout` (sha256
`2064450B...39424C`, first byte `{`, blackout `true`). The blackout is his and it stays.

**What `peak` measured, over 67 frame lines (33 s) of the big-leg rig:** 1-22 u/s, with two exceptions at
141k and 44k u/s that are the **arming and spawn teleports** (`shift_creature` by 2060 and 1068 units in
one frame). So the hull's per-frame motion in steady state is an order of magnitude **below** the ~89 u/s
the blackout gain needs to beat its 0.5/s decay. Whatever fills the overlay, it is not a shaking hull at
those speeds - so the frame line now also prints the overlay's own level and the longest frame:
`peak N u/s dtmax S blackout L` (the level is `breathAcceleration_` at `0x1_43a1_1934`, the global qol
names in its own module; a *hitch* is the other way that level can fill, since the accumulation is scaled
by the frame time).

**The clamped leg had no torque at all.** `IDLE_LOCK` is a +-2.9 degree revolute window and the idle
branch set both motors to `(0, 0)` - no speed *and no torque* - so a heavy leg could rattle from one hard
stop to the other at the physics rate with nothing damping it. That is "constantly shaking while
supposed to be clamped", and it is now a **brake** (`speed 0`, full motor torque): the limits still hold
the pose and the brake kills the motion.

**The damping term was differenced noise.** The PD's `omega1`/`omega2` were `(angle - last_angle) / dt`,
i.e. the real rate plus the frame's quantisation divided by its own length. They are now **read** from the
bodies every frame (`body_angular_velocity` of the thigh and the calf; their difference is exactly the
knee's relative speed), so a heavy leg is damped by what it is actually doing.

147 tests, DLL `602F5F39...54BFA389` (624 640 B). Shipped config unchanged. **Speed is settled by user
decision (2026-12-09): "people are happy with walking being as fast as it is" - no speed work, and
`stride`/`stance_pull` are not to be raised again.**

Watch in the next log: `blackout` while idling and while walking - if it is high with `peak` in the tens
and `dtmax` short, the overlay is being held by something outside this mod's hull motion and the next step
is reading the value the game feeds it, not guessing. If it is low while the screen still darkens, then
what you see is not that overlay and I need to know what it looks like. And a standing trot should show
`j1`/`j2` frozen *and* `peak` small; if `peak` still spikes while clamped, the brake is not the whole
story.

### The blackout does not read speed, it reads the hull's acceleration (2026-12-09, after the 07:20 log)

The level was read straight out of the game and it settles the question, without a bisect and without a
launch. From `Highfleetcracked_2026-12-09_07-20-10.log` (the standing big-leg rig, 23 frame lines):

```
peak 140761 u/s vpeak ... blackout 0.00     <- the arming teleport
peak 9      u/s vpeak ... blackout 0.25
peak 10     u/s vpeak ... blackout 0.50
peak 8      u/s vpeak ... blackout 0.76
peak 8      u/s vpeak ... blackout 1.00     <- and it never leaves the ceiling again
... 16 more lines, peak 3-9 u/s, blackout 1.00
```

`0 -> 1.00` in exactly 2.0 s is a net fill of **0.5 per second**, which is the gain term *saturated*
(`0.02 * 50 - 0.5`); a hull moving at 3-9 u/s cannot do that, so the number the game is fed is not the
one `peak` measures.

**It is the frame-over-frame change of the hull's own velocity.** Steam 1.163, `combatEvents`:

```
0x14029aac1  movss xmm9, [rdi+0x1854]        ; the hull's velocity, x      (creature+0x1854)
0x14029aace  subss xmm0, [0x147fc68f8]       ; - the value stored last frame
0x14029aad6  movss xmm1, [rdi+0x1858]        ; the hull's velocity, y
0x14029aade  subss xmm1, [0x147fc68fc]       ; - the value stored last frame
0x14029aae6  mulss xmm1, xmm1 / mulss xmm0, xmm0 / addss / sqrtss
0x14029ab0b  divss xmm0, xmm8                ; / the frame length = the "speed"
0x14029ab29  mulss xmm0, xmm0                ;  ^ the 42 bytes `highfleet-qol` replaces
0x14029ab2d  divss xmm0, 800000.0
0x14029ab35  minss xmm0, 0.02
0x14029ab3d  addss xmm0, [0x143a11934]       ; + the level (breathAcceleration_)
0x14029ab45  mulss xmm8, 0.5                 ; - decay * dt
0x14029ab4e  subss xmm0, xmm8
0x14029ab53  comiss / jbe / minss ...        ; clamp 0..1
0x14029ab64  movss [0x143a11934], xmm1       ; store, then a second global gets `1 - level`
```

and the two velocity fields come from the frame part: `Creature_CalculateStats 0x14007fcf0` copies
`[r15+0x130]` (the hull `Body`'s velocity, `0x130/0x134` in `highfleet-rs`, and `+0x13c` its angular
velocity) into `creature+0x1854/0x1858/0x185c` on every call. `r15` is `0x140048fc0(creature)`, the
outermost part above the frames, i.e. the hull.

So the gain is `a^2 / 800000` and it beats the `0.5`/s decay at **a = 89.4 units/s^2**, which at
100 fps (`Config.ini` `CORE_FRAMERATE=100`) is a velocity **change of 0.89 units/s in one frame** - not
89 u/s of speed. Everything in the two sections above that reasoned about a speed threshold was
reasoning about the wrong quantity; the hull is 10-30 times over the real one.

**What that means for the gait.** A hull standing on four pinned feet has a body velocity that is
re-made every frame: `hold_body` zeroes each planted calf's velocity (the log's `foot ... v (0.4, -0.5)`
is the velocity the *step* leaves on it: ~50 u/s), the pin teleports it back inside 0.5 units, and the
joints shove the reaction into the frame. The leg's momentum change is `m_calf` times tens of u/s, and
the hull's share of it is a couple of u/s per frame - hence `vpeak` 3-5 with `v` ~0 at the sample
instants, a speedometer that flashes, and a blackout pinned at its ceiling. Medium legs are light
enough that their share stays under 0.89; the big-leg rigs are not. This also explains why the earlier
`PIN_MAX_STEP` 1.0 -> 0.5 change did nothing: the teleport's size is not the input, the **velocity
step** is.

Two changes:

* **`jerk N u/s2` on the frame line**: the largest `|v - v_prev| / dt` of the hull since the last line,
  i.e. exactly the game's number (`walk::jerk_of`). `blackout` above 0 needs `jerk` above 89; if `jerk`
  stays under 89 and the level still fills, the level is being written by something else and that is
  the next thing to chase.
* **`gait.stance_freeze`** (new, default `true` = today's behaviour): `false` keeps the pin teleport but
  drops the per-frame velocity zeroing, in both the grip and the capture path. That is the cheapest
  A/B of the mechanism, and it is config-only.

The bisect, now with a number that answers it in one line each (all edits in
`163 Highfleet\Modloader\config\walkers.json`, no rebuild):

| # | change | if `jerk` drops and `blackout` decays, the velocity step comes from |
|---|---|---|
| 1 | `stance_freeze: false` (only) | `hold_body` - the freeze (the pin keeps the foot where it is on its own) |
| 2 | `stance_freeze: false` **and** `stance_pin: false` | the grip as a whole: then the motors/struts are next |
| 3 | `stance_pin: false` (only) | the teleport, with the freeze still running |
| 4 | `gait.enabled: false` | the gait at all (legs deploy, nothing drives them) |

Watch in the next log: **`jerk` while standing and while walking.** Under ~89 the screen should stay
clear; 150-500 with `blackout 1.00` confirms the mechanism and names the row above that fixed it. And
`vpeak` twice `jerk`-related sanity: a hull whose velocity stays under 3 u/s but whose `jerk` is 300 is
buzzing, not travelling.

### The wish flips every frame, and `jerk` says the hull does not (2026-12-09, 11:43 log)

The first build with `jerk` was played unedited (`stance_freeze: true`), and it does **not** confirm the
previous section's arithmetic:

```
vpeak 0 u/s   jerk 30 u/s2   blackout 0.25
vpeak 0 u/s   jerk 30 u/s2   blackout 0.50
vpeak 0 u/s   jerk 7  u/s2   blackout 0.76
vpeak 0 u/s   jerk 7  u/s2   blackout 1.00
```

The hull's own velocity is `(-0.1, 0.4)` at the samples, `jerk` is 7-30 u/s^2 - a third of the 89 the
gain needs - and the level still fills at the **saturated** rate (0.25 per 0.5 s). So the number qol's
callback receives is not the frame body's `b2` velocity that `jerk` measures. The build now prints the
game's own chain so that is answerable without another guess:

* `gv (x, y)` - `creature+0x1854/+0x1858`, the pair `combatEvents` differences;
* `gj N` - the largest per-frame change of `gv` over `dt`, i.e. the game's input as we can reconstruct it;
* `bv (x, y)` - the frame part's own `+0x130/+0x134`, which `Creature_CalculateStats` copies into `gv`.

If `gj` >= 126 with `jerk` ~20, the difference is in `bv`/`gv` and the next question is *who writes
`+0x130`*; if `gj` is also ~20 while `blackout` fills, the accumulation is being fed something else and
the hunt moves to the two history globals `0x147fc68f8/0x147fc68fc` and to whether qol's site is really
the one that runs.

**And the user's own observation names the actuator: *"the white wish position squares are constantly
switching, every frame, between being above or below the foot."*** The log shows it exactly - leg 0 on
alternating lines:

```
-> (1317.1, 183.0)  hold -6.4  reach 0.90  REACH     thigh -19->-19 calf +38->+38
-> (1317.1, 171.1)  hold +7.1               reach 0.70     thigh +15->+15 calf -1->-1
```

The wish jumps **12 units**, through the hip, every frame: `hold` is at `-7.1` on one line and `+7.1`
(the `HOLD_OFFSET_LIMIT`) on the next, so the hip servo is told to swing ~140 degrees back and forth at
`servo_speed` and never moves. `rise` (-5.1) and `pitch` (-0.1..-0.4) are steady across those lines, so
the flip is the **D terms**: `pitch_rate_gain 3.0` on the hull's angular velocity, which the game
reports per frame and which flips sign every frame, times a 52-unit hip lever. A few hundredths of a
radian per second of noise becomes 7 units of wish, both ways; `height_rate_gain 3.0` does the same at
the smaller height scale.

**Fix: both holds now read a first-order filtered rate** (`RATE_SMOOTHING_SECONDS` 0.1 s, `walk::
smoothed`). A real step's rate (second scale) passes; the ~50 Hz flip is attenuated ~60x. The idle
lock's stillness test uses the same filtered rates, which is the other half: the lock could never latch
while the rate it was watching flipped every frame.

This does not yet prove it is the blackout - the hull barely moves while the *legs* whip - but it is a
real defect either way, and a steady wish removes the largest per-frame impulse the gait puts into the
ship. The D terms may need to go *up* afterwards: they were partly answering the noise.

Watch in the next log: (1) do the wish squares stand still (the user's eyes are the test); (2) `hold`
constant, `aim` constant, `j1`/`j2` creeping instead of alternating; (3) `jerk` and `gj` against
`blackout`. If the screen still darkens with `gj` ~20, the blackout is not this mod's hull motion and the
numbers above say where to look next.

### The root cause of the shake is the actuator, and it is now replaceable (2026-12-09)

Everything this stage has fought - the shaking, the blackout, the foot that loses 19 % of the stroke, the
speed that plateaus at a third of what the config asks - comes from one design decision, and the notes
have said it for weeks without acting on it: *"the pin is the actuator"*. `pin_foot` teleports a planted
calf onto its plant every frame and `hold_body` zeroes that calf's whole velocity, so **the ground force
enters the ship as a per-frame position discontinuity** that box2d's position correction has to absorb.
It is a teleport pretending to be a foothold, and the only reason it exists is that the joint motors,
as tuned then, could not carry the hull on their own.

`gait.stance_hold: "foot"` makes the leg do what a leg does:

* no body writes at all - `pin_foot` and `hold_body` are not called, and `stance_pin`/`stance_freeze`
  are ignored in this mode (`written` in `drive`, `settings.stance_hold == StanceHold::Pin`);
* the two joint motors get **the rates that keep the foot's world point still** (`foot_hold_rates`):
  the foot point is `hip + l1 dir(a1 + theta0) + l2 dir(a2 + phi0)`, so its velocity is `J (ȧ1, ȧ2)` at
  the measured world angles; asking for zero against the hip's own velocity - the hull's translation
  plus its rotation about the hull's centre - inverts that 2x2 and subtracts the hull's angular rate
  back out (`ȧ1 = ω + q̇1`, `ȧ2 = ω + q̇1 + q̇2`). The rates are **added** to the servo's, so the leg still
  follows its wish and the stroke still moves the hull.

Why this is the root and not a tweak: the foot becomes a real pivot whose reaction goes through the
motor impulse, i.e. through the solver, at a bounded magnitude per step. A motor that runs out of torque
lets the foot **slip** - a physical, visible failure - instead of the hull being yanked by a teleport. It
also removes the frame-delay in the loop that made everything oscillate: there is no correction that is
one frame stale any more, because nothing is being corrected.

What to watch, in this order, on `stance_hold: "foot"`:

1. Does it still walk at all? Expect it to be **softer and possibly slower** - the motors may saturate.
   `foot ... v` should stay near zero through a stance; a large `v` with `moved` not advancing means the
   motors cannot hold and `torque_scale` is the lever to raise (it was never tested against a *real*
   hold: the 12/4 experiment ran with the pin on).
2. `jerk`/`gj` and `blackout`: the sawtooth should be gone. `jerk` near zero while `blackout` still
   fills would finally prove the overlay is not reading this hull at all.
3. `rise`/`pitch` during a stance: with the pin gone the holds are the only thing loading the legs, and
   their gains may need retuning.

If it degrades instead, `"pin"` is the old build's exact behaviour and nothing is lost.

### The sprawl is the arming plant, and the blackout's input is still unknown (2026-12-09, 11:57 log)

First play check of `stance_hold: "foot"`: **the idle blackout is gone**, which is the pin/freeze confirmed
as its cause. The legs still sprawl, and the log says why:

```
t=0.5  0 stance back-right  a1 90.0 a2 0.0  foot (-1477.0, 178.6) -> (-1461.4, 196.4) err 23.6  clr 17.8  reach 0.90 FREE
t=0.5  2 stance front-left  a1 -90.0 a2 0.0 foot (-1323.0, 178.4) -> (-1323.0, 188.4) err 10.0  clr 10.0  reach 0.87 FREE
...
t=6.1  0 stance back-right  a1 62.2 a2 3.4  -> (-1478.8, 198.0) err 3.4 clr 1.8 reach 0.90 REACH
t=6.1  2 stance front-left  a1 -80.7 a2 -25.4 ... reach 0.90 REACH
```

* Every leg arms with the calf **horizontal** (`a2 0.0`): the gear snap's deployed pose is an L, so the
  foot hangs ~24 units out to the side and 10-18 units **above** the ground.
* The first plant was taken at that foot's x, 23.5 units out on a 47.5-unit leg, i.e. **0.87-0.90 of the
  reach** - on the thigh cone (`thigh -53->-45`, `calf +38->+38` are the cone edges) and at
  `PLANT_MARGIN`. A leg pinned there can only fold or straighten along the splay, which is the sprawl.
* Because no foot touches at arming, `touching` is false for both ends, so **all four hips are released**
  (`FREE`) while the knees unfold the feet down; the hull then sags onto the 3 Hz struts by ~10 units
  (`rise 0 -> -9.8` over 1.5 s) before the holds climb it back.

**Changed:** the first stance now plants **under the hip** (`first_plant_under_hip`), falling back to the
foot's own ground when the hip's sample is missing. The same leg then stands at 0.69-0.82 with room both
ways, and the first swing plants ahead by `leading_step` as usual.

**And the blackout numbers do not fit any theory yet:** `gj` (the per-frame change of `creature+0x1854`,
the pair `combatEvents` differences) reads **271-1083 u/s^2** on those frame lines while `blackout` stays
**0.00-0.02**. So the level is *not* fed by that field - or qol's callback is not the one filling it -
and the earlier "it is an acceleration limit" section is wrong rather than incomplete. The pin's teleport
and velocity freeze fed the level *somehow*; that is the next thread, and it needs the pin back on for one
launch to compare (`stance_hold: "pin"` gives blackout again, `"foot"` does not).

Watch in the next log: the legs should stand near-vertical at arming (`reach` 0.7-0.85, no `REACH` on the
first lines, calf not horizontal), the hull should sag less, and `moved` should start from 0 without the
hull being walked sideways.

### Two settled idles, two failures: the release deadlock and box2d's sleep (2026-12-09, 12:05 log)

Both screenshots are *idle* poses after 5-10 s of standing, and they are two different failures.

**Battle two, the sunken one (`rise 0 -> -15.6` and still falling at 28 s):** the first plant now stands
under the hip, which is ~25 units *inward* of the gear's L pose, so the wish lay **across** the leg. The
`pushing` branch (which frees the hip so extending the knee lowers the foot instead of lifting the hull)
has no way to swing a leg sideways: the foot stayed 10 units in the air, `err` 25, `support` stayed 0
(`FREE` on the back pair for the whole battle), so nothing carried that end and the hull sank onto it.
**Fixed:** the hip is released only while the wish lies along the leg (`wish_along_the_leg`, cosine 0.95,
~18 degrees). A wish across the leg keeps the hip driven, so the leg swings in and then extends.

**Battle one, the lifted one:** the legs are planted (`clr 0.4`, `err 0.6`) but the pose is folded - thigh
55 degrees, calf horizontal, back pair `reach 0.89` - and `hold +0.0`, because the height hold's
correction wants to *lengthen* an already 0.89-reach leg and `stance_wish` clips it. And the whole rig
then **freezes**: every `a1`/`a2`/`j1`/`j2` identical to three decimals for eight seconds with `jerk 0`,
`gj 0`, `peak 0`, while the servo is still asking for 1.3 degrees of hip.

**Correction (user, with the full-screenshot markers): the wide stance itself is intentional.** This rig
is designed with its hips far apart and its legs standing *outward*, and the wish/plant/foot markers sit
together at both feet, so what reads as "sprawled" is the ship's own stance and no defect at all. What is
still wrong is the **height**: the same rig settles at `rise -2.7` in one battle and `-15.6` in the next,
and the frozen trace above is the settled state, not a transient. The first-plant change is therefore kept
for one reason only - arming at `reach 0.87-0.90` leaves the joystick's own holds no room to correct
height (`stance_wish` clips them), while 0.70-0.75 does - and not because the pose looked wrong.

That is **box2d's `autoSleep`**: a settled island stops being solved, and *nothing this stage does wakes
it* - `Joint_SetMotor` does not, reading a joint does not. So the trot answered nothing until something
external moved the bodies. (The pin masked this: `safeSetBodyPosition` on the calves every frame kept
touching the rig.)
**Fixed:** `gait::wake_body` sets the b2 `awake` flag and clears the sleep timer for the hull and every
driven thigh/calf each frame (`b2Body+0x04` bit `0x02`, `+0xAC`). No `readable` guard is spent on it: the
bodies were read a line earlier, and a `VirtualQuery` per body per frame is the overlay's old lag.

Open from that log: the settled pose is still folded (`reach 0.89`, calf horizontal) and 2.7 units low, and
the height hold cannot correct it because the plant is already at the margin. The next lever is where the
plant sits *after* the first stance (the hull moved 1.7 in x and sank 2.7 while the plant is fixed), or
`torque_scale` - in `foot` mode the motors carry what the pin used to fake, and the old "12/4 changes
nothing" test ran with the pin on, so it proved nothing.

### The same walk, scaled: every duration and joint rate now follows the leg (`Pace`, 2026-12-09 13:20)

Back on the `de55ed5` base (the pin, which is the actuator that works) the wish jitter is gone - the user
confirms it - and the remaining complaint is that the **big legs behave nothing like the small ones**:
*"give the same exact stats to the big legs ... same stride distance (but 2x slower), same stance, same
clamp logic, knee bending"*.

The distances were already scaled (`stride`, `stance_pull`, `lift`, the grip band, `foot_capture`), but the
**time** was not. A 47.5-unit leg (scale 1.98) took the same 4-second cycle as the 24-unit rig, so its foot
covered twice the distance in the same time: twice the foot speed, twice the angle swept per second, every
gain acting twice as hard. `Pace` now scales what the config writes for the *left* rig to the rig in front
of it:

* `Pace::seconds` (`x * leg_scale`): the cycle (`period`), the stroke's rate (`stance_seconds`) and the
  hip's release ramp. The big rig's 4 s cycle becomes 7.9 s, which is the "2x slower" that makes the
  *foot speed* equal on both.
* `Pace::rate` (`/ leg_scale`): `servo_gain` and the `servo_speed` cap, so a longer limb sweeps a smaller
  angle to cover the same foot distance.

Not scaled, deliberately: `torque_scale` (a force, not a length - the config's lever), `strut_hz` (a
spring's own frequency, and the value is already tuned), and the frame-derived time constants
(`RATE_SMOOTHING_SECONDS`, `IDLE_SETTLE_SECONDS`), which measure the game's frame, not the rig.
The frame line ends with `jerk`, the blackout's own input, so a rig that still buzzes says so in numbers.

Watch in the next log: the `trot armed` line prints the **effective** period (7.9 s on a 47-unit rig, 4.0
on the small one), and the big rig's `moved` should now advance at about the small rig's speed with the
same stride/plant geometry - same look, half the pace.

## Damage and failure
Legs are ordinary damageable parts.
A destroyed thigh/calf breaks its chain; the controller drops that chain and keeps the rest walking,
and the hull may sag.
A hull with no intact leg chain falls back to a passive spawned pose.
This is a consequence of the design, not extra code, but it needs a test.

## Swing and the thigh lift

The swing's "lift" is simply the hip revolute rotating the thigh upward, with the knee folding the
calf in underneath; the foot rises by roughly `L_thigh * sin(hip lift)` plus whatever the knee fold
adds.
For a 30-50 unit leg, a 20-30 degree hip lift gives 10-25 units of foot clearance, which is enough.

The motion itself is proven: the game's own gear state machine rotates the same joint with
`Joint_SetMotor` in both directions, and the revolute is a normal motorised joint.
Three things make it work in a gait:

* **Limits.** The spawn snap places the deployed pose exactly on one revolute limit (that is what
  `ShipLink_SnapBodyToAnchor` does with `m_cw`), so a swing that needs to go past that limit is
  blocked.
  The lift is fine when it moves away from the deployed limit (toward the folded one); a symmetric
  swing around the stance pose needs the limits widened.
  The robust plan is to rewrite the joint limits after the spawn, for the gait range, whatever the
  authoring does.
* **Struts.** The two distance joints (hip and knee) are 10 Hz springs that hold the deployed pose.
  They must be length-servoed to the IK's anchor distance (or softened to a low frequency) every
  frame, or they fight the lift and the leg barely moves.
* **Torque and speed.** Lifting the leg is light work (the fast leg is about 1.5 % of the hull mass)
  and the gear torque `m_mdl_leg_force` already swings it.
  A faster stride needs a few times that torque and a motor speed well above the deploy's 0.5 rad/s.

Two geometric limits matter:

* The thigh must not swing so far up that it visibly clips the hull; own parts do not collide, so
  this is a cosmetic choice of clearance and hip position.
* The stance foot must stay within `L_thigh + L_calf` of the hip; with a two-link leg the reach
  bounds the stride, so the rear of the stance is where the leg runs out of extension.

## Risks and open engine questions

* Motor strength: the leg torque in the vanilla gait is `m_mdl_leg_force` (400 for the fast leg).
  Moving a 1.25 M hull through foot friction may need a multiple of that and a higher motor speed.
  This is a tuning question, answered by the first probe.
* Strut interference: the struts are stiff springs (10 Hz). They will resist the IK until their
  length is servoed or their frequency is lowered.
* Joint limits: the design's limits are the deploy/retract limits (e.g. [0, 1.5708]).
  A gait needs a wider range; the mod must rewrite the b2 revolute limits (and the `Joint` fields
  used when the b2 joint is recreated) after the spawn.
* Foot friction: the leg fixtures use the default friction (0.6 in the logs). Slip decides whether
  the gait moves the hull or just spins feet; ground contact and mass distribution will be measured.
* Two legs at one hip: the pins say yes (see *Mounting two legs per hip*), the editor drop is still
  to be confirmed by hand.
* Render depth: `m_z` is confirmed for background art but not yet on a ship part; the first visual
  probe writes it on a duplicate and checks the draw order/scale.

## Staged plan

1. **Data**: two legs on one block; save; verify two revolute + two strut joint sets in the design.
   *Done offline 2026-12-05*: `Ships\walkersmall2.seria` carries two four-joint leg sets on one
   ferma block; the in-game load and the editor drop are the remaining halves.
2. **Depth probe**: duplicate one leg visually (or physically) with `m_z` 1.06 and confirm it draws
   behind, scaled, without touching collision.
3. **One-leg motor probe**: from the mod, drive one hip revolute to a target angle with a large
   torque; log the joint angle, foot contact and hull movement.
   *Built 2026-12-05* (`src/gait.rs`, `lift_probe`), awaiting the play check.
4. **IK probe**: one leg lifts and plants with the two-link IK, no hull translation.
   *Built 2026-12-05* (`mode: "ik"`): foot point on a straight line, both joints driven, `err 0.00`
   in play, hull perfectly still, calf kept level.
5. **Two-leg gait**: front/rear near pair walks with A/D; measure speed, slip and body height.
   *Built 2026-12-05* (`gait` section, `src/walk.rs`). First check: the legs cycle, but the hull
   slides and the plants were sometimes taken in the air; the `on_ground` gate and `stance_grip`
   are the answer (see *Third check*).
6. **Four-leg gait**: add the far pair with the diagonal phases; tune torque, stride and depth.
   *Works on the data side 2026-12-05*: the multi-joint rig walks four legs, phased `0.00/0.50` by
   the A/B thigh designation.
7. **Integration**: gear gate, damage fallback, map model untouched, release build.

## Decisions

Settled:

1. Both copies are real legs at the same 2D position; only `m_z` (render) and the gait phase differ.
2. Manual designation per leg assembly, cycled in the shipyard by right-clicking the assembly.
   Segment roles follow the chain order, so two- and three-joint legs both work.
3. First gait: the diagonal trot above.
4. A/D held = walk at a target speed.

Open:

1. Right-click cycle: a modifier (for example Alt+right-click) or replacing the pick when a leg is
   hovered?
2. Does `logicI1` survive the design save (the first data test), or do we need a sidecar?
3. Does the editor attach two legs to one block, or is a two-pin mount block needed?
   *Engine side answered 2026-12-05*: the block's single master pin (2003) is the leg's only
   partner and is not recorded as consumed, so a second leg should snap onto the same point.
   The editor drop itself is the remaining 30-second test.

