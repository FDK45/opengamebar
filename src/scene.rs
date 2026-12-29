//! Turns what the app observes into a statement: who is talking, is the round on, is the game in front?
//! Without an operating system, so that whole sequences can be tested.
use crate::games::{self, Report, Told};
use crate::rules::{Hold, Situation};
use std::time::{Duration, Instant};

/// Observation of one moment
#[derive(Clone, Copy, Default)]
pub struct Seen<'a> {
    /// Game in front
    pub front: Option<&'a str>,
    /// The game's push-to-talk key is down
    pub key: bool,
    /// You are talking, according to TeamSpeak or the microphone
    pub my_voice: bool,
    /// Someone in voice chat is talking
    pub others: bool,
    /// A pause in speech this long still counts as talking
    pub pause: Duration,
    /// Games that can report the rounds themselves are set up to do so
    pub connected: bool,
}

#[derive(Default)]
pub struct Scene {
    report: Option<(Report, Instant)>,
    game: Option<String>,
    me: Hold,
    /// Pause that currently applies to your own voice
    pause: Duration,
}

impl Scene {
    /// Report of a game. If it says nothing, the last state remains.
    pub fn report(&mut self, new: Report, now: Instant) {
        let before = self.report.take().filter(|(r, _)| r.game == new.game).map(|(r, _)| r.told).unwrap_or_default();
        let told = match new.told.playing {
            Some(_) => new.told,
            None => Told { playing: before.playing, watching: before.watching, ..new.told },
        };
        self.report = Some((Report { told, ..new }, now));
    }

    /// The running or last seen game
    pub fn game(&self) -> Option<&str> {
        self.game.as_deref()
    }

    /// As the game reports it
    pub fn alive(&self) -> Option<bool> {
        self.report.as_ref().filter(|(r, _)| self.game.as_deref().is_none_or(|g| g == r.game)).and_then(|(r, _)| r.told.playing)
    }

    /// Returns the situation and whether you are talking via the push-to-talk key in game.
    pub fn look(&mut self, seen: Seen, now: Instant) -> (Situation, bool) {
        // If the regular reports stop, the game is closed
        if self.report.as_ref().is_some_and(|(r, t)| now.duration_since(*t) > games::silence(&r.game)) {
            self.report = None;
        }
        // CS2 may keep reporting in the background while you are long playing something else
        let last = self.report.as_ref().map(|(r, _)| r).filter(|r| seen.front.is_none_or(|front| front == r.game));
        // the last seen game is meant even after Alt+Tab
        self.game = last.map(|r| r.game.clone()).or(seen.front.map(Into::into)).or(self.game.take());
        // on the desktop and while typing in chat the push-to-talk key is just a letter
        let typing = last.is_some_and(|r| r.told.typing);
        let key = seen.key && seen.front.is_some() && !typing;
        let talking = key || seen.my_voice;
        if talking {
            // voice detection itself already trails for about half a second
            self.pause = if key { seen.pause } else { seen.pause.saturating_sub(Duration::from_millis(500)) };
        }
        let playing = games::playing(seen.front, last, seen.connected);
        let situation = Situation {
            playing,
            guessed: playing && last.is_none(),
            out: last.is_some_and(|r| r.told.playing == Some(false)),
            tight: last.is_some_and(|r| r.told.tight),
            watching: last.is_some_and(|r| r.told.watching),
            starting: last.is_some_and(|r| r.told.starting && r.told.playing == Some(true)),
            game: self.game.clone(),
            in_game: seen.front.is_some(),
            someone_talks: seen.others,
            // there at once, and held across pauses in speech
            i_talk: self.me.update(now, talking, self.pause) || talking,
            // what has nothing to do with the game is added by the engine
            ..Situation::default()
        };
        (situation, key)
    }
}

/// How long a game that reports every 10 seconds may stay silent
pub const HEARTBEAT: Duration = Duration::from_secs(13);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{MUSIC, Preset};
    use crate::rules::mix;

    /// An evening of CS2, with the reports as the game sends them
    struct Evening {
        scene: Scene,
        now: Instant,
        seen: Seen<'static>,
        preset: Preset,
    }

    impl Evening {
        fn new(preset: Preset) -> Self {
            Evening { scene: Scene::default(), now: Instant::now(), seen: Seen { front: Some("cs2"), connected: true, ..Seen::default() }, preset }
        }

        fn cs2(&mut self, phase: &str, activity: &str, player: &str, health: u32) -> &mut Self {
            let map = if phase.is_empty() { String::new() } else { format!(r#""map":{{"phase":"{phase}"}},"#) };
            let text =
                format!(r#"{{{map}"auth":{{"token":"t"}},"provider":{{"steamid":"me"}},"player":{{"steamid":"{player}","activity":"{activity}","state":{{"health":{health}}}}}}}"#);
            self.scene.report(games::report(text.as_bytes(), "t").unwrap().settle(false, true), self.now);
            self
        }

        fn after(&mut self, ms: u64) -> &mut Self {
            self.now += Duration::from_millis(ms);
            self
        }

        /// (music in percent, voice chat gets muted)
        fn music(&mut self) -> (u8, bool) {
            let (situation, key) = self.scene.look(self.seen, self.now);
            (mix(&self.preset.rules(), &situation).get(MUSIC).copied().unwrap_or(100), key)
        }
    }

    #[test]
    fn a_round_from_warmup_to_the_end() {
        let mut e = Evening::new(Preset::Standard);
        assert_eq!(e.cs2("", "menu", "me", 0).music().0, 100, "main menu");
        assert_eq!(e.cs2("warmup", "playing", "me", 100).music().0, 100, "warmup");
        assert_eq!(e.cs2("live", "playing", "me", 100).music().0, 40, "alive");
        assert!(!e.scene.look(e.seen, e.now).0.guessed, "the game says so");
        assert_eq!(e.cs2("live", "playing", "mate", 100).music().0, 100, "dead, watching a mate");
        assert_eq!(e.cs2("live", "playing", "me", 100).music().0, 40, "next round");
        assert_eq!(e.cs2("intermission", "playing", "me", 100).music().0, 100, "half-time");
        assert_eq!(e.cs2("gameover", "playing", "me", 100).music().0, 100, "match over");
    }

    #[test]
    fn full_music_only_while_watching_the_others() {
        let mut e = Evening::new(Preset::Standard);
        let full = |e: &mut Evening| {
            let (now, _) = e.scene.look(e.seen, e.now);
            crate::rules::full_music(mix(&e.preset.rules(), &now).get(MUSIC).copied(), &now)
        };
        assert!(!full(e.cs2("", "menu", "me", 0)), "main menu");
        assert!(!full(e.cs2("warmup", "playing", "mate", 100)), "warmup");
        assert!(!full(e.cs2("live", "playing", "me", 100)), "alive");
        assert!(full(e.cs2("live", "playing", "me", 0)), "just died");
        assert!(full(e.cs2("live", "playing", "mate", 100)), "watching a mate");
        e.seen.others = true;
        assert!(!full(&mut e), "a mate talks");
        e.seen = Seen { front: None, ..Seen::default() };
        assert!(!full(&mut e), "tabbed out");
        e.seen.front = Some("cs2");
        assert!(full(&mut e), "back in the game");
        assert!(!full(e.cs2("intermission", "playing", "me", 0)), "half-time");
    }

    #[test]
    fn a_game_left_open_does_not_decide_for_the_one_in_front() {
        let mut e = Evening::new(Preset::Standard);
        e.cs2("", "menu", "me", 0);
        e.seen.front = Some("valorant");
        assert_eq!(e.music().0, 40, "Valorant is in front and does not report");
        assert_eq!((e.scene.game(), e.scene.alive()), (Some("valorant"), None));
        e.seen.front = Some("cs2");
        assert_eq!(e.music().0, 100, "back in the CS2 menu");
    }

    #[test]
    fn dying_in_deathmatch_does_not_move_the_music() {
        let look = |mode: &str, phase: &str, health: u32, rules: bool, others: bool| {
            let text = format!(
                r#"{{"map":{{"mode":"{mode}","phase":"{phase}"}},"auth":{{"token":"t"}},"provider":{{"steamid":"me"}},"player":{{"steamid":"me","activity":"playing","state":{{"health":{health}}}}}}}"#
            );
            let mut scene = Scene::default();
            scene.report(games::report(text.as_bytes(), "t").unwrap().settle(rules, true), Instant::now());
            let now = scene.look(Seen { front: Some("cs2"), connected: true, others, ..Seen::default() }, Instant::now()).0;
            let music = mix(&Preset::Standard.rules(), &now).get(MUSIC).copied();
            (music.unwrap_or(100), crate::rules::full_music(music, &now))
        };
        for (mode, phase) in [("deathmatch", "live"), ("gungameprogressive", "live"), ("competitive", "warmup")] {
            assert_eq!((look(mode, phase, 100, false, false), look(mode, phase, 0, false, false)), ((100, false), (100, false)), "{mode} {phase}");
            assert_eq!(look(mode, phase, 100, false, true).0, 20, "talking counts everywhere");
            assert_eq!((look(mode, phase, 100, true, false), look(mode, phase, 0, true, false)), ((40, false), (100, true)), "wanted anyway");
        }
        assert_eq!((look("competitive", "live", 100, false, false), look("casual", "live", 0, false, false)), ((40, false), (100, true)));
    }

    #[test]
    fn the_music_eases_into_the_round_and_is_back_when_it_is_decided() {
        let look = |map: &str, round: &str, player: &str, between: bool| {
            let text = format!(
                r#"{{"map":{{"phase":"{map}"}},"round":{{"phase":"{round}"}},"auth":{{"token":"t"}},"provider":{{"steamid":"me"}},"player":{{"steamid":"{player}","activity":"playing","state":{{"health":100}}}}}}"#
            );
            let mut scene = Scene::default();
            scene.report(games::report(text.as_bytes(), "t").unwrap().settle(false, between), Instant::now());
            let now = scene.look(Seen { front: Some("cs2"), connected: true, ..Seen::default() }, Instant::now()).0;
            let music = mix(&Preset::Standard.rules(), &now).get(MUSIC).copied();
            (music.unwrap_or(100), now.starting, crate::rules::full_music(music, &now))
        };
        // music in percent, slowly on the way there, full
        assert_eq!(look("live", "freezetime", "me", true), (40, true, false));
        assert_eq!(look("live", "live", "me", true), (40, false, false));
        assert_eq!(look("live", "over", "me", true), (100, false, true), "won and alive");
        assert_eq!(look("live", "over", "mate", true), (100, false, true));
        assert_eq!(look("gameover", "over", "me", true), (100, false, false), "the match is over");
        assert_eq!(look("warmup", "freezetime", "me", true), (100, false, false));
        // switched off: alive is alive
        assert_eq!((look("live", "freezetime", "me", false), look("live", "over", "me", false)), ((40, false, false), (40, false, false)));
    }

    /// (music, game) in percent
    fn party(preset: Preset, situation: &Situation) -> (u8, u8) {
        let mix = mix(&preset.rules(), situation);
        (mix.get(MUSIC).copied().unwrap_or(100), mix.get("cs2").copied().unwrap_or(100))
    }

    #[test]
    fn a_party_evening() {
        let mut scene = Scene::default();
        let now = Instant::now();
        let mut look = |phase: &str, round: &str, player: &str, health: u32, others: bool| {
            let text = format!(
                r#"{{"map":{{"phase":"{phase}"}},"round":{round},"auth":{{"token":"t"}},"provider":{{"steamid":"me"}},"player":{{"steamid":"{player}","activity":"playing","state":{{"health":{health}}}}}}}"#
            );
            scene.report(games::report(text.as_bytes(), "t").unwrap().settle(false, true), now);
            scene.look(Seen { front: Some("cs2"), connected: true, others, ..Seen::default() }, now).0
        };
        let live = r#"{"phase":"live"}"#;
        let bomb = r#"{"phase":"live","bomb":"planted"}"#;
        for preset in Preset::PARTY {
            let alive = party(preset, &look("live", live, "me", 100, false));
            let dead = party(preset, &look("live", live, "mate", 100, false));
            let talk = party(preset, &look("live", live, "me", 100, true));
            assert!(alive.0 >= alive.1, "the music is at least as loud as the game: {alive:?}");
            assert!(dead.0 == 100 && dead.1 < alive.1, "out: full music, the game steps back: {dead:?}");
            assert!(talk.0 <= 10 && talk.1 < alive.1, "talking: everything drops sharply: {talk:?}");
            for (round, health) in [(bomb, 100), (live, 20)] {
                assert_eq!(party(preset, &look("live", round, "me", health, false)), (15, alive.1), "tight");
            }
            // the bomb no longer matters to a dead player, and after the round it is over
            assert_eq!(party(preset, &look("live", bomb, "mate", 100, false)), dead);
            assert_eq!(party(preset, &look("live", r#"{"phase":"over","bomb":"planted"}"#, "me", 100, false)), dead);
            assert_eq!(party(preset, &look("warmup", live, "me", 100, false)), dead);
            assert_eq!(party(preset, &Situation { game: Some("cs2".into()), ..Situation::default() }), (100, 100), "on the desktop");
        }
        // not connected: nobody knows whether you are alive, so the game stays loud
        let silent = Scene::default().look(Seen { front: Some("cs2"), connected: true, ..Seen::default() }, now).0;
        assert_eq!(party(Preset::MusicFirst, &silent), (100, 100), "no report from the game");
        assert_eq!(party(Preset::FiftyFifty, &look("live", live, "me", 100, false)), (65, 65));
    }

    #[test]
    fn talking_is_lower_than_the_round_whoever_talks() {
        for (key, my_voice, others) in [(true, false, false), (false, true, false), (false, false, true)] {
            let mut e = Evening::new(Preset::Standard);
            e.seen = Seen { key, my_voice, others, ..e.seen };
            assert_eq!(e.cs2("warmup", "playing", "me", 100).music().0, 20, "warmup");
            assert_eq!(e.cs2("live", "playing", "me", 100).music(), (20, key), "alive");
            assert_eq!(e.cs2("live", "playing", "mate", 100).music(), (20, key), "dead");
        }
    }

    #[test]
    fn tabbing_out_keeps_the_round_but_not_the_talk_key() {
        let mut e = Evening::new(Preset::Standard);
        e.cs2("live", "playing", "me", 100).music();
        e.seen = Seen { front: None, key: true, ..Seen::default() };
        assert_eq!(e.music(), (40, false), "typing an x on the desktop, the round goes on");
        e.seen.key = false;
        e.seen.others = true;
        assert_eq!(e.music().0, 20, "someone in TeamSpeak talks");
        e.seen.others = false;
        assert_eq!(e.cs2("live", "playing", "mate", 100).music().0, 100, "died meanwhile");
        e.seen.my_voice = true;
        assert_eq!(e.music().0, 20, "talking to friends on the desktop");
    }

    #[test]
    fn chat_and_menu_during_a_round() {
        let mut e = Evening::new(Preset::Standard);
        e.cs2("live", "playing", "me", 100).music();
        e.seen.key = true;
        assert_eq!(e.cs2("live", "textinput", "me", 100).music(), (40, false), "an x in the chat is no talking");
        assert_eq!(e.cs2("live", "textinput", "me", 0).music(), (100, false), "died while typing");
        e.seen.key = false;
        assert_eq!(e.cs2("live", "menu", "me", 100).music().0, 40, "escape menu, still alive");
        assert_eq!(e.cs2("", "menu", "me", 0).music().0, 100, "left the match");
    }

    #[test]
    fn pauses_between_sentences_do_not_pump_the_music() {
        let mut e = Evening::new(Preset::Friends);
        e.seen.pause = Duration::from_millis(1500);
        e.seen.my_voice = true;
        assert_eq!(e.music().0, 20, "at once");
        e.after(200).music();
        e.seen.my_voice = false;
        assert_eq!(e.after(700).music().0, 20, "taking a breath");
        assert_eq!(e.after(600).music().0, 100, "finished");
        // releasing the key still opens the voice chat at once
        e.seen.key = true;
        e.music();
        assert!(e.after(200).music().1);
        e.seen.key = false;
        assert_eq!(e.after(50).music(), (20, false));
    }

    #[test]
    fn the_time_until_normal_can_be_set() {
        for seconds in [0.3, 1.0, 5.0] {
            let config = crate::config::Config { restore_seconds: seconds, ..Default::default() };
            let mut e = Evening::new(Preset::Friends);
            e.seen.pause = config.pause();
            e.seen.key = true;
            (0..5).for_each(|_| _ = e.after(50).music());
            e.seen.key = false;
            let waited = (0..200).find(|_| e.after(20).music().0 == 100).unwrap() as f32 * 0.02;
            assert!(waited < seconds * 0.5 + 0.05 && waited > (seconds * 0.5).min(1.0) - 0.05, "{seconds}: {waited}, the rest is the fade");
        }
    }

    #[test]
    fn the_game_is_closed_while_alive() {
        let mut e = Evening::new(Preset::Standard);
        e.cs2("live", "playing", "me", 100).music();
        e.seen.front = None;
        assert_eq!(e.after(11_000).music().0, 40, "a report every 10 seconds is enough");
        assert_eq!(e.after(3_000).music().0, 100);
        // other games may report less often
        e.scene.report(Report { game: "dota2".into(), told: Told { playing: Some(true), ..Told::default() } }, e.now);
        assert_eq!(e.after(20_000).music().0, 40);
        assert_eq!(e.after(6_000).music().0, 100);
    }

    #[test]
    fn every_preset_in_every_moment() {
        // (alive, someone talks) -> music; 0 = pause
        for (preset, dead, alive, dead_talk, alive_talk) in
            [(Preset::Standard, 100, 40, 20, 20), (Preset::Focus, 100, 0, 20, 0), (Preset::Relaxed, 100, 65, 100, 65), (Preset::Friends, 100, 100, 20, 20)]
        {
            for (health, others, expected) in [(0, false, dead), (100, false, alive), (0, true, dead_talk), (100, true, alive_talk)] {
                let mut e = Evening::new(preset);
                e.seen.others = others;
                assert_eq!(e.cs2("live", "playing", "me", health).music().0, expected, "{preset:?}, health {health}, talking {others}");
            }
        }
    }

    #[test]
    fn games_without_reports_count_while_in_front() {
        let mut e = Evening::new(Preset::Standard);
        e.seen.front = Some("valorant");
        assert_eq!(e.music().0, 40);
        assert!(e.scene.look(e.seen, e.now).0.guessed);
        e.seen.front = None;
        assert_eq!(e.music().0, 100);
        e.seen.front = Some("cs2");
        assert_eq!(e.music().0, 100, "CS2 will report by itself");
        e.seen.connected = false;
        assert_eq!(e.music().0, 40, "not connected: a game like any other");
    }
}
