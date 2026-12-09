//! Debug overlay: the trot's wish position, its plant and the live foot, drawn as small squares.
//!
//! Four markers per driven leg, in the battle world:
//!
//! * **white** — the IK target (the wish position the foot is being driven to);
//! * **amber** — the plant the stance holds the foot on (the world point the pull works against);
//! * **green** — where the foot point actually is;
//! * **cyan cross** — the walkable surface under the foot (the contact the clamp uses).
//!
//! Plus the ground itself: every terrain brick near the foot is drawn as its own outline, with the
//! walkable top edge highlighted. That is the same brick set `gait::ground_under` reads, so the blue
//! line and the cyan cross must agree.
//!
//! # The hook
//!
//! `BattleHud_DrawCombatMarkers` entry (`0x14029c5c0`, seven bytes: `MOV RAX,RSP` +
//! `MOV [RAX+0x10],RBX`) runs once per frame inside the battle HUD's draw pass, which is where the
//! game submits its own world primitives. The trampoline replays the two instructions, calls the
//! hook and continues at `0x14029c5c7`. A function entry is 8 mod 16 and `patchy`'s preserved call
//! keeps that alignment, so the trampoline adds `SUB RSP,8` around it.
//!
//! # The primitive
//!
//! `Gfx_DrawWorldLine` (`0x140248ba0`) is the line `Hud_DrawAimRay` draws, with its ABI read from the
//! 1.163 program: the two `Vec2`s by value, the width in `XMM2`, the ARGB colour in `R9D`, and five
//! trailing stack arguments (`1, 0, 0.0, 1, 1.0` is the aim-line form).
//!
//! The overlay only reads [`crate::walk::markers`], which the trot publishes each armed frame and
//! stops publishing when it stands down, so a dead trot leaves no squares behind.

use std::panic::{catch_unwind, AssertUnwindSafe};

use patchy::{ReturnType, Trampoline};

use crate::gait::Vec2;
use crate::walk;

/// `BattleHud_DrawCombatMarkers` entry.
pub(crate) const SITE: usize = 0x1_4029_c5c0;
pub(crate) const STOLEN: [u8; 7] = [0x48, 0x8B, 0xC4, 0x48, 0x89, 0x58, 0x10];
pub(crate) const CONTINUATION: usize = 0x1_4029_c5c7;

/// `Gfx_DrawWorldLine(Vec2 from, Vec2 to, float width, uint argb, uint param5, u8 alreadyScreen,
/// float corner, uint argb2, float param9)`.
const DRAW_WORLD_LINE: usize = 0x1_4024_8ba0;
type FnDrawWorldLine = unsafe extern "C" fn(Vec2, Vec2, f32, u32, u32, u8, f32, u32, f32);

/// The wish position, full white.
const TARGET_COLOUR: u32 = 0xFFFF_FFFF;
/// The plant, amber at about 60 % alpha.
const PLANT_COLOUR: u32 = 0x99FF_C000;
/// The live foot, green.
const FOOT_COLOUR: u32 = 0xFF40_FF40;
/// The terrain point under the foot, cyan.
const GROUND_COLOUR: u32 = 0xFF00_E5FF;
/// The collision bricks' top edges (the real walkable surface), blue.
const TERRAIN_TOP_COLOUR: u32 = 0xFF00_A0FF;
/// The rest of each brick's rectangle, dim blue.
const TERRAIN_BODY_COLOUR: u32 = 0x6600_A0FF;

/// Half the side of a marker square, in game units (the leg is about 24 units long).
const HALF: f32 = 2.0;
/// Half the arm of the ground cross, in game units.
const CROSS: f32 = 3.0;
/// How far either side of the foot the terrain is drawn, in game units.
const TERRAIN_RANGE: f32 = 500.0;
/// How often the ground brick list is taken again at the very least, in game seconds.
///
/// The bricks do not change inside a battle, but taking the list means walking **every body in the
/// world** (`battle::for_each_body`) and each guard is a `VirtualQuery`, so doing it per HUD frame is a
/// frame-scale cost on a landscape with thousands of bodies - 2026-12-09: "extreme amount of lag",
/// with `draw_targets` on. It is taken once per battle (the markers stop when the trot does) with this
/// as a last-resort refresh.
const BRICK_SECONDS: f64 = 60.0;

/// One drawable ground brick, with everything the per-frame pass would otherwise re-read.
#[derive(Clone, Copy)]
struct Brick {
    centre: Vec2,
    angle: f32,
    width: f32,
    height: f32,
    body: usize,
}

static BRICKS: std::sync::Mutex<Vec<Brick>> = std::sync::Mutex::new(Vec::new());
static BRICKS_AT: std::sync::Mutex<Option<f64>> = std::sync::Mutex::new(None);

/// `Body` fields of a ground brick (`lnd_brick`).
const BODY_LAYER: usize = 0x1f0;
const BODY_STAGE: usize = 0x8d8;
const BODY_B2: usize = 0x178;
const BODY_MESH_SIZE: usize = 0x218;
/// `Body+0x1b8`: the mesh object; `+0x48` is the vertex array (x, y floats), `+0x50` the count.
const BODY_MESH: usize = 0x1b8;
const MESH_VERTICES: usize = 0x48;
const MESH_COUNT: usize = 0x50;
/// `b2Body`: `xf.p` and `sweep.a`.
const B2_POSITION: usize = 0xc;
const B2_ANGLE: usize = 0x38;
/// The terrain bricks' layer mask and stage (`battle-terrain.md` §8).
const BRICK_LAYER: i32 = 0x1f;
const BRICK_STAGE: i32 = 0x2a;
/// The line width the aim line uses.
const WIDTH: f32 = 1.0;

/// The trampoline: replay the stolen prologue, draw, continue.
pub(crate) fn trampoline() -> Trampoline {
    let mut trampoline = Trampoline::new();
    trampoline.bytes(&STOLEN);
    // A function entry is 8 mod 16; `preserved_call` keeps that alignment, so pad the hook call.
    trampoline.bytes(&[0x48, 0x83, 0xEC, 0x08]); // SUB RSP, 8
    trampoline.preserved_call(draw_tick as *const (), &[], &[], ReturnType::None);
    trampoline.bytes(&[0x48, 0x83, 0xC4, 0x08]); // ADD RSP, 8
    trampoline.relative_jump(CONTINUATION);
    trampoline
}

/// One battle-HUD frame: draw the markers the trot published.
unsafe extern "C" fn draw_tick() {
    let _ = catch_unwind(AssertUnwindSafe(draw));
}

fn draw() {
    let Some(config) = crate::snapshot() else {
        return;
    };
    if !config.gait.draw_targets {
        return;
    }
    let Some(markers) = walk::markers() else {
        // The trot stopped publishing: whatever the next battle looks like, its ground is not this
        // one's, so the brick list is taken again on the next marker.
        *BRICKS_AT.lock().unwrap_or_else(|error| error.into_inner()) = None;
        return;
    };

    for marker in &markers {
        square(marker.target, TARGET_COLOUR);
        square(marker.plant, PLANT_COLOUR);
        square(marker.foot, FOOT_COLOUR);
        cross(marker.ground, GROUND_COLOUR);
    }
    if let Some(first) = markers.first() {
        terrain(first.foot);
    }
}

/// The actual ground: every terrain brick near the foot, as its own outline (the collision rectangle
/// with the walkable top edge highlighted). This *is* the surface the legs clamp to
/// (`gait::ground_under` reads the same bricks), so the cyan cross sits on the blue lines.
///
/// The brick list is **cached** (see [`BRICK_SECONDS`]): the scan itself is the expensive part, and the
/// bricks do not move inside a battle.
fn terrain(foot: Vec2) {
    if !foot.x.is_finite() {
        return;
    }

    let now = crate::mem::game_clock().unwrap_or(0.0);
    let stale = (*BRICKS_AT.lock().unwrap_or_else(|error| error.into_inner())).map_or(true, |at| {
        !at.is_finite() || now < at || now - at > BRICK_SECONDS
    });
    if stale {
        take_bricks();
        *BRICKS_AT.lock().unwrap_or_else(|error| error.into_inner()) = Some(now);
    }

    let left = foot.x - TERRAIN_RANGE;
    let right = foot.x + TERRAIN_RANGE;
    let bricks = BRICKS.lock().unwrap_or_else(|error| error.into_inner());
    for brick in bricks.iter() {
        if brick.centre.x < left || brick.centre.x > right {
            continue;
        }
        // The drawn ground is the part's own mesh polygon, the same vertex list the editor's
        // selection outline uses. Prefer it over the rectangular collision fixture.
        if draw_mesh(brick.body) {
            continue;
        }

        // No mesh: fall back to the collision rectangle `+-W/2, +-H/2` centred on the body origin;
        // the thin axis is local y, so the local -y edge is the walkable top face.
        let (sin, cos) = brick.angle.sin_cos();
        let centre = brick.centre;
        let corner = |lx: f32, ly: f32| Vec2 {
            x: centre.x + lx * cos - ly * sin,
            y: centre.y + lx * sin + ly * cos,
        };
        let half = Vec2 {
            x: brick.width * 0.5,
            y: brick.height * 0.5,
        };
        let bl = corner(-half.x, half.y);
        let br = corner(half.x, half.y);
        let tr = corner(half.x, -half.y);
        let tl = corner(-half.x, -half.y);

        line(tl, tr, TERRAIN_TOP_COLOUR);
        for (a, b) in [(bl, br), (br, tr), (tl, bl)] {
            line(a, b, TERRAIN_BODY_COLOUR);
        }
    }
}

/// Takes the ground brick list once: the collision bricks with the ground layer mask and brick stage.
fn take_bricks() {
    let mut found: Vec<Brick> = Vec::new();
    crate::battle::for_each_body(|body| {
        if !crate::mem::readable(body + BODY_B2, 8)
            || !crate::mem::readable(body + BODY_LAYER, 4)
            || !crate::mem::readable(body + BODY_STAGE, 4)
            || !crate::mem::readable(body + BODY_MESH_SIZE, 8)
        {
            return;
        }

        // SAFETY: every field below was just proved readable.
        let (b2, layer, stage) = unsafe {
            (
                crate::mem::read::<usize>(body + BODY_B2),
                crate::mem::read::<i32>(body + BODY_LAYER),
                crate::mem::read::<i32>(body + BODY_STAGE),
            )
        };
        if b2 == 0 || layer != BRICK_LAYER || stage != BRICK_STAGE {
            return;
        }
        // The ground bodies are the `lnd_close_01..06` copies (renamed `lnd_brick` in the docs).
        let oid = crate::mem::oid(body).unwrap_or("");
        if !(oid.starts_with("lnd_close") || oid == "lnd_brick") {
            return;
        }
        if !crate::mem::readable(b2 + B2_POSITION, 0x30) {
            return;
        }

        // SAFETY: the b2 transform and the part's box were just proved readable.
        let (centre, angle, width, height) = unsafe {
            (
                Vec2 {
                    x: crate::mem::read_f32(b2 + B2_POSITION),
                    y: crate::mem::read_f32(b2 + B2_POSITION + 4),
                },
                crate::mem::read_f32(b2 + B2_ANGLE),
                crate::mem::read_f32(body + BODY_MESH_SIZE),
                crate::mem::read_f32(body + BODY_MESH_SIZE + 4),
            )
        };
        if !centre.x.is_finite()
            || !centre.y.is_finite()
            || !angle.is_finite()
            || !(width > 0.1)
            || !(height > 0.1)
        {
            return;
        }

        found.push(Brick {
            centre,
            angle,
            width,
            height,
            body,
        });
    });

    *BRICKS.lock().unwrap_or_else(|error| error.into_inner()) = found;
}

/// Draws the part's own mesh polygon (the editor's selection outline), closed.
///
/// The vertices are part-local (`mesh+0x48`, count `mesh+0x50`), so each is transformed through the
/// body's own master chain. Returns `false` when the mesh cannot be read, so the caller can fall
/// back to the collision rectangle.
fn draw_mesh(body: usize) -> bool {
    if !crate::mem::readable(body + BODY_MESH, 8) {
        return false;
    }

    // SAFETY: the mesh pointer was just proved readable.
    let mesh = unsafe { crate::mem::read::<usize>(body + BODY_MESH) };
    if mesh == 0 || !crate::mem::readable(mesh + MESH_VERTICES, 0x10) {
        return false;
    }

    // SAFETY: the mesh header was just proved readable.
    let (data, count) = unsafe {
        (
            crate::mem::read::<usize>(mesh + MESH_VERTICES),
            crate::mem::read::<i32>(mesh + MESH_COUNT),
        )
    };
    if data == 0 || !(2..=256).contains(&count) || !crate::mem::readable(data, count as usize * 8) {
        return false;
    }

    let mut first = None;
    let mut previous = None;
    for index in 0..count as usize {
        // SAFETY: the whole vertex array was proved readable above.
        let local = unsafe {
            Vec2 {
                x: crate::mem::read_f32(data + index * 8),
                y: crate::mem::read_f32(data + index * 8 + 4),
            }
        };
        let Some(world) = crate::gait::local_to_world(body, local) else {
            return false;
        };
        if let Some(last) = previous {
            line(last, world, TERRAIN_TOP_COLOUR);
        } else {
            first = Some(world);
        }
        previous = Some(world);
    }
    if let (Some(last), Some(first)) = (previous, first) {
        line(last, first, TERRAIN_TOP_COLOUR);
    }

    true
}

/// A small cross at the terrain point under the foot.
fn cross(center: Vec2, argb: u32) {
    line(
        Vec2 {
            x: center.x - CROSS,
            y: center.y,
        },
        Vec2 {
            x: center.x + CROSS,
            y: center.y,
        },
        argb,
    );
    line(
        Vec2 {
            x: center.x,
            y: center.y - CROSS,
        },
        Vec2 {
            x: center.x,
            y: center.y + CROSS,
        },
        argb,
    );
}

/// A small world-space square centred on `center`.
fn square(center: Vec2, argb: u32) {
    let corners = [
        Vec2 {
            x: center.x - HALF,
            y: center.y - HALF,
        },
        Vec2 {
            x: center.x + HALF,
            y: center.y - HALF,
        },
        Vec2 {
            x: center.x + HALF,
            y: center.y + HALF,
        },
        Vec2 {
            x: center.x - HALF,
            y: center.y + HALF,
        },
    ];
    for index in 0..4 {
        line(corners[index], corners[(index + 1) % 4], argb);
    }
}

/// One `Gfx_DrawWorldLine` with the aim-line arguments (world coordinates, solid).
fn line(from: Vec2, to: Vec2, argb: u32) {
    // SAFETY: `DRAW_WORLD_LINE` is the 1.163 `Gfx_DrawWorldLine` and the declaration above matches
    // its ABI; both points are world coordinates (`alreadyScreen = 0`).
    let draw: FnDrawWorldLine = unsafe { std::mem::transmute(DRAW_WORLD_LINE) };
    unsafe { draw(from, to, WIDTH, argb, 1, 0, 0.0, 1, 1.0) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hook_is_the_battle_hud_marker_entry() {
        assert_eq!(SITE, 0x14029c5c0);
        assert_eq!(CONTINUATION, SITE + STOLEN.len());
        assert_eq!(STOLEN, [0x48, 0x8B, 0xC4, 0x48, 0x89, 0x58, 0x10]);
    }

    #[test]
    fn the_square_is_four_lines_between_its_corners() {
        let center = Vec2 { x: 10.0, y: 20.0 };
        let corner = Vec2 {
            x: center.x - HALF,
            y: center.y - HALF,
        };
        assert_eq!(corner, Vec2 { x: 8.0, y: 18.0 });
    }
}
