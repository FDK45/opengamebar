//! The Xbox Game Bar that comes with Windows. OpenGameBar leaves it alone unless the user turns it off
//! in the settings. That sets the same switches as the Windows settings, for this user alone, and how
//! they were is remembered.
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

/// None on other systems
pub fn is_on() -> Option<bool> {
    cfg!(windows).then(|| !off(platform::user_switches(&SWITCHES)))
}

pub fn set(on: bool, saved: &mut Saved) -> Result<(), String> {
    let now = platform::user_switches(&SWITCHES);
    if on {
        platform::set_user_switches(&SWITCHES, turn_on(now, saved))?;
        saved.clear();
    } else {
        let (values, before) = turn_off(now, saved);
        platform::set_user_switches(&SWITCHES, values)?;
        *saved = before;
    }
    Ok(())
}

/// Before OpenGameBar is removed: as it was, if OpenGameBar has turned it off
pub fn give_back(saved: &mut Saved) -> Result<(), String> {
    if saved.is_empty() { Ok(()) } else { set(true, saved) }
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
}
