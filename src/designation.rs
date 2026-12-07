//! Editor designation: `TAB` cycles the role of a held leg part.
//!
//! The mod can find a thigh, its calf and its joints in the data, but not which hip is front or
//! back, which of two coincident assemblies is the near copy, or (once a claw exists) which part is
//! the foot. A designation stores that in the part itself, survives a save and is readable at
//! runtime:
//!
//! | step | designation |
//! |---|---|
//! | 0 | (none) |
//! | 1 | `THIGH_FRONT_RIGHT` |
//! | 2 | `THIGH_FRONT_LEFT` |
//! | 3 | `THIGH_BACK_RIGHT` |
//! | 4 | `THIGH_BACK_LEFT` |
//! | 5 | `CALF_FRONT_RIGHT` |
//! | 6 | `CALF_FRONT_LEFT` |
//! | 7 | `CALF_BACK_RIGHT` |
//! | 8 | `CALF_BACK_LEFT` |
//! | 9 | back to none |
//!
//! Only parts with the vanilla landing-gear logic (`m_logic == 400`) take part, so `TAB` on any
//! other held part does nothing.
//!
//! # Why an int, not a name suffix
//!
//! The first plan was to append the designation to `m_oid`. That is not safe: the ship conversion
//! (`loadShipBackups_ 0x14023cd00`, which runs from `PreLoadLibraries` after a game version change)
//! rebuilds every saved design through `DefinePart 0x14021b190`, which looks a part up by `m_oid`
//! and returns `0` for a name that is not in `parts.seria`; one unknown name aborts the whole design
//! with `RECREATE_SHIP_INCORRECT_OBJECT`.
//!
//! The designation instead lives in `Body.m_logic_i1` (`+0x3e4`, `m_logic_i1` in the ship file). It
//! is serialized with the part, needs no new prototype and cannot break a lookup.
//!
//! # The hook
//!
//! [`SITE`] is the entry of `Editor_DrawShipInfoOverlay` (`0x1400d4380`), which the shipyard runs
//! once per frame. The qol manual-elevation feature detours the *call* at `0x140303fb4`, so the
//! entry is free; a function entry is `8 mod 16`, which is why the trampoline pads the stack.
//!
//! The held part is the editor's cursor body (`0x1403c0d88`) and the editor flag is
//! `0x1403ef368`, the same pair qol reads. The key poll and the write happen on the game thread, in
//! the render pass, exactly where qol writes the held part's floor.
//!
//! # The readout
//!
//! [`SITE`] is the instruction right after the editor's overlay call, which is also where qol's
//! manual-elevation readout draws: the editor's render target and projection are still bound, so the
//! same primitives draw the held part's designation in the bottom-left corner.

use std::{
    ffi::c_char,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{
        atomic::{AtomicBool, Ordering},
        OnceLock,
    },
};

use patchy::{ReturnType, Trampoline};
use windows_sys::Win32::{
    System::Threading::GetCurrentProcessId,
    UI::{
        Input::KeyboardAndMouse::GetAsyncKeyState,
        WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
    },
};

use crate::{config, mem, snapshot};

/// Which half of a leg a part is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Segment {
    Thigh,
    Calf,
}

/// Where a leg sits on the hull.
///
/// Front/back is the hip's position along the walking axis; right/left is the near or far copy of
/// the same 2D position (the twins that only differ in render depth).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Corner {
    FrontRight,
    FrontLeft,
    BackRight,
    BackLeft,
}

impl Corner {
    pub(crate) fn is_front(self) -> bool {
        matches!(self, Self::FrontRight | Self::FrontLeft)
    }

    pub(crate) fn is_right(self) -> bool {
        matches!(self, Self::FrontRight | Self::BackRight)
    }

    /// The diagonal trot phase: `FRONT_RIGHT` with `BACK_LEFT`, `FRONT_LEFT` with `BACK_RIGHT`.
    pub(crate) fn phase(self) -> f32 {
        if self.is_front() == self.is_right() {
            0.0
        } else {
            0.5
        }
    }

    /// True when this corner is on the leading side of the hull for a walk along `walk_forward`.
    ///
    /// `walk_forward` is the world direction times the hull's forward sign, so it is positive when
    /// the walk is toward the hull's front whatever way the bow points in world x.
    pub(crate) fn leads(self, walk_forward: f32) -> bool {
        if walk_forward >= 0.0 {
            self.is_front()
        } else {
            !self.is_front()
        }
    }

    /// A short name for the log lines.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::FrontRight => "front-right",
            Self::FrontLeft => "front-left",
            Self::BackRight => "back-right",
            Self::BackLeft => "back-left",
        }
    }
}

/// `VideoTask_RenderEditorScene`, right after `CALL Editor_DrawShipInfoOverlay`: the RIP-relative
/// `MOV RCX, [0x143a13950]` that follows the `MOV DL,1` (`0x140303fb9`).
pub(crate) const SITE: usize = 0x1_4030_3fbb;
pub(crate) const STOLEN: [u8; 7] = [0x48, 0x8b, 0x0d, 0x8e, 0xf9, 0x70, 0x03];
pub(crate) const CONTINUATION: usize = 0x1_4030_3fc2;
/// What the stolen load reads (`MOV RCX, [0x143a13950]`); the trampoline rebuilds it as an
/// absolute load, because a RIP-relative displacement cannot be replayed at another address.
const STOLEN_SOURCE: usize = 0x1_43a1_3950;

/// `0` outside the shipyard editor.
const EDITOR_ACTIVE: usize = 0x1_403e_f368;
/// The part in the editor's cursor, null when nothing is held.
const HELD_PART: usize = 0x1_403c_0d88;

/// `Body.m_logic`.
const BODY_LOGIC: usize = 0x3c4;
/// `Body.m_logic_i1`, the serialized int that holds the designation.
const BODY_DESIGNATION: usize = 0x3e4;
/// `Body.m_position.x`, local to the part's master; only used for the log line.
const BODY_POSITION: usize = 0x128;

/// The vanilla landing-gear logic id.
const LEG_LOGIC: i32 = 400;

/// The designation names, indexed by the stored step.
///
/// Step 0 is a leg with no designation; steps 1..=8 are the eight corners and segments.
pub(crate) const DESIGNATIONS: [&str; 9] = [
    "none",
    "THIGH_FRONT_RIGHT",
    "THIGH_FRONT_LEFT",
    "THIGH_BACK_RIGHT",
    "THIGH_BACK_LEFT",
    "CALF_FRONT_RIGHT",
    "CALF_FRONT_LEFT",
    "CALF_BACK_RIGHT",
    "CALF_BACK_LEFT",
];

/// The last frame's physical key state, so only a new press cycles.
static KEY_WAS_DOWN: AtomicBool = AtomicBool::new(false);
/// The configured key, resolved once.
static KEY_CODE: OnceLock<u16> = OnceLock::new();

/// `Font_SetupByName(name, scale, blend, colour) -> font`.
const FONT_SETUP: usize = 0x1_401a_8710;
/// `displayLableRotation_(font, x, y, alignment, text, 0, 0, 0.0, 0.0)`.
const DRAW_LABEL: usize = 0x1_4016_eb40;

/// A small monospace pixel font from the game's own list, the one qol's readout uses.
const READOUT_FONT: &[u8] = b"fixed_16\0";
/// Opaque white (`0xAARRGGBB`).
const READOUT_COLOUR: u32 = 0xffff_ffff;
/// Normal alpha blending (`BLEND_DEFAULT`).
const READOUT_BLEND: i32 = 2;
/// The editor draws in a 1920x1080 frame; the bottom-left corner is free.
const READOUT_X: f32 = 24.0;
const READOUT_Y: f32 = 1020.0;
/// `0` = left-aligned.
const READOUT_ALIGNMENT: u32 = 0;
/// The game's text code breaks the line at `@`, so the name sits under the label.
const READOUT_PREFIX: &[u8] = b"DESIGNATION:@";

type SetupFont = unsafe extern "C" fn(*const c_char, f32, i32, u32) -> usize;
type DrawLabel =
    unsafe extern "C" fn(usize, f32, f32, u32, *const u8, usize, usize, f32, f32) -> i32;

/// Trampoline at [`SITE`]: poll the key and draw the readout, then replay the stolen load.
pub(crate) fn trampoline() -> Trampoline {
    let mut trampoline = Trampoline::new();

    // The site is mid-function, where the game's own frame keeps RSP 16-byte aligned.
    trampoline.preserved_call(on_editor_frame as *const (), &[], &[], ReturnType::None);

    // The stolen load is RIP-relative, so it cannot be replayed at the trampoline's address; rebuild
    // it as an absolute load. R11 is caller-saved and dead after the preceding call.
    trampoline.bytes(&[0x49, 0xbb]); // MOV R11, imm64
    trampoline.bytes(&(STOLEN_SOURCE as u64).to_le_bytes());
    trampoline.bytes(&[0x49, 0x8b, 0x0b]); // MOV RCX, [R11]

    trampoline.relative_jump(CONTINUATION);
    trampoline
}

/// Hook at [`SITE`]: one key poll and one readout per editor frame.
unsafe extern "C" fn on_editor_frame() {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let Some(config) = snapshot() else {
            return;
        };

        // Track the key on every editor frame, even without a leg held, so picking a leg while the
        // key is already down is not a press.
        let code =
            *KEY_CODE.get_or_init(|| config::parse_key(&config.designation_key).unwrap_or(0));
        let down = code != 0 && key_down(code);
        let was = KEY_WAS_DOWN.swap(down, Ordering::Relaxed);

        let Some(part) = held_leg() else {
            return;
        };

        if down && !was && game_has_focus() {
            // SAFETY: the editor keeps the held body live on the game thread.
            unsafe { cycle(part) };
        }

        draw_readout(part);
    }));
}

/// The editor's held part when it is a leg, else `None`.
fn held_leg() -> Option<usize> {
    if !mem::readable(EDITOR_ACTIVE, 1) || unsafe { mem::read::<u8>(EDITOR_ACTIVE) } == 0 {
        return None;
    }
    if !mem::readable(HELD_PART, 8) {
        return None;
    }

    // SAFETY: the global was just proved readable; it holds the held `Body*` or null.
    let part = unsafe { mem::read::<usize>(HELD_PART) };
    if part == 0
        || !mem::readable(part + BODY_LOGIC, 4)
        || !mem::readable(part + BODY_DESIGNATION, 4)
    {
        return None;
    }

    // SAFETY: the logic field was just proved readable.
    let logic = unsafe { mem::read::<i32>(part + BODY_LOGIC) };
    (logic == LEG_LOGIC).then_some(part)
}

/// Draws `DESIGNATION: <name>` in the bottom-left corner of the editor.
fn draw_readout(part: usize) {
    // SAFETY: `held_leg` proved the field readable.
    let step = unsafe { mem::read::<i32>(part + BODY_DESIGNATION) };

    let mut text = [0u8; 64];
    let mut length = 0;
    for byte in READOUT_PREFIX
        .iter()
        .chain(designation_name(step).as_bytes())
    {
        text[length] = *byte;
        length += 1;
    }
    text[length] = 0;

    // SAFETY: both are the game's own text helpers, called with the arguments its editor labels use.
    unsafe {
        let setup: SetupFont = std::mem::transmute(FONT_SETUP);
        let font = setup(
            READOUT_FONT.as_ptr() as *const c_char,
            1.0,
            READOUT_BLEND,
            READOUT_COLOUR,
        );
        if font == 0 {
            return;
        }
        let draw: DrawLabel = std::mem::transmute(DRAW_LABEL);
        draw(
            font,
            READOUT_X,
            READOUT_Y,
            READOUT_ALIGNMENT,
            text.as_ptr(),
            0,
            0,
            0.0,
            0.0,
        );
    }
}

/// Advances the held leg part's designation by one step.
unsafe fn cycle(part: usize) {
    if !mem::readable(part + BODY_LOGIC, 4) || !mem::readable(part + BODY_DESIGNATION, 4) {
        return;
    }

    // SAFETY: both fields were just proved readable.
    let logic = unsafe { mem::read::<i32>(part + BODY_LOGIC) };
    if logic != LEG_LOGIC {
        return;
    }

    // SAFETY: the designation field was just proved readable.
    let current = unsafe { mem::read::<i32>(part + BODY_DESIGNATION) };
    let next = next_designation(current);

    // SAFETY: the field was proved writable by the same check.
    unsafe { mem::write_u32(part + BODY_DESIGNATION, next) };

    let (x, y) = position(part);
    log::info!(
        "hf_walkers: designation {} -> {} at ({x:.1}, {y:.1})",
        designation_name(current),
        DESIGNATIONS[next as usize]
    );
}

/// The next designation step: `0..=8`, wrapping from the last back to none.
///
/// A stored value outside the table (a hand-edited file) is treated as no designation.
pub(crate) fn next_designation(current: i32) -> u32 {
    let current = u32::try_from(current).unwrap_or(0);
    let current = if current as usize >= DESIGNATIONS.len() {
        0
    } else {
        current
    };
    (current + 1) % DESIGNATIONS.len() as u32
}

/// The stored step's display name.
pub(crate) fn designation_name(step: i32) -> &'static str {
    let step = usize::try_from(step).unwrap_or(usize::MAX);
    DESIGNATIONS.get(step).copied().unwrap_or("none")
}

/// The eight designations in cycle order, which is also the stored order (`1..=8`).
const ROLES: [(Segment, Corner); 8] = [
    (Segment::Thigh, Corner::FrontRight),
    (Segment::Thigh, Corner::FrontLeft),
    (Segment::Thigh, Corner::BackRight),
    (Segment::Thigh, Corner::BackLeft),
    (Segment::Calf, Corner::FrontRight),
    (Segment::Calf, Corner::FrontLeft),
    (Segment::Calf, Corner::BackRight),
    (Segment::Calf, Corner::BackLeft),
];

/// The stored step for a segment and corner (`1..=8`), the write side of the table.
pub(crate) fn step_of(segment: Segment, corner: Corner) -> i32 {
    ROLES
        .iter()
        .position(|role| *role == (segment, corner))
        .map_or(0, |index| index as i32 + 1)
}

/// Splits a stored step into its segment and corner, or `None` for "no designation".
pub(crate) fn parse(step: i32) -> Option<(Segment, Corner)> {
    let index = usize::try_from(step).ok()?.checked_sub(1)?;
    ROLES.get(index).copied()
}

/// Reads a leg part's designation from `Body.m_logic_i1`.
///
/// A part that is not readable, or whose stored value is outside the table, has no designation.
pub(crate) fn of(part: usize) -> Option<(Segment, Corner)> {
    if part == 0 || !mem::readable(part + BODY_DESIGNATION, 4) {
        return None;
    }

    // SAFETY: the field was just proved readable.
    let step = unsafe { mem::read::<i32>(part + BODY_DESIGNATION) };
    parse(step)
}

/// The part's local position for the log line, or `(NaN, NaN)`.
fn position(part: usize) -> (f32, f32) {
    if !mem::readable(part + BODY_POSITION, 8) {
        return (f32::NAN, f32::NAN);
    }
    // SAFETY: the two floats were just proved readable.
    unsafe {
        (
            mem::read_f32(part + BODY_POSITION),
            mem::read_f32(part + BODY_POSITION + 4),
        )
    }
}

fn key_down(code: u16) -> bool {
    // SAFETY: a plain OS key-state query with no pointers.
    (unsafe { GetAsyncKeyState(i32::from(code)) } as u16) & 0x8000 != 0
}

/// True when the game's window has the keyboard focus, so a key typed into another program is
/// ignored.
fn game_has_focus() -> bool {
    let mut process = 0u32;
    // SAFETY: both calls only query the foreground window and its owning process.
    let thread = unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut process) };
    thread != 0 && process == unsafe { GetCurrentProcessId() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_body_fields_are_the_1163_ones() {
        assert_eq!(BODY_LOGIC, 0x3c4, "Body.m_logic");
        assert_eq!(BODY_DESIGNATION, 0x3e4, "Body.m_logic_i1");
    }

    #[test]
    fn the_site_is_the_load_after_the_editor_overlay_call() {
        assert_eq!(SITE, 0x140303fbb);
        assert_eq!(CONTINUATION, SITE + STOLEN.len());
        // MOV RCX, [0x143a13950]
        assert_eq!(STOLEN, [0x48, 0x8b, 0x0d, 0x8e, 0xf9, 0x70, 0x03]);
        // The RIP-relative displacement resolves to the rebuilt global.
        assert_eq!(
            CONTINUATION as u64 + 0x0370_f98e,
            STOLEN_SOURCE as u64,
            "the stolen load reads STOLEN_SOURCE"
        );
    }

    #[test]
    fn the_trampoline_rebuilds_the_rip_relative_load_without_stack_padding() {
        let base = 0x1_5000_0000_usize;
        let code = trampoline().build(base).unwrap();

        // A mid-function site is already 16-byte aligned.
        assert_ne!(&code[0..4], &[0x48, 0x83, 0xec, 0x08]);

        let hook = on_editor_frame as *const () as usize;
        assert!(code.windows(8).any(|window| window == hook.to_le_bytes()));

        // MOV R11, imm64 ; MOV RCX, [R11]
        let mut rebuilt = vec![0x49, 0xbb];
        rebuilt.extend_from_slice(&(STOLEN_SOURCE as u64).to_le_bytes());
        rebuilt.extend_from_slice(&[0x49, 0x8b, 0x0b]);
        assert!(code.windows(rebuilt.len()).any(|window| window == rebuilt));

        // The stolen bytes are not replayed verbatim.
        assert!(!code.windows(STOLEN.len()).any(|window| window == STOLEN));

        assert_eq!(code[code.len() - 5], 0xe9, "ends with the jump back");
    }

    #[test]
    fn the_readout_text_fits_its_buffer_and_breaks_the_line() {
        // `@` is the game's line break, so the name sits under the label and the line stays narrow.
        assert_eq!(READOUT_PREFIX, b"DESIGNATION:@");

        let longest = DESIGNATIONS
            .iter()
            .map(|name| READOUT_PREFIX.len() + name.len())
            .max()
            .unwrap();
        assert!(longest < 64, "the stack buffer holds the longest line");
    }

    #[test]
    fn the_cycle_runs_through_the_eight_corners_and_back_to_none() {
        let mut step = 0;
        let mut seen = vec![designation_name(step)];

        for _ in 0..DESIGNATIONS.len() {
            step = next_designation(step) as i32;
            seen.push(designation_name(step));
        }
        assert_eq!(step, 0, "nine presses come back to none");

        assert_eq!(
            seen,
            vec![
                "none",
                "THIGH_FRONT_RIGHT",
                "THIGH_FRONT_LEFT",
                "THIGH_BACK_RIGHT",
                "THIGH_BACK_LEFT",
                "CALF_FRONT_RIGHT",
                "CALF_FRONT_LEFT",
                "CALF_BACK_RIGHT",
                "CALF_BACK_LEFT",
                "none",
            ]
        );
    }

    #[test]
    fn a_stored_value_outside_the_table_reads_as_none() {
        // A hand-edited out-of-range int is "no designation", so the next press starts the table.
        assert_eq!(next_designation(-1), 1);
        assert_eq!(next_designation(9), 1);
        assert_eq!(next_designation(1000), 1);
        assert_eq!(next_designation(0), 1);
        assert_eq!(next_designation(8), 0);
        assert_eq!(designation_name(-1), "none");
        assert_eq!(designation_name(9), "none");
        assert_eq!(designation_name(3), "THIGH_BACK_RIGHT");
    }

    #[test]
    fn every_step_parses_and_writes_back() {
        for step in 1..=8 {
            let (segment, corner) = parse(step).expect("a step in the table parses");
            assert_eq!(step_of(segment, corner), step);
            assert!(!designation_name(step).is_empty());
        }
        assert_eq!(parse(0), None, "no designation");
        assert_eq!(parse(9), None, "out of the table");
        assert_eq!(parse(-3), None, "hand-edited");
    }

    #[test]
    fn the_diagonal_pairs_share_a_phase() {
        // Front-right with back-left, front-left with back-right.
        assert_eq!(Corner::FrontRight.phase(), 0.0);
        assert_eq!(Corner::BackLeft.phase(), 0.0);
        assert_eq!(Corner::FrontLeft.phase(), 0.5);
        assert_eq!(Corner::BackRight.phase(), 0.5);
    }

    #[test]
    fn the_leading_corner_follows_the_walk_direction() {
        // Forward: the front is leading. Backward: the back is leading.
        assert!(Corner::FrontRight.leads(1.0));
        assert!(Corner::FrontLeft.leads(1.0));
        assert!(!Corner::BackRight.leads(1.0));
        assert!(!Corner::BackLeft.leads(1.0));

        assert!(!Corner::FrontRight.leads(-1.0));
        assert!(Corner::BackRight.leads(-1.0));
        assert!(Corner::BackLeft.leads(-1.0));
    }
}
