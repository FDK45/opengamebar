//! Things a player forgets about: how long the session already is, and batteries that run empty.
use crate::i18n::tr;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

/// After this long without a game a new session begins
const PAUSE: Duration = Duration::from_secs(10 * 60);

/// How long the user has been playing, breaks for the desktop not counted
#[derive(Default)]
pub struct PlayTime {
    pub played: Duration,
    last: Option<Instant>,
    told: u32,
    due: Option<Instant>,
}

impl PlayTime {
    pub fn update(&mut self, now: Instant, in_game: bool) {
        let gone = self.last.map_or(Duration::MAX, |last| now.saturating_duration_since(last));
        if gone > PAUSE {
            *self = PlayTime::default();
        }
        if in_game {
            // a longer gap means another program was in front, or the computer slept
            if gone < Duration::from_secs(5) {
                self.played += gone;
            }
            self.last = Some(now);
        }
    }

    /// Time for a reminder? Every `minutes` once, and not in the middle of a round unless that lasts long.
    pub fn remind(&mut self, now: Instant, minutes: u32, busy: bool) -> bool {
        let times = (self.played.as_secs() / 60) as u32 / minutes.max(1);
        if minutes == 0 || times <= self.told {
            // changed in the settings meanwhile
            self.told = self.told.min(times);
            self.due = None;
            return false;
        }
        let since = *self.due.get_or_insert(now);
        if busy && now.duration_since(since) < PAUSE {
            return false;
        }
        self.told = times;
        self.due = None;
        true
    }
}

pub fn duration(time: Duration) -> String {
    let minutes = time.as_secs() / 60;
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Battery {
    pub name: String,
    /// None: the device only tells roughly
    pub percent: Option<u8>,
    /// The device itself says that it is weak
    pub weak: bool,
    pub charging: bool,
}

/// Reports every weak battery once, and again only after it was charged
#[derive(Default)]
pub struct Batteries(BTreeSet<String>);

impl Batteries {
    pub fn update(&mut self, all: &[Battery], limit: u8) -> Vec<String> {
        let mut news = Vec::new();
        for battery in all {
            let weak = battery.percent.map_or(battery.weak, |p| p <= limit);
            // a reading that wavers around the limit is no news
            let fine = battery.charging || battery.percent.map_or(!battery.weak, |p| p > limit.saturating_add(5));
            if fine {
                self.0.remove(&battery.name);
            } else if weak && limit > 0 && self.0.insert(battery.name.clone()) {
                let level = battery.percent.map(|p| format!(" ({p} %)")).unwrap_or_default();
                news.push(format!("{}: {}{level}", battery.name, tr("battery is low", "Akku ist schwach")));
            }
        }
        news
    }
}

/// Programs that send or record the screen. OpenGameBar only looks whether one is running.
pub const STREAMING: [&str; 9] = ["obs64", "obs32", "obs", "streamlabs obs", "streamlabs desktop", "xsplit.core", "twitchstudio", "tiktok live studio", "prismlivestudio"];

#[cfg(test)]
mod tests {
    use super::*;

    fn play(time: &mut PlayTime, from: Instant, seconds: u64) -> Instant {
        (0..=seconds).for_each(|s| time.update(from + Duration::from_secs(s), true));
        from + Duration::from_secs(seconds)
    }

    #[test]
    fn a_short_break_does_not_count_and_a_long_one_starts_again() {
        let mut time = PlayTime::default();
        let now = play(&mut time, Instant::now(), 600);
        assert_eq!(time.played.as_secs(), 600);
        let now = play(&mut time, now + Duration::from_secs(120), 60);
        assert_eq!(time.played.as_secs(), 660, "two minutes on the desktop are left out");
        time.update(now + PAUSE + Duration::from_secs(1), false);
        assert_eq!(time.played.as_secs(), 0);
    }

    #[test]
    fn the_reminder_comes_once_and_waits_for_the_end_of_the_round() {
        let mut time = PlayTime::default();
        let mut now = play(&mut time, Instant::now(), 59 * 60);
        assert!(!time.remind(now, 60, false));
        now = play(&mut time, now, 60);
        assert!(!time.remind(now, 0, false), "switched off");
        assert!(!time.remind(now, 60, true), "in the middle of a round");
        assert!(time.remind(now, 60, false) && !time.remind(now, 60, false));
        now = play(&mut time, now, 60 * 60);
        assert!(!time.remind(now, 60, true));
        assert!(time.remind(now + PAUSE, 60, true), "nobody waits forever");
    }

    #[test]
    fn durations_are_short() {
        assert_eq!([59, 60 * 45, 3600, 4800].map(|s| duration(Duration::from_secs(s))), ["0 min", "45 min", "1 h", "1 h 20 min"]);
    }

    #[test]
    fn a_weak_battery_is_told_once() {
        crate::i18n::set("en");
        let pad = |percent, charging| [Battery { name: "Pad".into(), percent: Some(percent), charging, ..Default::default() }];
        let mut all = Batteries::default();
        assert!(all.update(&pad(16, false), 15).is_empty());
        assert_eq!(all.update(&pad(15, false), 15), ["Pad: battery is low (15 %)"]);
        assert!(all.update(&pad(16, false), 15).is_empty() && all.update(&pad(14, false), 15).is_empty());
        assert!(all.update(&pad(14, true), 15).is_empty());
        assert_eq!(all.update(&pad(14, false), 15).len(), 1, "charged in between, weak again");
        let rough = [Battery { name: "Controller".into(), weak: true, ..Default::default() }];
        assert_eq!(all.update(&rough, 15), ["Controller: battery is low"]);
        assert!(Batteries::default().update(&rough, 0).is_empty(), "switched off");
    }
}
