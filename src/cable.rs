//! Sets up VB-CABLE for the noise filter on Windows: loads the package of its maker, checks that it
//! is exactly the known one and opens their setup. Only when the user presses the button.
use crate::engine::{Cable, State, lock};
use crate::i18n::tr;

const PACKAGE: &str = "VBCABLE_Driver_Pack46";
const SUM: &str = "bc44e8974191a5a2427d6c979e2dab08dbb09925f3f435dfa2f0ba3e45b6eb90";

fn run() -> Result<(), String> {
    let folder = std::env::temp_dir().join(format!("opengamebar-cable-{}", std::process::id()));
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let file = folder.join(format!("{PACKAGE}.zip"));
    crate::update::fetch(&format!("https://download.vb-audio.com/Download_CABLE/{PACKAGE}.zip"), &file)?;
    if crate::update::sha256(&file).as_deref() != Some(SUM) {
        let _ = std::fs::remove_file(&file);
        return Err(tr("The file is not the one I know. Please use the website", "Die Datei ist nicht die, die ich kenne. Bitte nimm die Website").into());
    }
    crate::update::unpack(&file, &folder)?;
    if crate::platform::run_as_admin(&folder.join("VBCABLE_Setup_x64.exe")) {
        Ok(())
    } else {
        Err(tr("The setup was not started", "Die Installation wurde nicht gestartet").into())
    }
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
    fn app_and_installer_use_the_same_package() {
        let script = include_str!("../packaging/windows.ps1");
        assert!(script.contains(&format!("$package = '{}'", super::PACKAGE)) && script.contains(&format!("$sum = '{}'", super::SUM)));
    }
}
