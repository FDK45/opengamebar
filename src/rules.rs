//! Entscheidungen ohne Windows: wer stumm wird und wann Musik pausiert.
use crate::config::{GAME, Only, Rule, When};
use std::collections::{BTreeMap, BTreeSet};

pub struct MicSession {
    pub id: String,
    /// einheitlicher Name aus `config::voice_app`
    pub app: String,
    pub muted: bool,
}

/// Vergleicht gewuenscht und tatsaechlich. Liefert (Index, stumm) fuer jede noetige Aenderung.
/// `ours` enthaelt nur Sitzungen, die wir selbst stummgeschaltet haben; eine
/// Stummschaltung des Nutzers bleibt dadurch unangetastet.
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

/// Was gerade passiert, unabhaengig vom Spiel und vom Voice-Programm
#[derive(Default, Clone, Debug)]
pub struct Situation {
    /// Prozessname des Spiels
    pub game: Option<String>,
    /// das Spiel ist im Vordergrund
    pub in_game: bool,
    pub playing: bool,
    /// das Spiel meldet, dass man gerade nicht spielt; ohne Meldung weiss man es nicht
    pub out: bool,
    /// Man lebt, und es wird eng
    pub tight: bool,
    /// Man ist aus der Runde und schaut den anderen zu
    pub watching: bool,
    pub someone_talks: bool,
    pub i_talk: bool,
}

/// Programm -> Lautstaerke in Prozent der normalen. Bei mehreren Regeln gewinnt die leiseste.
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
        };
        let allowed = match rule.only {
            Only::Anytime => true,
            Only::InGame => now.in_game,
            Only::WhilePlaying => now.playing,
        };
        let app = if rule.app == GAME { now.game.clone() } else { Some(rule.app.clone()) };
        if let (true, true, Some(app)) = (active, allowed, app) {
            let percent = result.entry(app).or_insert(100);
            *percent = rule.percent.min(*percent);
        }
    }
    result
}

/// Weshalb der Mix gerade so ist, in wenigen Worten fuer das Overlay
pub fn why(now: &Situation) -> &'static str {
    use crate::i18n::tr;
    if now.i_talk {
        tr("You are talking", "Du sprichst")
    } else if now.someone_talks {
        tr("Someone is talking", "Jemand spricht")
    } else if now.playing && now.tight {
        tr("It gets tight", "Es wird eng")
    } else if now.playing {
        tr("The round is on", "Runde läuft")
    } else if now.in_game && now.watching {
        tr("You are watching", "Du schaust zu")
    } else if now.in_game && now.out {
        tr("Not in a round", "Nicht in der Runde")
    } else {
        tr("Back to normal", "Wieder normal")
    }
}

/// Welche Aenderungen des Mix das Overlay nennt. In einem Gespraech wechselt er staendig, das zeigt
/// es nur ab und zu.
#[derive(Default)]
pub struct Announce {
    talked: bool,
    last_talk: Option<std::time::Instant>,
}

impl Announce {
    /// Bei jeder Aenderung aufrufen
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

/// Darf die Musik voll aufdrehen? Beim Zuschauen, solange niemand spricht und keine Regel sie
/// leiser haben will. `music`: was die Regeln fuer sie ergeben.
pub fn full_music(music: Option<u8>, now: &Situation) -> bool {
    now.in_game && now.watching && !now.someone_talks && !now.i_talk && music.is_none_or(|percent| percent == 100)
}

/// Stellt die Regeln, die gerade fuer eines der Programme `apps` gelten, so ein, dass `percent` herauskommt.
pub fn retune(rules: &mut [Rule], now: &Situation, apps: &[&str], percent: u8) {
    let applies = |r: &Rule| r.percent > 0 && mix(std::slice::from_ref(r), now).keys().any(|a| apps.contains(&a.as_str()));
    let Some(quietest) = rules.iter().filter(|r| applies(r)).map(|r| r.percent).min() else { return };
    // lauter: keine darf mehr leiser sein; leiser: es genuegt die, die sich durchsetzt
    for rule in rules.iter_mut().filter(|r| applies(r)) {
        if if percent > quietest { rule.percent < percent } else { rule.percent == quietest } {
            rule.percent = percent;
        }
    }
}

/// Warum ein Programm gerade leiser ist: der Ausloeser der Regel, die sich durchgesetzt hat.
/// Statt der gemeinsamen Sprech-Regel kommt die genaue Antwort, wer spricht.
pub fn reason(rules: &[Rule], now: &Situation, app: &str) -> Option<When> {
    let quietest = *mix(rules, now).get(app).filter(|percent| **percent < 100)?;
    let rule = rules.iter().find(|r| r.app == app && r.percent == quietest && mix(std::slice::from_ref(r), now).contains_key(app))?;
    Some(match rule.when {
        When::AnyoneTalks if now.i_talk => When::ITalk,
        When::AnyoneTalks => When::SomeoneTalks,
        when => when,
    })
}

/// Haelt das Spiel gleich gut hoerbar, waehrend jemand spricht.
///
/// Stimmen verdecken das Spiel umso mehr, je lauter sie dagegen sind. Der Ausgleich hebt das Spiel
/// um genau diese Verdeckung an: gleich laut = 3 dB, hoechstens 6 dB, damit Schuesse nicht
/// erschrecken. Was ueber 100 % hinausginge, wird stattdessen den anderen abgezogen.
/// `game` und `voice`: Pegel in dB, soweit messbar; `volume`: eingestellte Lautstaerke des Spiels.
/// Liefert die Faktoren fuer (Spiel, Voice-Chat und Musik).
pub fn balance(game: Option<f32>, voice: Option<f32>, someone_talks: bool, volume: f32) -> (f32, f32) {
    let boost = match (game, voice) {
        (Some(game), Some(voice)) if someone_talks => (10.0 * (1.0 + 10_f32.powf((voice - game) / 10.0)).log10()).min(6.0),
        _ => 3.0, // wie laut man sich selbst hoert, laesst sich nicht messen
    };
    let want = 10_f32.powf(boost / 20.0);
    let game = want.min(1.0 / volume.clamp(0.05, 1.0));
    (game, game / want)
}

/// Mittlerer Pegel ueber einige Sekunden, in dB. Stille zaehlt nicht mit.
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

/// Veraenderte Lautstaerke eines Programms
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Debug)]
pub struct Ducked {
    /// Lautstaerke, die der Nutzer eingestellt hat
    pub normal: f32,
    /// Anteil davon, der gerade gilt
    pub factor: f32,
}

impl Ducked {
    /// Ein Schritt des Uebergangs in Richtung `target`: schnell leiser, sanfter zurueck.
    pub fn step(&mut self, target: f32, seconds: f32) {
        // weit ueber der normalen Lautstaerke (beim Zuschauen) muss es entsprechend schneller gehen
        let speed = seconds * if target < self.factor { 6.0 * self.factor.max(1.0) } else { 2.0 };
        self.factor = if (target - self.factor).abs() <= speed { target } else { self.factor + speed * (target - self.factor).signum() };
    }

    /// Ein Schritt eines ruhigen Uebergangs, wenn niemand darauf wartet, etwas zu verstehen.
    /// Gleiche Schritte der Wurzel klingen gleichmaessig; gleiche Schritte des Reglers wirken unten
    /// wie ein Sprung und oben wie Stillstand. Von einem Drittel auf voll dauert es knapp 2 s.
    pub fn glide(&mut self, target: f32, step: f32) {
        let (from, to) = (self.volume().sqrt(), (self.normal * target).clamp(0.0, 1.0).sqrt());
        self.factor = if (to - from).abs() <= step { target } else { (from + step * (to - from).signum()).powi(2) / self.normal };
    }

    pub fn volume(&self) -> f32 {
        (self.normal * self.factor).clamp(0.0, 1.0)
    }

    /// Der Nutzer regelt selbst. Was er einstellt, gilt sofort und bleibt.
    /// Waehrend eine Regel wirkt, stellt er damit deren Staerke ein (Ergebnis: neue Prozent der
    /// Regel); danach ist es wieder so laut wie zuvor. Ohne Regel gilt es als normale Lautstaerke.
    /// `goal`: Anteil, auf den es gerade zugeht. `rule`: Anteil, den davon die Regel verlangt; der
    /// Rest kommt vom Ausgleich, der ohnehin dazukommt und deshalb nicht in die Regel gehoert.
    pub fn user_set(&mut self, volume: f32, goal: f32, rule: Option<f32>) -> Option<u8> {
        let aim = aim(self.volume(), (self.normal * goal).clamp(0.0, 1.0), volume);
        self.normal = if rule.is_some() { self.normal.max(aim) } else { aim };
        self.factor = if self.normal > 0.0 { volume / self.normal } else { 1.0 };
        let balance = goal.max(0.001) / rule?.max(0.001);
        Some((aim / self.normal.max(0.01) / balance * 100.0).round().clamp(5.0, 100.0) as u8)
    }
}

impl Ducked {
    /// Der Nutzer regelt, waehrend nur der Ausgleich wirkt (`goal` = dessen Anteil).
    pub fn unbalance(&mut self, volume: f32, goal: f32) {
        self.normal = (aim(self.volume(), (self.normal * goal).clamp(0.0, 1.0), volume) / goal).clamp(0.0, 1.0);
        self.factor = if self.normal > 0.0 { volume / self.normal } else { 1.0 };
    }
}

/// Was der Nutzer meint, wenn er mitten in einem Uebergang von `now` nach `goal` auf `volume` stellt.
/// Der Zwischenstand ist zufaellig und darf nicht zur Einstellung werden.
pub fn aim(now: f32, goal: f32, volume: f32) -> f32 {
    if (now - goal).abs() < 0.005 {
        volume
    } else if now < goal {
        // wird lauter: noch lauter stellen darf das Ziel nicht senken, leiser heisst "so bleiben"
        if volume > now { goal.max(volume) } else { volume }
    } else if volume < now {
        // wird leiser: leiser stellen darf das Ziel nicht heben
        goal.min(volume)
    } else {
        (goal + volume - now).min(1.0)
    }
}

/// Tempo fuer `glide`, mit dem ein Wechsel der Lautstaerke genau `seconds` dauert
pub fn fade_speed(from: f32, to: f32, seconds: f32) -> f32 {
    ((to.clamp(0.0, 1.0).sqrt() - from.clamp(0.0, 1.0).sqrt()).abs() / seconds.max(0.05)).max(0.01)
}

/// Haelt einen flackernden Zustand (Sprechpausen) eine Weile fest.
#[derive(Default)]
pub struct Hold {
    since: Option<std::time::Instant>,
    last: Option<std::time::Instant>,
}

impl Hold {
    /// Wahr, sobald es 0,15 s anhaelt (kein Benachrichtigungston), bis `keep` danach.
    pub fn update(&mut self, now: std::time::Instant, active: bool, keep: std::time::Duration) -> bool {
        use std::time::Duration;
        if self.last.is_some_and(|t| now.duration_since(t) > keep) {
            *self = Hold::default();
        }
        if active {
            self.since.get_or_insert(now);
            self.last = Some(now);
        }
        matches!((self.since, self.last), (Some(a), Some(b)) if b.duration_since(a) >= Duration::from_millis(150))
    }
}

/// Bleibt nach dem letzten Mal noch 3 s wahr. Zwischen zwei Titeln meldet ein Player kurz Stille,
/// deshalb darf nicht gleich der ganze Mix wechseln.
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

/// Pausiert beim Leben und setzt nur fort, was wir selbst pausiert haben.
#[derive(Default)]
pub struct MusicRule {
    pub paused_by_us: bool,
    /// Seit unserer Pause stand die Musik wirklich still
    stopped: bool,
    was_alive: bool,
}

impl MusicRule {
    /// Was der Player meldet. Laeuft die Musik trotz unserer Pause wieder, hat der Nutzer sie gestartet,
    /// egal womit. Ab dann entscheidet er: Haelt er sie wieder an, bleibt sie nach der Runde aus.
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

/// Waechst, solange man zu laut ist, und geht nach dem Leiserwerden schnell zurueck.
#[derive(Default)]
pub struct Alarm {
    /// 0 = aus, bis 1 = ganzer Bildschirm
    pub level: f32,
    /// Sekunden, die es schon zu laut ist
    over: f32,
}

impl Alarm {
    pub const START: f32 = 0.08;
    /// Eine kurze Spitze ist kein Grund, ueber dem Spiel etwas aufleuchten zu lassen
    const PATIENCE: f32 = 0.6;

    /// `excess`: Abstand ueber der Grenze. Wer viel zu laut ist, sieht die Warnung schneller wachsen.
    pub fn update(&mut self, seconds: f32, excess: Option<f32>, growth: f32) -> f32 {
        self.over = if excess.is_some() { self.over + seconds } else { 0.0 };
        // Anfang und Ende blenden weich, der Teil dazwischen waechst mit der Lautstaerke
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
    fn talking_counts_the_same_for_me_and_others_and_says_who_it_was() {
        let rules = crate::config::Preset::Standard.rules();
        let music = |now: &Situation| (mix(&rules, now).get("music").copied(), reason(&rules, now, "music"));
        assert_eq!(music(&Situation::default()), (None, None));
        assert_eq!(music(&Situation { i_talk: true, ..Default::default() }), (Some(20), Some(When::ITalk)));
        assert_eq!(music(&Situation { someone_talks: true, ..Default::default() }), (Some(20), Some(When::SomeoneTalks)));
        assert_eq!(music(&Situation { playing: true, ..Default::default() }), (Some(40), Some(When::Playing)));
    }

    #[test]
    fn leiseste_regel_gewinnt_und_bedingungen_zaehlen() {
        let rules = [on(When::SomeoneTalks, "spotify", 40, Only::Anytime), on(When::ITalk, "spotify", 20, Only::Anytime), on(When::SomeoneTalks, GAME, 70, Only::WhilePlaying)];
        let mut now = Situation { game: Some("dota2".into()), someone_talks: true, ..Situation::default() };
        assert_eq!(mix(&rules, &now), BTreeMap::from([("spotify".into(), 40)]));
        now.i_talk = true;
        now.playing = true;
        assert_eq!(mix(&rules, &now), BTreeMap::from([("spotify".into(), 20), ("dota2".into(), 70)]));
        assert!(mix(&rules, &Situation::default()).is_empty());
        // ausgeschaltet zaehlt nicht
        assert!(mix(&[Rule::new(When::ITalk, "spotify", 20, Only::Anytime)], &now).is_empty());
    }

    #[test]
    fn ausgleich_folgt_der_verdeckung_und_bleibt_begrenzt() {
        let db = |f: f32| 20.0 * f.log10();
        let (game, others) = balance(Some(-20.0), Some(-20.0), true, 0.5);
        assert!((db(game) - 3.0).abs() < 0.1 && others == 1.0);
        assert!(db(balance(Some(-10.0), Some(-30.0), true, 0.5).0) < 0.1, "leise Stimme stoert nicht");
        assert!((db(balance(Some(-50.0), Some(-5.0), true, 0.2).0) - 6.0).abs() < 0.01, "Obergrenze");
        // Spiel schon auf 100 %: die anderen werden leiser, der Abstand stimmt trotzdem
        let (game, others) = balance(Some(-20.0), Some(-20.0), true, 1.0);
        assert!(game == 1.0 && (db(others) + 3.0).abs() < 0.1);
        assert!((db(balance(None, None, false, 0.5).0) - 3.0).abs() < 0.1);
    }

    #[test]
    fn pegel_ueber_sekunden() {
        let mut l = Loudness::default();
        assert_eq!(l.db(), None);
        (0..200).for_each(|_| l.update(0.1, 0.1));
        l.update(0.0, 0.1);
        assert!((l.db().unwrap() + 20.0).abs() < 0.1);
        l.update(1.0, 0.1); // ein Schuss aendert wenig
        assert!(l.db().unwrap() < -6.0);
    }

    #[test]
    fn uebergang_und_eigenes_nachregeln() {
        let mut d = Ducked { normal: 0.8, factor: 1.0 };
        d.step(0.5, 0.05);
        assert!(d.factor < 1.0 && d.factor > 0.5);
        (0..10).for_each(|_| d.step(0.5, 0.05));
        assert_eq!((d.factor, d.volume()), (0.5, 0.4));
        // waehrend die Regel wirkt, aendert man ihre Staerke, nicht die normale Lautstaerke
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
        // und genauso wieder zurueck, genau auf die alte Lautstaerke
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
        // Regel 20 %, der Ausgleich halbiert zusaetzlich: zu hoeren sind 10 %
        let mut d = Ducked { normal: 1.0, factor: 0.1 };
        assert_eq!(d.user_set(0.15, 0.1, Some(0.2)), Some(30), "louder must raise the rule");
        let mut d = Ducked { normal: 1.0, factor: 0.1 };
        assert_eq!(d.user_set(0.05, 0.1, Some(0.2)), Some(10));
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
        // normal 50 %, beim Reden auf 70 % angehoben, einmal 5 % leiser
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
    fn sprechpausen_und_kurze_toene() {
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
        // angehalten zur Runde, danach geht es weiter
        let mut music = MusicRule::default();
        assert_eq!(music.update(true, true, true), Some(Music::Pause));
        music.notice(true); // der Player meldet sich verspaetet
        music.notice(false);
        assert_eq!(music.update(true, false, false), Some(Music::Resume));
        // schon vor der Runde aus: bleibt aus
        assert_eq!((music.update(true, true, false), music.update(true, false, false)), (None, None));
        // mitten in der Runde gestartet und wieder angehalten: bleibt aus
        assert_eq!(music.update(true, true, true), Some(Music::Pause));
        [false, true, true, false].into_iter().for_each(|playing| music.notice(playing));
        assert_eq!(music.update(true, false, false), None);
        // mitten in der Runde gestartet: laeuft weiter, die naechste Runde haelt wieder an
        assert_eq!(music.update(true, true, true), Some(Music::Pause));
        [false, true].into_iter().for_each(|playing| music.notice(playing));
        assert_eq!(music.update(true, false, true), None);
        assert_eq!(music.update(true, true, true), Some(Music::Pause));
    }

    /// Focus haelt die Musik an, obwohl keine laeuft: Das darf nicht als Musik zaehlen
    #[test]
    fn a_pause_that_paused_nothing_is_not_music() {
        let mut music = MusicRule::default();
        assert_eq!(music.update(true, true, false), None);
        assert!(music.is_paused() && !music.paused_by_us);
    }

    #[test]
    fn warnung_waechst_und_verschwindet() {
        let mut alarm = Alarm::default();
        assert_eq!(alarm.update(0.1, None, 8.0), 0.0);
        // eine kurze Spitze zeigt nichts, auch nicht mehrmals hintereinander
        for _ in 0..5 {
            assert!((0..5).all(|_| alarm.update(0.1, Some(0.16), 8.0) == 0.0));
            alarm.update(0.1, None, 8.0);
        }
        let start: Vec<f32> = (0..12).map(|_| alarm.update(0.1, Some(0.16), 8.0)).collect();
        assert!(start.windows(2).all(|w| w[1] - w[0] < 0.04), "blendet ein: {start:?}");
        assert!((0.05..0.15).contains(&start[11]));
        (0..38).for_each(|_| {
            alarm.update(0.1, Some(0.16), 8.0);
        });
        assert!((0.4..0.7).contains(&alarm.level), "{}", alarm.level);
        (0..60).for_each(|_| {
            alarm.update(0.1, Some(0.16), 8.0);
        });
        assert_eq!(alarm.level, 1.0);
        // kurzes Luftholen setzt nicht zurueck, Ruhe schon
        alarm.update(0.3, None, 8.0);
        assert!(alarm.level > 0.7);
        let end: Vec<f32> = (0..30).map(|_| alarm.update(0.1, None, 8.0)).collect();
        assert!(end.contains(&0.0) && end.iter().filter(|l| (0.001..Alarm::START).contains(*l)).count() >= 4, "blendet aus: {end:?}");
    }

    #[test]
    fn wer_viel_zu_laut_ist_wird_schneller_gewarnt() {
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
    fn eigene_stummschaltung_des_nutzers_bleibt() {
        let none = BTreeSet::new();
        assert!(mute_changes(&[mic("a", "discord", true)], &none, &["discord".into()]).is_empty());
        assert!(mute_changes(&[mic("a", "discord", true)], &none, &[]).is_empty());
    }

    #[test]
    fn spaete_sitzung_wird_auch_stumm() {
        let ours = BTreeSet::from(["a".to_string()]);
        let list = [mic("a", "discord", true), mic("b", "teamspeak", false)];
        assert_eq!(mute_changes(&list, &ours, &["discord".into(), "teamspeak".into()]), [(1, true)]);
    }

    #[test]
    fn abgewaehltes_programm_wird_wieder_frei() {
        let ours = BTreeSet::from(["a".to_string(), "b".to_string()]);
        let list = [mic("a", "discord", true), mic("b", "teamspeak", true)];
        assert_eq!(mute_changes(&list, &ours, &["teamspeak".into()]), [(0, false)]);
    }

    #[test]
    fn setzt_nur_eigene_pausen_fort() {
        let mut rule = MusicRule::default();
        assert_eq!(rule.update(true, true, true), Some(Music::Pause));
        assert_eq!(rule.update(true, true, false), None);
        assert_eq!(rule.update(true, false, false), Some(Music::Resume));
        // Nutzer hat selbst pausiert: nach dem Tod bleibt es still
        assert_eq!(rule.update(true, true, false), None);
        assert_eq!(rule.update(true, false, false), None);
    }

    #[test]
    fn abschalten_setzt_fort() {
        let mut rule = MusicRule::default();
        rule.update(true, true, true);
        assert_eq!(rule.update(false, true, false), Some(Music::Resume));
    }
}
