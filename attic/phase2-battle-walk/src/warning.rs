//! The visual warning drawn over a mixed fleet.
//!
//! The mod does not touch any game state for this: it only draws text, with the same two calls the
//! game's own map labels use.
//!
//! `displayLables` (`0x14010a980`) is called once per labelled map object per frame from
//! `Map_DrawMarkerAndLabels` (`0x1401053c6`) and receives, in `RDX`, the object and, in `R9`, its
//! screen position (`Vec2`). Hooking its entry gives the object and the anchor without recomputing the
//! projection, and the draw happens inside the map's own render pass.
//!
//! The primitives are the ones `hf_wish_tilt` uses in play: `Font_SetupByName(name, scale, 2, colour)`
//! and `displayLableRotation_(font, x, y, alignment, text, 0, 0, 0.0, 0.0)`, with a plain
//! NUL-terminated string. The colour comes from `Color_SetPulsingAlpha`, exactly like vanilla's own
//! `NO_MOVE` / `NO_COMMUNICATION` map labels, so the warning blinks instead of sitting there.
//!
//! Only objects the fleet hooks have already classified are drawn for (`cached_fleet_kind`), so a city
//! or a missile that reaches the same function is never inspected.

use std::ffi::{c_char, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::OnceLock;

use patchy::{ReturnType, Trampoline};

use crate::{mem, patches, patches::FleetKind, snapshot};

/// `displayLables` entry: `MOV RAX,RSP` + `PUSH RBP` + `PUSH RBX`, resumed at `PUSH RSI`.
pub(crate) const SITE: usize = 0x1_4010_a980;
pub(crate) const STOLEN: [u8; 5] = [0x48, 0x8b, 0xc4, 0x55, 0x53];
pub(crate) const CONTINUATION: usize = 0x1_4010_a985;

/// `Font_SetupByName(char *name, float scale, int param3, uint argb) -> font`.
const FONT_SETUP: usize = 0x1_401a_8710;
/// `displayLableRotation_(font, float x, float y, uint alignment, char *text, 0, 0, 0.0, 0.0)`.
const DRAW_LABEL: usize = 0x1_4016_eb40;
/// `Color_SetPulsingAlpha(uint argb, float rate) -> uint`.
const PULSE_COLOUR: usize = 0x1_4021_c720;

/// The label font `displayLables` itself uses for values.
const FONT: &[u8] = b"dinpro_14_med\0";
/// Vanilla's warning yellow.
const COLOUR: u32 = 0xffff_cc00;
/// The rate vanilla's own map warnings pulse at (`0x41200000`).
const PULSE_RATE: f32 = 10.0;
/// Below the marker: the game's own labels stack upwards.
const Y_OFFSET: f32 = 26.0;
/// Centred, like the game's single-line map labels.
const ALIGNMENT: u32 = 2;
/// `map view + 0x1b4`: the extra y offset every label in `displayLables` adds.
const VIEW_LABEL_OFFSET: usize = 0x1b4;

type SetupFont = unsafe extern "C" fn(*const c_char, f32, i32, u32) -> usize;
type DrawLabel =
    unsafe extern "C" fn(usize, f32, f32, u32, *const u8, usize, usize, f32, f32) -> i32;
type PulseColour = unsafe extern "C" fn(u32, f32) -> u32;

/// The configured warning, leaked once so the draw does not allocate.
static WARNING: OnceLock<usize> = OnceLock::new();

/// Trampoline at [`SITE`]: draw the warning, then run `displayLables` untouched.
pub(crate) fn trampoline() -> Trampoline {
    let mut trampoline = Trampoline::new();

    // A function entry is 8 mod 16, and the bridge assumes an aligned frame.
    trampoline.bytes(&[0x48, 0x83, 0xec, 0x08]); // SUB RSP, 8
    trampoline.preserved_call(
        draw_warning as *const (),
        // MOV R8,RCX (view) ; MOV RCX,RDX (object) ; MOV RDX,R9 (screen anchor)
        &[0x49, 0x89, 0xc8, 0x48, 0x89, 0xd1, 0x4c, 0x89, 0xca],
        &[],
        ReturnType::None,
    );
    trampoline.bytes(&[0x48, 0x83, 0xc4, 0x08]); // ADD RSP, 8

    trampoline.bytes(&STOLEN);
    trampoline.relative_jump(CONTINUATION);
    trampoline
}

/// Hook at [`SITE`]: draws `mixed_fleet_warning` below a mixed fleet's marker.
unsafe extern "C" fn draw_warning(object: usize, screen: *const f32, view: usize) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let Some(config) = snapshot() else {
            return;
        };
        if object == 0 || screen.is_null() {
            return;
        }
        if !matches!(patches::cached_fleet_kind(object), Some(FleetKind::Mixed)) {
            return;
        }

        let text = warning_name(config);
        if text == 0 {
            return;
        }

        // SAFETY: the map hands `displayLables` its own screen anchor, a `Vec2`.
        let (x, y) = unsafe { (*screen, *screen.add(1)) };
        if !x.is_finite() || !y.is_finite() {
            return;
        }
        let offset = if view != 0 && mem::readable(view + VIEW_LABEL_OFFSET, 4) {
            // SAFETY: the map view's own label offset was just proved readable.
            unsafe { mem::read_f32(view + VIEW_LABEL_OFFSET) }
        } else {
            0.0
        };

        // SAFETY: the three addresses are the game's own text and colour helpers, called with the same
        // arguments `displayLables` uses for its warning labels.
        unsafe {
            let pulse: PulseColour = std::mem::transmute(PULSE_COLOUR);
            let colour = pulse(COLOUR, PULSE_RATE);

            let setup: SetupFont = std::mem::transmute(FONT_SETUP);
            let font = setup(FONT.as_ptr() as *const c_char, 1.0, 2, colour);
            if font == 0 {
                return;
            }

            let draw: DrawLabel = std::mem::transmute(DRAW_LABEL);
            draw(
                font,
                x,
                y + offset + Y_OFFSET,
                ALIGNMENT,
                text as *const u8,
                0,
                0,
                0.0,
                0.0,
            );
        }
    }));
}

/// The configured warning as a leaked C string, or `0` when there is none.
fn warning_name(config: &'static crate::config::Config) -> usize {
    *WARNING.get_or_init(|| leak(&config.mixed_fleet_warning))
}

/// Leaks `text` as a C string the draw can keep; blank or embedded-NUL text is `0`.
fn leak(text: &str) -> usize {
    let text = text.trim();
    if text.is_empty() {
        return 0;
    }

    match CString::new(text) {
        Ok(text) => Box::leak(Box::new(text)).as_ptr() as usize,
        Err(_) => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_site_is_the_map_label_entry() {
        assert_eq!(SITE, 0x14010a980);
        assert_eq!(CONTINUATION, SITE + STOLEN.len());
        // MOV RAX,RSP ; PUSH RBP ; PUSH RBX
        assert_eq!(STOLEN, [0x48, 0x8b, 0xc4, 0x55, 0x53]);
    }

    #[test]
    fn the_trampoline_pads_an_entry_and_moves_the_arguments() {
        let base = 0x1_5000_0000_usize;
        let code = trampoline().build(base).unwrap();

        assert_eq!(
            &code[0..4],
            &[0x48, 0x83, 0xec, 0x08],
            "entry needs the pad"
        );
        let setup = [0x49, 0x89, 0xc8, 0x48, 0x89, 0xd1, 0x4c, 0x89, 0xca];
        assert!(code.windows(setup.len()).any(|window| window == setup));

        let hook = draw_warning as *const () as usize;
        assert!(code.windows(8).any(|window| window == hook.to_le_bytes()));

        // The pad comes back off before the original prologue is replayed.
        let tail = code.len() - (STOLEN.len() + 5);
        assert_eq!(&code[tail - 4..tail], &[0x48, 0x83, 0xc4, 0x08]);
        assert_eq!(&code[tail..tail + STOLEN.len()], &STOLEN);
        assert_eq!(code[tail + STOLEN.len()], 0xe9);
    }

    #[test]
    fn a_blank_warning_draws_nothing() {
        assert_eq!(leak(""), 0);
        assert_eq!(leak("   "), 0);
        assert_ne!(leak(" MIXED FLEET "), 0);
    }
}
