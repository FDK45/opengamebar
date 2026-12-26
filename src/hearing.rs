//! Wer hoert wen? Wer stumm ist, stoert niemanden: Danach richten sich Musik und Overlay.
use crate::config::{Config, app_label, can_mute};
use crate::engine::Live;
use crate::teamspeak::Link;
use std::collections::BTreeMap;

/// Hoert mich gerade jemand, wenn ich rede? `mics`: Programm, hoert zu, stumm.
pub fn heard(mics: &[(String, bool, bool)], teamspeak: &Link, config: &Config, voice_key: bool) -> bool {
    let mic_off = matches!(teamspeak, Link::Online(s) if s.mic_muted);
    mics.iter().any(|(app, active, muted)| {
        // bei Spielen mit Sprechtaste zaehlt die Taste, nicht das offene Mikrofon
        let listens = can_mute(app) && app != "parec" || !voice_key && config.games.contains(app);
        *active && !muted && listens && !(app == "teamspeak" && mic_off)
    })
}

/// Hoere ich dieses Programm gerade?
pub fn audible(app: &str, volume: f32, muted: bool, teamspeak: &Link) -> bool {
    !muted && volume > 0.01 && !(app == "teamspeak" && matches!(teamspeak, Link::Online(s) if s.sound_muted))
}

#[derive(PartialEq, Eq, PartialOrd, Ord, Clone, Copy, Debug)]
pub enum What {
    Mic,
    Sound,
}

/// Etwas wurde gerade stumm oder wieder laut
#[derive(Clone, PartialEq, Debug)]
pub struct Change {
    pub apps: Vec<String>,
    pub what: What,
    pub muted: bool,
}

/// Merkt sich, was stumm ist, und meldet jeden Wechsel einmal.
#[derive(Default)]
pub struct Watch {
    known: BTreeMap<(String, What), bool>,
    /// von OpenGameBar selbst stumm geschaltet
    ours: Vec<String>,
}

impl Watch {
    pub fn update(&mut self, live: &Live) -> Option<Change> {
        let mut now = BTreeMap::new();
        if let Link::Online(s) = &live.teamspeak {
            now.insert((app_label("teamspeak"), What::Mic), s.mic_muted);
            now.insert((app_label("teamspeak"), What::Sound), s.sound_muted);
        }
        if let Some(muted) = live.discord {
            now.insert((app_label("discord"), What::Mic), muted);
        }
        // andere Programme kennt man nur, solange man sie selbst stumm schaltet
        for app in &self.ours {
            now.entry((app.clone(), What::Mic)).or_insert(false);
        }
        now.extend(live.muted_apps.iter().map(|app| ((app.clone(), What::Mic), true)));
        self.ours.clone_from(&live.muted_apps);

        let before = std::mem::replace(&mut self.known, now);
        // zum ersten Mal gesehen ist noch kein Wechsel, ausser wir selbst haben gerade stumm geschaltet
        let was = |key: &(String, What)| before.get(key).copied().or((key.1 == What::Mic && self.ours.contains(&key.0)).then_some(false));
        let changed: Vec<_> = self.known.iter().filter(|(key, muted)| was(key).is_some_and(|w| w != **muted)).collect();
        // das Oeffnen beim Sprechen hat eine eigene Anzeige, sonst blinkte es bei jedem Satz
        let ((_, what), muted) = *changed.iter().find(|((_, what), _)| *what == What::Sound || live.gate.is_none())?;
        let apps = changed.iter().filter(|((_, w), m)| w == what && *m == muted).map(|((app, _), _)| app.clone()).collect();
        Some(Change { apps, what: *what, muted: *muted })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::teamspeak::Status;

    fn teamspeak(mic_muted: bool, sound_muted: bool) -> Link {
        Link::Online(Status { mic_muted, sound_muted, ..Status::default() })
    }

    #[test]
    fn whoever_is_muted_does_not_make_the_music_quieter() {
        let config = Config { games: vec!["cs2".into()], ..Config::default() };
        let mic = |app: &str, active, muted| (app.to_string(), active, muted);
        let open = teamspeak(false, false);
        assert!(heard(&[mic("discord", true, false)], &Link::NoKey, &config, true));
        assert!(!heard(&[mic("discord", true, true)], &Link::NoKey, &config, true), "muted");
        assert!(!heard(&[mic("discord", false, false)], &Link::NoKey, &config, true), "not in a call");
        assert!(heard(&[mic("teamspeak", true, false)], &open, &config, true));
        assert!(!heard(&[mic("teamspeak", true, false)], &teamspeak(true, false), &config, true), "muted inside TeamSpeak");
        assert!(heard(&[mic("discord", true, true), mic("teamspeak", true, false)], &open, &config, true), "one of them still hears me");
        // ein Spiel ohne Sprechtaste hoert immer zu, eines mit Taste nur solange sie unten ist
        assert!(heard(&[mic("cs2", true, false)], &Link::NoKey, &config, false) && !heard(&[mic("cs2", true, false)], &Link::NoKey, &config, true));
        assert!(!heard(&[mic("obs64", true, true), mic("claude", true, false)], &Link::NoKey, &config, true));

        assert!(audible("teamspeak", 0.8, false, &open));
        assert!(!audible("teamspeak", 0.8, false, &teamspeak(false, true)), "sound off inside TeamSpeak");
        assert!(!audible("discord", 0.8, true, &open) && !audible("discord", 0.0, false, &open), "muted or turned down in the mixer");
        assert!(audible("discord", 0.8, false, &teamspeak(false, true)));
    }

    #[test]
    fn every_change_is_told_once() {
        let mut watch = Watch::default();
        let mut live = Live { teamspeak: teamspeak(true, false), ..Live::default() };
        let change = |apps: &[&str], what, muted| Some(Change { apps: apps.iter().map(|a| a.to_string()).collect(), what, muted });
        assert_eq!(watch.update(&live), None, "already muted when we start");
        live.teamspeak = teamspeak(false, false);
        assert_eq!(watch.update(&live), change(&["TeamSpeak"], What::Mic, false));
        assert_eq!(watch.update(&live), None);
        live.teamspeak = teamspeak(false, true);
        assert_eq!(watch.update(&live), change(&["TeamSpeak"], What::Sound, true));
        live.teamspeak = teamspeak(false, false);
        assert_eq!(watch.update(&live), change(&["TeamSpeak"], What::Sound, false));
        // die Sprechtaste im Spiel: beide zusammen, auch ein Programm, von dem man sonst nichts weiss
        live.muted_apps = vec!["Mumble".into(), "TeamSpeak".into()];
        assert_eq!(watch.update(&live), change(&["Mumble", "TeamSpeak"], What::Mic, true));
        live.muted_apps.clear();
        assert_eq!(watch.update(&live), change(&["Mumble", "TeamSpeak"], What::Mic, false));
        assert_eq!(watch.update(&live), None);
        // beim Sprechen geoeffnet: kein Wechsel, den man melden muss
        live.gate = Some(false);
        live.muted_apps = vec!["Mumble".into()];
        assert_eq!(watch.update(&live), None);
        live.gate = Some(true);
        live.muted_apps.clear();
        assert_eq!(watch.update(&live), None);
        live.gate = None;
        // wer auflegt, wird nicht wieder laut
        live.discord = Some(true);
        assert_eq!(watch.update(&live), None);
        live.discord = None;
        live.teamspeak = Link::NoServer;
        assert_eq!(watch.update(&live), None);
    }
}
