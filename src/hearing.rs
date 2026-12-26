//! Wer hoert wen? Wer stumm ist, stoert niemanden: Danach richten sich Musik und Overlay.
use crate::config::{Config, app_label, can_mute};
use crate::engine::Live;
use crate::teamspeak::Link;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

/// Ist im Gespraech ueberhaupt noch jemand? Nur TeamSpeak sagt das. Bei den anderen gilt man als
/// allein, wenn von dort fuenf Minuten lang gar nichts zu hoeren war.
#[derive(Default)]
pub struct Company(BTreeMap<String, Instant>);

impl Company {
    const QUIET: Duration = Duration::from_secs(300);

    /// `sound`: Von dort kommt etwas, oder man koennte es gar nicht hoeren und weiss es deshalb nicht.
    pub fn notice(&mut self, now: Instant, app: String, sound: bool) {
        let last = self.0.entry(app).or_insert(now);
        if sound {
            *last = now;
        }
    }

    /// `calls`: Programme, mit denen gerade ein Gespraech laeuft. Ein neues Gespraech zaehlt von vorn.
    pub fn alone(&mut self, now: Instant, calls: &BTreeSet<String>) -> BTreeSet<String> {
        self.0.retain(|app, _| calls.contains(app));
        self.0.iter().filter(|(_, last)| now.duration_since(**last) > Self::QUIET).map(|(app, _)| app.clone()).collect()
    }
}

/// Hoert mich gerade jemand, wenn ich rede? `mics`: Programm, hoert zu, stumm. `alone`: Dort ist sonst niemand.
pub fn heard(mics: &[(String, bool, bool)], teamspeak: &Link, config: &Config, voice_key: bool, alone: &BTreeSet<String>) -> bool {
    let nobody = |app: &str| match teamspeak {
        Link::Online(s) if app == "teamspeak" => s.mic_muted || s.alone,
        _ => alone.contains(app),
    };
    mics.iter().any(|(app, active, muted)| {
        // bei Spielen mit Sprechtaste zaehlt die Taste, nicht das offene Mikrofon
        let listens = can_mute(app) && app != "parec" || !voice_key && config.games.contains(app);
        *active && !muted && listens && !nobody(app)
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
        assert!(heard(&[mic("discord", true, false)], &Link::NoKey, &config, true, &BTreeSet::new()));
        assert!(!heard(&[mic("discord", true, true)], &Link::NoKey, &config, true, &BTreeSet::new()), "muted");
        assert!(!heard(&[mic("discord", false, false)], &Link::NoKey, &config, true, &BTreeSet::new()), "not in a call");
        assert!(heard(&[mic("teamspeak", true, false)], &open, &config, true, &BTreeSet::new()));
        assert!(!heard(&[mic("teamspeak", true, false)], &teamspeak(true, false), &config, true, &BTreeSet::new()), "muted inside TeamSpeak");
        assert!(heard(&[mic("discord", true, true), mic("teamspeak", true, false)], &open, &config, true, &BTreeSet::new()), "one of them still hears me");
        // ein Spiel ohne Sprechtaste hoert immer zu, eines mit Taste nur solange sie unten ist
        assert!(
            heard(&[mic("cs2", true, false)], &Link::NoKey, &config, false, &BTreeSet::new()) && !heard(&[mic("cs2", true, false)], &Link::NoKey, &config, true, &BTreeSet::new())
        );
        assert!(!heard(&[mic("obs64", true, true), mic("claude", true, false)], &Link::NoKey, &config, true, &BTreeSet::new()));

        assert!(audible("teamspeak", 0.8, false, &open));
        assert!(!audible("teamspeak", 0.8, false, &teamspeak(false, true)), "sound off inside TeamSpeak");
        assert!(!audible("discord", 0.8, true, &open) && !audible("discord", 0.0, false, &open), "muted or turned down in the mixer");
        assert!(audible("discord", 0.8, false, &teamspeak(false, true)));
    }

    #[test]
    fn talking_alone_disturbs_nobody() {
        let config = Config::default();
        let mics = |app: &str| [(app.to_string(), true, false)];
        let nobody = |app: &str| BTreeSet::from([app.to_string()]);
        let room = |alone| Link::Online(Status { alone, ..Status::default() });
        assert!(!heard(&mics("teamspeak"), &room(true), &config, true, &BTreeSet::new()), "alone in the channel");
        assert!(heard(&mics("teamspeak"), &room(false), &config, true, &nobody("teamspeak")), "TeamSpeak knows better than the silence");
        assert!(!heard(&mics("discord"), &room(false), &config, true, &nobody("discord")));
        assert!(heard(&mics("discord"), &Link::NoKey, &config, true, &BTreeSet::new()));
    }

    #[test]
    fn five_silent_minutes_mean_alone() {
        let (mut company, start) = (Company::default(), Instant::now());
        let at = |s| start + Duration::from_secs(s);
        let calls = BTreeSet::from(["discord".to_string()]);
        company.notice(at(0), "discord".into(), false);
        assert!(company.alone(at(200), &calls).is_empty(), "not sure yet");
        company.notice(at(250), "discord".into(), true);
        assert!(company.alone(at(540), &calls).is_empty(), "someone was there");
        assert_eq!(company.alone(at(560), &calls), calls);
        company.notice(at(561), "discord".into(), true);
        assert!(company.alone(at(562), &calls).is_empty(), "someone joined, at once");
        // aufgelegt und neu angerufen: zaehlt von vorn
        company.alone(at(900), &BTreeSet::new());
        company.notice(at(901), "discord".into(), false);
        assert!(company.alone(at(902), &calls).is_empty());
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
