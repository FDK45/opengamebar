//! Sets up VB-CABLE for the noise filter on Windows: loads the package of its maker, checks that it
//! is exactly the known one and opens their setup. Only when the user presses the button.
use crate::engine::{Cable, State, lock};
use crate::i18n::tr;
use std::{fs::File, path::Path};

const PACKAGE: &str = "VBCABLE_Driver_Pack46";
const SUM: &str = "bc44e8974191a5a2427d6c979e2dab08dbb09925f3f435dfa2f0ba3e45b6eb90";

fn run() -> Result<(), String> {
    // a new folder with a name nobody can prepare, because the setup runs as administrator
    let folder = std::env::temp_dir().join(format!("opengamebar-cable-{}", crate::config::random_token()));
    std::fs::create_dir(&folder).map_err(|e| e.to_string())?;
    let result = start(&folder);
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&folder);
    }
    result
}

/// While this is held, others can read the file but not change or replace it.
fn hold(file: &Path) -> Result<File, String> {
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 1); // FILE_SHARE_READ
    options.open(file).map_err(|e| e.to_string())
}

fn start(folder: &Path) -> Result<(), String> {
    let file = folder.join(format!("{PACKAGE}.zip"));
    crate::update::fetch(&format!("https://download.vb-audio.com/Download_CABLE/{PACKAGE}.zip"), &file)?;
    let _package = hold(&file)?;
    if crate::update::sha256(&file).as_deref() != Some(SUM) {
        return Err(tr("The file is not the one I know. Please use the website", "Die Datei ist nicht die, die ich kenne. Bitte nimm die Website").into());
    }
    crate::update::unpack(&file, folder)?;
    let setup = folder.join("VBCABLE_Setup_x64.exe");
    let _setup = hold(&setup)?;
    if crate::platform::run_as_admin(&setup) { Ok(()) } else { Err(tr("The setup was not started", "Die Installation wurde nicht gestartet").into()) }
}

/// In the background; the state tells how it goes. The caller may hold the lock.
pub fn install(state: &State) {
    let state = state.clone();
    std::thread::spawn(move || {
        lock(&state).live.cable = Cable::Loading;
        let result = run();
        lock(&state).live.cable = match result {
            Ok(()) => Cable::Started,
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
    fn app_and_installer_use_the_same_package() {
        let script = include_str!("../packaging/windows.ps1");
        assert!(script.contains(&format!("$package = '{}'", super::PACKAGE)) && script.contains(&format!("$sum = '{}'", super::SUM)));
    }
}
