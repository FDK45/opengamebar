//! The Xbox Game Bar that comes with Windows: two bars at once record twice and react to the same
//! controller button. Turned off means the same switches as in the Windows settings, and how they
//! were is remembered. Win+G still opens it then, so it can also be removed. Both only for this
//! user, only when asked, and both can be undone.
use crate::platform;
use std::collections::BTreeMap;

/// Folder in the user's part of the registry, name
pub const SWITCHES: [(&str, &str); 3] = [
    // the controller button opens it
    ("Software\\Microsoft\\GameBar", "UseNexusForGameBarEnabled"),
    // recording, also in the background
    ("Software\\Microsoft\\Windows\\CurrentVersion\\GameDVR", "AppCaptureEnabled"),
    ("System\\GameConfigStore", "GameDVR_Enabled"),
];

const FAMILY: &str = "Microsoft.XboxGamingOverlay_8wekyb3d8bbwe";
/// Windows opens these on Win+G and when a game starts. Without the bar it would ask for an app.
const LINKS: [&str; 3] = ["ms-gamebar", "ms-gamebarservices", "ms-gamingoverlay"];
/// Noted in `Saved` when OpenGameBar has removed it
const REMOVED: &str = "removed";

/// How the switches were before. None: not set, which means on
pub type Saved = BTreeMap<String, Option<u32>>;
type Values = [Option<u32>; 3];

fn off(now: Values) -> bool {
    now.iter().all(|v| *v == Some(0))
}

/// What to write to turn it off, and what to remember for later
fn turn_off(now: Values, saved: &Saved) -> (Values, Saved) {
    let mut saved = saved.clone();
    for ((_, name), value) in SWITCHES.iter().zip(now) {
        if value != Some(0) {
            saved.insert(name.to_string(), value);
        }
    }
    ([Some(0); 3], saved)
}

/// What to write to turn it on. What is no longer off was changed by the user meanwhile and stays.
fn turn_on(now: Values, saved: &Saved) -> Values {
    std::array::from_fn(|i| match saved.get(SWITCHES[i].1) {
        Some(before) if now[i] == Some(0) => *before,
        // it was off before OpenGameBar, so there is nothing to go back to
        None if saved.is_empty() => Some(1),
        _ => now[i],
    })
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    On,
    /// Records nothing and does not react to the controller; Win+G opens it
    Off,
    Removed,
}

/// None on other systems
pub fn state() -> Option<State> {
    cfg!(windows).then(|| match () {
        _ if !platform::package_there(FAMILY) => State::Removed,
        _ if off(platform::user_switches(&SWITCHES)) => State::Off,
        _ => State::On,
    })
}

/// The Ryzen 9 with 3D cache has two kinds of cores, and its driver learns from the bar what a game is.
pub fn needed_by(processor: &str) -> bool {
    processor.contains("Ryzen 9") && processor.contains("X3D")
}

pub fn set(on: bool, saved: &mut Saved) -> Result<(), String> {
    let now = platform::user_switches(&SWITCHES);
    if on {
        platform::set_user_switches(&SWITCHES, turn_on(now, saved))?;
        saved.retain(|name, _| name == REMOVED);
    } else {
        let (values, before) = turn_off(now, saved);
        platform::set_user_switches(&SWITCHES, values)?;
        *saved = before;
    }
    Ok(())
}

/// Takes a few seconds
pub fn remove(saved: &mut Saved) -> Result<(), String> {
    if !cfg!(windows) {
        return Err("only on Windows".into());
    }
    set(false, saved)?;
    platform::silence_links(&LINKS, true)?;
    if let Err(error) = platform::remove_package(FAMILY) {
        let _ = platform::silence_links(&LINKS, false);
        return Err(error);
    }
    saved.insert(REMOVED.into(), Some(1));
    Ok(())
}

/// Back as it was. Windows often still has the files; false: it has to come from the Microsoft Store.
pub fn bring_back(saved: &mut Saved) -> Result<bool, String> {
    platform::silence_links(&LINKS, false)?;
    let there = platform::package_there(FAMILY) || platform::register_package(FAMILY).is_ok();
    saved.remove(REMOVED);
    // what was off before anyway stays off
    if !saved.is_empty() {
        set(true, saved)?;
    }
    Ok(there)
}

/// Before OpenGameBar is removed: as it was, if OpenGameBar has changed it
pub fn give_back(saved: &mut Saved) -> Result<(), String> {
    if saved.contains_key(REMOVED) {
        bring_back(saved)?;
    }
    if saved.is_empty() { Ok(()) } else { set(true, saved) }
}

/// At the start: whoever got the bar from the Store again wants Win+G to open it.
pub fn tidy() {
    if cfg!(windows) && platform::package_there(FAMILY) {
        let _ = platform::silence_links(&LINKS, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comes_back_the_way_it_was() {
        let before = [None, Some(1), Some(0)];
        let (now, saved) = turn_off(before, &Saved::new());
        assert!(off(now) && !off(before));
        assert_eq!(turn_on(now, &saved), before, "what was off before stays off");
        assert_eq!(turn_off(now, &saved), (now, saved.clone()), "twice remembers the first state");
        assert_eq!(turn_on([Some(0), Some(7), Some(1)], &saved), [None, Some(7), Some(1)], "changed by the user meanwhile");
    }

    #[test]
    fn turned_off_by_the_user_it_can_be_turned_on() {
        let (now, saved) = turn_off([Some(0); 3], &Saved::new());
        assert!(saved.is_empty());
        assert_eq!(turn_on(now, &saved), [Some(1); 3]);
        assert_eq!(give_back(&mut Saved::new()), Ok(()), "and removing the app leaves it alone");
    }

    #[test]
    fn only_processors_with_two_kinds_of_cores_need_it() {
        assert!(needed_by("AMD Ryzen 9 7950X3D 16-Core Processor") && needed_by("AMD Ryzen 9 9955HX3D"));
        assert!(!needed_by("AMD Ryzen 7 7800X3D 8-Core Processor") && !needed_by("AMD Ryzen 9 7950X") && !needed_by(""));
    }

    /// Changes the system, so only on the runner: tests/windows-installer.ps1 makes the package
    #[test]
    #[ignore]
    #[cfg(windows)]
    fn windows_removes_a_package() {
        assert!(std::env::var_os("GITHUB_ACTIONS").is_some(), "only on the runner");
        let family = std::env::var("OPENGAMEBAR_TEST_PACKAGE").unwrap();
        platform::init_thread();
        assert!(platform::package_there(&family));
        platform::remove_package(&family).unwrap();
        assert!(!platform::package_there(&family));
        assert_eq!(platform::remove_package(&family), Ok(()), "nothing left to do");
    }
}
