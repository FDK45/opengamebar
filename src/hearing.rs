//! Who hears whom? Whoever is muted disturbs nobody: music and overlay act on that.
use crate::config::{Config, app_label};
use crate::engine::Live;
use crate::links::Links;
use crate::rules::Hold;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

/// In which voice chats someone talks right now, judged by the sound of the program.
#[derive(Default)]
pub struct Voices(BTreeMap<String, Hold>);

impl Voices {
    /// `chats`: programs in a call, `sounding`: programs that make a sound right now.
    /// Outside a call every sound is a notification, within one a single short sound still is.
    pub fn update(&mut self, now: Instant, chats: &BTreeMap<String, bool>, sounding: &BTreeSet<String>) -> Vec<String> {
        self.0.retain(|app, _| chats.contains_key(app));
        // short pauses between words must not make it flicker
        chats.keys().filter(|app| self.0.entry(app.to_string()).or_default().update(now, sounding.contains(*app), Duration::from_millis(900))).cloned().collect()
    }
}

/// Is anyone still in the conversation at all? A connected chat tells. With the others you count as
/// alone if nothing at all was heard from there for five minutes.
#[derive(Default)]
pub struct Company(BTreeMap<String, Instant>);

impl Company {
    const QUIET: Duration = Duration::from_secs(300);

    /// `sound`: something comes from there, or you could not hear it anyway and therefore do not know.
    pub fn notice(&mut self, now: Instant, app: String, sound: bool) {
        let last = self.0.entry(app).or_insert(now);
        if sound {
            *last = now;
        }
    }

    /// `calls`: programs with a conversation going on. A new conversation counts from the start.
    pub fn alone(&mut self, now: Instant, calls: &BTreeSet<String>) -> BTreeSet<String> {
        self.0.retain(|app, _| calls.contains(app));
        self.0.iter().filter(|(_, last)| now.duration_since(**last) > Self::QUIET).map(|(app, _)| app.clone()).collect()
    }
}

/// Does anyone hear me right now when I talk? `mics`: program, listening, muted. `alone`: nobody else is there.
pub fn heard(mics: &[(String, bool, bool)], links: &Links, config: &Config, voice_key: bool, alone: &BTreeSet<String>) -> bool {
    let nobody = |app: &str| links.of(app).map_or_else(|| alone.contains(app), |s| s.mic_muted || s.alone);
    mics.iter().any(|(app, active, muted)| {
        // in games with push-to-talk the key counts, not the open microphone
        let listens = config.may_chat(app) || !voice_key && config.games.contains(app);
        *active && !muted && listens && !nobody(app)
    })
}

/// Am I hearing this program right now?
pub fn audible(app: &str, volume: f32, muted: bool, links: &Links) -> bool {
    !muted && volume > 0.01 && !links.of(app).is_some_and(|s| s.sound_muted)
}

#[derive(PartialEq, Eq, PartialOrd, Ord, Clone, Copy, Debug)]
pub enum What {
    Mic,
    Sound,
}

/// Something just got muted or audible again
#[derive(Clone, PartialEq, Debug)]
pub struct Change {
    pub apps: Vec<String>,
    pub what: What,
    pub muted: bool,
}

/// Remembers what is muted and reports every change once.
#[derive(Default)]
pub struct Watch {
    known: BTreeMap<(String, What), bool>,
    /// muted by OpenGameBar itself
    ours: Vec<String>,
}

impl Watch {
    pub fn update(&mut self, live: &Live) -> Option<Change> {
        let mut now = BTreeMap::new();
        for (app, s) in live.links.online() {
            now.insert((app_label(app), What::Mic), s.mic_muted);
            now.insert((app_label(app), What::Sound), s.sound_muted);
        }
        // what a program says about itself is more exact
        now.extend(live.chats.iter().filter(|(app, _)| *app != "teamspeak" && !live.links.connected(app)).map(|(app, muted)| ((app_label(app), What::Mic), *muted)));
        // other programs are only known as long as we mute them ourselves
        for app in &self.ours {
            now.entry((app.clone(), What::Mic)).or_insert(false);
        }
        now.extend(live.muted_apps.iter().map(|app| ((app.clone(), What::Mic), true)));
        self.ours.clone_from(&live.muted_apps);

        let before = std::mem::replace(&mut self.known, now);
        // seen for the first time is no change yet, unless we ourselves just muted it
        let was = |key: &(String, What)| before.get(key).copied().or((key.1 == What::Mic && self.ours.contains(&key.0)).then_some(false));
        let changed: Vec<_> = self.known.iter().filter(|(key, muted)| was(key).is_some_and(|w| w != **muted)).collect();
        // opening while talking has its own indicator, otherwise it would blink with every sentence
        let ((_, what), muted) = *changed.iter().find(|((_, what), _)| *what == What::Sound || live.gate.is_none())?;
        let apps = changed.iter().filter(|((_, w), m)| w == what && *m == muted).map(|((app, _), _)| app.clone()).collect();
        Some(Change { apps, what: *what, muted: *muted })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::links::{Link, Status};

    #[test]
    fn a_ping_is_not_someone_talking() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let call = BTreeMap::from([("discord".to_string(), false)]);
        let (sound, silence) = (BTreeSet::from(["discord".to_string()]), BTreeSet::new());
        let mut voices = Voices::default();
        for ms in [0, 200, 400] {
            assert!(voices.update(at(ms), &BTreeMap::new(), &sound).is_empty(), "not in a call");
        }
        assert!(voices.update(at(1000), &call, &sound).is_empty() && voices.update(at(1100), &call, &silence).is_empty(), "too short");
        voices.update(at(3000), &call, &sound);
        assert_eq!(voices.update(at(3200), &call, &sound), ["discord"]);
        assert_eq!(voices.update(at(3900), &call, &silence), ["discord"], "a breath");
        assert!(voices.update(at(4200), &call, &silence).is_empty());
    }

    fn teamspeak(mic_muted: bool, sound_muted: bool) -> Links {
        Links { teamspeak: Link::Online(Status { mic_muted, sound_muted, ..Status::default() }), ..Links::default() }
    }

    #[test]
    fn whoever_is_muted_does_not_make_the_music_quieter() {
        let config = Config { games: vec!["cs2".into()], ..Config::default() };
        let mic = |app: &str, active, muted| (app.to_string(), active, muted);
        let open = teamspeak(false, false);
        assert!(heard(&[mic("discord", true, false)], &Links::default(), &config, true, &BTreeSet::new()));
        assert!(!heard(&[mic("discord", true, true)], &Links::default(), &config, true, &BTreeSet::new()), "muted");
        assert!(!heard(&[mic("discord", false, false)], &Links::default(), &config, true, &BTreeSet::new()), "not in a call");
        assert!(heard(&[mic("teamspeak", true, false)], &open, &config, true, &BTreeSet::new()));
        assert!(!heard(&[mic("teamspeak", true, false)], &teamspeak(true, false), &config, true, &BTreeSet::new()), "muted inside TeamSpeak");
        assert!(heard(&[mic("discord", true, true), mic("teamspeak", true, false)], &open, &config, true, &BTreeSet::new()), "one of them still hears me");
        // a game without push-to-talk always listens, one with a key only while it is down
        assert!(
            heard(&[mic("cs2", true, false)], &Links::default(), &config, false, &BTreeSet::new())
                && !heard(&[mic("cs2", true, false)], &Links::default(), &config, true, &BTreeSet::new())
        );
        assert!(!heard(&[mic("obs64", true, true), mic("claude", true, false)], &Links::default(), &config, true, &BTreeSet::new()));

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
        let room = |alone| Links { teamspeak: Link::Online(Status { alone, ..Status::default() }), ..Links::default() };
        assert!(!heard(&mics("teamspeak"), &room(true), &config, true, &BTreeSet::new()), "alone in the channel");
        assert!(heard(&mics("teamspeak"), &room(false), &config, true, &nobody("teamspeak")), "TeamSpeak knows better than the silence");
        assert!(!heard(&mics("discord"), &room(false), &config, true, &nobody("discord")));
        assert!(heard(&mics("discord"), &Links::default(), &config, true, &BTreeSet::new()));
        let discord = |alone| Links { discord: room(alone).teamspeak, ..Links::default() };
        assert!(!heard(&mics("discord"), &discord(true), &config, true, &BTreeSet::new()) && heard(&mics("discord"), &discord(false), &config, true, &nobody("discord")));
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
        // hung up and called again: counts from the start
        company.alone(at(900), &BTreeSet::new());
        company.notice(at(901), "discord".into(), false);
        assert!(company.alone(at(902), &calls).is_empty());
    }

    #[test]
    fn every_change_is_told_once() {
        let mut watch = Watch::default();
        let mut live = Live { links: teamspeak(true, false), ..Live::default() };
        let change = |apps: &[&str], what, muted| Some(Change { apps: apps.iter().map(|a| a.to_string()).collect(), what, muted });
        assert_eq!(watch.update(&live), None, "already muted when we start");
        live.links = teamspeak(false, false);
        assert_eq!(watch.update(&live), change(&["TeamSpeak"], What::Mic, false));
        assert_eq!(watch.update(&live), None);
        live.links = teamspeak(false, true);
        assert_eq!(watch.update(&live), change(&["TeamSpeak"], What::Sound, true));
        live.links = teamspeak(false, false);
        assert_eq!(watch.update(&live), change(&["TeamSpeak"], What::Sound, false));
        // the push-to-talk key in the game: both together, also a program otherwise unknown
        live.muted_apps = vec!["Mumble".into(), "TeamSpeak".into()];
        assert_eq!(watch.update(&live), change(&["Mumble", "TeamSpeak"], What::Mic, true));
        live.muted_apps.clear();
        assert_eq!(watch.update(&live), change(&["Mumble", "TeamSpeak"], What::Mic, false));
        assert_eq!(watch.update(&live), None);
        // opened while talking: no change that needs reporting
        live.gate = Some(false);
        live.muted_apps = vec!["Mumble".into()];
        assert_eq!(watch.update(&live), None);
        live.gate = Some(true);
        live.muted_apps.clear();
        assert_eq!(watch.update(&live), None);
        live.gate = None;
        // whoever hangs up does not become audible again
        live.chats.insert("discord".into(), true);
        assert_eq!(watch.update(&live), None);
        live.chats.clear();
        live.links.teamspeak = Link::NoChannel;
        assert_eq!(watch.update(&live), None);
        // a connected Discord knows its own switches, and hanging up changes neither
        live.chats.insert("discord".into(), false);
        live.links.discord = teamspeak(false, false).teamspeak;
        watch.update(&live);
        live.links.discord = teamspeak(true, false).teamspeak;
        assert_eq!(watch.update(&live), change(&["Discord"], What::Mic, true));
        live.links.discord = Link::NoChannel;
        assert_eq!(watch.update(&live), None);
    }
}
