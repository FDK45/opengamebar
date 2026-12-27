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
const SETUP_SUM: &str = "734c35dfa6d98f48782a451633ceb471166ec70d60482fd89a1123d0ee3c4f41";
const SPEAKER_NAME: &str = "OpenGameBar Filter";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Installed {
    /// It was there before, so it is not ours to remove
    Before,
    Now,
    /// Installed, but Windows only shows the devices after a restart
    AfterRestart,
}

/// The sound devices of the system and which of them programs use
#[derive(Default, Debug)]
pub struct Devices {
    /// Playing, then recording; each for system, media and calls
    pub defaults: Vec<Option<String>>,
    pub all: Vec<String>,
}

impl Devices {
    /// Places where a device that did not exist before has pushed the user's own aside
    fn pushed_aside<'a>(&'a self, now: &Devices) -> Vec<(usize, &'a str)> {
        let places = self.defaults.iter().zip(&now.defaults).enumerate();
        places
            .filter_map(|(place, (mine, new))| {
                let (mine, new) = (mine.as_ref()?, new.as_ref()?);
                (!self.all.contains(new) && now.all.contains(mine)).then_some((place, mine.as_str()))
            })
            .collect()
    }

    /// Windows likes to make a new device the default at once. Then nobody hears anything, so
    /// the user's own go back. It can do that a moment late.
    fn put_back(&self) {
        for _ in 0..12 {
            for (place, id) in self.pushed_aside(&platform::sound_devices()) {
                platform::set_default_device(place, id);
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}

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

/// Unpacks the checked package and runs its setup as administrator, without a window.
fn setup(arguments: &str) -> Result<bool, String> {
    // a new folder with a name nobody can prepare
    let folder = std::env::temp_dir().join(format!("opengamebar-cable-{}", crate::config::random_token()));
    std::fs::create_dir(&folder).map_err(|e| e.to_string())?;
    let result = setup_in(&folder, arguments);
    let _ = std::fs::remove_dir_all(&folder);
    result
}

fn setup_in(folder: &Path, arguments: &str) -> Result<bool, String> {
    let unknown = || tr("The file is not the one I know. Please use the website", "Die Datei ist nicht die, die ich kenne. Bitte nimm die Website").to_string();
    let file = package(folder)?;
    let _package = hold(&file)?;
    if crate::update::sha256(&file).as_deref() != Some(SUM) {
        return Err(unknown());
    }
    crate::update::unpack(&file, folder)?;
    let setup = folder.join(SETUP);
    let _setup = hold(&setup)?;
    // checked again while it is held: it could have been replaced since unpacking
    if crate::update::sha256(&setup).as_deref() != Some(SETUP_SUM) {
        return Err(unknown());
    }
    Ok(platform::run_as_admin(&setup, arguments))
}

/// Waits up to 15 seconds until Windows shows the devices, or no longer does.
fn devices(there: bool) -> bool {
    (0..60).any(|_| {
        let done = filter::virtual_microphone().is_some() == there;
        if !done {
            std::thread::sleep(Duration::from_millis(250));
        }
        done
    })
}

/// Only looks nicer, so a refusal does not matter: the app shows the real name everywhere.
pub fn name_devices() {
    let _ = platform::name_cable(filter::OUTPUT_NAME, SPEAKER_NAME);
}

/// Installs the driver without a window; Windows asks once for permission. Takes a few seconds.
pub fn install() -> Result<Installed, String> {
    if !cfg!(windows) {
        return Err("only needed on Windows".into());
    }
    if filter::virtual_microphone().is_some() {
        return Ok(Installed::Before);
    }
    let before = present();
    let mine = platform::sound_devices();
    if !setup("-i -h")? {
        return Err(tr("The driver was not installed", "Der Treiber wurde nicht installiert").into());
    }
    let there = devices(true);
    mine.put_back();
    match (there, before) {
        (true, false) => {}
        (true, true) => return Ok(Installed::Before),
        (false, false) => return Ok(Installed::AfterRestart),
        (false, true) => {
            let text = tr(
                "The driver is there, but Windows does not show it. Restart the PC, or turn on “CABLE Output” in the Windows sound settings",
                "Der Treiber ist da, aber Windows zeigt ihn nicht. Starte den PC neu oder schalte „CABLE Output“ in den Windows-Soundeinstellungen ein",
            );
            return Err(text.into());
        }
    }
    name_devices();
    Ok(Installed::Now)
}

/// Is the driver there, even if its devices are switched off or wait for a restart?
fn present() -> bool {
    let files = std::env::var("ProgramFiles").map(|folder| Path::new(&folder).join("VB/CABLE").join(SETUP));
    filter::virtual_microphone().is_some() || files.is_ok_and(|setup| setup.is_file())
}

/// Removes the driver with everything its setup left behind. False if Windows needs a restart
/// for that. Nothing to do if someone else already removed it.
pub fn remove() -> Result<bool, String> {
    if !cfg!(windows) {
        return Err("only needed on Windows".into());
    }
    if !present() {
        return Ok(true);
    }
    // its own copy under Program Files could not delete itself
    if !setup("-u -h")? {
        return Err(tr("The driver was not removed", "Der Treiber wurde nicht entfernt").into());
    }
    Ok(devices(false))
}

/// On start: whoever removed the driver without us may set up their own later, and that is not ours.
pub fn forget_if_gone(state: &State) {
    let ours = lock(state).config.cable_by_us;
    if ours && !present() {
        lock(state).config.cable_by_us = false;
    }
}

/// In the background; the state tells how it goes. The caller may hold the lock.
pub fn start(state: &State, install_it: bool) {
    let state = state.clone();
    std::thread::spawn(move || {
        platform::init_thread();
        lock(&state).live.cable = Cable::Working;
        let result = if install_it { set_up(&state) } else { take_away(&state) };
        lock(&state).live.cable = result.unwrap_or_else(Cable::Failed);
    });
}

fn set_up(state: &State) -> Result<Cable, String> {
    let before = lock(state).config.cable_by_us;
    // noted first: the setup goes on even if the app is closed meanwhile
    lock(state).config.cable_by_us = before || !present();
    let done = install();
    if matches!(done, Err(_) | Ok(Installed::Before)) {
        lock(state).config.cable_by_us = before;
    }
    Ok(if done? == Installed::AfterRestart { Cable::Restart } else { Cable::Idle })
}

fn take_away(state: &State) -> Result<Cable, String> {
    // Windows only lets go of a device that nobody uses
    let filtered = std::mem::replace(&mut lock(state).config.noise_filter, false);
    for _ in 0..30 {
        if lock(state).live.filter == filter::Status::Off {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    match remove() {
        Ok(gone) => {
            lock(state).config.cable_by_us &= !gone;
            Ok(if gone { Cable::Idle } else { Cable::Restart })
        }
        Err(error) => {
            lock(state).config.noise_filter = filtered;
            Err(error)
        }
    }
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
    fn a_new_device_never_replaces_the_users_own() {
        let devices = |defaults: &[&str], all: &[&str]| super::Devices {
            defaults: defaults.iter().map(|d| (!d.is_empty()).then(|| d.to_string())).collect(),
            all: all.iter().map(|d| d.to_string()).collect(),
        };
        let mine = devices(&["headset", "headset", "chat", "mic"], &["headset", "chat", "mic", "tv"]);
        let all = ["headset", "chat", "mic", "tv", "cable in", "cable out"];
        assert_eq!(mine.pushed_aside(&devices(&["cable in", "cable in", "chat", "cable out"], &all)), [(0, "headset"), (1, "headset"), (3, "mic")]);
        assert!(mine.pushed_aside(&devices(&["headset", "tv", "chat", "mic"], &all)).is_empty(), "chosen by the user meanwhile");
        assert!(mine.pushed_aside(&devices(&["cable in", "cable in", "chat", "mic"], &["chat", "mic", "cable in"])).is_empty(), "unplugged meanwhile");
        assert!(devices(&["", ""], &[]).pushed_aside(&devices(&["cable in", "cable in"], &["cable in"])).is_empty(), "had none before");
    }

    /// Switches the real default device, so only where nobody listens: on the GitHub runner.
    #[test]
    #[ignore]
    #[cfg(windows)]
    fn windows_takes_the_default_device() {
        assert!(std::env::var_os("GITHUB_ACTIONS").is_some(), "not on somebody's computer");
        crate::platform::init_thread();
        let before = crate::platform::sound_devices();
        let first = before.defaults[0].clone().expect("a default device");
        // the third end of the cable was hidden by the setup; here it is the second device
        let spare = crate::platform::show_spare_end(true).expect("the hidden end");
        assert!(!before.all.contains(&spare), "it was not hidden");
        assert!(crate::platform::sound_devices().all.contains(&spare));
        assert!(crate::platform::set_default_device(0, &spare));
        assert_eq!(crate::platform::sound_devices().defaults[0], Some(spare));
        assert!(crate::platform::set_default_device(0, &first));
        assert_eq!(crate::platform::sound_devices().defaults[0], Some(first));
        crate::platform::show_spare_end(false).expect("hides it again");
    }

    #[test]
    fn the_app_ships_the_package_it_knows() {
        let script = include_str!("../packaging/cable.ps1");
        assert!(script.contains(&format!("$package = '{}'", super::PACKAGE)) && script.contains(&format!("$sum = '{}'", super::SUM)));
        assert!(script.contains(super::FILE) && include_str!("../packaging/windows.iss").contains(super::FILE));
        assert!(crate::update::FILES.contains(&super::FILE));
    }
}
