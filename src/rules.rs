//! Decisions without Windows: who gets muted and when music pauses.
use crate::config::{GAME, Only, Rule, When};
use std::collections::{BTreeMap, BTreeSet};

pub struct MicSession {
    pub id: String,
    /// uniform name from `config::voice_app`
    pub app: String,
    pub muted: bool,
}

/// Compares wanted and actual state. Returns (index, muted) for every change needed.
/// `ours` contains only sessions that we muted ourselves; a mute set by the
/// user therefore stays untouched.
pub fn mute_changes(sessions: &[MicSession], ours: &BTreeSet<String>, wanted: &[String]) -> Vec<(usize, bool)> {
    let mut changes = Vec::new();
    for (i, s) in sessions.iter().enumerate() {
        let want = wanted.contains(&s.app);
        if want && !s.muted {
            changes.push((i, true));
        } else if !want && ours.contains(&s.id) {
            changes.push((i, false));
        }
    }
    changes
}

/// What is happening right now, independent of the game and the voice program
#[derive(Default, Clone, Debug)]
pub struct Situation {
    /// process name of the game
    pub game: Option<String>,
    /// the game is in front
    pub in_game: bool,
    pub playing: bool,
    /// the game reports that you are not playing right now; without a report nobody knows
    pub out: bool,
    /// You are alive, and it gets tight
    pub tight: bool,
    /// You are out of the round and watching the others
    pub watching: bool,
    /// You are alive, but the round only begins in a moment
    pub starting: bool,
    pub someone_talks: bool,
    pub i_talk: bool,
    /// Only the game in front says that you are playing; it does not report anything itself
    pub guessed: bool,
    /// A browser or a video player makes sound
    pub video: bool,
    /// The screen is recorded or streamed
    pub recording: bool,
    pub night: bool,
}

/// Program -> volume in percent of the normal one. With several rules the quietest wins.
pub fn mix(rules: &[Rule], now: &Situation) -> BTreeMap<String, u8> {
    let mut result = BTreeMap::new();
    for rule in rules.iter().filter(|r| r.enabled) {
        let active = match rule.when {
            When::Playing => now.playing,
            When::SomeoneTalks => now.someone_talks,
            When::ITalk => now.i_talk,
            When::AnyoneTalks => now.someone_talks || now.i_talk,
            When::Tight => now.playing && now.tight,
            When::Out => now.in_game && now.out,
            When::Watching => now.in_game && now.watching,
            When::Desktop => !now.in_game,
            When::Video => now.video,
            When::Recording => now.recording,
            When::Always => true,
        };
        let allowed = match rule.only {
            Only::Anytime => true,
            Only::InGame => now.in_game,
            Only::WhilePlaying => now.playing,
            Only::AtNight => now.night,
        };
        let app = if rule.app == GAME { now.game.clone() } else { Some(rule.app.clone()) };
        if let (true, true, Some(app)) = (active, allowed, app) {
            let percent = result.entry(app).or_insert(100);
            *percent = rule.percent.min(*percent);
        }
    }
    result
}

/// The triggers that have nothing to do with the round or with talking, in a few words
pub fn around(when: When) -> Option<&'static str> {
    use crate::i18n::tr;
    Some(match when {
        When::Desktop => tr("No game in front", "Kein Spiel im Vordergrund"),
        When::Video => tr("A video is playing", "Ein Video läuft"),
        When::Recording => tr("You are recording or streaming", "Du nimmst auf oder streamst"),
        When::Always => tr("As your rule says", "Wie in deiner Regel"),
        _ => return None,
    })
}

/// Why the mix is the way it is right now, in a few words for the overlay. `reason`: the rule that prevailed for the music.
pub fn why(now: &Situation, reason: Option<When>) -> &'static str {
    use crate::i18n::tr;
    if let Some(text) = reason.and_then(around) {
        text
    } else if now.i_talk {
        tr("You are talking", "Du sprichst")
    } else if now.someone_talks {
        tr("Someone is talking", "Jemand spricht")
    } else if now.playing && now.tight {
        tr("It gets tight", "Es wird eng")
    } else if now.starting {
        tr("The round is about to start", "Die Runde beginnt gleich")
    } else if now.playing {
        tr("You are playing", "Du spielst")
    } else if now.in_game && now.watching {
        tr("You are watching", "Du schaust zu")
    } else if now.in_game && now.out {
        tr("Not playing right now", "Gerade nicht am Spielen")
    } else {
        tr("Back to normal", "Wieder normal")
    }
}

/// Notices that the game in front makes no sound, and says so once.
#[derive(Default)]
pub struct Silence(Option<(String, std::time::Instant, bool)>);

impl Silence {
    /// `game`: the one in front; `silent`: it could play sound but is muted.
    /// Returns (say it now, it still is).
    pub fn update(&mut self, now: std::time::Instant, game: Option<&str>, silent: bool) -> (bool, bool) {
        // nothing is forgotten on the desktop, otherwise every Alt+Tab would bring the notice again
        let Some(game) = game else { return (false, false) };
        if !silent {
            self.0 = None;
            return (false, false);
        }
        if self.0.as_ref().is_none_or(|(g, ..)| g != game) {
            self.0 = Some((game.into(), now, false));
        }
        let Some((_, since, told)) = &mut self.0 else { return (false, false) };
        // a game that is just starting may well be silent for a moment
        let say = !*told && now.duration_since(*since) > std::time::Duration::from_secs(4);
        *told |= say;
        (say, *told)
    }
}

/// Which changes of the mix the overlay mentions. In a conversation it changes constantly, so it
/// shows that only now and then.
#[derive(Default)]
pub struct Announce {
    talked: bool,
    last_talk: Option<std::time::Instant>,
}

impl Announce {
    /// Call on every change
    pub fn allows(&mut self, now: std::time::Instant, talking: bool) -> bool {
        let about_talk = std::mem::replace(&mut self.talked, talking) || talking;
        if about_talk && self.last_talk.is_some_and(|t| now.duration_since(t) < std::time::Duration::from_secs(30)) {
            return false;
        }
        if about_talk {
            self.last_talk = Some(now);
        }
        true
    }
}

/// May the music go to full volume? While watching, as long as nobody talks and no rule wants it
/// quieter. `music`: what the rules yield for it.
pub fn full_music(music: Option<u8>, now: &Situation) -> bool {
    now.in_game && now.watching && !now.someone_talks && !now.i_talk && music.is_none_or(|percent| percent == 100)
}

/// Adjusts the rules that currently apply to one of the programs `apps` so that `percent` results.
pub fn retune(rules: &mut [Rule], now: &Situation, apps: &[&str], percent: u8) {
    let applies = |r: &Rule| r.percent > 0 && mix(std::slice::from_ref(r), now).keys().any(|a| apps.contains(&a.as_str()));
    let Some(quietest) = rules.iter().filter(|r| applies(r)).map(|r| r.percent).min() else { return };
    // louder: none may be quieter any more; quieter: the one that prevails is enough
    for rule in rules.iter_mut().filter(|r| applies(r)) {
        if if percent > quietest { rule.percent < percent } else { rule.percent == quietest } {
            rule.percent = percent;
        }
    }
}

/// Why a program is quieter right now: the trigger of the rule that prevailed.
/// Instead of the joint talk rule, the exact answer is who is talking.
pub fn reason(rules: &[Rule], now: &Situation, app: &str) -> Option<When> {
    let quietest = *mix(rules, now).get(app).filter(|percent| **percent < 100)?;
    let rule = rules.iter().find(|r| r.app == app && r.percent == quietest && mix(std::slice::from_ref(r), now).contains_key(app))?;
    Some(match rule.when {
        When::AnyoneTalks if now.i_talk => When::ITalk,
        When::AnyoneTalks => When::SomeoneTalks,
        when => when,
    })
}

/// What the slider between game and voice chat leaves of each: (game, voice chat). One side always
/// stays as it is, and neither falls silent.
pub fn fader(chat_mix: i32) -> (f32, f32) {
    let less = |percent: i32| (1.0 - percent.clamp(0, 100) as f32 / 100.0).max(0.05);
    (less(chat_mix), less(-chat_mix))
}

/// Keeps the game as audible as before while someone talks.
///
/// Voices mask the game the more, the louder they are compared to it. The balance raises the game
/// by exactly this masking: equally loud = 3 dB, at most 6 dB, so that shots do not
/// startle. Whatever would go above 100 % is instead taken away from the others.
/// `game` and `voice`: levels in dB, as far as measurable; `volume`: the volume set for the game.
/// Returns the factors for (game, voice chat and music).
pub fn balance(game: Option<f32>, voice: Option<f32>, someone_talks: bool, volume: f32) -> (f32, f32) {
    let boost = match (game, voice) {
        (Some(game), Some(voice)) if someone_talks => (10.0 * (1.0 + 10_f32.powf((voice - game) / 10.0)).log10()).min(6.0),
        _ => 3.0, // how loud you hear yourself cannot be measured
    };
    let want = 10_f32.powf(boost / 20.0);
    let game = want.min(1.0 / volume.clamp(0.05, 1.0));
    (game, game / want)
}

/// Average level over a few seconds, in dB. Silence does not count.
#[derive(Default)]
pub struct Loudness(Option<f32>);

impl Loudness {
    pub fn update(&mut self, peak: f32, seconds: f32) {
        if peak > 0.003 {
            let power = peak * peak;
            self.0 = Some(self.0.map_or(power, |p| p + (power - p) * (seconds / 3.0).min(1.0)));
        }
    }

    pub fn db(&self) -> Option<f32> {
        self.0.map(|p| 10.0 * p.log10())
    }
}

/// Changed volume of a program
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Debug)]
pub struct Ducked {
    /// Volume that the user has set
    pub normal: f32,
    /// Share of it that currently applies
    pub factor: f32,
}

impl Ducked {
    /// One step of the transition towards `target`: quickly quieter, more gently back.
    pub fn step(&mut self, target: f32, seconds: f32) {
        // far above the normal volume (while watching) it has to be correspondingly faster
        let speed = seconds * if target < self.factor { 6.0 * self.factor.max(1.0) } else { 2.0 };
        self.factor = if (target - self.factor).abs() <= speed { target } else { self.factor + speed * (target - self.factor).signum() };
    }

    /// One step of a calm transition, when nobody is waiting to understand something.
    /// Equal steps of the square root sound even; equal steps of the slider feel like a
    /// jump at the bottom and like standstill at the top. From a third to full takes just under 2 s.
    pub fn glide(&mut self, target: f32, step: f32) {
        let (from, to) = (self.volume().sqrt(), (self.normal * target).clamp(0.0, 1.0).sqrt());
        self.factor = if (to - from).abs() <= step { target } else { (from + step * (to - from).signum()).powi(2) / self.normal };
    }

    pub fn volume(&self) -> f32 {
        (self.normal * self.factor).clamp(0.0, 1.0)
    }

    /// The user adjusts the volume. What they set applies at once and stays.
    /// While a rule is active, this sets the strength of that rule (result: new percent of the
    /// rule); afterwards it is as loud as before again. Without a rule it counts as the normal volume.
    /// `goal`: share it is currently heading for. `rule`: share of that which the rule demands; the
    /// rest comes from the balance, which is added anyway and therefore does not belong in the rule.
    pub fn user_set(&mut self, volume: f32, goal: f32, rule: Option<f32>) -> Option<u8> {
        let aim = aim(self.volume(), (self.normal * goal).clamp(0.0, 1.0), volume);
        self.normal = if rule.is_some() { self.normal.max(aim) } else { aim };
        self.factor = if self.normal > 0.0 { volume / self.normal } else { 1.0 };
        let balance = goal.max(0.001) / rule?.max(0.001);
        Some((aim / self.normal.max(0.01) / balance * 100.0).round().clamp(5.0, 100.0) as u8)
    }
}

impl Ducked {
    /// The user adjusts while only the balance is active (`goal` = its share).
    pub fn unbalance(&mut self, volume: f32, goal: f32) {
        self.normal = (aim(self.volume(), (self.normal * goal).clamp(0.0, 1.0), volume) / goal).clamp(0.0, 1.0);
        self.factor = if self.normal > 0.0 { volume / self.normal } else { 1.0 };
    }
}

/// What the user means when they set `volume` in the middle of a transition from `now` to `goal`.
/// The intermediate value is random and must not become the setting.
pub fn aim(now: f32, goal: f32, volume: f32) -> f32 {
    if (now - goal).abs() < 0.005 {
        volume
    } else if now < goal {
        // getting louder: setting it even louder must not lower the goal, quieter means "keep it like this"
        if volume > now { goal.max(volume) } else { volume }
    } else if volume < now {
        // getting quieter: setting it quieter must not raise the goal
        goal.min(volume)
    } else {
        (goal + volume - now).min(1.0)
    }
}

/// CS2 gives 15 seconds before a round; the music should be down shortly before that
const EASE: f32 = 12.0;
/// A rule that pauses the music only does so when the round begins; until then it gets this quiet
pub const EASE_TO: u8 = 10;

/// Seconds a calm volume change takes: long for music that `sinks` before a round, otherwise what the user has set
pub fn fade_time(now: &Situation, restore: f32, sinks: bool) -> f32 {
    if now.starting && sinks { EASE } else { restore }
}

/// Speed for `glide` with which a volume change takes exactly `seconds`
pub fn fade_speed(from: f32, to: f32, seconds: f32) -> f32 {
    ((to.clamp(0.0, 1.0).sqrt() - from.clamp(0.0, 1.0).sqrt()).abs() / seconds.max(0.05)).max(0.01)
}

/// Holds a flickering state (pauses in speech) for a while.
#[derive(Default)]
pub struct Hold {
    since: Option<std::time::Instant>,
    last: Option<std::time::Instant>,
}

impl Hold {
    /// True as soon as it lasts 0.15 s (not a notification sound), until `keep` afterwards.
    pub fn update(&mut self, now: std::time::Instant, active: bool, keep: std::time::Duration) -> bool {
        self.update_after(now, active, keep, std::time::Duration::from_millis(150))
    }

    /// The same, but it has to last for `least`
    pub fn update_after(&mut self, now: std::time::Instant, active: bool, keep: std::time::Duration, least: std::time::Duration) -> bool {
        if self.last.is_some_and(|t| now.duration_since(t) > keep) {
            *self = Hold::default();
        }
        if active {
            self.since.get_or_insert(now);
            self.last = Some(now);
        }
        matches!((self.since, self.last), (Some(a), Some(b)) if b.duration_since(a) >= least)
    }
}

/// Stays true for 3 s after the last time. Between two songs a player briefly reports silence,
/// so the whole mix must not change right away.
#[derive(Default)]
pub struct Linger(Option<std::time::Instant>);

impl Linger {
    pub fn update(&mut self, now: std::time::Instant, active: bool) -> bool {
        if active {
            self.0 = Some(now);
        }
        self.0.is_some_and(|t| now.duration_since(t) < std::time::Duration::from_secs(3))
    }
}

#[derive(PartialEq, Debug)]
pub enum Music {
    Pause,
    Resume,
}

/// Pauses while alive and only resumes what we paused ourselves.
#[derive(Default)]
pub struct MusicRule {
    pub paused_by_us: bool,
    /// The music really stood still since our pause
    stopped: bool,
    was_alive: bool,
}

impl MusicRule {
    /// What the player reports. If the music plays again despite our pause, the user started it,
    /// no matter how. From then on they decide: if they stop it again, it stays off after the round.
    pub fn notice(&mut self, playing: bool) {
        if !self.paused_by_us || !playing {
            self.stopped = self.paused_by_us;
        } else if self.stopped {
            (self.paused_by_us, self.stopped) = (false, false);
        }
    }

    pub fn is_paused(&self) -> bool {
        self.was_alive
    }

    pub fn update(&mut self, enabled: bool, alive: bool, playing: bool) -> Option<Music> {
        let alive = enabled && alive;
        let changed = alive != self.was_alive;
        self.was_alive = alive;
        if !changed {
            return None;
        }
        if alive && playing {
            (self.paused_by_us, self.stopped) = (true, false);
            Some(Music::Pause)
        } else if !alive && std::mem::take(&mut self.paused_by_us) {
            Some(Music::Resume)
        } else {
            None
        }
    }
}

/// Grows as long as you are too loud, and goes back quickly once you are quieter.
#[derive(Default)]
pub struct Alarm {
    /// 0 = off, up to 1 = whole screen
    pub level: f32,
    /// Seconds it has been too loud already
    over: f32,
}

impl Alarm {
    pub const START: f32 = 0.08;
    /// A short peak is no reason to light something up over the game
    const PATIENCE: f32 = 0.6;

    /// `excess`: distance above the limit. Whoever is far too loud sees the warning grow faster.
    pub fn update(&mut self, seconds: f32, excess: Option<f32>, growth: f32) -> f32 {
        self.over = if excess.is_some() { self.over + seconds } else { 0.0 };
        // Start and end fade softly, the part in between grows with the loudness
        let faint = self.level < Self::START;
        self.level = match excess {
            Some(_) if faint && self.level == 0.0 && self.over < Self::PATIENCE => 0.0,
            Some(_) if faint => (self.level + seconds * Self::START / 0.3).min(Self::START),
            Some(excess) => (self.level + seconds / growth * (0.6 + 2.5 * excess).clamp(0.6, 4.0)).min(1.0),
            None if self.level > Self::START => (self.level - seconds / 1.5).max(Self::START),
            None => (self.level - seconds * Self::START / 0.6).max(0.0),
        };
        self.level
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(when: When, app: &str, percent: u8, only: Only) -> Rule {
        Rule { enabled: true, ..Rule::new(when, app, percent, only) }
    }

    #[test]
    fn a_silent_game_is_mentioned_once() {
        let start = std::time::Instant::now();
        let at = |s| start + std::time::Duration::from_secs(s);
        let mut silence = Silence::default();
        assert_eq!(silence.update(at(0), Some("cs2"), true), (false, false));
        assert_eq!(silence.update(at(5), Some("cs2"), true), (true, true));
        assert_eq!(silence.update(at(6), None, false), (false, false), "on the desktop");
        assert_eq!(silence.update(at(20), Some("cs2"), true), (false, true), "not again after Alt+Tab");
        assert_eq!(silence.update(at(21), Some("dota2"), true), (false, false));
        assert_eq!(silence.update(at(26), Some("dota2"), true), (true, true), "another game counts on its own");
        assert_eq!(silence.update(at(27), Some("dota2"), false), (false, false));
        assert_eq!(silence.update(at(28), Some("dota2"), true), (false, false), "muted anew");
    }

    #[test]
    fn talking_counts_the_same_for_me_and_others_and_says_who_it_was() {
        let rules = crate::config::Preset::Standard.rules();
        let music = |now: &Situation| (mix(&rules, now).get("music").copied(), reason(&rules, now, "music"));
        assert_eq!(music(&Situation::default()), (None, None));
        assert_eq!(music(&Situation { i_talk: true, ..Default::default() }), (Some(20), Some(When::ITalk)));
        assert_eq!(music(&Situation { someone_talks: true, ..Default::default() }), (Some(20), Some(When::SomeoneTalks)));
        assert_eq!(music(&Situation { playing: true, ..Default::default() }), (Some(40), Some(When::Playing)));
    }

    #[test]
    fn quietest_rule_wins_and_conditions_count() {
        let rules = [on(When::SomeoneTalks, "spotify", 40, Only::Anytime), on(When::ITalk, "spotify", 20, Only::Anytime), on(When::SomeoneTalks, GAME, 70, Only::WhilePlaying)];
        let mut now = Situation { game: Some("dota2".into()), someone_talks: true, ..Situation::default() };
        assert_eq!(mix(&rules, &now), BTreeMap::from([("spotify".into(), 40)]));
        now.i_talk = true;
        now.playing = true;
        assert_eq!(mix(&rules, &now), BTreeMap::from([("spotify".into(), 20), ("dota2".into(), 70)]));
        assert!(mix(&rules, &Situation::default()).is_empty());
        // disabled does not count
        assert!(mix(&[Rule::new(When::ITalk, "spotify", 20, Only::Anytime)], &now).is_empty());
    }

    #[test]
    fn rules_about_what_happens_around_the_game() {
        let music = |when, only, now: &Situation| mix(&[on(when, "music", 30, only)], now).contains_key("music");
        let desktop = Situation { game: Some("dota2".into()), ..Situation::default() };
        let game = Situation { in_game: true, playing: true, ..desktop.clone() };
        assert!(music(When::Desktop, Only::Anytime, &desktop) && !music(When::Desktop, Only::Anytime, &game));
        assert!(!music(When::Video, Only::Anytime, &game) && music(When::Video, Only::Anytime, &Situation { video: true, ..desktop.clone() }));
        assert!(!music(When::Recording, Only::Anytime, &game) && music(When::Recording, Only::InGame, &Situation { recording: true, ..game.clone() }));
        assert!(music(When::Always, Only::Anytime, &desktop) && !music(When::Always, Only::InGame, &desktop) && music(When::Always, Only::InGame, &game));
        assert!(!music(When::Playing, Only::AtNight, &game) && music(When::Playing, Only::AtNight, &Situation { night: true, ..game.clone() }));
        // out of the round, and really watching it instead of the menu
        let out = Situation { playing: false, out: true, ..game };
        assert!(!music(When::Watching, Only::Anytime, &out) && music(When::Watching, Only::Anytime, &Situation { watching: true, ..out }));
    }

    #[test]
    fn every_trigger_has_its_own_reason() {
        let now = Situation { in_game: false, video: true, recording: true, ..Situation::default() };
        let mut texts: Vec<_> = When::ALL.into_iter().filter_map(around).collect();
        assert_eq!(texts.len(), 4);
        texts.dedup();
        assert_eq!(texts.len(), 4);
        let rules = [on(When::Video, "music", 0, Only::Anytime), on(When::Desktop, "music", 60, Only::Anytime)];
        assert_eq!(why(&now, reason(&rules, &now, "music")), "A video is playing");
        assert_eq!(why(&now, None), "Back to normal");
    }

    #[test]
    fn the_fader_only_ever_lowers_one_side() {
        assert_eq!([0, 40, -40, 100, -100].map(fader), [(1.0, 1.0), (0.6, 1.0), (1.0, 0.6), (0.05, 1.0), (1.0, 0.05)]);
    }

    #[test]
    fn balance_follows_the_masking_and_stays_limited() {
        let db = |f: f32| 20.0 * f.log10();
        let (game, others) = balance(Some(-20.0), Some(-20.0), true, 0.5);
        assert!((db(game) - 3.0).abs() < 0.1 && others == 1.0);
        assert!(db(balance(Some(-10.0), Some(-30.0), true, 0.5).0) < 0.1, "a quiet voice does not matter");
        assert!((db(balance(Some(-50.0), Some(-5.0), true, 0.2).0) - 6.0).abs() < 0.01, "upper limit");
        // game already at 100 %: the others get quieter, the difference is still right
        let (game, others) = balance(Some(-20.0), Some(-20.0), true, 1.0);
        assert!(game == 1.0 && (db(others) + 3.0).abs() < 0.1);
        assert!((db(balance(None, None, false, 0.5).0) - 3.0).abs() < 0.1);
    }

    #[test]
    fn level_over_seconds() {
        let mut l = Loudness::default();
        assert_eq!(l.db(), None);
        (0..200).for_each(|_| l.update(0.1, 0.1));
        l.update(0.0, 0.1);
        assert!((l.db().unwrap() + 20.0).abs() < 0.1);
        l.update(1.0, 0.1); // one shot changes little
        assert!(l.db().unwrap() < -6.0);
    }

    #[test]
    fn transition_and_manual_adjustment() {
        let mut d = Ducked { normal: 0.8, factor: 1.0 };
        d.step(0.5, 0.05);
        assert!(d.factor < 1.0 && d.factor > 0.5);
        (0..10).for_each(|_| d.step(0.5, 0.05));
        assert_eq!((d.factor, d.volume()), (0.5, 0.4));
        // while the rule is active you change its strength, not the normal volume
        assert_eq!(d.user_set(0.2, 0.5, Some(0.5)), Some(25));
        assert!((d.normal - 0.8).abs() < 1e-6 && (d.volume() - 0.2).abs() < 1e-6);
        (0..20).for_each(|_| d.step(1.0, 0.05));
        assert!((d.volume() - 0.8).abs() < 1e-6);
    }

    #[test]
    fn a_calm_change_is_even_and_arrives() {
        let mut d = Ducked { normal: 0.32, factor: 1.0 };
        let mut heard = vec![d.volume().sqrt()];
        while d.volume() < 1.0 {
            d.glide(1.0 / 0.32, 0.01);
            heard.push(d.volume().sqrt());
            assert!(heard.len() < 100, "never arrives");
        }
        let seconds = heard.len() as f32 * 0.04;
        assert!((1.5..2.5).contains(&seconds), "{seconds}");
        assert!(heard.windows(2).all(|w| w[1] > w[0] && w[1] - w[0] < 0.0101), "no jump: {heard:?}");
        // and back the same way, exactly to the old volume
        (0..100).for_each(|_| d.glide(1.0, 0.01));
        assert_eq!((d.factor, d.volume()), (1.0, 0.32));
        let mut silent = Ducked { normal: 0.0, factor: 1.0 };
        silent.glide(0.4, 0.01);
        assert_eq!(silent.volume(), 0.0);
    }

    #[test]
    fn louder_stays_louder_while_a_rule_lowers_the_music() {
        // reported by a user: normal volume at 100 %, rule at 40 %, every step up jumped back
        let mut d = Ducked { normal: 1.0, factor: 0.4 };
        assert_eq!(d.user_set(0.5, 0.4, Some(0.4)), Some(50));
        assert!((d.volume() - 0.5).abs() < 1e-6 && d.normal == 1.0);
        let mut d = Ducked { normal: 0.5, factor: 0.4 };
        assert_eq!(d.user_set(0.9, 0.4, Some(0.4)), Some(100));
        assert!((d.volume() - 0.9).abs() < 1e-6, "even above the former normal volume");
        // the rule just ended and the volume is on its way back to 100 %
        let mut d = Ducked { normal: 1.0, factor: 0.6 };
        assert_eq!(d.user_set(0.65, 1.0, None), None);
        assert!((d.volume() - 0.65).abs() < 1e-6 && d.normal == 1.0);
        d.user_set(0.3, 1.0, None);
        assert_eq!((d.normal, d.volume()), (0.3, 0.3));
        d.user_set(0.0, 1.0, None);
        assert_eq!(d.volume(), 0.0);
    }

    #[test]
    fn a_key_during_a_fade_moves_the_goal_not_the_passing_volume() {
        // back in the round after watching: normal 50 %, rule 40 %, still at 90 %
        let mut d = Ducked { normal: 0.5, factor: 1.8 };
        assert_eq!(d.user_set(0.85, 0.4, Some(0.4)), Some(40), "quieter must not raise the rule");
        assert!(d.normal == 0.5 && (d.volume() - 0.85).abs() < 1e-6);
        assert_eq!(d.user_set(0.9, 0.4, Some(0.4)), Some(50), "louder: one step more than the rule");
        assert_eq!(d.normal, 0.5);
        // tabbed out while watching
        let mut d = Ducked { normal: 0.5, factor: 1.8 };
        assert_eq!(d.user_set(0.85, 1.0, None), None);
        assert_eq!(d.normal, 0.5);
        assert_eq!(aim(0.3, 1.0, 0.35), 1.0, "louder while fading up keeps full music");
        assert_eq!(aim(1.0, 1.0, 0.7), 0.7);
    }

    #[test]
    fn a_conversation_is_announced_only_now_and_then() {
        use std::time::{Duration, Instant};
        let (mut a, start) = (Announce::default(), Instant::now());
        let at = |s| start + Duration::from_secs(s);
        assert!(a.allows(at(0), false), "the round begins");
        assert!(a.allows(at(5), true), "first words");
        assert!(!a.allows(at(7), false) && !a.allows(at(9), true) && !a.allows(at(11), false), "the conversation goes on");
        assert!(a.allows(at(12), false), "died");
        assert!(a.allows(at(40), true), "talking again much later");
    }

    #[test]
    fn the_balance_does_not_end_up_in_the_rule() {
        // rule 20 %, the balance halves it on top: 10 % is what you hear
        let mut d = Ducked { normal: 1.0, factor: 0.1 };
        assert_eq!(d.user_set(0.15, 0.1, Some(0.2)), Some(30), "louder must raise the rule");
        let mut d = Ducked { normal: 1.0, factor: 0.1 };
        assert_eq!(d.user_set(0.05, 0.1, Some(0.2)), Some(10));
    }

    #[test]
    fn eases_down_evenly_before_a_round() {
        let starting = Situation { playing: true, starting: true, ..Situation::default() };
        let mut d = Ducked { normal: 0.5, factor: 1.0 };
        let speed = fade_speed(d.volume(), 0.2, fade_time(&starting, 1.0, true));
        let mut volumes = vec![d.volume()];
        for _ in 0..12 {
            (0..25).for_each(|_| d.glide(0.4, speed * 0.04));
            volumes.push(d.volume());
        }
        assert!(volumes.windows(2).all(|v| v[1] < v[0] + 0.001), "{volumes:?}");
        assert!(volumes[3] > 0.38 && volumes[10] > 0.21 && (volumes[12] - 0.2).abs() < 0.01, "{volumes:?}");
        assert_eq!(fade_time(&Situation::default(), 1.0, true), 1.0);
        assert_eq!(fade_time(&starting, 1.0, false), 1.0, "after talking the game is back as fast as ever");
    }

    #[test]
    fn full_music_makes_way_at_once_when_someone_talks() {
        for normal in [0.05, 0.1, 0.5] {
            let mut d = Ducked { normal, factor: 1.0 / normal };
            (0..15).for_each(|_| d.step(0.2, 0.04));
            assert!(d.volume() < 0.15, "{normal}: {}", d.volume());
        }
    }

    #[test]
    fn turning_the_volume_changes_the_rules_that_apply() {
        let rules = || vec![on(When::Playing, "music", 40, Only::Anytime), on(When::AnyoneTalks, "music", 20, Only::Anytime), on(When::Playing, "discord", 50, Only::Anytime)];
        let percents = |r: &[Rule]| r.iter().map(|r| r.percent).collect::<Vec<_>>();
        let both = Situation { playing: true, i_talk: true, ..Default::default() };
        let mut r = rules();
        retune(&mut r, &both, &["spotify", "music"], 60);
        assert_eq!(percents(&r), [60, 60, 50], "louder: no rule may pull it back");
        let mut r = rules();
        retune(&mut r, &both, &["spotify", "music"], 30);
        assert_eq!(percents(&r), [40, 30, 50]);
        let mut r = rules();
        retune(&mut r, &both, &["spotify", "music"], 10);
        assert_eq!(percents(&r), [40, 10, 50]);
        let mut r = rules();
        retune(&mut r, &Situation { playing: true, ..Default::default() }, &["spotify", "music"], 60);
        assert_eq!(percents(&r), [60, 20, 50]);
        let mut pause = vec![on(When::Playing, "music", 0, Only::Anytime)];
        retune(&mut pause, &both, &["music"], 60);
        assert_eq!(pause[0].percent, 0, "a pause stays a pause");
    }

    #[test]
    fn turning_the_game_down_while_it_is_balanced_makes_it_quieter() {
        // normal 50 %, raised to 70 % while talking, once 5 % quieter
        let mut d = Ducked { normal: 0.5, factor: 1.4 };
        d.unbalance(0.65, 1.4);
        assert!((d.volume() - 0.65).abs() < 1e-4 && (d.normal * 1.4 - 0.65).abs() < 1e-4, "stays where it was put: {}", d.normal);
        assert!(d.normal < 0.5, "and afterwards it is quieter than before");
    }

    #[test]
    fn a_fade_takes_as_long_as_set() {
        for (from, to) in [(0.1_f32, 1.0_f32), (1.0, 0.4), (0.7, 0.75)] {
            let mut d = Ducked { normal: 1.0, factor: from };
            let speed = fade_speed(from, to, 2.0);
            let steps = (1..200)
                .find(|_| {
                    d.glide(to, speed * 0.04);
                    d.factor == to
                })
                .unwrap();
            assert!((steps as f32 * 0.04 - 2.0).abs() < 0.1, "{from} to {to}: {steps}");
        }
        assert!(fade_speed(0.5, 0.5, 1.0) > 0.0, "always arrives");
    }

    #[test]
    fn pauses_in_speech_and_short_sounds() {
        use std::time::{Duration, Instant};
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut hold = Hold::default();
        assert!(!hold.update(at(0), true, Duration::from_secs(1)));
        assert!(!hold.update(at(100), true, Duration::from_secs(1)) && !hold.update(at(500), false, Duration::from_secs(1)));
        assert!(!hold.update(at(1200), false, Duration::from_secs(1)));
        hold.update(at(2000), true, Duration::from_secs(1));
        assert!(hold.update(at(2200), true, Duration::from_secs(1)));
        assert!(hold.update(at(2900), false, Duration::from_secs(1)));
        assert!(!hold.update(at(3300), false, Duration::from_secs(1)));
    }

    #[test]
    fn a_gap_between_two_songs_does_not_change_the_mix() {
        let (mut linger, start) = (Linger::default(), std::time::Instant::now());
        let mut at = |ms, active| linger.update(start + std::time::Duration::from_millis(ms), active);
        assert!(!at(0, false), "no music yet");
        assert!(at(100, true) && at(200, false) && at(2_900, false));
        assert!(!at(3_200, false) && !at(9_000, false), "the music is over");
    }

    #[test]
    fn starting_and_stopping_the_music_is_up_to_the_user() {
        // paused for the round, afterwards it continues
        let mut music = MusicRule::default();
        assert_eq!(music.update(true, true, true), Some(Music::Pause));
        music.notice(true); // the player reports late
        music.notice(false);
        assert_eq!(music.update(true, false, false), Some(Music::Resume));
        // already off before the round: stays off
        assert_eq!((music.update(true, true, false), music.update(true, false, false)), (None, None));
        // started in the middle of the round and stopped again: stays off
        assert_eq!(music.update(true, true, true), Some(Music::Pause));
        [false, true, true, false].into_iter().for_each(|playing| music.notice(playing));
        assert_eq!(music.update(true, false, false), None);
        // started in the middle of the round: keeps playing, the next round pauses again
        assert_eq!(music.update(true, true, true), Some(Music::Pause));
        [false, true].into_iter().for_each(|playing| music.notice(playing));
        assert_eq!(music.update(true, false, true), None);
        assert_eq!(music.update(true, true, true), Some(Music::Pause));
    }

    /// Focus pauses the music although none is playing: that must not count as music
    #[test]
    fn a_pause_that_paused_nothing_is_not_music() {
        let mut music = MusicRule::default();
        assert_eq!(music.update(true, true, false), None);
        assert!(music.is_paused() && !music.paused_by_us);
    }

    #[test]
    fn warning_grows_and_disappears() {
        let mut alarm = Alarm::default();
        assert_eq!(alarm.update(0.1, None, 8.0), 0.0);
        // a short peak shows nothing, not even several times in a row
        for _ in 0..5 {
            assert!((0..5).all(|_| alarm.update(0.1, Some(0.16), 8.0) == 0.0));
            alarm.update(0.1, None, 8.0);
        }
        let start: Vec<f32> = (0..12).map(|_| alarm.update(0.1, Some(0.16), 8.0)).collect();
        assert!(start.windows(2).all(|w| w[1] - w[0] < 0.04), "fades in: {start:?}");
        assert!((0.05..0.15).contains(&start[11]));
        (0..38).for_each(|_| {
            alarm.update(0.1, Some(0.16), 8.0);
        });
        assert!((0.4..0.7).contains(&alarm.level), "{}", alarm.level);
        (0..60).for_each(|_| {
            alarm.update(0.1, Some(0.16), 8.0);
        });
        assert_eq!(alarm.level, 1.0);
        // taking a quick breath does not reset it, silence does
        alarm.update(0.3, None, 8.0);
        assert!(alarm.level > 0.7);
        let end: Vec<f32> = (0..30).map(|_| alarm.update(0.1, None, 8.0)).collect();
        assert!(end.contains(&0.0) && end.iter().filter(|l| (0.001..Alarm::START).contains(*l)).count() >= 4, "fades out: {end:?}");
    }

    #[test]
    fn whoever_is_far_too_loud_is_warned_sooner() {
        let time = |excess| {
            let mut alarm = Alarm::default();
            (1..500).find(|_| alarm.update(0.1, Some(excess), 8.0) == 1.0).unwrap()
        };
        assert!(time(0.05) > 2 * time(0.8) && time(0.8) > time(1.5), "{} {} {}", time(0.05), time(0.8), time(1.5));
    }

    fn mic(id: &str, app: &str, muted: bool) -> MicSession {
        MicSession { id: id.into(), app: app.into(), muted }
    }

    #[test]
    fn the_users_own_mute_stays() {
        let none = BTreeSet::new();
        assert!(mute_changes(&[mic("a", "discord", true)], &none, &["discord".into()]).is_empty());
        assert!(mute_changes(&[mic("a", "discord", true)], &none, &[]).is_empty());
    }

    #[test]
    fn a_late_session_gets_muted_too() {
        let ours = BTreeSet::from(["a".to_string()]);
        let list = [mic("a", "discord", true), mic("b", "teamspeak", false)];
        assert_eq!(mute_changes(&list, &ours, &["discord".into(), "teamspeak".into()]), [(1, true)]);
    }

    #[test]
    fn a_deselected_program_is_released() {
        let ours = BTreeSet::from(["a".to_string(), "b".to_string()]);
        let list = [mic("a", "discord", true), mic("b", "teamspeak", true)];
        assert_eq!(mute_changes(&list, &ours, &["teamspeak".into()]), [(0, false)]);
    }

    #[test]
    fn resumes_only_its_own_pauses() {
        let mut rule = MusicRule::default();
        assert_eq!(rule.update(true, true, true), Some(Music::Pause));
        assert_eq!(rule.update(true, true, false), None);
        assert_eq!(rule.update(true, false, false), Some(Music::Resume));
        // the user paused it themselves: it stays quiet after death
        assert_eq!(rule.update(true, true, false), None);
        assert_eq!(rule.update(true, false, false), None);
    }

    #[test]
    fn switching_off_resumes() {
        let mut rule = MusicRule::default();
        rule.update(true, true, true);
        assert_eq!(rule.update(false, true, false), Some(Music::Resume));
    }
}
