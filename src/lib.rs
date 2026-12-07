//! HighFleet Steam 1.163 вЂ” **walker legs drive strategic-map speed**.
//!
//! Leg parts listed in `Modloader/config/walkers.json` contribute their `m_mdl_thrust_map` to the
//! ship's map thrust, so the game derives a walker's speed with its own formula
//! (`50 * sqrt(TWR - 1)` m/s, TWR from map thrust over mass).
//! A leg rule can name a dependency part such as `MDL_WALKER_GYRO`; without it the leg walks slower
//! and/or burns more fuel.
//!
//! The engine evidence and the exact hook are in `docs/DESIGN.md`.
//! The player-facing description and the data recipe are in `README.md`.
//!
//! In battle a walker is a ground unit: its spawn is put down on the terrain with the legs already
//! deployed (`src/battle.rs`), and it does not fly (it has no engine parts).

highfleet_mod_api::export_logger!();

mod battle;
mod config;
mod designation;
mod gait;
mod legs;
mod mem;
mod motion;
mod overlay;
mod patches;
mod sound;
mod sweep;
mod terrain;
mod walk;
mod warning;

use std::sync::{
    atomic::{AtomicBool, Ordering},
    OnceLock,
};

use patchy::PatchSession;

const IMAGE_BASE: usize = 0x1_4000_0000;
const _: () = assert!(IMAGE_BASE == 0x140000000);

/// A generous upper bound on the packed image (the unpacked 1.163 executable is under 8 MB).
const IMAGE_SPAN: usize = 0x80_0000;

/// True when `address` points inside the game's own image.
///
/// Used to reject a vtable or a function pointer that came from freed heap memory before it is
/// called.
pub(crate) fn in_image(address: usize) -> bool {
    (IMAGE_BASE..IMAGE_BASE + IMAGE_SPAN).contains(&address)
}

/// The validated config, leaked once so the hook can reach it without a lock.
static SNAPSHOT: OnceLock<&'static config::Config> = OnceLock::new();
static INSTALLED: AtomicBool = AtomicBool::new(false);

pub(crate) fn snapshot() -> Option<&'static config::Config> {
    SNAPSHOT.get().copied()
}

unsafe fn install() -> Result<(), String> {
    let mut session = PatchSession::new();
    // SAFETY: the site is the mass load in `Creature_CalculateStats`, pinned to the Steam 1.163 build.
    match unsafe {
        session.detour_trampoline(
            patches::SITE,
            patches::STOLEN.len(),
            patches::stats_trampoline(),
        )
    } {
        Ok(_) => log::info!(
            "hf_walkers: leg stats hooked at {:#x} (resumes at {:#x})",
            patches::SITE,
            patches::CONTINUATION
        ),
        Err(error) => return Err(format!("leg stats hook not prepared: {error}")),
    }

    // The one fleet hook: a walker never wants altitude, whatever asked it to climb.
    // SAFETY: the site is the altitude-need load in `UpdateStrategicFleet`.
    match unsafe {
        session.detour_trampoline(
            patches::HOLD_SITE,
            patches::HOLD_STOLEN.len(),
            patches::hold_trampoline(),
        )
    } {
        Ok(_) => log::info!(
            "hf_walkers: fleet altitude need hooked at {:#x} (resumes at {:#x})",
            patches::HOLD_SITE,
            patches::HOLD_CONTINUATION
        ),
        Err(error) => return Err(format!("altitude need hook not prepared: {error}")),
    }

    // A walker's ambient map loop is the configured sample instead of the vanilla turbine.
    // SAFETY: the site is the ambient-loop name load in `UpdateStrategicFleet`.
    match unsafe {
        session.detour_trampoline(
            patches::AMBIENT_SITE,
            patches::AMBIENT_STOLEN.len(),
            patches::ambient_trampoline(),
        )
    } {
        Ok(_) => log::info!(
            "hf_walkers: ambient loop name hooked at {:#x} (resumes at {:#x})",
            patches::AMBIENT_SITE,
            patches::AMBIENT_CONTINUATION
        ),
        Err(error) => log::warn!("hf_walkers: ambient loop hook not prepared: {error}"),
    }

    // A mixed fleet gets a visual warning drawn over its marker, nothing else.
    // SAFETY: the site is the entry of the map label pass.
    match unsafe {
        session.detour_trampoline(warning::SITE, warning::STOLEN.len(), warning::trampoline())
    } {
        Ok(_) => log::info!(
            "hf_walkers: mixed-fleet warning drawn at {:#x} (resumes at {:#x})",
            warning::SITE,
            warning::CONTINUATION
        ),
        Err(error) => log::warn!("hf_walkers: mixed-fleet warning not installed: {error}"),
    }
    // Vanilla pins a grounded fleet's ambient loop at pitch 0.1; a walker's loop plays as configured.
    // SAFETY: the site is the ambient pitch store in `UpdateStrategicFleet`.
    match unsafe {
        session.detour_trampoline(
            patches::PITCH_SITE,
            patches::PITCH_STOLEN.len(),
            patches::pitch_trampoline(),
        )
    } {
        Ok(_) => log::info!(
            "hf_walkers: ambient pitch hooked at {:#x} (resumes at {:#x})",
            patches::PITCH_SITE,
            patches::PITCH_CONTINUATION
        ),
        Err(error) => log::error!("hf_walkers: ambient pitch hook not prepared: {error}"),
    }

    // The loop's base volume: vanilla's 40.0, scaled for a walker.
    // SAFETY: the site is the base-volume setup of the ambient-loop call.
    match unsafe {
        session.detour_trampoline(
            patches::VOLUME_SITE,
            patches::VOLUME_STOLEN.len(),
            patches::volume_trampoline(),
        )
    } {
        Ok(_) => log::info!(
            "hf_walkers: ambient volume hooked at {:#x} (resumes at {:#x})",
            patches::VOLUME_SITE,
            patches::VOLUME_CONTINUATION
        ),
        Err(error) => log::error!("hf_walkers: ambient volume hook not prepared: {error}"),
    }

    // SAFETY: the site is the travel-speed store in `Escadra_RecalculateAggregateStats`.
    match unsafe {
        session.detour_trampoline(
            patches::SPEED_SITE,
            patches::SPEED_STOLEN.len(),
            patches::speed_trampoline(),
        )
    } {
        Ok(_) => log::info!(
            "hf_walkers: walk speed hooked at {:#x} (resumes at {:#x})",
            patches::SPEED_SITE,
            patches::SPEED_CONTINUATION
        ),
        Err(error) => return Err(format!("walk speed hook not prepared: {error}")),
    }

    // A landed fleet also skips the movement block; walkers must not.
    // SAFETY: the site is the altitude gate in `UpdateStrategicFleet`.
    match unsafe {
        session.detour_trampoline(
            patches::GATE_SITE,
            patches::GATE_STOLEN.len(),
            patches::gate_trampoline(),
        )
    } {
        Ok(_) => log::info!(
            "hf_walkers: landed movement gate hooked at {:#x}",
            patches::GATE_SITE
        ),
        Err(error) => log::warn!("hf_walkers: movement gate hook not prepared: {error}"),
    }

    // A walking fleet burns fuel like a flying one; vanilla only burns for a fleet that is in the air.
    // SAFETY: the site is the grounded fuel gate in `UpdateStrategicFleet`.
    match unsafe {
        session.detour_trampoline(
            patches::FUEL_SITE,
            patches::FUEL_STOLEN.len(),
            patches::fuel_trampoline(),
        )
    } {
        Ok(_) => log::info!(
            "hf_walkers: walker fuel burn hooked at {:#x} (burn path {:#x})",
            patches::FUEL_SITE,
            patches::FUEL_BURN
        ),
        Err(error) => log::error!("hf_walkers: walker fuel burn not installed: {error}"),
    }

    // A walker that a battle spawner places is put on the ground with its gear deployed.
    // SAFETY: the site is the gear-state store at the end of `ShipLink_SnapAllBodies`.
    match unsafe {
        session.detour_trampoline(battle::SITE, battle::STOLEN.len(), battle::trampoline())
    } {
        Ok(_) => log::info!(
            "hf_walkers: battle ground spawn hooked at {:#x} (resumes at {:#x})",
            battle::SITE,
            battle::CONTINUATION
        ),
        Err(error) => log::error!("hf_walkers: battle ground spawn not installed: {error}"),
    }

    // The editor designation cycle: the key on a held leg part sets its front/back and near/far.
    // SAFETY: the site is the entry of the editor overlay that runs once per editor frame.
    match unsafe {
        session.detour_trampoline(
            designation::SITE,
            designation::STOLEN.len(),
            designation::trampoline(),
        )
    } {
        Ok(_) => log::info!(
            "hf_walkers: designation key hooked at {:#x} (resumes at {:#x})",
            designation::SITE,
            designation::CONTINUATION
        ),
        Err(error) => log::warn!("hf_walkers: designation cycle not installed: {error}"),
    }

    // Phase 4: the trot or the single-leg probe, whichever the config asks for.
    if snapshot().is_some_and(|config| config.lift_probe.enabled || config.gait.enabled) {
        // SAFETY: the site is the argument save just before `b2World_Step`.
        match unsafe {
            session.detour_trampoline(gait::SITE, gait::STOLEN.len(), gait::trampoline())
        } {
            Ok(_) => log::info!(
                "hf_walkers: lift probe hooked at {:#x} (resumes at {:#x})",
                gait::SITE,
                gait::CONTINUATION
            ),
            Err(error) => log::error!("hf_walkers: lift probe not installed: {error}"),
        }
    } else {
        log::info!("hf_walkers: lift probe disabled (lift_probe.enabled is false)");
    }

    // Flat ground for the gait: the scene writes the landscape amplitudes from code, so this has to
    // happen at the generator's entry.
    if snapshot().is_some_and(|config| config.flat_ground) {
        // SAFETY: the site is `generateCityLandscape`'s entry, pinned to the Steam 1.163 build.
        match unsafe {
            session.detour_trampoline(terrain::SITE, terrain::STOLEN.len(), terrain::trampoline())
        } {
            Ok(_) => log::info!(
                "hf_walkers: flat ground hooked at {:#x} (resumes at {:#x})",
                terrain::SITE,
                terrain::CONTINUATION
            ),
            Err(error) => log::warn!("hf_walkers: flat ground not installed: {error}"),
        }
    }

    // The debug overlay: the wish position, the plant and the live foot in the battle world.
    if snapshot().is_some_and(|config| config.gait.enabled && config.gait.draw_targets) {
        // SAFETY: the site is the battle HUD's marker pass entry, pinned to the Steam 1.163 build.
        match unsafe {
            session.detour_trampoline(overlay::SITE, overlay::STOLEN.len(), overlay::trampoline())
        } {
            Ok(_) => log::info!(
                "hf_walkers: target overlay hooked at {:#x} (resumes at {:#x})",
                overlay::SITE,
                overlay::CONTINUATION
            ),
            Err(error) => log::warn!("hf_walkers: target overlay not installed: {error}"),
        }
    }

    // SAFETY: the sites were prepared above; the session installs as one batch.
    match unsafe { session.install_permanently() } {
        Ok(()) => Ok(()),
        Err(error) => Err(format!("not installed: {error}")),
    }
}

#[no_mangle]
unsafe extern "C" fn version(version: *const std::ffi::c_char) -> bool {
    // SAFETY: the loader passes a live NUL-terminated version string (or null).
    let name = if version.is_null() {
        String::new()
    } else {
        unsafe { std::ffi::CStr::from_ptr(version) }
            .to_string_lossy()
            .into_owned()
    };

    log::info!(
        "hf_walkers: the modloader reports version {name:?}; the addresses are the Steam 1.163 ones"
    );
    true
}

#[no_mangle]
unsafe extern "C" fn init() -> bool {
    // SAFETY: a null module name asks for the main module.
    let image_base =
        unsafe { windows_sys::Win32::System::LibraryLoader::GetModuleHandleA(std::ptr::null()) }
            as usize;
    log::info!(
        "hf_walkers v{}: image base {image_base:#x}",
        env!("CARGO_PKG_VERSION")
    );
    if image_base != IMAGE_BASE {
        log::error!(
            "hf_walkers: unexpected image base {image_base:#x} (want {IMAGE_BASE:#x}); not started"
        );
        return false;
    }

    let config = match config::load() {
        Ok(config) => config,
        Err(errors) => {
            for error in &errors {
                log::error!("hf_walkers: config rejected: {error}");
            }
            log::error!(
                "hf_walkers: {} problem(s) in {}; nothing is patched",
                errors.len(),
                config::PATH
            );
            return true;
        }
    };

    if INSTALLED.load(Ordering::Relaxed) {
        return true;
    }

    let leaked = Box::leak(Box::new(config));
    let _ = SNAPSHOT.set(leaked);
    log::info!(
        "hf_walkers: verbose_logging={}, {} walker leg(s) registered",
        leaked.verbose_logging,
        leaked.legs.len()
    );
    for name in leaked.legs.keys() {
        log::info!("hf_walkers: leg {name}");
    }
    if leaked.verbose_logging {
        let _ = sound::speed_up_key();
    }

    match unsafe { install() } {
        Ok(()) => {
            INSTALLED.store(true, Ordering::Relaxed);
            log::info!("hf_walkers: installed; walker legs feed the map thrust sums");
            true
        }
        Err(error) => {
            log::error!("hf_walkers: not installed: {error}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_image_base_is_the_1163_one() {
        assert_eq!(IMAGE_BASE, 0x140000000);
    }
}
