//! Flat battle ground, and the walkable surface the legs clamp to.
//!
//! # The flat ground
//!
//! The battle ground is generated at scene start by `generateCityLandscape`
//! (`0x1402eeb90`), from two globals that `SCR_COMBAT` sets in code:
//! `LVL_LANDSCAPE_L1` (`0x1403c2b70`, noise amplitude, random 200..800) and
//! `LVL_LANDSCAPE_HILL` (`0x147fc6fa0`, cosine hill amplitude, random 0..1).
//! A level file cannot make the ground flat because the scene overwrites both.
//!
//! The trampoline zeroes both globals at the function's entry, then replays the
//! stolen `MOV [RSP+8],RBX` and continues at `0x1402eeb95`. `ZERO` (`0x1403c2b74`,
//! `200.0`) sits immediately after `L1`, and the city size (`0x147fc6fa4`) right
//! after `HILL`, so both stores are four bytes and nothing else is touched.
//!
//! This is the `hf_wrap` recipe (`docs/DESIGN.md`, `flat_ground_trampoline`).
//! `L1 = HILL = 0` still leaves the generator's own small wobble (about +-20),
//! i.e. a straight, level strip rather than a pixel-perfect edge.
//!
//! # The surface
//!
//! The walkable ground is not the generator's polyline (`Landscape_GroundHeightAt`) but the ground
//! **bricks** it builds: static bodies with the layer mask `0x1f`, stage `0x2a` and an oid of
//! `lnd_close_*` (or `lnd_brick`), each a collision rectangle `+-W/2, +-H/2` about its origin. Their
//! top face is 13.7..18.7 units *above* the polyline and the value varies per brick, which is why the
//! old `ground_height_offset` was only ever an average: it left the feet floating or sunk.
//!
//! [`surface_at`] answers with the highest brick top at a given `x`, cached per frame (the body walk
//! and its oid strings are far too expensive to run per leg). `gait::ground_under` prefers it and
//! falls back to the offset-corrected polyline only when no brick is under the point (the map, the
//! pre-combat card, or a gap between bricks).

use std::sync::Mutex;

use patchy::Trampoline;

use crate::gait::Vec2;
use crate::mem;

/// `generateCityLandscape` entry: its first instruction is `MOV [RSP+8],RBX`.
pub(crate) const SITE: usize = 0x1_402e_eb90;
pub(crate) const STOLEN: [u8; 5] = [0x48, 0x89, 0x5c, 0x24, 0x08];
pub(crate) const CONTINUATION: usize = 0x1_402e_eb95;

/// `LVL_LANDSCAPE_L1` (noise amplitude) and `LVL_LANDSCAPE_HILL` (cosine hill amplitude).
const LANDSCAPE_L1: usize = 0x1_403c_2b70;
const LANDSCAPE_HILL: usize = 0x1_47fc_6fa0;

/// `Body` fields of a ground brick.
const BODY_B2: usize = 0x178;
const BODY_LAYER: usize = 0x1f0;
const BODY_STAGE: usize = 0x8d8;
const BODY_SIZE: usize = 0x218;
const B2_POSITION: usize = 0xc;
const B2_ANGLE: usize = 0x38;
/// The terrain bricks' layer mask and stage (`battle-terrain.md` §8).
const BRICK_LAYER: i32 = 0x1f;
const BRICK_STAGE: i32 = 0x2a;
/// How far a query may reach for the nearest brick before the polyline fallback is used.
const NEAREST_REACH: f32 = 20.0;
/// How far a brick's top may sit from the polyline prior and still be believed, in game units.
///
/// The bricks are 13.7..18.7 above the chord, and the layer-7 polyline the bricks are built from can
/// differ from the one the query returns by another few units; a genuine 30-unit ledge still passes,
/// while a foreign body (a stale arena, a raised prop) does not.
const VERTICAL_REACH: f32 = 60.0;

/// Zeroes `L1` and `HILL`, then replays the entry and returns to the generator.
pub(crate) fn trampoline() -> Trampoline {
    let mut trampoline = Trampoline::new();
    for address in [LANDSCAPE_L1, LANDSCAPE_HILL] {
        trampoline.bytes(&[0x48, 0xb8]); // MOV RAX, imm64
        trampoline.bytes(&(address as u64).to_le_bytes());
        trampoline.bytes(&[0xc7, 0x00, 0x00, 0x00, 0x00, 0x00]); // MOV dword [RAX], 0
    }
    trampoline.bytes(&STOLEN);
    trampoline.relative_jump(CONTINUATION);
    trampoline
}

/// One walkable ground brick: its collision rectangle in world space.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Brick {
    centre: Vec2,
    sin: f32,
    cos: f32,
    half_width: f32,
    half_height: f32,
}

impl Brick {
    /// How far `x` is outside the brick's top edge, and that edge's `y` at `x` (clamped onto it).
    ///
    /// The collision fixture is `+-W/2, +-H/2` about the body origin, so the walkable face is the
    /// local `-y` edge (world y points down). A rotated brick's top edge is still that edge, and the
    /// gap lets a query find the nearest brick when it falls just outside one.
    fn top_at(&self, x: f32) -> (f32, f32) {
        let corner = |lx: f32, ly: f32| Vec2 {
            x: self.centre.x + lx * self.cos - ly * self.sin,
            y: self.centre.y + lx * self.sin + ly * self.cos,
        };
        let a = corner(-self.half_width, -self.half_height);
        let b = corner(self.half_width, -self.half_height);
        let (low, high) = if a.x <= b.x { (a.x, b.x) } else { (b.x, a.x) };
        let clamped = x.clamp(low, high);
        let gap = (x - clamped).abs();
        let run = b.x - a.x;
        let t = if run.abs() < 1e-6 {
            0.0
        } else {
            (clamped - a.x) / run
        };
        (gap, a.y + (b.y - a.y) * t)
    }
}

/// The bricks of the current frame, and the game clock they were read at.
struct Cache {
    at: f64,
    bricks: Vec<Brick>,
}

static CACHE: Mutex<Cache> = Mutex::new(Cache {
    at: f64::NAN,
    bricks: Vec::new(),
});

/// The walkable surface at world `x`, chosen against `prior` (the polyline sample, which is only ever a
/// few units off for a ground brick).
///
/// Among the bricks whose top edge spans `x` (or reach it within [`NEAREST_REACH`]) it takes the one
/// closest to `prior`, not the highest. A "highest wins" rule picks up anything tall that shares the
/// ground's layer/stage and oid — a stale body from the scene the ship just left, a raised ledge — and
/// the 2026-12-08 first battle armed with its front legs planted 37 units above the terrain that way,
/// so both front legs were `passive` and the hull pitched to the tip guard with no key held.
pub(crate) fn surface_at(x: f32, prior: f32) -> Option<f32> {
    if !x.is_finite() || !prior.is_finite() {
        return None;
    }
    let now = mem::game_clock()?;

    let mut cache = CACHE.lock().unwrap_or_else(|error| error.into_inner());
    if cache.at != now {
        cache.at = now;
        cache.bricks.clear();
        collect(&mut cache.bricks);
    }

    let mut best: Option<(f32, f32)> = None;
    for brick in &cache.bricks {
        let (gap, top) = brick.top_at(x);
        if gap > NEAREST_REACH {
            continue;
        }
        let offset = (top - prior).abs();
        if offset > VERTICAL_REACH {
            continue;
        }
        // A brick directly over the point beats a nearer one that is further off in height, so seams
        // are bridged but a foreign body is never preferred.
        let score = gap * 2.0 + offset;
        if best.is_none_or(|(best, _)| score < best) {
            best = Some((score, top));
        }
    }

    best.map(|(_, top)| top)
}

/// Reads every ground brick of the live body array into `bricks`.
fn collect(bricks: &mut Vec<Brick>) {
    crate::battle::for_each_body(|body| {
        if !mem::readable(body + BODY_B2, 8)
            || !mem::readable(body + BODY_LAYER, 4)
            || !mem::readable(body + BODY_STAGE, 4)
            || !mem::readable(body + BODY_SIZE, 8)
        {
            return;
        }

        // SAFETY: every field below was just proved readable.
        let (b2, layer, stage) = unsafe {
            (
                mem::read::<usize>(body + BODY_B2),
                mem::read::<i32>(body + BODY_LAYER),
                mem::read::<i32>(body + BODY_STAGE),
            )
        };
        if b2 == 0 || layer != BRICK_LAYER || stage != BRICK_STAGE {
            return;
        }
        // The ground bodies are the `lnd_close_01..06` copies (renamed `lnd_brick` in the docs).
        let oid = mem::oid(body).unwrap_or("");
        if !(oid.starts_with("lnd_close") || oid == "lnd_brick") {
            return;
        }
        if !mem::readable(b2 + B2_POSITION, 0x30) {
            return;
        }

        // SAFETY: the b2 transform and the part's box were just proved readable.
        let (centre, angle, width, height) = unsafe {
            (
                Vec2 {
                    x: mem::read_f32(b2 + B2_POSITION),
                    y: mem::read_f32(b2 + B2_POSITION + 4),
                },
                mem::read_f32(b2 + B2_ANGLE),
                mem::read_f32(body + BODY_SIZE),
                mem::read_f32(body + BODY_SIZE + 4),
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

        let (sin, cos) = angle.sin_cos();
        bricks.push(Brick {
            centre,
            sin,
            cos,
            half_width: width * 0.5,
            half_height: height * 0.5,
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brick(centre: Vec2, angle: f32, width: f32, height: f32) -> Brick {
        let (sin, cos) = angle.sin_cos();
        Brick {
            centre,
            sin,
            cos,
            half_width: width * 0.5,
            half_height: height * 0.5,
        }
    }

    #[test]
    fn the_site_is_the_generator_entry() {
        assert_eq!(SITE, 0x1402eeb90);
        assert_eq!(CONTINUATION, SITE + STOLEN.len());
        assert_eq!(STOLEN, [0x48, 0x89, 0x5c, 0x24, 0x08], "MOV [RSP+8],RBX");
    }

    #[test]
    fn the_flat_ground_trampoline_zeroes_both_amplitudes() {
        let bytes = trampoline().build(0x1_5000_0000).unwrap();
        for address in [LANDSCAPE_L1, LANDSCAPE_HILL] {
            let mut expected = vec![0x48, 0xb8];
            expected.extend_from_slice(&(address as u64).to_le_bytes());
            assert!(
                bytes
                    .windows(expected.len())
                    .any(|window| window == expected),
                "{address:#x} is written"
            );
        }
        // The stores must be four-byte writes: the neighbouring globals sit immediately after.
        assert!(bytes
            .windows(6)
            .any(|window| window == [0xc7, 0x00, 0, 0, 0, 0]));
        assert!(bytes.windows(STOLEN.len()).any(|window| window == STOLEN));
        assert_eq!(bytes[bytes.len() - 5], 0xe9, "ends with the jump back");
    }

    #[test]
    fn a_level_brick_gives_its_top_face() {
        let brick = brick(Vec2 { x: 100.0, y: 200.0 }, 0.0, 40.0, 20.0);
        assert_eq!(brick.top_at(100.0), (0.0, 190.0));
        assert_eq!(brick.top_at(80.0), (0.0, 190.0));
        // Outside it: the gap is where the query sits, and the y is the clamped edge.
        assert_eq!(brick.top_at(125.0), (5.0, 190.0));
        assert_eq!(brick.top_at(70.0), (10.0, 190.0));
    }

    #[test]
    fn a_rotated_brick_gives_the_top_edge_that_tilts_with_it() {
        // Rolled onto its side, the walkable (-y) edge is a vertical face at x = +10, so a query at 0
        // is ten units away; the returned y is the edge's clamped end.
        let upright = brick(
            Vec2 { x: 0.0, y: 0.0 },
            std::f32::consts::FRAC_PI_2,
            40.0,
            20.0,
        );
        let (gap, y) = upright.top_at(0.0);
        assert!((gap - 10.0).abs() < 1e-4);
        assert!(y.is_finite());

        // A gentle tilt: the top edge is a slope, so its two ends differ.
        let slope = (0.25_f32).atan();
        let tilted = brick(Vec2 { x: 0.0, y: 0.0 }, slope, 40.0, 20.0);
        let (_, left) = tilted.top_at(-10.0);
        let (_, right) = tilted.top_at(10.0);
        assert!(left.is_finite() && right.is_finite());
        assert!((right - left).abs() > 1.0, "the top edge is a slope");
    }
}
