//! The virtual microphone for the noise filter on Windows. Windows only accepts drivers signed
//! through Microsoft, so this uses VB-CABLE by VB-Audio: the unchanged package lies next to the
//! app, its setup runs without a window of its own, and only when the user asks for it.
//! https://vb-audio.com/Services/licensing.htm allows this; their name stays in the device name.
use crate::engine::{Cable, State, lock};
use crate::i18n::tr;
use crate::{filter, platform};
use std::path::{Path, PathBuf};
use std::time::Duration;

const PACKAGE: &str = "VBCABLE_Driver_Pack46";
const SUM: &str = "bc44e8974191a5a2427d6c979e2dab08dbb09925f3f435dfa2f0ba3e45b6eb90";
/// How the package is called next to the app
pub const FILE: &str = "VB-CABLE.zip";
const SETUP: &str = "VBCABLE_Setup_x64.exe";
const SPEAKER_NAME: &str = "OpenGameBar Filter";

/// While this is held, others can read the file but not change or replace it.
fn hold(file: &Path) -> Result<std::fs::File, String> {
    let mut options = std::fs::File::options();
    options.read(true);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 1); // FILE_SHARE_READ
    options.open(file).map_err(|e| e.to_string())
}

/// Copies the package from next to the app, or loads it from its maker if it is missing there.
fn package(folder: &Path) -> Result<PathBuf, String> {
    let file = folder.join(FILE);
    let shipped = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join(FILE))).filter(|p| p.is_file());
    if shipped.is_some_and(|from| std::fs::copy(from, &file).is_ok() && crate::update::sha256(&file).as_deref() == Some(SUM)) {
        return Ok(file);
    }
    crate::update::fetch(&format!("https://download.vb-audio.com/Download_CABLE/{PACKAGE}.zip"), &file)?;
    Ok(file)
}

fn run(folder: &Path) -> Result<(), String> {
    let file = package(folder)?;
    let _package = hold(&file)?;
    if crate::update::sha256(&file).as_deref() != Some(SUM) {
        return Err(tr("The file is not the one I know. Please use the website", "Die Datei ist nicht die, die ich kenne. Bitte nimm die Website").into());
    }
    crate::update::unpack(&file, folder)?;
    let setup = folder.join(SETUP);
    let _setup = hold(&setup)?;
    if !platform::run_as_admin(&setup, "-i -h") {
        return Err(tr("The driver was not installed", "Der Treiber wurde nicht installiert").into());
    }
    // Windows needs a moment until the new devices are there
    if !(0..60).any(|_| wait(filter::virtual_microphone().is_some())) {
        return Err(tr("The driver is installed. Restart the PC once so that Windows finds it", "Der Treiber ist installiert. Starte den PC einmal neu, damit Windows ihn findet").into());
    }
    let _ = platform::name_cable(filter::OUTPUT_NAME, SPEAKER_NAME); // only looks nicer
    Ok(())
}

fn wait(done: bool) -> bool {
    if !done {
        std::thread::sleep(Duration::from_millis(250));
    }
    done
}

/// Installs the driver without a window; Windows asks once for permission. Takes a few seconds.
pub fn install() -> Result<(), String> {
    if !cfg!(windows) {
        return Err("only needed on Windows".into());
    }
    if filter::virtual_microphone().is_some() {
        let _ = platform::name_cable(filter::OUTPUT_NAME, SPEAKER_NAME);
        return Ok(());
    }
    // a new folder with a name nobody can prepare, because the setup runs as administrator
    let folder = std::env::temp_dir().join(format!("opengamebar-cable-{}", crate::config::random_token()));
    std::fs::create_dir(&folder).map_err(|e| e.to_string())?;
    let result = run(&folder);
    let _ = std::fs::remove_dir_all(&folder);
    result
}

/// Removes the driver with everything its setup left behind.
pub fn remove() -> Result<(), String> {
    let setup = PathBuf::from(std::env::var_os("ProgramFiles").unwrap_or_default()).join("VB/CABLE").join(SETUP);
    if !setup.is_file() {
        return Err(tr("The driver is not installed", "Der Treiber ist nicht installiert").into());
    }
    if platform::run_as_admin(&setup, "-u -h") { Ok(()) } else { Err(tr("The driver was not removed", "Der Treiber wurde nicht entfernt").into()) }
}

/// In the background; the state tells how it goes. The caller may hold the lock.
pub fn start(state: &State, install_it: bool) {
    let state = state.clone();
    std::thread::spawn(move || {
        platform::init_thread();
        lock(&state).live.cable = Cable::Working;
        let result = if install_it { install() } else { remove() };
        let s = &mut *lock(&state);
        s.live.cable = match result {
            Ok(()) => {
                s.config.cable_by_us = install_it;
                Cable::Idle
            }
            Err(error) => Cable::Failed(error),
        };
    });
}

#[cfg(test)]
mod tests {
    #[test]
    #[cfg(windows)]
    fn a_checked_file_cannot_be_swapped() {
        let file = std::env::temp_dir().join(format!("ogb-hold-{}", std::process::id()));
        std::fs::write(&file, "checked").unwrap();
        let held = super::hold(&file).unwrap();
        assert!(std::fs::write(&file, "other").is_err() && std::fs::remove_file(&file).is_err());
        assert!(std::fs::rename(&file, file.with_extension("x")).is_err());
        assert!(crate::update::sha256(&file).is_some(), "but it can be read");
        drop(held);
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn the_app_ships_the_package_it_knows() {
        let script = include_str!("../packaging/cable.ps1");
        assert!(script.contains(&format!("$package = '{}'", super::PACKAGE)) && script.contains(&format!("$sum = '{}'", super::SUM)));
        assert!(script.contains(super::FILE) && include_str!("../packaging/windows.iss").contains(super::FILE));
        assert!(crate::update::FILES.contains(&super::FILE));
    }
}
