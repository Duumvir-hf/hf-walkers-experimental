//! Raw game-memory helpers for the hook sites.

use std::mem::{size_of, MaybeUninit};

use windows_sys::Win32::System::Memory::{
    VirtualQuery, MEMORY_BASIC_INFORMATION, MEM_COMMIT, PAGE_GUARD, PAGE_NOACCESS,
};

/// `Body::m_oid` is an MSVC `std::string`: buffer, length, capacity.
pub(crate) const OID_DATA: usize = 0x190;
pub(crate) const OID_LENGTH: usize = 0x1a0;
pub(crate) const OID_CAPACITY: usize = 0x1a8;

/// Reads `T` from `address`.
pub(crate) unsafe fn read<T: Copy>(address: usize) -> T {
    // SAFETY: every caller proves the range readable first.
    unsafe { (address as *const T).read_unaligned() }
}

/// Reads the `f32` at `address`.
pub(crate) unsafe fn read_f32(address: usize) -> f32 {
    // SAFETY: the caller proved the range readable.
    unsafe { read::<f32>(address) }
}

/// Reads the `f64` at `address`.
pub(crate) unsafe fn read_f64(address: usize) -> f64 {
    // SAFETY: the caller proved the range readable.
    unsafe { read::<f64>(address) }
}

/// Writes `value` to the `f32` at `address`.
pub(crate) unsafe fn write_f32(address: usize, value: f32) {
    // SAFETY: the caller proved the range writable (it belongs to a live Creature).
    unsafe { (address as *mut f32).write_unaligned(value) }
}

/// Writes `value` to the `f64` at `address`.
pub(crate) unsafe fn write_f64(address: usize, value: f64) {
    // SAFETY: the caller proved the range writable.
    unsafe { (address as *mut f64).write_unaligned(value) }
}

/// Writes `value` to the byte at `address`.
pub(crate) unsafe fn write_u8(address: usize, value: u8) {
    // SAFETY: the caller proved the range writable.
    unsafe { (address as *mut u8).write_unaligned(value) }
}

/// Writes `value` to the `u32` at `address`.
pub(crate) unsafe fn write_u32(address: usize, value: u32) {
    // SAFETY: the caller proved the range writable.
    unsafe { (address as *mut u32).write_unaligned(value) }
}

/// True when `size` bytes at `address` sit in a committed, readable, guard-free page.
pub(crate) fn readable(address: usize, size: usize) -> bool {
    if address < 0x1_0000 {
        return false;
    }

    let mut information = MaybeUninit::<MEMORY_BASIC_INFORMATION>::uninit();
    // SAFETY: VirtualQuery only inspects an address; the buffer is sized and aligned for the struct.
    let queried = unsafe {
        VirtualQuery(
            address as *const _,
            information.as_mut_ptr(),
            size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    if queried != size_of::<MEMORY_BASIC_INFORMATION>() {
        return false;
    }

    // SAFETY: VirtualQuery returned a complete structure.
    let information = unsafe { information.assume_init() };
    if information.State != MEM_COMMIT
        || information.Protect == PAGE_NOACCESS
        || information.Protect & PAGE_GUARD != 0
    {
        return false;
    }

    let region_offset = address.saturating_sub(information.BaseAddress as usize);
    size <= information.RegionSize.saturating_sub(region_offset)
}

/// Returns the part's `m_oid` without allocating, or `None` when it cannot be read safely.
pub(crate) fn oid(part: usize) -> Option<&'static str> {
    if !readable(part + OID_DATA, 0x20) {
        return None;
    }

    // SAFETY: the object header was just proved readable.
    let length = unsafe { read::<usize>(part + OID_LENGTH) };
    // SAFETY: the object header was just proved readable.
    let capacity = unsafe { read::<usize>(part + OID_CAPACITY) };
    if length == 0 || length > 0x100 || capacity < length {
        return None;
    }

    let data = if capacity < 0x10 {
        part + OID_DATA
    } else {
        // SAFETY: the object header was just proved readable.
        unsafe { read::<usize>(part + OID_DATA) }
    };
    if !readable(data, length) {
        return None;
    }

    // SAFETY: the length was checked and the bytes are readable.
    let bytes = unsafe { std::slice::from_raw_parts(data as *const u8, length) };
    std::str::from_utf8(bytes).ok()
}

/// The game's simulation clock in seconds (`GameClock` at `0x143a119c0`).
///
/// `!FrameFunc` advances it by `time_related_global_` every frame and adds nothing while the freeze
/// byte is set, so pausing stops it.
/// That is what a gameplay timer must use: the `HGE + 0xd68` application timer is wall-clock time and
/// keeps counting through the pause.
pub(crate) fn game_clock() -> Option<f64> {
    /// The double `GameClock` accumulates the simulation step into.
    const GAME_CLOCK: usize = 0x1_43a1_19c0;

    if !readable(GAME_CLOCK, 8) {
        return None;
    }

    // SAFETY: the global was just proved readable; it holds a double.
    let value = unsafe { read_f64(GAME_CLOCK) };
    value.is_finite().then_some(value)
}

/// The application clock in seconds (`*(HGE + 0xd68)`).
///
/// The HGE system adds its own frame delta every frame, so this is wall-clock time: it keeps running
/// while the game is paused. Only the start-sound cooldown uses it; gameplay timing uses
/// [`game_clock`].
pub(crate) fn clock() -> Option<f32> {
    /// The global that holds the `HGE` interface pointer.
    const HGE: usize = 0x1_43a1_19e0;
    /// `Timer_GetTime` reads the accumulated application time from `HGE + 0xd68`.
    const HGE_TIME: usize = 0xd68;

    if !readable(HGE, 8) {
        return None;
    }

    // SAFETY: the global was just proved readable; it holds the interface pointer.
    let hge = unsafe { read::<usize>(HGE) };
    if hge < 0x1_0000 || !readable(hge + HGE_TIME, 4) {
        return None;
    }

    // SAFETY: the field was just proved readable.
    let value = unsafe { read_f32(hge + HGE_TIME) };
    value.is_finite().then_some(value)
}
