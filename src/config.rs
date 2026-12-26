//! Einstellungen und Tastenkuerzel. Reine Daten, ohne Windows.
use crate::effort::Sound;
use crate::i18n::tr;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const CTRL: u8 = 1;
pub const ALT: u8 = 2;
pub const SHIFT: u8 = 4;
pub const WIN: u8 = 8;
pub const VOLUME_DOWN: u32 = 0xAE;
pub const VOLUME_UP: u32 = 0xAF;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Action {
    VolumeUp,
    VolumeDown,
    Mute,
    PlayPause,
    Next,
    Previous,
    AutoMix,
    Drunk,
    LoudWarning,
    NoiseFilter,
    Overlay,
    Panel,
    Screenshot,
    Record,
}

impl Action {
    pub const ALL: [Action; 14] = [
        Action::VolumeUp,
        Action::VolumeDown,
        Action::Mute,
        Action::PlayPause,
        Action::Next,
        Action::Previous,
        Action::AutoMix,
        Action::Drunk,
        Action::LoudWarning,
        Action::NoiseFilter,
        Action::Overlay,
        Action::Panel,
        Action::Screenshot,
        Action::Record,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Action::VolumeUp => tr("Volume up", "Lauter"),
            Action::VolumeDown => tr("Volume down", "Leiser"),
            Action::Mute => tr("Mute on/off", "Stumm an/aus"),
            Action::PlayPause => tr("Play / pause", "Wiedergabe / Pause"),
            Action::Next => tr("Next track", "Nächster Titel"),
            Action::Previous => tr("Previous track", "Voriger Titel"),
            Action::AutoMix => tr("Mix rules on/off", "Mix-Regeln an/aus"),
            Action::Drunk => tr("Drunk Mode on/off", "Drunk Mode an/aus"),
            Action::LoudWarning => tr("Loudness warning on/off", "Lautstärke-Warnung an/aus"),
            Action::NoiseFilter => tr("Noise filter on/off", "Rauschfilter an/aus"),
            Action::Overlay => tr("Overlay on/off", "Overlay an/aus"),
            Action::Panel => tr("Open/hide OpenGameBar", "OpenGameBar öffnen/ausblenden"),
            Action::Screenshot => "Screenshot",
            Action::Record => tr("Start/stop recording", "Aufnahme starten/stoppen"),
        }
    }

    pub fn has_app(self) -> bool {
        matches!(self, Action::VolumeUp | Action::VolumeDown | Action::Mute)
    }

    pub fn has_step(self) -> bool {
        matches!(self, Action::VolumeUp | Action::VolumeDown)
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Binding {
    pub enabled: bool,
    pub mods: u8,
    pub key: u32,
    pub action: Action,
    /// Programmname ohne .exe, leer = Programm im Vordergrund
    pub app: String,
    /// Prozentpunkte
    pub step: u8,
    pub only_in_game: bool,
}

impl Binding {
    pub fn new(mods: u8, key: u32, action: Action, app: &str, step: u8, only_in_game: bool) -> Self {
        Binding { enabled: true, mods, key, action, app: app.into(), step, only_in_game }
    }
}

/// Passendes Kuerzel: exakte Zusatztasten gewinnen. Im Spiel stoeren zusaetzlich
/// gehaltenes Strg/Umschalt (Ducken, Gehen) nicht.
pub fn find(bindings: &[Binding], key: u32, mods: u8, in_game: bool) -> Option<&Binding> {
    bindings
        .iter()
        .filter(|b| b.enabled && b.key == key && (in_game || !b.only_in_game))
        .filter(|b| b.mods == mods || (in_game && b.mods & !mods == 0 && (mods & !b.mods) & !(CTRL | SHIFT) == 0))
        .max_by_key(|b| b.mods.count_ones())
}

/// Welche Kombinationen der Lautstaerketasten die App abfaengt: genau die, fuer die `find` etwas
/// findet. Sonst waere das Rad tot oder regelte Windows mit. Bit = Zusatztasten, lauter ab Bit 16.
pub fn wheel_mask(bindings: &[Binding], in_game: bool) -> u32 {
    let bit = |key, up: u32| (0..16u8).filter(|mods| find(bindings, key, *mods, in_game).is_some()).fold(0, |all, mods| all | 1 << (mods as u32 + up));
    bit(VOLUME_DOWN, 0) | bit(VOLUME_UP, 16)
}

/// Index eines anderen Kuerzels mit derselben Kombination.
pub fn conflict(bindings: &[Binding], candidate: &Binding, own: Option<usize>) -> Option<usize> {
    bindings.iter().enumerate().find(|(i, b)| Some(*i) != own && b.key == candidate.key && b.mods == candidate.mods).map(|(i, _)| i)
}

/// Steht in einer Regel fuer das Spiel, das gerade laeuft
pub const GAME: &str = "game";
/// Steht in Regeln und Kuerzeln fuer den eingestellten Musik-Player
pub const MUSIC: &str = "music";
/// Unter diesem Namen stehen die Regeln des Drunk Mode neben denen der Spiele
pub const DRUNK: &str = "drunk-mode";
/// Vorschlaege fuer die Auswahl. Es geht jeder Player, den die Mediensteuerung des Systems kennt.
pub const PLAYERS: [&str; 7] = ["spotify", "applemusic", "deezer", "tidal", "foobar2000", "musicbee", "vlc"];

/// Ausloeser einer Mix-Regel
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum When {
    /// Man spielt gerade aktiv, zum Beispiel lebt man in der Runde
    Playing,
    /// Im Voice-Chat spricht jemand
    SomeoneTalks,
    /// Man spricht selbst
    ITalk,
    /// Jemand spricht, man selbst oder andere
    AnyoneTalks,
    /// Es wird eng: Man lebt, und die Bombe liegt oder es ist kaum noch Leben uebrig. Wie viele noch
    /// leben, verraet CS2 nur Zuschauern.
    Tight,
    /// Im Spiel, aber gerade nicht in der Runde: tot, im Warmup, im Menue
    Out,
}

impl When {
    pub const ALL: [When; 6] = [When::Playing, When::Tight, When::Out, When::AnyoneTalks, When::SomeoneTalks, When::ITalk];

    /// Haengt nur vom Reden ab, laesst sich also auf Spiel oder Runde einschraenken
    pub fn is_talk(self) -> bool {
        matches!(self, When::AnyoneTalks | When::SomeoneTalks | When::ITalk)
    }

    pub fn name(self) -> &'static str {
        match self {
            When::Playing => tr("I am playing a round", "ich in der Runde lebe"),
            When::AnyoneTalks => tr("anyone talks, me or others", "jemand spricht, ich oder andere"),
            When::SomeoneTalks => tr("others talk in voice chat", "andere im Voice-Chat sprechen"),
            When::ITalk => tr("I am talking", "ich spreche"),
            When::Tight => tr("it gets tight (bomb, low health)", "es eng wird (Bombe, kaum Leben)"),
            When::Out => tr("I am dead or waiting", "ich tot bin oder warte"),
        }
    }
}

/// Einschraenkung einer Mix-Regel
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Only {
    Anytime,
    InGame,
    WhilePlaying,
}

impl Only {
    pub const ALL: [Only; 3] = [Only::Anytime, Only::InGame, Only::WhilePlaying];

    pub fn name(self) -> &'static str {
        match self {
            Only::Anytime => tr("at any time", "jederzeit"),
            Only::InGame => tr("only in a game", "nur im Spiel"),
            Only::WhilePlaying => tr("only during a round", "nur in der Runde"),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Rule {
    pub enabled: bool,
    pub when: When,
    /// Programm oder `GAME`
    pub app: String,
    /// Lautstaerke in Prozent der normalen; 0 = anhalten (nur die Musik)
    pub percent: u8,
    pub only: Only,
}

impl Rule {
    pub fn new(when: When, app: &str, percent: u8, only: Only) -> Self {
        Rule { enabled: false, when, app: app.into(), percent, only }
    }
}

/// Fertige Regelsaetze. Das Spiel selbst bleibt immer laut: Schritte und Schuesse sind wichtiger.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Preset {
    Standard,
    Focus,
    Relaxed,
    Friends,
    /// Drunk Mode
    MusicFirst,
    FiftyFifty,
}

impl Preset {
    pub const ALL: [Preset; 4] = [Preset::Standard, Preset::Focus, Preset::Relaxed, Preset::Friends];
    pub const DRUNK: [Preset; 2] = [Preset::MusicFirst, Preset::FiftyFifty];

    pub fn name(self) -> &'static str {
        match self {
            Preset::Standard => tr("Quieter in the round", "In der Runde leiser"),
            Preset::Focus => tr("Paused in the round", "In der Runde Pause"),
            Preset::Relaxed => tr("Only a bit quieter", "Nur etwas leiser"),
            Preset::Friends => tr("Only when talking", "Nur beim Reden"),
            Preset::MusicFirst => tr("Music over game", "Musik lauter als Spiel"),
            Preset::FiftyFifty => tr("Both equally loud", "Beides gleich laut"),
        }
    }

    /// Die Werte in Kurzform. Sie kommen aus den Regeln selbst und stimmen deshalb immer.
    pub fn short(self) -> String {
        let value = |when, app: &str| self.rules().iter().find(|r| r.when == when && r.app == app).map(|r| r.percent);
        let text = |p: Option<u8>| match p {
            None => tr("unchanged", "unverändert").to_string(),
            Some(0) => tr("pause", "Pause").into(),
            Some(p) => format!("{p} %"),
        };
        if Preset::DRUNK.contains(&self) {
            return format!("{} {} · {} {}", tr("Music", "Musik"), text(value(When::Playing, MUSIC)), tr("Game", "Spiel"), text(value(When::Playing, GAME)));
        }
        format!("{} {} · {} {}", tr("Round", "Runde"), text(value(When::Playing, MUSIC)), tr("Talking", "Reden"), text(value(When::AnyoneTalks, MUSIC)))
    }

    pub fn detail(self) -> &'static str {
        match self {
            Preset::Standard => tr(
                "Music gets quieter while you are alive, and even quieter when you or others talk",
                "Musik wird leiser, solange du lebst, und noch leiser, wenn du oder andere sprechen",
            ),
            Preset::Focus => {
                tr("Music pauses while you are alive and gets quieter when you or others talk", "Musik pausiert, solange du lebst, und wird leiser, wenn du oder andere sprechen")
            }
            Preset::Relaxed => tr("Music gets a bit quieter while you are alive. Talking changes nothing", "Musik wird etwas leiser, solange du lebst. Reden ändert nichts"),
            Preset::Friends => {
                tr("Music gets quieter while you or others talk. The round changes nothing", "Musik wird leiser, solange du oder andere sprechen. Die Runde ändert nichts")
            }
            Preset::MusicFirst => tr(
                "The game steps back, the music carries on. It drops sharply when someone talks or it gets tight",
                "Das Spiel tritt zurück, die Musik läuft weiter. Sie fällt stark ab, wenn jemand spricht oder es eng wird",
            ),
            Preset::FiftyFifty => tr(
                "Music and game equally loud while you are alive. The music drops sharply when someone talks or it gets tight",
                "Musik und Spiel gleich laut, solange du lebst. Die Musik fällt stark ab, wenn jemand spricht oder es eng wird",
            ),
        }
    }

    pub fn rules(self) -> Vec<Rule> {
        let music = |when, percent| Rule { enabled: true, ..Rule::new(when, MUSIC, percent, Only::Anytime) };
        let game = |when, percent, only| Rule { enabled: true, ..Rule::new(when, GAME, percent, only) };
        match self {
            // beim Sprechen noch leiser, sonst merkt man es in der Runde nicht
            Preset::Standard => vec![music(When::Playing, 40), music(When::AnyoneTalks, 20)],
            Preset::Focus => vec![music(When::Playing, 0), music(When::AnyoneTalks, 20)],
            Preset::Relaxed => vec![music(When::Playing, 65)],
            Preset::Friends => vec![music(When::AnyoneTalks, 20)],
            Preset::MusicFirst => vec![
                music(When::Playing, 75),
                game(When::Playing, 45, Only::Anytime),
                game(When::Out, 25, Only::Anytime),
                music(When::Tight, 15),
                music(When::AnyoneTalks, 10),
                game(When::AnyoneTalks, 30, Only::InGame),
            ],
            Preset::FiftyFifty => vec![
                music(When::Playing, 65),
                game(When::Playing, 65, Only::Anytime),
                game(When::Out, 45, Only::Anytime),
                music(When::Tight, 15),
                music(When::AnyoneTalks, 10),
                game(When::AnyoneTalks, 45, Only::InGame),
            ],
        }
    }
}

/// Wann ein Baustein des Overlays zu sehen ist
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Show {
    Off,
    Events,
    Always,
}

/// Bausteine des Overlays
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Part {
    Loud,
    MicMuted,
    Volume,
    Music,
    TeamSpeak,
    Discord,
    Recording,
    Performance,
    Notices,
}

impl Part {
    pub const ALL: [Part; 9] = [Part::Loud, Part::MicMuted, Part::Volume, Part::Music, Part::TeamSpeak, Part::Discord, Part::Recording, Part::Performance, Part::Notices];

    pub fn name(self) -> &'static str {
        match self {
            Part::Loud => tr("Too loud", "Zu laut"),
            Part::MicMuted => tr("Mic muted and why", "Mikro stumm und warum"),
            Part::Volume => tr("Volume", "Lautstärke"),
            Part::Music => tr("Music", "Musik"),
            Part::TeamSpeak => "TeamSpeak",
            Part::Discord => "Discord",
            Part::Recording => tr("Recording", "Aufnahme"),
            Part::Performance => tr("Performance", "Leistung"),
            Part::Notices => tr("Notices", "Hinweise"),
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            Part::Loud => tr("Text next to the glow", "Text zum Leuchten am Rand"),
            Part::MicMuted => tr("Shows every change when you mute or unmute, and why", "Zeigt jeden Wechsel beim Stummschalten und warum"),
            Part::Volume => tr(
                "On events: which app gets quieter or louder, and why. Always: your music player",
                "Bei Ereignissen: welches Programm leiser oder lauter wird und warum. Immer: dein Musik-Player",
            ),
            Part::Music => tr("Title and artist", "Titel und Künstler"),
            Part::TeamSpeak => tr("Your mic and sound, who is talking", "Dein Mikro und Ton, wer gerade spricht"),
            Part::Discord => tr("Whether Discord uses your mic or is muted", "Ob Discord dein Mikro benutzt oder stumm ist"),
            Part::Recording => tr("Running time", "Laufende Zeit"),
            Part::Performance => tr("GPU, CPU and memory", "GPU, CPU und Arbeitsspeicher"),
            Part::Notices => tr("For example: screenshot saved", "Zum Beispiel: Screenshot gespeichert"),
        }
    }

    /// Ergibt "bei Ereignissen" einen Unterschied zu "immer"?
    pub fn has_events(self) -> bool {
        self != Part::Performance
    }

    /// Bausteine, die es nur bei einem Ereignis gibt
    /// Ohne Spiel im Vordergrund stoert es nur
    pub fn only_in_game(self) -> bool {
        matches!(self, Part::Music | Part::TeamSpeak | Part::Discord | Part::Performance)
    }

    pub fn has_always(self) -> bool {
        matches!(self, Part::Volume | Part::Music | Part::TeamSpeak | Part::Discord | Part::Performance)
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub struct Item {
    pub part: Part,
    pub show: Show,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Config {
    /// Aufbau der Datei, fuer spaetere Umstellungen
    pub version: u32,
    pub bindings: Vec<Binding>,
    /// Sprachtaste in CS2; ein gehaltener Zustand, deshalb kein normales Kuerzel
    pub voice: u32,
    /// Sprachtaste aus den Einstellungen des Spiels lesen, soweit bekannt; sonst gilt `voice`
    pub voice_from_game: bool,
    /// Hauptschalter fuer alle Mix-Regeln
    pub auto_mix: bool,
    /// Neue Versionen von selbst laden
    pub auto_update: bool,
    /// Eintrag im Startmenue
    pub menu_entry: bool,
    /// Spiel gleich gut hoerbar halten, waehrend jemand spricht
    pub balance: bool,
    /// Wer aus der Runde ist und zuschaut, bekommt die Musik in dieser Lautstaerke statt seiner normalen
    pub music_watching: bool,
    pub music_watching_volume: f32,
    /// Sekunden vom letzten Wort bis wieder alles normal laut ist
    pub restore_seconds: f32,
    /// Regeln fuer alle Spiele
    pub rules: Vec<Rule>,
    /// Spiele, fuer die stattdessen eigene Regeln gelten
    pub game_rules: BTreeMap<String, Vec<Rule>>,
    /// Fuer den Abend mit Musik und Bier: eigene Regeln, die alle anderen ersetzen, solange Musik laeuft
    pub drunk: bool,
    pub drunk_rules: Vec<Rule>,
    /// Musikkits in CS2 stumm, solange der Musik-Player laeuft
    pub cs2_kits_off: bool,
    /// Regeln fuer die Runde auch dort, wo es um nichts geht
    pub casual_rounds: bool,
    /// Lautstaerken der Musikkits, wie der Nutzer sie hatte
    pub cs2_kits_saved: BTreeMap<String, String>,
    /// Programme, die als Spiel gelten (Prozessnamen)
    pub games: Vec<String>,
    /// Spiele selbst erkennen
    pub detect_games: bool,
    /// Vom Nutzer als "kein Spiel" festgelegt
    pub not_games: Vec<String>,
    /// Programme, deren Mikrofon beim Sprechen im Spiel stumm wird (Namen wie aus `voice_app`)
    pub mute_apps: Vec<String>,
    /// Statt einzelner Programme jeder Voice-Chat, auch einer, der spaeter dazukommt
    pub mute_all: bool,
    /// Ausnahmen von `mute_all`
    pub mute_except: Vec<String>,
    pub mute_on_claude: bool,
    /// Das Mikrofon ist im Voice-Chat nur offen, solange man spricht
    pub voice_gate: bool,
    /// Rauschfilter fuers Mikrofon ueber ein virtuelles Mikrofon
    pub noise_filter: bool,
    /// Name des Mikrofons; leer = Standard des Systems
    pub microphone: String,
    pub warn_loud: bool,
    pub warn_beep: bool,
    pub flash: bool,
    /// auf allen Bildschirmen, sonst nur auf dem mit dem Spiel
    pub flash_everywhere: bool,
    pub flash_strength: f32,
    pub voice_profile: Option<Sound>,
    /// 0 = normale Stimme, 1 = gemessene laute Stimme
    pub loud_limit: f32,
    /// Sekunden bis zur vollen Warnung
    pub loud_growth: f32,
    pub overlay: bool,
    /// Reihenfolge von oben nach unten
    /// Titel, Voice-Chat und Leistung nur ueber Spielen zeigen, nicht auf dem Desktop
    pub overlay_only_in_game: bool,
    pub overlay_items: Vec<Item>,
    /// 0-5: oben links/mitte/rechts, unten links/mitte/rechts
    pub overlay_anchor: u8,
    pub overlay_margin: f32,
    pub overlay_scale: f32,
    pub overlay_opacity: f32,
    /// API-Schluessel fuer TeamSpeak 3 (ClientQuery)
    pub teamspeak_key: String,
    /// Programmname des Players, den `MUSIC` meint
    pub music_player: String,
    pub language: String,
    pub theme: String,
    pub close_to_tray: bool,
    /// Der Hinweis auf das Symbol neben der Uhr kam schon
    pub tray_explained: bool,
    pub gsi_token: String,
}

impl Default for Config {
    fn default() -> Self {
        // Das Lautstaerkerad braucht einen Tastatur-Hook. Der soll nicht ungefragt laufen.
        let wheel = |key, action| Binding { enabled: false, ..Binding::new(CTRL, key, action, MUSIC, 5, false) };
        Config {
            version: 3,
            bindings: vec![
                wheel(VOLUME_UP, Action::VolumeUp),
                wheel(VOLUME_DOWN, Action::VolumeDown),
                Binding::new(0, 0x21, Action::VolumeUp, MUSIC, 10, true),
                Binding::new(0, 0x22, Action::VolumeDown, MUSIC, 10, true),
                Binding::new(0, 0x23, Action::AutoMix, "", 5, true),
                Binding::new(ALT, 0x47, Action::Panel, "", 5, false),
                Binding::new(ALT, 0x78, Action::Screenshot, "", 5, false),
                Binding::new(ALT, 0x79, Action::Record, "", 5, false),
            ],
            voice: 0x56,
            voice_from_game: true,
            auto_mix: true,
            auto_update: true,
            menu_entry: true,
            music_player: "spotify".into(),
            balance: false,
            music_watching: true,
            music_watching_volume: 1.0,
            restore_seconds: 1.0,
            rules: Preset::Standard.rules(),
            game_rules: BTreeMap::new(),
            drunk: false,
            drunk_rules: Preset::MusicFirst.rules(),
            cs2_kits_off: false,
            casual_rounds: false,
            cs2_kits_saved: BTreeMap::new(),
            games: crate::games::ALL.iter().map(|g| g.process.into()).collect(),
            detect_games: true,
            not_games: Vec::new(),
            mute_apps: Vec::new(),
            mute_all: false,
            mute_except: Vec::new(),
            mute_on_claude: false,
            voice_gate: false,
            noise_filter: false,
            microphone: String::new(),
            warn_loud: false,
            warn_beep: false,
            flash: true,
            flash_everywhere: true,
            flash_strength: 0.7,
            voice_profile: None,
            loud_limit: 1.0,
            loud_growth: 8.0,
            overlay: true,
            overlay_only_in_game: true,
            overlay_items: Part::ALL.map(|part| Item { part, show: if matches!(part, Part::Discord | Part::Performance) { Show::Off } else { Show::Events } }).into(),
            overlay_anchor: 0,
            overlay_margin: 24.0,
            overlay_scale: 1.0,
            overlay_opacity: 0.85,
            teamspeak_key: String::new(),
            language: "auto".into(),
            theme: "auto".into(),
            close_to_tray: true,
            tray_explained: false,
            gsi_token: String::new(),
        }
    }
}

impl Config {
    /// So lange ueberbrueckt der Mix Sprechpausen. Der Rest von `restore_seconds` ist das Aufblenden.
    pub fn pause(&self) -> std::time::Duration {
        std::time::Duration::from_secs_f32((self.restore_seconds * 0.5).min(1.0))
    }

    /// Uebernimmt jedes gueltige Feld einzeln; ein kaputtes Feld kostet nicht die ganze Datei.
    pub fn from_json(text: &str) -> Option<Self> {
        let Value::Object(given) = serde_json::from_str(text).ok()? else { return None };
        let mut merged = serde_json::to_value(Config::default()).ok()?;
        for (key, value) in given {
            if merged.get(&key).is_some() {
                let previous = std::mem::replace(&mut merged[&key], value);
                if serde_json::from_value::<Config>(merged.clone()).is_err() {
                    merged[&key] = previous;
                }
            }
        }
        let mut config: Config = serde_json::from_value(merged).ok()?;
        config.clamp();
        if config.version < 2 {
            config.join_talk_rules();
            // eine selbst gewaehlte Sprachtaste bleibt gueltig
            config.voice_from_game = config.voice == Config::default().voice;
        }
        if config.version < 3 {
            config.lower_talk_rules();
        }
        config.version = 3;
        Some(config)
    }

    /// 0.2.0 machte die Musik beim Sprechen nur so leise wie in der Runde. Unveraenderte Vorgaben ziehen mit.
    fn lower_talk_rules(&mut self) {
        for rules in [&mut self.rules, &mut self.drunk_rules].into_iter().chain(self.game_rules.values_mut()) {
            for (preset, talk) in [(Preset::Standard, 40), (Preset::Focus, 40), (Preset::Friends, 30)] {
                let mut before = preset.rules();
                before.iter_mut().filter(|r| r.when == When::AnyoneTalks).for_each(|r| r.percent = talk);
                if *rules == before {
                    *rules = preset.rules();
                }
            }
        }
    }

    /// Bis 0.1.0 hatten die Vorgaben eigene Regeln fuer andere und fuer einen selbst. Wer sie nie
    /// geaendert hat, bekommt die gemeinsame; eigene Regeln bleiben, wie sie sind.
    fn join_talk_rules(&mut self) {
        for rules in [&mut self.rules, &mut self.drunk_rules].into_iter().chain(self.game_rules.values_mut()) {
            let old = |when, percent| Rule { enabled: true, ..Rule::new(when, MUSIC, percent, Only::Anytime) };
            for (preset, before) in [
                (Preset::Standard, vec![old(When::Playing, 40), old(When::SomeoneTalks, 40)]),
                (Preset::Focus, vec![old(When::Playing, 0), old(When::SomeoneTalks, 40)]),
                (Preset::Friends, vec![old(When::SomeoneTalks, 30), old(When::ITalk, 30)]),
            ] {
                if *rules == before {
                    *rules = preset.rules();
                }
            }
        }
    }

    pub fn clamp(&mut self) {
        self.music_player = voice_app(&self.music_player);
        if ["", MUSIC, GAME].contains(&self.music_player.as_str()) {
            self.music_player = Config::default().music_player;
        }
        for b in &mut self.bindings {
            b.step = b.step.clamp(1, 50);
            b.app = b.app.trim().trim_end_matches(".exe").to_lowercase();
            // wer den Player beim Namen nennt, meint die Musik; so folgt alles einem Wechsel des Players
            if b.app == self.music_player {
                b.app = MUSIC.into();
            }
        }
        // ein Spiel selbst darf nie stumm werden, sonst hoert einen das Team nicht
        let games = std::mem::take(&mut self.games);
        self.games = games.iter().map(|g| voice_app(g)).filter(|g| !g.is_empty()).collect();
        self.mute_apps = std::mem::take(&mut self.mute_apps).iter().map(|a| voice_app(a)).filter(|a| can_mute(a) && !self.games.contains(a)).collect();
        self.mute_apps.sort();
        self.mute_apps.dedup();
        self.mute_except = std::mem::take(&mut self.mute_except).iter().map(|a| voice_app(a)).filter(|a| can_mute(a)).collect();
        self.mute_except.sort();
        self.mute_except.dedup();
        self.flash_strength = self.flash_strength.clamp(0.2, 1.0);
        self.loud_limit = self.loud_limit.clamp(*crate::voice::LIMITS.start(), *crate::voice::LIMITS.end());
        for r in self.rules.iter_mut().chain(&mut self.drunk_rules).chain(self.game_rules.values_mut().flatten()) {
            r.app = voice_app(&r.app);
            if r.app == self.music_player {
                r.app = MUSIC.into();
            }
            // nur die Musik laesst sich gezielt anhalten; alles andere wird stattdessen sehr leise
            r.percent = if r.percent == 0 && r.app == MUSIC { 0 } else { r.percent.clamp(5, 100) };
        }
        self.not_games = std::mem::take(&mut self.not_games).iter().map(|g| voice_app(g)).filter(|g| !g.is_empty() && !self.games.contains(g)).collect();
        self.not_games.sort();
        self.not_games.dedup();
        self.games.sort();
        self.games.dedup();
        self.loud_growth = self.loud_growth.clamp(2.0, 30.0);
        self.restore_seconds = self.restore_seconds.clamp(0.3, 5.0);
        // jeder Baustein genau einmal, auch nach einem Update mit neuen
        let mut items: Vec<Item> = Vec::new();
        for item in self.overlay_items.drain(..).chain(Config::default().overlay_items) {
            if !items.iter().any(|i| i.part == item.part) {
                items.push(item);
            }
        }
        for item in &mut items {
            match item.show {
                Show::Always if !item.part.has_always() => item.show = Show::Events,
                Show::Events if !item.part.has_events() => item.show = Show::Always,
                _ => {}
            }
        }
        self.overlay_items = items;
        self.overlay_anchor = self.overlay_anchor.min(5);
        self.overlay_margin = self.overlay_margin.clamp(0.0, 300.0);
        self.overlay_scale = self.overlay_scale.clamp(0.7, 1.6);
        self.overlay_opacity = self.overlay_opacity.clamp(0.3, 1.0);
        // ohne Messung wuerde die Warnung nur raten
        self.warn_loud &= self.voice_profile.is_some();
    }

    /// Die Regeln, die gerade gelten: eigene des Spiels oder die allgemeinen
    /// Regeln eines Spiels, des Drunk Mode oder (None) die allgemeinen
    pub fn rules_for(&self, game: Option<&str>) -> &[Rule] {
        if game == Some(DRUNK) {
            return &self.drunk_rules;
        }
        game.and_then(|g| self.game_rules.get(g)).unwrap_or(&self.rules)
    }

    pub fn rules_for_mut(&mut self, game: Option<&str>) -> &mut [Rule] {
        if game == Some(DRUNK) {
            return &mut self.drunk_rules;
        }
        game.and_then(|g| self.game_rules.get_mut(g)).unwrap_or(&mut self.rules)
    }

    /// Soll das Mikrofon dieses Programms (Name wie aus `voice_app`) beim Sprechen im Spiel stumm werden?
    pub fn mutes(&self, app: &str) -> bool {
        let named = |list: &[String]| list.iter().any(|a| a == app);
        if !self.mute_all {
            return named(&self.mute_apps);
        }
        // Aufnahmen sollen einen weiter hoeren; ueber Steam laeuft bei manchen Spielen die Stimme ans Team.
        // Wer sie selbst auswaehlt, bekommt sie trotzdem stumm.
        const NO_CHAT: [&str; 8] = ["obs64", "obs32", "obs", "streamlabs obs", "audacity", "nvidia share", "steam", "parec"];
        !named(&self.mute_except) && (named(&self.mute_apps) || can_mute(app) && !NO_CHAT.contains(&app) && !named(&self.games))
    }

    pub fn mutes_any(&self) -> bool {
        self.mute_all || !self.mute_apps.is_empty()
    }

    pub fn set_mute(&mut self, app: &str, on: bool) {
        self.mute_apps.retain(|a| a != app);
        self.mute_except.retain(|a| a != app);
        if self.mutes(app) != on {
            if on { &mut self.mute_apps } else { &mut self.mute_except }.push(app.into());
        }
    }

    pub fn set_game(&mut self, app: &str, is_game: bool) {
        let app = voice_app(app);
        self.games.retain(|g| *g != app);
        self.not_games.retain(|g| *g != app);
        if is_game { &mut self.games } else { &mut self.not_games }.push(app);
    }

    /// Braucht irgendeine aktive Regel diesen Ausloeser?
    pub fn needs(&self, when: When) -> bool {
        let wants = |r: &Rule| r.enabled && (r.when == when || r.when == When::AnyoneTalks && when.is_talk());
        self.balance && when.is_talk()
            || self.music_watching && (self.auto_mix || self.drunk) && when == When::SomeoneTalks
            || self.auto_mix && self.rules.iter().chain(self.game_rules.values().flatten()).any(wants)
            || self.drunk && self.drunk_rules.iter().any(wants)
    }

    pub fn load() -> Self {
        let path = file("config.json");
        let mut config = match std::fs::read_to_string(&path) {
            Ok(text) => Config::from_json(&text).unwrap_or_else(|| {
                let _ = std::fs::copy(&path, file("config.broken.json"));
                Config::default()
            }),
            // beim ersten Start nur Spiele anbieten, die es hier auch gibt
            Err(_) => {
                let mut fresh = Config::default();
                fresh.games.retain(|name| crate::games::ALL.iter().any(|g| g.process == name && (g.installed)()));
                fresh
            }
        };
        if config.gsi_token.is_empty() {
            config.gsi_token = random_token();
            let _ = config.save();
        }
        config
    }

    /// Erst vollstaendig schreiben, dann ersetzen.
    pub fn save(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(folder())?;
        // je Prozess eine eigene Zwischendatei, damit App und ogb sich nicht stoeren
        let temporary = file(&format!("config.{}.tmp", std::process::id()));
        std::fs::write(&temporary, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(temporary, file("config.json"))
    }
}

fn random_token() -> String {
    use std::hash::{BuildHasher, Hasher};
    // RandomState wird vom Betriebssystem zufaellig geseedet
    (0..2).map(|_| format!("{:016x}", std::collections::hash_map::RandomState::new().build_hasher().finish())).collect()
}

/// Uebernimmt, was jemand anderes (z. B. ogb) seit `base` in der Datei geaendert hat,
/// und behaelt ansonsten den eigenen Stand.
pub fn merge(base: &Config, ours: &Config, theirs: &Config) -> Config {
    let value = |c: &Config| serde_json::to_value(c).unwrap_or_default();
    let (base, mut merged, theirs) = (value(base), value(ours), value(theirs));
    if let Value::Object(fields) = theirs {
        for (key, new) in fields {
            if base.get(&key) != Some(&new) {
                merged[&key] = new;
            }
        }
    }
    serde_json::from_value(merged).unwrap_or_else(|_| ours.clone())
}

/// Ordner fuer Einstellungen: unter Windows neben dem Programm, sonst nach XDG.
pub fn folder() -> PathBuf {
    if let Some(path) = std::env::var_os("OPENGAMEBAR_DIR") {
        return path.into();
    }
    if cfg!(windows) {
        return std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)).unwrap_or_default();
    }
    let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
    base.unwrap_or_default().join("opengamebar")
}

pub fn file(name: &str) -> PathBuf {
    folder().join(name)
}

/// Einheitlicher Name eines Voice-Programms: seine Varianten zaehlen als eines.
pub fn voice_app(process: &str) -> String {
    let name = process.trim().to_lowercase();
    match name.trim_end_matches(".exe") {
        "discordcanary" | "discordptb" | "discorddevelopment" => "discord".into(),
        "ts3client_win64" | "ts3client_win32" | "ts3client_linux_amd64" | "ts3client" => "teamspeak".into(),
        other => other.into(),
    }
}

pub fn can_mute(app: &str) -> bool {
    !matches!(app, "" | "game" | "cs2" | "claude" | "opengamebar")
}

pub fn app_label(app: &str) -> String {
    match app {
        "" => tr("App in front", "Programm im Vordergrund").into(),
        "ts3client_win64" | "ts3client_win32" | "teamspeak" => "TeamSpeak".into(),
        GAME => tr("the game", "das Spiel").into(),
        MUSIC => tr("Music", "Musik").into(),
        "applemusic" => "Apple Music".into(),
        "musicbee" => "MusicBee".into(),
        "vlc" => "VLC".into(),
        "cs2" => "Counter-Strike 2".into(),
        _ => {
            let mut chars = app.chars();
            chars.next().map(|c| c.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exakte_kombination_gewinnt() {
        let list = vec![Binding::new(0, 0x77, Action::PlayPause, "", 5, false), Binding::new(CTRL, 0x77, Action::Next, "", 5, false)];
        assert_eq!(find(&list, 0x77, CTRL, true).unwrap().action, Action::Next);
        assert_eq!(find(&list, 0x77, 0, false).unwrap().action, Action::PlayPause);
        assert!(find(&list, 0x77, ALT, true).is_none());
    }

    #[test]
    fn ducken_stoert_nur_ausserhalb_des_spiels() {
        let list = vec![Binding::new(0, 0x77, Action::PlayPause, "", 5, false)];
        assert!(find(&list, 0x77, CTRL, true).is_some());
        assert!(find(&list, 0x77, CTRL, false).is_none());
    }

    #[test]
    fn nur_in_game_und_abgeschaltet() {
        let mut list = vec![Binding::new(0, 0x21, Action::VolumeUp, "spotify", 5, true)];
        assert!(find(&list, 0x21, 0, false).is_none());
        assert!(find(&list, 0x21, 0, true).is_some());
        list[0].enabled = false;
        assert!(find(&list, 0x21, 0, true).is_none());
    }

    #[test]
    fn the_wheel_is_only_taken_when_a_shortcut_answers() {
        let mut list = vec![Binding::new(CTRL, VOLUME_UP, Action::VolumeUp, MUSIC, 5, true)];
        let up = |mods: u8| 1u32 << (mods + 16);
        assert_eq!(wheel_mask(&list, false), 0, "outside a game Windows keeps the wheel");
        assert_eq!(wheel_mask(&list, true), up(CTRL) | up(CTRL | SHIFT), "crouching or walking does not hand it back");
        list[0].only_in_game = false;
        assert_eq!(wheel_mask(&list, false), up(CTRL));
        list[0].enabled = false;
        assert_eq!(wheel_mask(&list, true), 0);
    }

    #[test]
    fn untouched_presets_from_0_1_0_get_the_joint_talk_rule() {
        let rule = |when: &str, percent: u8| format!(r#"{{"enabled": true, "when": "{when}", "app": "spotify", "percent": {percent}, "only": "Anytime"}}"#);
        let load = |version: u32, a: String, b: String| Config::from_json(&format!(r#"{{"version": {version}, "rules": [{a}, {b}]}}"#)).unwrap().rules;
        assert_eq!(load(1, rule("Playing", 40), rule("SomeoneTalks", 40)), Preset::Standard.rules());
        assert_eq!(load(2, rule("Playing", 40), rule("AnyoneTalks", 40)), Preset::Standard.rules());
        assert_eq!(load(2, rule("Playing", 40), rule("AnyoneTalks", 45))[1].percent, 45, "own values stay");
        assert_eq!(load(3, rule("Playing", 40), rule("AnyoneTalks", 40))[1].percent, 40);
        assert_eq!(load(1, rule("SomeoneTalks", 30), rule("ITalk", 30)), Preset::Friends.rules());
        assert_eq!(load(1, rule("Playing", 40), rule("SomeoneTalks", 50))[1].when, When::SomeoneTalks, "eigene Werte bleiben");
        assert_eq!(load(2, rule("Playing", 40), rule("SomeoneTalks", 40))[1].when, When::SomeoneTalks, "getrennt gewollt bleibt getrennt");
    }

    #[test]
    fn rules_and_shortcuts_follow_the_music_player() {
        // eine Datei aus 0.1.0 nennt noch Spotify
        let mut c = Config { rules: vec![Rule::new(When::Playing, "spotify", 0, Only::Anytime)], ..Config::default() };
        c.bindings = vec![Binding::new(0, 0x21, Action::VolumeUp, "Spotify.exe", 5, true)];
        c.clamp();
        assert_eq!((c.rules[0].app.as_str(), c.rules[0].percent, c.bindings[0].app.as_str()), (MUSIC, 0, MUSIC));
        c.music_player = "VLC.exe".into();
        c.rules.push(Rule::new(When::Playing, "spotify", 0, Only::Anytime));
        c.clamp();
        assert_eq!((c.music_player.as_str(), c.rules[0].app.as_str()), ("vlc", MUSIC));
        assert_eq!((c.rules[1].app.as_str(), c.rules[1].percent), ("spotify", 5), "nur der gewaehlte Player kann pausieren");
        c.music_player = MUSIC.into();
        c.clamp();
        assert_eq!(c.music_player, "spotify");
    }

    #[test]
    fn doppelte_belegung() {
        let list = Config::default().bindings;
        assert_eq!(conflict(&list, &list[1].clone(), None), Some(1));
        assert_eq!(conflict(&list, &list[1].clone(), Some(1)), None);
    }

    #[test]
    fn ein_kaputtes_feld_kostet_nicht_alles() {
        let config = Config::from_json(r#"{"voice": 66, "loud_limit": "kaputt", "unbekannt": 1, "mute_apps": ["discord"]}"#).unwrap();
        assert!(config.voice_from_game);
        assert!(!Config::from_json(r#"{"version": 1, "voice": 66}"#).unwrap().voice_from_game, "own key from 0.1.0 stays");
        assert!(Config::from_json(r#"{"version": 1}"#).unwrap().voice_from_game);
        assert_eq!((config.voice, config.loud_limit, config.mute_apps.len()), (66, 1.0, 1));
        assert!(Config::from_json("{abgeschnitten").is_none());
    }

    #[test]
    fn overlay_bausteine_sind_vollstaendig_und_einmalig() {
        let text = r#"{"overlay_items": [{"part":"Music","show":"Always"},{"part":"Music","show":"Off"},{"part":"Performance","show":"Events"},{"part":"Loud","show":"Always"}]}"#;
        let items = Config::from_json(text).unwrap().overlay_items;
        assert_eq!(items.len(), Part::ALL.len());
        assert_eq!(items[0], Item { part: Part::Music, show: Show::Always });
        assert_eq!(items[1], Item { part: Part::Performance, show: Show::Always });
        assert_eq!(items[2], Item { part: Part::Loud, show: Show::Events });
    }

    #[test]
    fn jedes_voice_programm_aber_nie_das_spiel() {
        let config = Config::from_json(r#"{"mute_apps": ["ts3client_win64", "TeamSpeak", "Mumble.exe", "cs2", "valorant", ""], "games": ["VALORANT.exe"]}"#).unwrap();
        assert_eq!(config.mute_apps, ["mumble", "teamspeak"]);
    }

    #[test]
    fn presets_lassen_das_spiel_laut_und_ausnahmen_gelten_je_spiel() {
        for p in Preset::ALL {
            assert!(p.rules().iter().all(|r| r.app == MUSIC && r.enabled), "{p:?}");
            let mut c = Config { rules: p.rules(), ..Config::default() };
            c.clamp();
            assert_eq!(c.rules, p.rules());
        }
        let mut c = Config::default();
        c.game_rules.insert("cs2".into(), Preset::Friends.rules());
        assert_eq!(c.rules_for(Some("cs2")), Preset::Friends.rules());
        assert_eq!(c.rules_for(Some("dota2")), Preset::Standard.rules());
        assert_eq!(c.rules_for(None), Preset::Standard.rules());
        assert!(c.needs(When::ITalk) && !Config { rules: Preset::Relaxed.rules(), ..Config::default() }.needs(When::ITalk));
        let relaxed = |on| Config { rules: Preset::Relaxed.rules(), music_watching: on, ..Config::default() };
        assert!(relaxed(true).needs(When::SomeoneTalks) && !relaxed(false).needs(When::SomeoneTalks), "full music makes way for the others");
    }

    #[test]
    fn hook_laeuft_nicht_ungefragt() {
        assert!(Config::default().bindings.iter().all(|b| !b.enabled || !matches!(b.key, VOLUME_DOWN | VOLUME_UP)));
    }

    #[test]
    fn fremde_und_eigene_aenderungen_bleiben_beide() {
        let base = Config::default();
        let (mut ours, mut theirs) = (base.clone(), base.clone());
        ours.voice = 66;
        ours.overlay_anchor = 4;
        theirs.overlay_anchor = 2;
        theirs.mute_apps = vec!["steam".into()];
        let merged = merge(&base, &ours, &theirs);
        assert_eq!((merged.voice, merged.overlay_anchor, merged.mute_apps.len()), (66, 2, 1));
    }

    #[test]
    fn werte_werden_begrenzt() {
        let mut config = Config::default();
        config.bindings[0].step = 200;
        config.overlay_anchor = 99;
        config.warn_loud = true;
        let config = Config::from_json(&serde_json::to_string(&config).unwrap()).unwrap();
        assert_eq!((config.bindings[0].step, config.overlay_anchor, config.warn_loud), (50, 5, false));
    }

    #[test]
    fn one_switch_mutes_every_voice_chat_but_never_the_game() {
        let mut c = Config { games: vec!["cs2".into(), "valorant".into()], ..Config::default() };
        assert!(!c.mutes_any() && !c.mutes("discord"));
        c.mute_all = true;
        for app in ["discord", "teamspeak", "a chat from next year"] {
            assert!(c.mutes(app), "{app}");
        }
        // the team must still hear you, and so must your recording
        for app in ["cs2", "valorant", "steam", "obs64", "claude", "opengamebar", ""] {
            assert!(!c.mutes(app), "{app}");
        }
        c.set_mute("discord", false);
        assert!(!c.mutes("discord") && c.mutes("teamspeak"));
        c.set_mute("discord", true);
        assert!(c.mutes("discord") && c.mute_except.is_empty());
        // chosen by hand it counts, and can be taken back
        c.set_mute("steam", true);
        assert!(c.mutes("steam"));
        c.set_mute("steam", false);
        assert!(!c.mutes("steam") && c.mute_apps.is_empty() && c.mute_except.is_empty());
        c.mute_all = false;
        c.set_mute("mumble", true);
        assert!(c.mutes("mumble") && !c.mutes("discord"));
    }
}
