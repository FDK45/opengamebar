//! Macht aus dem, was die App beobachtet, eine Aussage: Wer spricht, laeuft die Runde, liegt das Spiel vorn?
//! Ohne Betriebssystem, damit sich ganze Ablaeufe testen lassen.
use crate::games::{self, Report};
use crate::rules::{Hold, Situation};
use std::time::{Duration, Instant};

/// Beobachtung eines Augenblicks
#[derive(Clone, Copy, Default)]
pub struct Seen<'a> {
    /// Spiel im Vordergrund
    pub front: Option<&'a str>,
    /// Die Sprechtaste des Spiels ist unten
    pub key: bool,
    /// Man selbst spricht laut TeamSpeak oder Mikrofon
    pub my_voice: bool,
    /// Jemand im Voice-Chat spricht
    pub others: bool,
}

#[derive(Default)]
pub struct Scene {
    report: Option<(Report, Instant)>,
    game: Option<String>,
    me: Hold,
}

impl Scene {
    /// Meldung eines Spiels. Ohne Aussage gilt der letzte Stand weiter.
    pub fn report(&mut self, new: Report, now: Instant) {
        let before = self.report.take().filter(|(r, _)| r.game == new.game).and_then(|(r, _)| r.playing);
        self.report = Some((Report { playing: new.playing.or(before), ..new }, now));
    }

    /// Das laufende oder zuletzt gesehene Spiel
    pub fn game(&self) -> Option<&str> {
        self.game.as_deref()
    }

    /// Wie das Spiel es meldet
    pub fn alive(&self) -> Option<bool> {
        self.report.as_ref().and_then(|(r, _)| r.playing)
    }

    /// Liefert die Lage und ob gerade ueber die Sprechtaste im Spiel gesprochen wird.
    pub fn look(&mut self, seen: Seen, now: Instant) -> (Situation, bool) {
        // Bleiben die regelmaessigen Meldungen aus, ist das Spiel zu
        if self.report.as_ref().is_some_and(|(r, t)| now.duration_since(*t) > games::silence(&r.game)) {
            self.report = None;
        }
        let last = self.report.as_ref().map(|(r, _)| r);
        // auch nach Alt+Tab ist das zuletzt gesehene Spiel gemeint
        self.game = last.map(|r| r.game.clone()).or(seen.front.map(Into::into)).or(self.game.take());
        // auf dem Desktop und beim Schreiben im Chat ist die Sprechtaste nur ein Buchstabe
        let typing = last.is_some_and(|r| r.typing);
        let key = seen.key && seen.front.is_some() && !typing;
        let talking = key || seen.my_voice;
        let situation = Situation {
            playing: games::playing(seen.front, last),
            game: self.game.clone(),
            in_game: seen.front.is_some(),
            someone_talks: seen.others,
            // sofort da, und ueber Sprechpausen hinweg gehalten
            i_talk: self.me.update(now, talking) || talking,
        };
        (situation, key)
    }
}

/// So lange darf ein Spiel schweigen, das sich alle 10 Sekunden meldet
pub const HEARTBEAT: Duration = Duration::from_secs(13);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{MUSIC, Preset};
    use crate::rules::mix;

    /// Ein Abend mit CS2, mit den Meldungen, wie das Spiel sie schickt
    struct Evening {
        scene: Scene,
        now: Instant,
        seen: Seen<'static>,
        preset: Preset,
    }

    impl Evening {
        fn new(preset: Preset) -> Self {
            Evening { scene: Scene::default(), now: Instant::now(), seen: Seen { front: Some("cs2"), ..Seen::default() }, preset }
        }

        fn cs2(&mut self, phase: &str, activity: &str, player: &str, health: u32) -> &mut Self {
            let map = if phase.is_empty() { String::new() } else { format!(r#""map":{{"phase":"{phase}"}},"#) };
            let text =
                format!(r#"{{{map}"auth":{{"token":"t"}},"provider":{{"steamid":"me"}},"player":{{"steamid":"{player}","activity":"{activity}","state":{{"health":{health}}}}}}}"#);
            self.scene.report(games::report(text.as_bytes(), "t").unwrap(), self.now);
            self
        }

        fn after(&mut self, ms: u64) -> &mut Self {
            self.now += Duration::from_millis(ms);
            self
        }

        /// (Musik in Prozent, Voice-Chat wird stummgeschaltet)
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
        assert_eq!(e.cs2("live", "playing", "mate", 100).music().0, 100, "dead, watching a mate");
        assert_eq!(e.cs2("live", "playing", "me", 100).music().0, 40, "next round");
        assert_eq!(e.cs2("intermission", "playing", "me", 100).music().0, 100, "half-time");
        assert_eq!(e.cs2("gameover", "playing", "me", 100).music().0, 100, "match over");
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
        e.seen.my_voice = true;
        assert_eq!(e.music().0, 20, "at once");
        e.after(200).music();
        e.seen.my_voice = false;
        assert_eq!(e.after(700).music().0, 20, "taking a breath");
        assert_eq!(e.after(600).music().0, 100, "finished");
        // die Taste loszulassen oeffnet den Voice-Chat trotzdem sofort
        e.seen.key = true;
        e.music();
        assert!(e.after(200).music().1);
        e.seen.key = false;
        assert_eq!(e.after(50).music(), (20, false));
    }

    #[test]
    fn the_game_is_closed_while_alive() {
        let mut e = Evening::new(Preset::Standard);
        e.cs2("live", "playing", "me", 100).music();
        e.seen.front = None;
        assert_eq!(e.after(11_000).music().0, 40, "a report every 10 seconds is enough");
        assert_eq!(e.after(3_000).music().0, 100);
        // andere Spiele duerfen sich seltener melden
        e.scene.report(Report { game: "dota2".into(), playing: Some(true), typing: false }, e.now);
        assert_eq!(e.after(20_000).music().0, 40);
        assert_eq!(e.after(6_000).music().0, 100);
    }

    #[test]
    fn every_preset_in_every_moment() {
        // (lebt, jemand spricht) -> Musik; 0 = Pause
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
        e.seen.front = None;
        assert_eq!(e.music().0, 100);
        e.seen.front = Some("cs2");
        assert_eq!(e.music().0, 100, "CS2 not connected: nobody knows whether you are alive");
    }
}
