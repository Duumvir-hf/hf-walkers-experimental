//! Input bindings, read from the game's own `Config.ini`.
//!
//! The game writes the file itself, so a rebound key is followed without a config key of its own.
//! Only the plain `binding=` lines are read: `bindingMapmode=` and `bindingOther=` are the same
//! actions for the other input modes, and the battle uses the plain group.
//!
//! The map's speed-up key is the `boost` action; the battle walk uses the two lateral movement
//! actions. `GetAsyncKeyState` is polled once per frame on the game thread, exactly like the game's
//! own input task.

use std::sync::OnceLock;

use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;

/// The action `SetDefaultKeyBindings` gives the boost key (`0x1006`), which is also the map's
/// "speed up time" key.
pub(crate) const SPEED_UP_ACTION: u32 = 0x1006;
/// The battle controls' left / right movement actions.
pub(crate) const WALK_LEFT_ACTION: u32 = 0x1002;
pub(crate) const WALK_RIGHT_ACTION: u32 = 0x1003;
/// Their keys when `Config.ini` has no `binding=` line: `VK_SHIFT`, `VK_A`, `VK_D`.
pub(crate) const DEFAULT_SPEED_UP: i32 = 0x10;
pub(crate) const DEFAULT_WALK_LEFT: i32 = 0x41;
pub(crate) const DEFAULT_WALK_RIGHT: i32 = 0x44;

/// The game's own settings file, next to the executable.
const CONFIG_INI: &str = "Config.ini";

/// The file's text, read once; a missing file leaves every action on its default.
static TEXT: OnceLock<Option<String>> = OnceLock::new();

static SPEED_UP: OnceLock<i32> = OnceLock::new();
static WALK_LEFT: OnceLock<i32> = OnceLock::new();
static WALK_RIGHT: OnceLock<i32> = OnceLock::new();

/// The key code bound to the map's speed-up action.
pub(crate) fn speed_up_key() -> i32 {
    *SPEED_UP.get_or_init(|| {
        let key = key_for(SPEED_UP_ACTION, DEFAULT_SPEED_UP);
        log::info!("hf_walkers: map speed-up key {key:#x} (the boost binding, {CONFIG_INI})");
        key
    })
}

/// The key code bound to walking left in battle.
pub(crate) fn walk_left_key() -> i32 {
    *WALK_LEFT.get_or_init(|| {
        let key = key_for(WALK_LEFT_ACTION, DEFAULT_WALK_LEFT);
        log::info!("hf_walkers: battle walk left key {key:#x} ({CONFIG_INI})");
        key
    })
}

/// The key code bound to walking right in battle.
pub(crate) fn walk_right_key() -> i32 {
    *WALK_RIGHT.get_or_init(|| {
        let key = key_for(WALK_RIGHT_ACTION, DEFAULT_WALK_RIGHT);
        log::info!("hf_walkers: battle walk right key {key:#x} ({CONFIG_INI})");
        key
    })
}

/// True while `key` is down.
pub(crate) fn held(key: i32) -> bool {
    if key <= 0 {
        return false;
    }
    // SAFETY: a plain OS query with no pointers, polled once per frame on the game thread.
    (unsafe { GetAsyncKeyState(key) } as u16) & 0x8000 != 0
}

/// `-1` while the left key is held, `+1` for the right key, and `0` when neither (or both).
pub(crate) fn walk_direction() -> i32 {
    let right = i32::from(held(walk_right_key()));
    let left = i32::from(held(walk_left_key()));
    right - left
}

/// The key code a `Config.ini` text gives `action`, like `binding=4102|16`.
fn key_for(action: u32, default: i32) -> i32 {
    TEXT.get_or_init(|| std::fs::read_to_string(CONFIG_INI).ok())
        .as_deref()
        .and_then(|text| parse_binding_key(text, action))
        .unwrap_or(default)
}

/// The key code a `Config.ini` text gives `action`.
///
/// Only `binding=` lines count; the other binding groups belong to other input modes.
fn parse_binding_key(text: &str, action: u32) -> Option<i32> {
    let text = text.trim_start_matches('\u{feff}');
    for line in text.lines() {
        let line = line.trim();
        let Some((name, rest)) = line.split_once('=') else {
            continue;
        };
        if name != "binding" {
            continue;
        }
        let Some((bound_action, key)) = rest.split_once('|') else {
            continue;
        };
        if bound_action.trim().parse::<u32>().ok() == Some(action) {
            return key.trim().parse::<i32>().ok();
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_speed_up_key_is_read_from_the_boost_binding() {
        let config =
            "{\nCORE_FRAMERATE=100\nbinding=4096|87\nbinding=4102|16\nbindingMapmode=4102|17\n}\n";
        assert_eq!(parse_binding_key(config, SPEED_UP_ACTION), Some(16));

        let rebound = "binding=4102|88\n";
        assert_eq!(parse_binding_key(rebound, SPEED_UP_ACTION), Some(88));

        assert_eq!(
            parse_binding_key("binding=4096|87\n", SPEED_UP_ACTION),
            None
        );
        assert_eq!(parse_binding_key("", SPEED_UP_ACTION), None);
    }

    #[test]
    fn the_walk_keys_are_the_lateral_bindings() {
        // Vanilla: A is 4098 (0x1002) and D is 4099 (0x1003).
        let config = "binding=4098|65\nbinding=4099|68\nbindingMapmode=4098|81\n";
        assert_eq!(parse_binding_key(config, WALK_LEFT_ACTION), Some(65));
        assert_eq!(parse_binding_key(config, WALK_RIGHT_ACTION), Some(68));
        assert_eq!(WALK_LEFT_ACTION, 4098);
        assert_eq!(WALK_RIGHT_ACTION, 4099);
    }

    #[test]
    fn the_other_binding_groups_are_not_read() {
        let config = "bindingMapmode=4098|81\nbindingOther=4098|82\n";
        assert_eq!(parse_binding_key(config, WALK_LEFT_ACTION), None);
    }

    #[test]
    fn only_the_plain_binding_group_counts() {
        assert_eq!(SPEED_UP_ACTION, 0x1006, "TITLE_CTRL_BOOST / RL_BOOST");
        assert_eq!(DEFAULT_SPEED_UP, 0x10, "VK_SHIFT");
        assert_eq!(DEFAULT_WALK_LEFT, 0x41, "VK_A");
        assert_eq!(DEFAULT_WALK_RIGHT, 0x44, "VK_D");
    }
}
