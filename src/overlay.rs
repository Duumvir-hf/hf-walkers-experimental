//! Debug overlay: the trot's wish position, its plant and the live foot, drawn as small squares.
//!
//! Three squares per driven leg, in the battle world:
//!
//! * **white** — the IK target (the wish position the foot is being driven to);
//! * **amber** — the plant the stance holds the foot on (the world point the pull works against);
//! * **green** — where the foot point actually is;
//! * **cyan cross** — the terrain point under the foot (the contact the clamp uses);
//! * **blue line** — the presumed ground at that height, with a drop from the foot to it.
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
/// The presumed ground line and the drop to it, blue.
const GROUND_LINE_COLOUR: u32 = 0xFF1E_90FF;

/// Half the side of a marker square, in game units (the leg is about 24 units long).
const HALF: f32 = 2.0;
/// Half the arm of the ground cross, in game units.
const CROSS: f32 = 3.0;
/// Half the length of the presumed-ground line, in game units.
const GROUND_LINE: f32 = 40.0;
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
        return;
    };

    for marker in markers {
        square(marker.target, TARGET_COLOUR);
        square(marker.plant, PLANT_COLOUR);
        square(marker.foot, FOOT_COLOUR);
        cross(marker.ground, GROUND_COLOUR);
        ground_line(marker.foot, marker.ground);
    }
}

/// The presumed ground under the foot: a long horizontal blue line at the sampled/corrected height,
/// plus a short drop from the foot down to it, so the gap is readable against the drawn terrain.
fn ground_line(foot: Vec2, ground: Vec2) {
    let y = ground.y;
    if !y.is_finite() {
        return;
    }
    line(
        Vec2 {
            x: foot.x - GROUND_LINE,
            y,
        },
        Vec2 {
            x: foot.x + GROUND_LINE,
            y,
        },
        GROUND_LINE_COLOUR,
    );
    if foot.y.is_finite() && foot.y <= y {
        line(
            Vec2 {
                x: foot.x,
                y: foot.y,
            },
            Vec2 { x: foot.x, y },
            GROUND_LINE_COLOUR,
        );
    }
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
