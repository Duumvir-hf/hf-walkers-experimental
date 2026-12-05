//! The sound a walker fleet plays when it is given an order.
//!
//! A fleet's map audio is the game's own: `UpdateStrategicFleet` drives the ambient turbine loop and
//! the engine loop every frame from the fleet's altitude and its `+0x460` fuel-burn byte, and its
//! takeoff branch plays `engine_ignit_int` followed by `env_horn`.
//!
//! The mod stops that branch from running for walkers (see `patches.rs`), so the ignition has to be
//! played here instead, and `walkers.json` decides which sample it is.
//!
//! `playSFXSound_(channel, soundName, owner, volume, pitch, fadeVolume, pitchScale, loop, falloffBand,
//! param10, persistent, pan, param13)` is called exactly as vanilla calls it for the ignition:
//! channel `12`, the world node as the owner, no volume or pitch pointers and no loop.
//!
//! The walk cycle (`walk_cycle_sound`) is a second, repeating one-shot on the same call, played while
//! the fleet is actually moving. Its delay follows the map throttle (`fleet + 0x464`) and halves while
//! the map's speed-up key is held, so the steps keep step with the walk instead of the wall clock.

use std::{
    collections::HashMap,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{Mutex, OnceLock},
};

use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;

use crate::{config::Config, mem, snapshot};

/// `playSFXSound_` in the sound layer.
const PLAY_SFX: usize = 0x1_402e_30e0;
/// Its first eight bytes, checked before the first call so a wrong build is reported, not called.
const PLAY_SFX_ENTRY: [u8; 8] = [0x48, 0x8b, 0xc4, 0x48, 0x89, 0x58, 0x08, 0x48];
/// The global the game passes as the owner for world sounds (`Level_m_world`).
const WORLD_NODE: usize = 0x1_47fc_6f88;
/// The channel vanilla uses for the fleet ignition.
const CHANNEL: i32 = 12;
/// The shortest gap between two start sounds for the same fleet, in game seconds.
const MIN_INTERVAL: f32 = 1.0;
/// The action `SetDefaultKeyBindings` gives the boost key (`0x1006`), which is also the map's
/// "speed up time" key.
const BOOST_BINDING: u32 = 0x1006;
/// Its key when `Config.ini` has no `binding=` line for it: `VK_SHIFT`.
const DEFAULT_BOOST_KEY: i32 = 0x10;
/// The game's own settings file, next to the executable.
const CONFIG_INI: &str = "Config.ini";
/// How much the delay shrinks while the speed-up key is held (the map runs twice as fast).
const SPEED_UP_FACTOR: f32 = 2.0;

/// `float playSFXSound_(int, char *, void *, float, float, float *, float *, char, int, char, char,
/// float, char)`.
type PlaySfx = unsafe extern "C" fn(
    i32,
    *const std::ffi::c_char,
    usize,
    f32,
    f32,
    *const f32,
    *const f32,
    u8,
    i32,
    u8,
    u8,
    f32,
    u8,
) -> f32;

/// When each fleet last played its start sound.
static LAST_START: Mutex<Option<HashMap<usize, f32>>> = Mutex::new(None);

/// The configured walking loop, leaked once so the game can keep the pointer.
static WALK_NAME: OnceLock<usize> = OnceLock::new();

/// The configured walk-cycle sample, leaked once so every step reuses one C string.
static CYCLE_NAME: OnceLock<usize> = OnceLock::new();

/// When a fleet that is walking plays its next cycle sound.
static CYCLE: Mutex<Option<HashMap<usize, Cycle>>> = Mutex::new(None);

/// The key code bound to the map's speed-up action, read from `Config.ini` once.
static BOOST_KEY: OnceLock<i32> = OnceLock::new();

/// One fleet's walk-cycle schedule.
struct Cycle {
    /// Simulation time of the next step.
    next: f64,
    /// Whether the last frame counted as walking, so a start is logged once.
    walking: bool,
}

/// Hook at [`crate::patches::AMBIENT_SITE`]: the sample a fleet's ambient loop plays.
///
/// Every fleet's map loop is `turbine_01`; a walker fleet of the player's gets `walk_sound` instead,
/// so the walking loop reuses the game's own record, channel, volume ramp and pitch.
/// Everything else, and every failure path, returns the vanilla name, because the trampoline always
/// writes `RDX` and must therefore always be handed a valid pointer.
pub(crate) unsafe extern "C" fn ambient_name() -> usize {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(config) = snapshot() else {
            return crate::patches::TURBINE_NAME;
        };

        let fleet = crate::patches::player_fleet();
        if fleet == 0 || !crate::patches::fleet_kind(config, fleet).may_walk() {
            return crate::patches::TURBINE_NAME;
        }

        let name = walk_name(config);
        if name == 0 {
            return crate::patches::TURBINE_NAME;
        }
        name
    }))
    .unwrap_or(crate::patches::TURBINE_NAME)
}

/// The configured walking loop as a leaked C string, or `0` when it is not usable.
fn walk_name(config: &'static Config) -> usize {
    *WALK_NAME.get_or_init(|| leak_name(&config.walk_sound))
}

/// Leaks `name` as a C string the game can keep; an empty or interior-NUL name is `0`.
fn leak_name(name: &str) -> usize {
    let name = name.trim();
    if name.is_empty() {
        return 0;
    }

    match std::ffi::CString::new(name) {
        // The game keeps the pointer for the lifetime of the loop, so the `CString` is leaked and the
        // pointer handed over is its own buffer, not the box.
        Ok(name) => Box::leak(Box::new(name)).as_ptr() as usize,
        Err(_) => 0,
    }
}

/// Plays the configured start sound for a walker fleet, at most once a second per fleet.
pub(crate) fn fleet_started(config: &'static Config, fleet: usize) {
    let name = config.start_sound.trim();
    if name.is_empty() || !(config.start_sound_volume > 0.0) {
        return;
    }

    let now = mem::clock();
    let mut guard = LAST_START.lock().unwrap_or_else(|error| error.into_inner());
    let cache = guard.get_or_insert_with(HashMap::new);
    if let (Some(now), Some(last)) = (now, cache.get(&fleet)) {
        if now - last < MIN_INTERVAL {
            return;
        }
    }
    if cache.len() > 1024 {
        cache.clear();
    }
    cache.insert(fleet, now.unwrap_or(0.0));
    drop(guard);

    let Ok(name) = std::ffi::CString::new(name) else {
        return;
    };
    let Some(played) = play_one_shot(name.as_ptr() as usize, config.start_sound_volume) else {
        return;
    };

    if config.verbose_logging {
        log::info!(
            "hf_walkers: fleet {fleet:#x} ordered to walk, start sound {:?} -> {played:.1}",
            config.start_sound
        );
    }
}

/// Plays one world sound with vanilla's own argument list for a one-shot.
///
/// Returns the game's own return value, or `None` when the call is not safe to make (a wrong build, an
/// unreadable world node).
fn play_one_shot(name: usize, volume: f32) -> Option<f32> {
    if name == 0 || !entry_matches() || !mem::readable(WORLD_NODE, 8) {
        return None;
    }
    // SAFETY: the global was just proved readable; it holds the world node pointer.
    let owner = unsafe { mem::read::<usize>(WORLD_NODE) };
    if owner == 0 {
        return None;
    }

    // SAFETY: the address is the game's own `playSFXSound_`, called with vanilla's arguments for a
    // one-shot world sound.
    let play: PlaySfx = unsafe { std::mem::transmute(PLAY_SFX) };
    // SAFETY: the name is NUL-terminated and outlives the call, and a null volume or pitch pointer
    // is what the game's own ignition call passes.
    Some(unsafe {
        play(
            CHANNEL,
            name as *const std::ffi::c_char,
            owner,
            volume,
            1.0,
            std::ptr::null(),
            std::ptr::null(),
            0,
            0,
            0,
            0,
            0.0,
            0,
        )
    })
}

/// The configured walk cycle as a leaked C string, or `0` when it is not usable.
fn cycle_name(config: &'static Config) -> usize {
    *CYCLE_NAME.get_or_init(|| leak_name(&config.walk_cycle_sound))
}

/// Keeps the walk cycle running while the fleet walks: one step every
/// `walk_cycle_seconds / (throttle x speed factor)`.
///
/// Called once per frame from the ambient **pitch** hook, which runs every frame for the player's own
/// fleet.
/// The delay is counted from the moment the step is played, so a sample longer than the delay simply
/// overlaps the next one.
/// A fleet that is parked keeps its next step pushed forward, so a restart waits a full delay again;
/// an empty cycle name, a fleet with no throttle or an unreadable fleet drop the schedule entirely.
pub(crate) fn cycle_tick(config: &'static Config, fleet: usize) {
    let name = cycle_name(config);
    if name == 0 || !(config.walk_cycle_volume > 0.0) {
        forget_cycle(fleet);
        return;
    }

    let Some((_position, throttle)) = crate::patches::fleet_walk_state(fleet) else {
        forget_cycle(fleet);
        return;
    };
    let Some(now) = mem::game_clock() else {
        return;
    };
    if !(throttle > 0.0) {
        forget_cycle(fleet);
        return;
    }

    let interval = f64::from(cycle_interval(
        config.walk_cycle_seconds,
        throttle,
        config.walk_cycle_min_throttle,
        speed_up_factor(),
    ));
    let walking = crate::motion::moving(fleet);

    let mut guard = CYCLE.lock().unwrap_or_else(|error| error.into_inner());
    let cache = guard.get_or_insert_with(HashMap::new);
    if cache.len() > 1024 {
        cache.clear();
    }

    let cycle = cache.entry(fleet).or_insert_with(|| Cycle {
        // The first step comes one full delay after the walk starts, not on the starting frame.
        next: now + interval,
        walking: false,
    });

    // A clock that jumped back (a new campaign, a battle hand-over) restarts the schedule.
    if now < cycle.next - 60.0 {
        cycle.next = now + interval;
        cycle.walking = walking;
        return;
    }

    let started = walking && !cycle.walking;
    cycle.walking = walking;
    if !walking {
        // Parked: keep pushing the next step away, so a restart waits a full delay again.
        cycle.next = now + interval;
        return;
    }

    if started && config.verbose_logging {
        log::info!(
            "hf_walkers: fleet {fleet:#x} walking, cycle {:?} every {interval:.2} s at throttle \
             {throttle:.2}",
            config.walk_cycle_sound
        );
    }

    if now >= cycle.next {
        cycle.next = now + interval;
        drop(guard);
        let _ = play_one_shot(name, config.walk_cycle_volume);
    }
}

/// Drops a fleet's schedule, so the next walk starts with a fresh first delay.
fn forget_cycle(fleet: usize) {
    let mut guard = CYCLE.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(cache) = guard.as_mut() {
        cache.remove(&fleet);
    }
}

/// The delay between two cycle sounds: shorter with the throttle and while the map is sped up.
///
/// `min_throttle` keeps the divisor away from zero, so a fleet that crawls repeats slowly instead of
/// never; the shipped `1.0 s` base and `0.01` clamp make the longest delay 100 s.
fn cycle_interval(base: f32, throttle: f32, min_throttle: f32, speed_up: f32) -> f32 {
    base / (throttle.max(min_throttle) * speed_up.max(1.0))
}

/// `SPEED_UP_FACTOR` while the map's speed-up key is held, `1.0` otherwise.
fn speed_up_factor() -> f32 {
    if boost_held() {
        SPEED_UP_FACTOR
    } else {
        1.0
    }
}

/// True while the key bound to the map's speed-up action is down.
pub(crate) fn boost_held() -> bool {
    let key = speed_up_key();
    if key <= 0 {
        return false;
    }
    // SAFETY: a plain OS query with no pointers, polled once per frame on the game thread.
    (unsafe { GetAsyncKeyState(key) } as u16) & 0x8000 != 0
}

/// The key code bound to the map's speed-up action, read from `Config.ini` once.
pub(crate) fn speed_up_key() -> i32 {
    *BOOST_KEY.get_or_init(|| {
        let key = std::fs::read_to_string(CONFIG_INI)
            .ok()
            .and_then(|text| parse_boost_key(&text))
            .unwrap_or(DEFAULT_BOOST_KEY);
        log::info!("hf_walkers: map speed-up key {key:#x} (the boost binding, {CONFIG_INI})");
        key
    })
}

/// The key code a `Config.ini` text gives action [`BOOST_BINDING`], like `binding=4102|16`.
///
/// The game writes the file itself, so a rebound key is followed without a config key of its own.
fn parse_boost_key(text: &str) -> Option<i32> {
    let text = text.trim_start_matches('\u{feff}');
    for line in text.lines() {
        let line = line.trim();
        let Some((name, rest)) = line.split_once('=') else {
            continue;
        };
        if !name.starts_with("binding") {
            continue;
        }
        let Some((action, key)) = rest.split_once('|') else {
            continue;
        };
        if action.trim().parse::<u32>().ok() == Some(BOOST_BINDING) {
            return key.trim().parse::<i32>().ok();
        }
    }

    None
}

/// True when `playSFXSound_` still starts with the bytes this mod was written against.
///
/// Checked once; a mismatch is logged once and the start sound is skipped, so a wrong game build only
/// costs the sound and never a call into an unknown function.
fn entry_matches() -> bool {
    use std::sync::OnceLock;

    static MATCHES: OnceLock<bool> = OnceLock::new();

    *MATCHES.get_or_init(|| {
        if !mem::readable(PLAY_SFX, PLAY_SFX_ENTRY.len()) {
            log::warn!("hf_walkers: playSFXSound_ at {PLAY_SFX:#x} is not readable; no start sound");
            return false;
        }

        // SAFETY: the bytes were just proved readable.
        let entry: [u8; 8] = unsafe { mem::read(PLAY_SFX) };
        if entry != PLAY_SFX_ENTRY {
            log::warn!(
                "hf_walkers: playSFXSound_ starts with {entry:02x?}, not {PLAY_SFX_ENTRY:02x?}; no start sound"
            );
            return false;
        }

        true
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_channel_is_the_vanilla_ignition_one() {
        // `playSFXSound_(0xc, "engine_ignit_int", ...)` in the fleet takeoff branch.
        assert_eq!(CHANNEL, 0xc);
    }

    #[test]
    fn the_default_sound_is_the_vanilla_ignition() {
        assert_eq!(Config::default().start_sound, "engine_ignit_int");
    }

    #[test]
    fn the_default_walking_loop_is_the_gear_loop() {
        assert_eq!(Config::default().walk_sound, "gear_loop");
    }

    #[test]
    fn an_empty_walking_loop_keeps_the_vanilla_turbine() {
        assert_eq!(leak_name(""), 0, "nothing configured means no swap");
        assert_eq!(leak_name("   "), 0, "blank means no swap");
    }

    #[test]
    fn a_configured_walking_loop_is_handed_over_as_a_c_string() {
        let pointer = leak_name(" gear_loop ");
        assert_ne!(pointer, 0);

        // SAFETY: the pointer is the leaked `CString` `leak_name` just made.
        let text = unsafe { std::ffi::CStr::from_ptr(pointer as *const std::ffi::c_char) };
        assert_eq!(text.to_str().unwrap(), "gear_loop");
    }

    #[test]
    fn the_cycle_waits_longer_the_slower_the_fleet_walks() {
        let base = 1.0;
        let floor = 0.01;

        assert_eq!(cycle_interval(base, 1.0, floor, 1.0), 1.0, "full throttle");
        assert_eq!(cycle_interval(base, 0.5, floor, 1.0), 2.0, "half throttle");
        assert_eq!(
            cycle_interval(base, 0.0, floor, 1.0),
            100.0,
            "the 0.01 clamp turns the stop into 100 s"
        );
        assert_eq!(
            cycle_interval(base, 0.001, floor, 1.0),
            100.0,
            "anything below the clamp is the clamp"
        );
    }

    #[test]
    fn the_cycle_halves_while_the_map_is_sped_up() {
        let base = 1.0;
        let floor = 0.01;

        assert_eq!(cycle_interval(base, 1.0, floor, 2.0), 0.5);
        assert_eq!(cycle_interval(base, 0.5, floor, 2.0), 1.0);
        assert_eq!(
            cycle_interval(base, 0.0, floor, 2.0),
            50.0,
            "the clamp still bounds the sped-up delay"
        );
        assert_eq!(
            cycle_interval(base, 1.0, floor, 0.5),
            1.0,
            "nothing slows the gait below 1x"
        );
    }

    #[test]
    fn the_speed_up_key_is_read_from_the_boost_binding() {
        let config =
            "{\nCORE_FRAMERATE=100\nbinding=4096|87\nbinding=4102|16\nbindingMapmode=4102|17\n}\n";
        assert_eq!(parse_boost_key(config), Some(16));

        let rebound = "binding=4102|88\n";
        assert_eq!(parse_boost_key(rebound), Some(88));

        assert_eq!(parse_boost_key("binding=4096|87\n"), None);
        assert_eq!(parse_boost_key(""), None);
    }

    #[test]
    fn the_boost_binding_is_the_vanilla_shift_action() {
        assert_eq!(BOOST_BINDING, 0x1006, "TITLE_CTRL_BOOST / RL_BOOST");
        assert_eq!(DEFAULT_BOOST_KEY, 0x10, "VK_SHIFT");
    }
}
