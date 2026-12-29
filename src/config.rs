//! Settings and keyboard shortcuts. Pure data, no Windows.
use crate::effort::Sound;
use crate::i18n::tr;
use crate::rules::Situation;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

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
    #[serde(alias = "Drunk")] // its name until 0.6.0
    Party,
    LoudWarning,
    NoiseFilter,
    Overlay,
    Arrange,
    Menu,
    Panel,
    Screenshot,
    Record,
    SaveReplay,
    MoreGame,
    MoreChat,
}

impl Action {
    pub const ALL: [Action; 19] = [
        Action::VolumeUp,
        Action::VolumeDown,
        Action::Mute,
        Action::MoreGame,
        Action::MoreChat,
        Action::PlayPause,
        Action::Next,
        Action::Previous,
        Action::AutoMix,
        Action::Party,
        Action::LoudWarning,
        Action::NoiseFilter,
        Action::Overlay,
        Action::Arrange,
        Action::Menu,
        Action::Panel,
        Action::Screenshot,
        Action::Record,
        Action::SaveReplay,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Action::VolumeUp => tr("Volume up", "Lauter"),
            Action::VolumeDown => tr("Volume down", "Leiser"),
            Action::Mute => tr("Mute on/off", "Stumm an/aus"),
            Action::MoreGame => tr("More game, less voice chat", "Mehr Spiel, weniger Voice-Chat"),
            Action::MoreChat => tr("More voice chat, less game", "Mehr Voice-Chat, weniger Spiel"),
            Action::PlayPause => tr("Play / pause", "Wiedergabe / Pause"),
            Action::Next => tr("Next track", "Nächster Titel"),
            Action::Previous => tr("Previous track", "Voriger Titel"),
            Action::AutoMix => tr("Mix rules on/off", "Mix-Regeln an/aus"),
            Action::Party => tr("Party Mode on/off", "Party-Modus an/aus"),
            Action::LoudWarning => tr("Loudness warning on/off", "Lautstärke-Warnung an/aus"),
            Action::NoiseFilter => tr("Noise filter on/off", "Rauschfilter an/aus"),
            Action::Overlay => tr("Overlay on/off", "Overlay an/aus"),
            Action::Arrange => tr("Arrange the overlay", "Overlay anordnen"),
            Action::Menu => tr("Open/close the quick menu", "Schnellmenü öffnen/schließen"),
            Action::Panel => tr("Open/hide OpenGameBar", "OpenGameBar öffnen/ausblenden"),
            Action::Screenshot => "Screenshot",
            Action::Record => tr("Start/stop recording", "Aufnahme starten/stoppen"),
            Action::SaveReplay => tr("Save the last seconds", "Letzte Sekunden sichern"),
        }
    }

    pub fn has_app(self) -> bool {
        matches!(self, Action::VolumeUp | Action::VolumeDown | Action::Mute)
    }

    pub fn has_step(self) -> bool {
        matches!(self, Action::VolumeUp | Action::VolumeDown | Action::MoreGame | Action::MoreChat)
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Binding {
    pub enabled: bool,
    pub mods: u8,
    pub key: u32,
    pub action: Action,
    /// Program name without .exe, empty = the program in front
    pub app: String,
    /// Percentage points
    pub step: u8,
    pub only_in_game: bool,
}

impl Binding {
    pub fn new(mods: u8, key: u32, action: Action, app: &str, step: u8, only_in_game: bool) -> Self {
        Binding { enabled: true, mods, key, action, app: app.into(), step, only_in_game }
    }
}

/// The matching shortcut: exact modifiers win. In a game, additionally held
/// Ctrl/Shift (crouching, walking) do not get in the way.
pub fn find(bindings: &[Binding], key: u32, mods: u8, in_game: bool) -> Option<&Binding> {
    bindings
        .iter()
        .filter(|b| b.enabled && b.key == key && (in_game || !b.only_in_game))
        .filter(|b| b.mods == mods || (in_game && b.mods & !mods == 0 && (mods & !b.mods) & !(CTRL | SHIFT) == 0))
        .max_by_key(|b| b.mods.count_ones())
}

/// Which volume key combinations the app intercepts: exactly those for which `find` finds
/// something. Otherwise the wheel would be dead or Windows would act too. Bit = modifiers, louder from bit 16.
pub fn wheel_mask(bindings: &[Binding], in_game: bool) -> u32 {
    let bit = |key, up: u32| (0..16u8).filter(|mods| find(bindings, key, *mods, in_game).is_some()).fold(0, |all, mods| all | 1 << (mods as u32 + up));
    bit(VOLUME_DOWN, 0) | bit(VOLUME_UP, 16)
}

/// Index of another shortcut with the same combination.
pub fn conflict(bindings: &[Binding], candidate: &Binding, own: Option<usize>) -> Option<usize> {
    bindings.iter().enumerate().find(|(i, b)| Some(*i) != own && b.key == candidate.key && b.mods == candidate.mods).map(|(i, _)| i)
}

/// In a rule, stands for the game that is currently running
pub const GAME: &str = "game";
/// In rules and shortcuts, stands for the configured music player
pub const MUSIC: &str = "music";
/// The rules of the Party Mode are stored under this name next to those of the games
pub const PARTY: &str = "party-mode";
/// Suggestions for the selection. Any player known to the system's media controls works.
pub const PLAYERS: [&str; 16] = [
    "spotify",
    "applemusic",
    "youtube music",
    "amazon music",
    "deezer",
    "tidal",
    "qobuz",
    "itunes",
    "foobar2000",
    "musicbee",
    "aimp",
    "winamp",
    "strawberry",
    "rhythmbox",
    "elisa",
    "vlc",
];
/// Voice chats that count as such even while their microphone is closed. Every other one counts
/// as soon as it uses the microphone.
pub const VOICE_CHATS: [&str; 8] = ["discord", "vesktop", "legcord", "teamspeak", "mumble", "ventrilo", "guilded", "zoom"];
/// Music, videos and calls come from the same program here, so nothing can be told from its sound
/// They play videos, like the browsers
pub const VIDEO_PLAYERS: [&str; 10] = ["vlc", "mpv", "mpc-hc64", "mpc-hc", "mpc-be64", "potplayermini64", "kodi", "plex", "netflix", "smplayer"];
pub const BROWSERS: [&str; 12] = ["chrome", "chromium", "firefox", "msedge", "opera", "opera_gx", "brave", "vivaldi", "zen", "librewolf", "waterfox", "arc"];
/// They use the microphone, but nobody listens there
const NO_CHAT: [&str; 20] = [
    "obs64",
    "obs32",
    "obs",
    "streamlabs obs",
    "audacity",
    "reaper",
    "nvidia share",
    "nvidia app",
    "radeonsoftware",
    "gamebar",
    "medal",
    "outplayed",
    "bandicam",
    "gpu-screen-recorder",
    "voicemod",
    // these pass on the sound of the whole computer
    "steelseriessonar",
    "nvidia broadcast",
    "krisp",
    "claude",
    "parec",
];

/// What triggers a mix rule
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum When {
    /// You are actively playing, for example alive in the round
    Playing,
    /// Someone is talking in voice chat
    SomeoneTalks,
    /// You are talking yourself
    ITalk,
    /// Someone is talking, you or others
    AnyoneTalks,
    /// It gets tight: you are alive, and the bomb is planted or you have hardly any health left. How many are
    /// still alive, CS2 only tells spectators.
    Tight,
    /// In the game, but currently not in the round: dead, in warmup, in the menu
    Out,
    /// Out of the round and looking at the others or at a replay, not in the menu
    Watching,
    /// No game is in front
    Desktop,
    /// A browser or a video player makes sound
    Video,
    /// The screen is recorded or streamed
    Recording,
    /// No trigger; for rules that only have a restriction
    Always,
}

impl When {
    pub const ALL: [When; 11] =
        [When::Playing, When::Tight, When::Out, When::Watching, When::Desktop, When::AnyoneTalks, When::SomeoneTalks, When::ITalk, When::Video, When::Recording, When::Always];

    /// Depends only on talking, so it can be limited to the game or the round
    pub fn is_talk(self) -> bool {
        matches!(self, When::AnyoneTalks | When::SomeoneTalks | When::ITalk)
    }

    /// The restrictions that make sense for it. The others say themselves whether a game is on.
    pub fn restrictions(self) -> &'static [Only] {
        let anywhere = self.is_talk() || matches!(self, When::Video | When::Recording | When::Always);
        if anywhere { &Only::ALL } else { &[Only::Anytime, Only::AtNight] }
    }

    pub fn name(self) -> &'static str {
        match self {
            When::Playing => tr("I am playing", "ich spiele"),
            When::AnyoneTalks => tr("anyone talks, me or others", "jemand spricht, ich oder andere"),
            When::SomeoneTalks => tr("others talk in voice chat", "andere im Voice-Chat sprechen"),
            When::ITalk => tr("I am talking", "ich spreche"),
            When::Tight => tr("it gets tight (if the game reports it)", "es eng wird (wenn das Spiel es meldet)"),
            When::Out => tr("I am out or waiting (if the game reports it)", "ich raus bin oder warte (wenn das Spiel es meldet)"),
            When::Watching => tr("I am watching (if the game reports it)", "ich zuschaue (wenn das Spiel es meldet)"),
            When::Desktop => tr("no game is in front", "kein Spiel im Vordergrund ist"),
            When::Video => tr("a browser or video player makes sound", "ein Browser oder Videoplayer Ton abspielt"),
            When::Recording => tr("I am recording or streaming", "ich aufnehme oder streame"),
            When::Always => tr("always", "immer"),
        }
    }
}

/// Restriction of a mix rule
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Only {
    Anytime,
    InGame,
    WhilePlaying,
    /// Between `loud_night_from` and `loud_night_to`
    AtNight,
}

impl Only {
    pub const ALL: [Only; 4] = [Only::Anytime, Only::InGame, Only::WhilePlaying, Only::AtNight];

    pub fn name(self) -> &'static str {
        match self {
            Only::Anytime => tr("at any time", "jederzeit"),
            Only::InGame => tr("only in a game", "nur im Spiel"),
            Only::WhilePlaying => tr("only while I am playing", "nur während ich spiele"),
            Only::AtNight => tr("only at night", "nur nachts"),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Rule {
    pub enabled: bool,
    pub when: When,
    /// Program or `GAME`
    pub app: String,
    /// Volume in percent of the normal one; 0 = pause (music only)
    pub percent: u8,
    pub only: Only,
}

impl Rule {
    pub fn new(when: When, app: &str, percent: u8, only: Only) -> Self {
        Rule { enabled: false, when, app: app.into(), percent, only }
    }

    /// Pauses the music for as long as you play
    pub fn pauses_the_round(&self) -> bool {
        self.percent == 0 && self.when == When::Playing
    }
}

/// Ready-made rule sets. The game itself always stays loud: footsteps and shots matter more.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Preset {
    Standard,
    Focus,
    Relaxed,
    Friends,
    /// Party Mode
    MusicFirst,
    FiftyFifty,
}

impl Preset {
    /// The first one is what a new installation starts with: nothing changes just because a game is open
    pub const ALL: [Preset; 4] = [Preset::Friends, Preset::Standard, Preset::Relaxed, Preset::Focus];
    pub const PARTY: [Preset; 2] = [Preset::MusicFirst, Preset::FiftyFifty];

    pub fn name(self) -> &'static str {
        match self {
            Preset::Standard => tr("Quieter while playing", "Beim Spielen leiser"),
            Preset::Focus => tr("Paused while playing", "Beim Spielen Pause"),
            Preset::Relaxed => tr("Only a bit quieter", "Nur etwas leiser"),
            Preset::Friends => tr("Only when talking", "Nur beim Reden"),
            Preset::MusicFirst => tr("Music over game", "Musik lauter als Spiel"),
            Preset::FiftyFifty => tr("Both equally loud", "Beides gleich laut"),
        }
    }

    /// The values in short form. They come from the rules themselves and therefore are always right.
    pub fn short(self) -> String {
        let value = |when, app: &str| self.rules().iter().find(|r| r.when == when && r.app == app).map(|r| r.percent);
        let text = |p: Option<u8>| match p {
            None => tr("unchanged", "unverändert").to_string(),
            Some(0) => tr("pause", "Pause").into(),
            Some(p) => format!("{p} %"),
        };
        if Preset::PARTY.contains(&self) {
            return format!("{} {} · {} {}", tr("Music", "Musik"), text(value(When::Playing, MUSIC)), tr("Game", "Spiel"), text(value(When::Playing, GAME)));
        }
        format!("{} {} · {} {}", tr("In game", "Spielen"), text(value(When::Playing, MUSIC)), tr("Talking", "Reden"), text(value(When::AnyoneTalks, MUSIC)))
    }

    pub fn detail(self) -> &'static str {
        match self {
            Preset::Standard => tr(
                "Music gets quieter while you play, and even quieter when you or others talk",
                "Musik wird leiser, solange du spielst, und noch leiser, wenn du oder andere sprechen",
            ),
            Preset::Focus => {
                tr("Music pauses while you play and gets quieter when you or others talk", "Musik pausiert, solange du spielst, und wird leiser, wenn du oder andere sprechen")
            }
            Preset::Relaxed => tr("Music gets a bit quieter while you play. Talking changes nothing", "Musik wird etwas leiser, solange du spielst. Reden ändert nichts"),
            Preset::Friends => tr(
                "Music gets quieter while you or others talk. Playing alone changes nothing",
                "Musik wird leiser, solange du oder andere sprechen. Das Spielen allein ändert nichts",
            ),
            Preset::MusicFirst => tr(
                "The game steps back, the music carries on. It drops sharply when someone talks or it gets tight",
                "Das Spiel tritt zurück, die Musik läuft weiter. Sie fällt stark ab, wenn jemand spricht oder es eng wird",
            ),
            Preset::FiftyFifty => tr(
                "Music and game equally loud while you play. The music drops sharply when someone talks or it gets tight",
                "Musik und Spiel gleich laut, solange du spielst. Die Musik fällt stark ab, wenn jemand spricht oder es eng wird",
            ),
        }
    }

    pub fn rules(self) -> Vec<Rule> {
        let music = |when, percent| Rule { enabled: true, ..Rule::new(when, MUSIC, percent, Only::Anytime) };
        let game = |when, percent, only| Rule { enabled: true, ..Rule::new(when, GAME, percent, only) };
        match self {
            // even quieter while talking, otherwise you do not notice it during the round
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

/// Presets for certain games from `presets/rules.json`, which anyone can add to
#[derive(Deserialize, Debug)]
pub struct Shipped {
    pub name: String,
    name_de: String,
    about: String,
    about_de: String,
    /// Process names of the games it was made for
    pub games: Vec<String>,
    pub rules: Vec<Rule>,
}

impl Shipped {
    pub fn all() -> &'static [Shipped] {
        static ALL: std::sync::LazyLock<Vec<Shipped>> = std::sync::LazyLock::new(|| serde_json::from_str(include_str!("../presets/rules.json")).expect("checked by a test"));
        &ALL
    }

    pub fn title(&'static self) -> &'static str {
        tr(&self.name, &self.name_de)
    }

    pub fn detail(&'static self) -> &'static str {
        tr(&self.about, &self.about_de)
    }
}

/// Is this the name of a preset that comes with the app? Such names stay reserved.
pub fn shipped_name(name: &str) -> bool {
    let name = name.trim().to_lowercase();
    Preset::ALL.iter().chain(&Preset::PARTY).any(|p| format!("{p:?}").to_lowercase() == name || p.name().to_lowercase() == name)
        || Shipped::all().iter().any(|p| [p.name.as_str(), &p.name_de, p.title()].iter().any(|n| n.to_lowercase() == name))
}

/// Keeps a mix under a name. Upper and lower case make no difference. False: the name is not possible.
pub fn save_preset(own: &mut BTreeMap<String, Vec<Rule>>, name: &str, rules: &[Rule]) -> bool {
    if name.trim().is_empty() || shipped_name(name) {
        return false;
    }
    forget_preset(own, name);
    own.insert(name.trim().into(), rules.to_vec());
    true
}

/// False: there is none with this name
pub fn forget_preset(own: &mut BTreeMap<String, Vec<Rule>>, name: &str) -> bool {
    let before = own.len();
    own.retain(|n, _| n.to_lowercase() != name.trim().to_lowercase());
    own.len() < before
}

/// When a part of the overlay is visible
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Show {
    Off,
    Events,
    Always,
}

/// Parts of the overlay
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Part {
    Loud,
    MicMuted,
    Volume,
    Music,
    /// The voice chat in use, whatever program that is
    VoiceChat,
    Recording,
    Clock,
    Performance,
    Notices,
    Messages,
    /// Whether the music is turned down right now, why, and in which mode
    Status,
}

impl Part {
    pub const ALL: [Part; 11] =
        [Part::Loud, Part::MicMuted, Part::Volume, Part::Status, Part::Music, Part::VoiceChat, Part::Recording, Part::Clock, Part::Performance, Part::Notices, Part::Messages];

    pub fn name(self) -> &'static str {
        match self {
            Part::Loud => tr("Too loud", "Zu laut"),
            Part::MicMuted => tr("Mic muted", "Mikro stumm"),
            Part::Volume => tr("Volume", "Lautstärke"),
            Part::Music => tr("Music", "Musik"),
            Part::VoiceChat => tr("Voice chat", "Voice-Chat"),
            Part::Recording => tr("Recording", "Aufnahme"),
            Part::Clock => tr("Clock and playing time", "Uhr und Spielzeit"),
            Part::Performance => tr("Performance", "Leistung"),
            Part::Notices => tr("Notices", "Hinweise"),
            Part::Messages => tr("Messages", "Nachrichten"),
            Part::Status => tr("Status of the music", "Status der Musik"),
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            Part::Loud => tr("Text next to the glow", "Text zum Leuchten am Rand"),
            Part::MicMuted => tr("Every change, and why", "Jeder Wechsel und warum"),
            Part::Volume => tr("What gets quieter or louder, and why", "Was leiser oder lauter wird und warum"),
            Part::Music => tr("Title and artist", "Titel und Künstler"),
            Part::VoiceChat => tr("Who is talking, and whether your mic is off", "Wer spricht und ob dein Mikro aus ist"),
            Part::Recording => tr("Running time", "Laufende Zeit"),
            Part::Clock => tr("The time, and how long you have been playing", "Die Uhrzeit, und wie lange du schon spielst"),
            Part::Performance => tr("GPU, CPU and memory", "GPU, CPU und Arbeitsspeicher"),
            Part::Notices => tr("For example: screenshot saved", "Zum Beispiel: Screenshot gespeichert"),
            Part::Messages => tr("From the programs chosen below", "Von den unten gewählten Programmen"),
            Part::Status => tr("Whether it is turned down, and why", "Ob sie leiser gestellt ist und warum"),
        }
    }

    /// Does "on events" make any difference compared to "always"?
    pub fn has_events(self) -> bool {
        !matches!(self, Part::Performance | Part::Clock)
    }

    /// Can it be shown shorter?
    pub fn has_detail(self) -> bool {
        !matches!(self, Part::Performance | Part::Clock | Part::Notices)
    }

    /// Without a game in front it is just in the way
    pub fn only_in_game(self) -> bool {
        matches!(self, Part::Music | Part::VoiceChat | Part::Clock | Part::Performance | Part::Messages | Part::Status)
    }

    pub fn has_always(self) -> bool {
        matches!(self, Part::Volume | Part::Music | Part::VoiceChat | Part::Clock | Part::Performance | Part::Status)
    }
}

/// How much a part of the overlay says
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
pub enum Detail {
    /// only the symbol, for volumes with the value
    Icon,
    /// one line
    Short,
    #[default]
    Full,
}

impl Detail {
    pub const ALL: [Detail; 3] = [Detail::Icon, Detail::Short, Detail::Full];

    pub fn name(self) -> &'static str {
        match self {
            Detail::Icon => tr("Icon", "Symbol"),
            Detail::Short => tr("One line", "Eine Zeile"),
            Detail::Full => tr("Full", "Alles"),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub struct Item {
    pub part: Part,
    pub show: Show,
    #[serde(default)]
    pub detail: Detail,
}

/// TeamSpeak and Discord had a part each until 0.7.0. The one that showed more decides.
fn join_voice_chats(items: &mut Vec<Value>) {
    let old = |item: &Value| item["part"] == "TeamSpeak" || item["part"] == "Discord";
    let rank = |item: &Value| ["Off", "Events", "Always"].iter().position(|s| item["show"] == *s);
    let Some(mut best) = items.iter().filter(|i| old(i)).max_by_key(|i| (rank(i), i["part"] == "TeamSpeak")).cloned() else { return };
    best["part"] = "VoiceChat".into();
    let place = items.iter().position(old).unwrap_or(0);
    items[place] = best;
    items.retain(|i| !old(i));
}

/// Place and size of the overlay over one game
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub struct Look {
    pub anchor: u8,
    pub margin: f32,
    pub scale: f32,
    /// for all parts; None = as set for each
    pub detail: Option<Detail>,
    /// How far the mouse moved it from that corner
    #[serde(default)]
    pub nudge: [f32; 2],
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Config {
    /// Layout of the file, for later migrations
    pub version: u32,
    pub bindings: Vec<Binding>,
    /// Key held to talk in a game, for all games without their own; not a normal shortcut
    pub voice: u32,
    /// Read the push-to-talk key from the game's settings, if known; otherwise `voice` applies
    pub voice_from_game: bool,
    /// Games in which the user talks with another key
    pub game_voice: BTreeMap<String, u32>,
    /// Master switch for all mix rules
    pub auto_mix: bool,
    /// Load new versions automatically
    pub auto_update: bool,
    /// Entry in the start menu
    pub menu_entry: bool,
    /// Keep the game as audible as before while someone talks
    pub balance: bool,
    /// Game against voice chat: below 0 the voice chat gets quieter by that many percent, above 0 the game
    pub chat_mix: i32,
    /// Out of the round and watching: the music gets this volume instead of its normal one
    pub music_watching: bool,
    /// Where a rule pauses the music while playing, but the game does not report its rounds, the music
    /// gets this quiet instead: such a game counts as playing for as long as it is in front. 0 = pause anyway
    pub pause_without_rounds: u8,
    /// Rocket League may report its matches
    pub rocket_league: bool,
    /// Before a round the music gets quieter slowly, and it is back as soon as the round is decided
    pub music_between_rounds: bool,
    pub music_watching_volume: f32,
    /// Seconds from the last word until everything is back at its normal volume
    pub restore_seconds: f32,
    /// Rules for all games
    pub rules: Vec<Rule>,
    /// Games with their own rules instead
    pub game_rules: BTreeMap<String, Vec<Rule>>,
    /// For an evening with music and beer: own rules that replace all others while music is playing
    pub party: bool,
    pub party_rules: Vec<Rule>,
    /// Mixes the user saved under a name
    pub own_presets: BTreeMap<String, Vec<Rule>>,
    /// Mute music kits in CS2 while the music player is running
    pub cs2_kits_off: bool,
    /// Round rules also where nothing is at stake
    pub casual_rounds: bool,
    /// Music kit volumes as the user had them
    pub cs2_kits_saved: BTreeMap<String, String>,
    /// How the Xbox Game Bar was set before OpenGameBar turned it off
    pub xbox_bar_saved: crate::xbox_bar::Saved,
    /// Programs that count as a game (process names)
    pub games: Vec<String>,
    /// Detect games automatically
    pub detect_games: bool,
    /// Marked by the user as "not a game"
    pub not_games: Vec<String>,
    /// Programs whose microphone gets muted while talking in game (names as from `voice_app`)
    pub mute_apps: Vec<String>,
    /// Every voice chat instead of single programs, including ones added later
    pub mute_all: bool,
    /// Exceptions to `mute_all`
    pub mute_except: Vec<String>,
    /// Programs one dictates to: voice chats are muted while they listen, they themselves never are
    pub dictation_apps: Vec<String>,
    /// More folders with screenshots and videos for the gallery
    pub gallery_folders: Vec<String>,
    /// Largest size of a new clip in MB, 0 = best quality
    pub clip_size: u32,
    /// Write new clips as H.265 if this computer can
    pub clip_hevc: bool,
    /// The user's own voice in recordings too
    pub record_voice: bool,
    /// Keep the last seconds of the game in memory, so that they can be saved afterwards
    pub replay: bool,
    pub replay_seconds: u32,
    /// Service chosen last, a key of `share::SERVICES`
    pub share_with: String,
    /// The microphone is only open in voice chat while you are talking
    pub voice_gate: bool,
    /// Noise filter for the microphone via a virtual microphone
    pub noise_filter: bool,
    /// Removes more, but needs more of the processor
    pub noise_filter_strong: bool,
    /// Name of the microphone; empty = system default
    pub microphone: String,
    pub warn_loud: bool,
    pub warn_beep: bool,
    pub flash: bool,
    /// on all screens, otherwise only on the one with the game
    pub flash_everywhere: bool,
    pub flash_strength: f32,
    pub voice_profile: Option<Sound>,
    /// 0 = normal voice, 1 = measured loud voice
    pub loud_limit: f32,
    /// How much lower the limit is at night, and from which to which hour that is
    pub loud_night: f32,
    pub loud_night_from: u8,
    pub loud_night_to: u8,
    /// No warning by day
    pub loud_only_at_night: bool,
    /// Counts what goes through a wall: low voices more, high ones less
    pub loud_walls: bool,
    /// Seconds until the full warning
    pub loud_growth: f32,
    pub overlay: bool,
    /// Order from top to bottom
    /// Show song, voice chat and performance only over games, not on the desktop
    pub overlay_only_in_game: bool,
    pub overlay_items: Vec<Item>,
    /// 0-5: top left/center/right, bottom left/center/right
    pub overlay_anchor: u8,
    pub overlay_margin: f32,
    pub overlay_scale: f32,
    pub overlay_opacity: f32,
    /// How far the mouse moved the overlay from its corner
    pub overlay_nudge: [f32; 2],
    /// Games with a place of their own
    pub overlay_games: BTreeMap<String, Look>,
    /// Programs whose messages the overlay shows, names as from `messages::plain_name`. Empty: none are read
    pub message_apps: Vec<String>,
    /// Show the text too, not only who writes
    pub message_text: bool,
    /// While something records or streams the screen, show only which program has a message
    pub message_private: bool,
    /// Minutes of playing after which the overlay suggests a break, 0 = never
    pub break_after: u32,
    /// Percent from which on a battery counts as weak, 0 = never say anything
    pub battery_warning: u8,
    /// API key for TeamSpeak 3 (ClientQuery)
    pub teamspeak_key: String,
    /// Ask Discord who is talking. The permission itself is kept in `discord.json`
    pub discord: bool,
    /// Program name of the player that `MUSIC` refers to
    pub music_player: String,
    /// Nobody chose the player: take the one that is running
    pub music_player_auto: bool,
    pub language: String,
    pub theme: String,
    pub close_to_tray: bool,
    /// The hint about the icon next to the clock was already shown
    pub tray_explained: bool,
    /// OpenGameBar set up the driver VB-CABLE, so it may also remove it
    pub cable_by_us: bool,
    pub gsi_token: String,
}

/// Next to the ones for a screenshot and a recording
fn replay_key() -> Binding {
    Binding::new(CTRL, 0x77, Action::SaveReplay, "", 5, true)
}

impl Default for Config {
    fn default() -> Self {
        // The volume wheel needs a keyboard hook. It should not run without being asked for.
        let wheel = |key, action| Binding { enabled: false, ..Binding::new(CTRL, key, action, MUSIC, 5, false) };
        Config {
            version: 6,
            bindings: vec![
                wheel(VOLUME_UP, Action::VolumeUp),
                wheel(VOLUME_DOWN, Action::VolumeDown),
                // alone, these keys belong to the camera or the chat in many games
                Binding::new(CTRL, 0x21, Action::VolumeUp, MUSIC, 10, true),
                Binding::new(CTRL, 0x22, Action::VolumeDown, MUSIC, 10, true),
                Binding::new(CTRL, 0x23, Action::AutoMix, "", 5, true),
                Binding::new(ALT, 0x47, Action::Menu, "", 5, false),
                // free in the overlays of NVIDIA (Alt+F9, Alt+F10), AMD (Ctrl+Shift+...) and Steam (Ctrl+F11, Ctrl+F12)
                Binding::new(CTRL, 0x78, Action::Screenshot, "", 5, false),
                Binding::new(CTRL, 0x79, Action::Record, "", 5, false),
                replay_key(),
            ],
            // every game and every player has another one; a wrong guess would lower the music at random
            voice: 0,
            voice_from_game: true,
            game_voice: BTreeMap::new(),
            auto_mix: true,
            auto_update: true,
            menu_entry: true,
            music_player: "spotify".into(),
            music_player_auto: true,
            balance: false,
            chat_mix: 0,
            music_watching: true,
            pause_without_rounds: 100,
            rocket_league: false,
            music_between_rounds: true,
            music_watching_volume: 1.0,
            restore_seconds: 1.0,
            rules: Preset::Friends.rules(),
            game_rules: BTreeMap::new(),
            party: false,
            party_rules: Preset::MusicFirst.rules(),
            own_presets: BTreeMap::new(),
            cs2_kits_off: false,
            casual_rounds: false,
            cs2_kits_saved: BTreeMap::new(),
            xbox_bar_saved: BTreeMap::new(),
            games: crate::games::ALL.iter().map(|g| g.process.into()).collect(),
            detect_games: true,
            not_games: Vec::new(),
            mute_apps: Vec::new(),
            mute_all: false,
            mute_except: Vec::new(),
            dictation_apps: Vec::new(),
            gallery_folders: Vec::new(),
            clip_size: 0,
            clip_hevc: false,
            share_with: "youtube".into(),
            record_voice: false,
            replay: false,
            replay_seconds: 30,
            voice_gate: false,
            noise_filter: false,
            noise_filter_strong: false,
            microphone: String::new(),
            warn_loud: false,
            warn_beep: false,
            flash: true,
            flash_everywhere: true,
            flash_strength: 0.7,
            voice_profile: None,
            loud_limit: 1.0,
            loud_night: 0.0,
            loud_night_from: 22,
            loud_night_to: 7,
            loud_only_at_night: false,
            loud_walls: false,
            loud_growth: 8.0,
            overlay: true,
            overlay_only_in_game: true,
            overlay_items: Part::ALL
                .map(|part| Item {
                    part,
                    // it stays on screen for a whole round, so it is one line
                    detail: if part == Part::Status { Detail::Short } else { Detail::Full },
                    show: if matches!(part, Part::Clock | Part::Performance | Part::Messages) { Show::Off } else { Show::Events },
                })
                .into(),
            overlay_anchor: 0,
            overlay_margin: 24.0,
            overlay_scale: 1.0,
            overlay_opacity: 0.85,
            overlay_nudge: [0.0; 2],
            // in CS2 the kill feed starts a little below the top right corner; one line fits above it
            overlay_games: [("cs2".to_string(), Look { anchor: 2, margin: 10.0, scale: 0.9, detail: Some(Detail::Short), nudge: [0.0; 2] })].into(),
            message_apps: Vec::new(),
            message_text: true,
            message_private: true,
            break_after: 0,
            battery_warning: 15,
            teamspeak_key: String::new(),
            discord: false,
            language: "auto".into(),
            theme: "auto".into(),
            close_to_tray: true,
            tray_explained: false,
            cable_by_us: false,
            gsi_token: String::new(),
        }
    }
}

impl Config {
    /// This is how long the mix bridges pauses in speech. The rest of `restore_seconds` is the fade back up.
    pub fn pause(&self) -> std::time::Duration {
        std::time::Duration::from_secs_f32((self.restore_seconds * 0.5).min(1.0))
    }

    /// Takes over each valid field individually; one broken field does not cost the whole file.
    pub fn from_json(text: &str) -> Option<Self> {
        let Value::Object(mut given) = serde_json::from_str(text).ok()? else { return None };
        // the Party Mode had another name until 0.6.0
        for (old, new) in [("drunk", "party"), ("drunk_rules", "party_rules")] {
            if let Some(value) = given.remove(old) {
                given.entry(new).or_insert(value);
            }
        }
        // a shortcut for something only a newer version can do costs just this one shortcut
        if let Some(Value::Array(all)) = given.get_mut("bindings") {
            let known = |b: &Value| serde_json::from_value::<Binding>(b.clone()).is_ok();
            if all.iter().any(known) {
                all.retain(known);
            }
        }
        // the same for a part of the overlay
        if let Some(parts) = given.remove("overlay_parts") {
            given.insert("overlay_items".into(), parts);
        }
        if let Some(Value::Array(all)) = given.get_mut("overlay_items") {
            join_voice_chats(all);
            all.retain(|item| serde_json::from_value::<Item>(item.clone()).is_ok());
        }
        // until 0.9.0 there was a switch for one such program
        if given.remove("mute_on_claude") == Some(true.into()) {
            given.entry("dictation_apps").or_insert(serde_json::json!(["claude"]));
        }
        // until 0.9.0 the player was always the one in the settings
        if given.contains_key("music_player") {
            given.entry("music_player_auto").or_insert(false.into());
        }
        let old = !given.contains_key("overlay_games");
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
        // whoever already chose a place keeps it over every game
        if old && config.look() != Config::default().look() {
            config.overlay_games.clear();
        }
        if config.version < 2 {
            config.join_talk_rules();
            // a push-to-talk key chosen by the user stays valid
            config.voice_from_game = matches!(config.voice, 0 | 0x56);
        }
        if config.version < 3 {
            config.lower_talk_rules();
        }
        if config.version < 4 {
            // the usual shortcut now opens the quick menu, and from there the app
            let before = Binding::new(ALT, 0x47, Action::Panel, "", 5, false);
            config.bindings.iter_mut().filter(|b| **b == before).for_each(|b| b.action = Action::Menu);
        }
        if config.version < 5 {
            // bare symbols turned out to be hard to read
            config.overlay_items.iter_mut().filter(|i| i.part == Part::Status && i.detail == Detail::Icon).for_each(|i| i.detail = Detail::Short);
        }
        if config.version < 6 {
            // a key of the user's own on the same place wins
            let key = replay_key();
            if !config.bindings.iter().any(|b| b.key == key.key && b.mods == key.mods) {
                config.bindings.push(key);
            }
        }
        config.version = 6;
        Some(config)
    }

    /// 0.2.0 made the music only as quiet while talking as in the round. Unchanged defaults move along.
    fn lower_talk_rules(&mut self) {
        for rules in [&mut self.rules, &mut self.party_rules].into_iter().chain(self.game_rules.values_mut()) {
            for (preset, talk) in [(Preset::Standard, 40), (Preset::Focus, 40), (Preset::Friends, 30)] {
                let mut before = preset.rules();
                before.iter_mut().filter(|r| r.when == When::AnyoneTalks).for_each(|r| r.percent = talk);
                if *rules == before {
                    *rules = preset.rules();
                }
            }
        }
    }

    /// Up to 0.1.0 the defaults had separate rules for others and for yourself. Whoever never changed
    /// them gets the joint one; own rules stay as they are.
    fn join_talk_rules(&mut self) {
        for rules in [&mut self.rules, &mut self.party_rules].into_iter().chain(self.game_rules.values_mut()) {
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
            // naming the player means the music; this way everything follows a change of player
            if b.app == self.music_player {
                b.app = MUSIC.into();
            }
        }
        // a game itself must never be muted, otherwise the team cannot hear you
        let games = std::mem::take(&mut self.games);
        self.games = games.iter().map(|g| voice_app(g)).filter(|g| !g.is_empty()).collect();
        self.dictation_apps = std::mem::take(&mut self.dictation_apps).iter().map(|a| voice_app(a)).filter(|a| !a.is_empty() && !self.games.contains(a)).collect();
        // a whole drive would take forever
        self.gallery_folders.retain(|f| std::path::Path::new(f).is_absolute() && std::path::Path::new(f).parent().is_some());
        self.gallery_folders.sort();
        if !crate::share::SERVICES.iter().any(|(key, ..)| *key == self.share_with) {
            self.share_with = Config::default().share_with;
        }
        self.clip_size = if self.clip_size == 0 { 0 } else { self.clip_size.clamp(2, 2000) };
        self.gallery_folders.dedup();
        self.dictation_apps.sort();
        self.dictation_apps.dedup();
        let listens = &self.dictation_apps;
        self.game_voice.retain(|_, key| *key != 0);
        self.mute_apps = std::mem::take(&mut self.mute_apps).iter().map(|a| voice_app(a)).filter(|a| can_mute(a) && !self.games.contains(a) && !listens.contains(a)).collect();
        self.mute_apps.sort();
        self.mute_apps.dedup();
        self.mute_except = std::mem::take(&mut self.mute_except).iter().map(|a| voice_app(a)).filter(|a| can_mute(a)).collect();
        self.mute_except.sort();
        self.mute_except.dedup();
        self.flash_strength = self.flash_strength.clamp(0.2, 1.0);
        self.loud_limit = self.loud_limit.clamp(*crate::voice::LIMITS.start(), *crate::voice::LIMITS.end());
        for r in self.rules.iter_mut().chain(&mut self.party_rules).chain(self.game_rules.values_mut().flatten()).chain(self.own_presets.values_mut().flatten()) {
            r.app = voice_app(&r.app);
            if r.app == self.music_player {
                r.app = MUSIC.into();
            }
            // only the music can be paused on purpose; everything else becomes very quiet instead
            r.percent = if r.percent == 0 && r.app == MUSIC { 0 } else { r.percent.clamp(5, 100) };
        }
        self.not_games = std::mem::take(&mut self.not_games).iter().map(|g| voice_app(g)).filter(|g| !g.is_empty() && !self.games.contains(g)).collect();
        self.not_games.sort();
        self.not_games.dedup();
        self.games.sort();
        self.games.dedup();
        let mut seen = std::collections::BTreeSet::new();
        self.message_apps = self.message_apps.iter().map(|a| crate::messages::plain_name(a)).filter(|a| !a.is_empty() && seen.insert(a.clone())).collect();
        self.chat_mix = self.chat_mix.clamp(-100, 100);
        self.break_after = self.break_after.min(600);
        self.replay_seconds = self.replay_seconds.clamp(10, 300);
        self.battery_warning = self.battery_warning.min(50);
        self.loud_growth = self.loud_growth.clamp(2.0, 30.0);
        self.restore_seconds = self.restore_seconds.clamp(0.3, 5.0);
        // every part exactly once, also after an update with new ones
        let mut items: Vec<Item> = Vec::new();
        // the state of the music came with 0.9.0: next to its volume, and off where that is off
        let volume = self.overlay_items.iter().position(|i| i.part == Part::Volume);
        if let Some(at) = volume.filter(|_| !self.overlay_items.iter().any(|i| i.part == Part::Status)) {
            let mut status = Config::default().overlay_items.into_iter().find(|i| i.part == Part::Status).unwrap();
            if self.overlay_items[at].show == Show::Off {
                status.show = Show::Off;
            }
            self.overlay_items.insert(at + 1, status);
        }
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
        self.overlay_nudge = self.overlay_nudge.map(|n| n.clamp(-8000.0, 8000.0));
        for look in self.overlay_games.values_mut() {
            look.anchor = look.anchor.min(5);
            look.margin = look.margin.clamp(0.0, 300.0);
            look.scale = look.scale.clamp(0.7, 1.6);
            look.nudge = look.nudge.map(|n| n.clamp(-8000.0, 8000.0));
        }
        self.pause_without_rounds = self.pause_without_rounds.min(100);
        self.loud_night = self.loud_night.clamp(0.0, 1.0);
        self.loud_night_from = self.loud_night_from.min(23);
        self.loud_night_to = self.loud_night_to.min(23);
        // without calibration the warning would only be guessing
        self.warn_loud &= self.voice_profile.is_some();
    }

    /// Show messages of this program or not. The first one also switches on the part of the overlay.
    pub fn set_messages(&mut self, app: &str, on: bool) {
        let app = crate::messages::plain_name(app);
        if app.is_empty() {
            return;
        }
        self.message_apps.retain(|a| *a != app);
        if on {
            self.message_apps.push(app);
            self.overlay_items.iter_mut().filter(|i| i.part == Part::Messages && i.show == Show::Off).for_each(|i| i.show = Show::Events);
        }
    }

    /// The settings as they apply over this game: with its own place for the overlay, if it has one
    pub fn over(mut self, game: Option<&str>) -> Self {
        if let Some(look) = game.and_then(|g| self.overlay_games.get(g)).copied() {
            self.set_look(None, look);
            if let Some(detail) = look.detail {
                // symbols stay symbols, they are not a shorter form of the other parts
                let symbols = |i: &Item| i.part == Part::Status && i.detail == Detail::Icon;
                self.overlay_items.iter_mut().filter(|i| !symbols(i)).for_each(|i| i.detail = detail);
            }
        }
        self
    }

    /// How much the parts of the overlay say, if that is the same for all
    pub fn common_detail(&self) -> Option<Detail> {
        let mut all = self.overlay_items.iter().filter(|i| i.part.has_detail() && i.part != Part::Status).map(|i| i.detail);
        let first = all.next()?;
        all.all(|d| d == first).then_some(first)
    }

    pub fn set_detail(&mut self, detail: Detail) {
        for item in self.overlay_items.iter_mut().filter(|i| i.part.has_detail()) {
            // the status stays on screen for a whole round, so it is never longer than one line
            item.detail = if item.part == Part::Status && detail == Detail::Full { Detail::Short } else { detail };
        }
    }

    /// The general place, as a start for a game's own
    pub fn look(&self) -> Look {
        Look { anchor: self.overlay_anchor, margin: self.overlay_margin, scale: self.overlay_scale, detail: None, nudge: self.overlay_nudge }
    }

    /// Place over a game, or everywhere (None)
    pub fn look_for(&self, game: Option<&str>) -> Look {
        game.and_then(|g| self.overlay_games.get(g)).copied().unwrap_or(self.look())
    }

    pub fn set_look(&mut self, game: Option<&str>, look: Look) {
        match game {
            Some(game) => {
                self.overlay_games.insert(game.into(), look);
            }
            None => (self.overlay_anchor, self.overlay_margin, self.overlay_scale, self.overlay_nudge) = (look.anchor, look.margin, look.scale, look.nudge),
        }
    }

    /// A preset by its name: shipped with the app or saved by the user
    pub fn named_preset(&self, name: &str) -> Option<Vec<Rule>> {
        let own = self.own_presets.iter().find(|(n, _)| n.to_lowercase() == name.trim().to_lowercase()).map(|(_, r)| r.clone());
        own.or_else(|| Shipped::all().iter().find(|p| p.name.eq_ignore_ascii_case(name)).map(|p| p.rules.clone()))
    }

    /// The rules that currently apply: the game's own or the general ones
    /// Rules of a game, of the Party Mode or (None) the general ones
    pub fn rules_for(&self, game: Option<&str>) -> &[Rule] {
        if game == Some(PARTY) {
            return &self.party_rules;
        }
        game.and_then(|g| self.game_rules.get(g)).unwrap_or(&self.rules)
    }

    /// The same, with what the moment makes of them. Nobody wants a pause that lasts as long as the game
    /// is open. Rules made for this very game count to the letter.
    pub fn rules_now(&self, game: Option<&str>, now: &Situation) -> Cow<'_, [Rule]> {
        let rules = self.rules_for(game);
        let own = game.is_some_and(|g| g != PARTY && self.game_rules.contains_key(g));
        if !now.guessed || own || self.pause_without_rounds == 0 || !rules.iter().any(Rule::pauses_the_round) {
            return Cow::Borrowed(rules);
        }
        Cow::Owned(rules.iter().map(|r| Rule { percent: if r.pauses_the_round() { self.pause_without_rounds } else { r.percent }, ..r.clone() }).collect())
    }

    /// The user wants another volume: changes whatever applies right now, see `rules::retune`.
    pub fn retune(&mut self, game: Option<&str>, now: &Situation, apps: &[&str], percent: u8) {
        let mut rules = self.rules_now(game, now).into_owned();
        let before = rules.clone();
        crate::rules::retune(&mut rules, now, apps, percent);
        for (i, (new, old)) in rules.iter().zip(before).enumerate().filter(|(_, (new, old))| new.percent != old.percent) {
            let rule = &mut self.rules_for_mut(game)[i];
            if rule.percent == old.percent { rule.percent = new.percent } else { self.pause_without_rounds = new.percent }
        }
    }

    pub fn rules_for_mut(&mut self, game: Option<&str>) -> &mut [Rule] {
        if game == Some(PARTY) {
            return &mut self.party_rules;
        }
        game.and_then(|g| self.game_rules.get_mut(g)).unwrap_or(&mut self.rules)
    }

    /// Should the microphone of this program (name as from `voice_app`) be muted while talking in game?
    /// The one to follow from now on, if nobody chose a player and the current one is not running
    pub fn other_player(&self, running: &[String]) -> Option<&'static str> {
        let runs = |name: &str| running.iter().any(|app| app == name);
        // whoever has rules or shortcuts for a player wants it to be something else than the music
        let named = |name: &str| {
            self.bindings.iter().any(|b| b.app == name)
                || self.rules.iter().chain(&self.party_rules).chain(self.game_rules.values().chain(self.own_presets.values()).flatten()).any(|r| r.app == name)
        };
        if !self.music_player_auto || runs(&self.music_player) {
            return None;
        }
        PLAYERS.into_iter().find(|p| runs(p) && !named(p))
    }

    /// Its microphone may be muted: neither a game nor a program one dictates to
    pub fn mutable(&self, app: &str) -> bool {
        let named = |list: &[String]| list.iter().any(|a| a == app);
        can_mute(app) && !named(&self.dictation_apps) && !named(&self.games)
    }

    /// With an open microphone, others can hear the user there
    pub fn may_chat(&self, app: &str) -> bool {
        self.mutable(app) && (self.mute_apps.iter().any(|a| a == app) || !NO_CHAT.contains(&app) && !app.starts_with("voicemeeter"))
    }

    /// Does the sound of this program mean that others talk? `open`: it uses the microphone.
    pub fn is_voice_chat(&self, app: &str, open: bool) -> bool {
        VOICE_CHATS.contains(&app) || self.mute_apps.iter().any(|a| a == app) || open && self.may_chat(app) && !BROWSERS.contains(&app)
    }

    pub fn mutes(&self, app: &str) -> bool {
        let named = |list: &[String]| list.iter().any(|a| a == app);
        if !self.mute_all {
            return named(&self.mute_apps);
        }
        // Recordings should still hear you; in some games the voice goes to the team through Steam.
        // Whoever picks them explicitly gets them muted anyway.
        !named(&self.mute_except) && (named(&self.mute_apps) || self.may_chat(app) && app != "steam")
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

    /// Does any active rule need this trigger?
    pub fn needs(&self, when: When) -> bool {
        let wants = |r: &Rule| r.enabled && (r.when == when || r.when == When::AnyoneTalks && when.is_talk());
        self.balance && when.is_talk()
            || self.music_watching && (self.auto_mix || self.party) && when == When::SomeoneTalks
            || self.auto_mix && self.rules.iter().chain(self.game_rules.values().flatten()).any(wants)
            || self.party && self.party_rules.iter().any(wants)
    }

    pub fn load() -> Self {
        let path = file("config.json");
        let mut config = match std::fs::read_to_string(&path) {
            Ok(text) => Config::from_json(&text).unwrap_or_else(|| {
                let _ = std::fs::copy(&path, file("config.broken.json"));
                Config::default()
            }),
            // on the first start only offer games that actually exist here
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

    /// The Party Mode is also written under its old name: right after an update the old version
    /// may still be running and read this file, and someone may go back to it.
    fn for_file(&self) -> serde_json::Result<Value> {
        let mut all = serde_json::to_value(self)?;
        for (old, new) in [("drunk", "party"), ("drunk_rules", "party_rules")] {
            all[old] = all[new].clone();
        }
        for b in all["bindings"].as_array_mut().into_iter().flatten().filter(|b| b["action"] == "Party") {
            b["action"] = "Drunk".into();
        }
        all["mute_on_claude"] = self.dictation_apps.iter().any(|a| a == "claude").into();
        // 0.7.0 drops all parts of the overlay as soon as it does not know one of them
        all["overlay_parts"] = all["overlay_items"].take();
        let mut before = Vec::new();
        for item in all["overlay_parts"].as_array().into_iter().flatten() {
            let part = |name: &str| serde_json::json!({ "part": name, "show": item["show"], "detail": item["detail"] });
            match item["part"].as_str() {
                Some("VoiceChat") => {
                    let mut discord = part("Discord");
                    discord["show"] = "Off".into();
                    before.extend([part("TeamSpeak"), discord]);
                }
                Some("Messages" | "Status" | "Clock") | None => {}
                Some(name) => before.push(part(name)),
            }
        }
        all["overlay_items"] = before.into();
        Ok(all)
    }

    /// Write completely first, then replace.
    pub fn save(&self) -> std::io::Result<()> {
        self.write(&folder())
    }

    fn write(&self, folder: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(folder)?;
        // one temporary file per process, so that the app and ogb do not get in each other's way
        let temporary = folder.join(format!("config.{}.tmp", std::process::id()));
        std::fs::write(&temporary, serde_json::to_string_pretty(&self.for_file()?)?)?;
        std::fs::rename(temporary, folder.join("config.json"))
    }

    /// For the app: saves unless someone else has written the file since `seen`.
    /// Returns the new time of the file, or None if it has to be read first.
    pub fn save_unless_changed(&self, folder: &Path, seen: Stamp) -> std::io::Result<Option<Stamp>> {
        let _one_at_a_time = lock_file(folder);
        if stamp(folder) != seen {
            return Ok(None);
        }
        self.write(folder)?;
        Ok(Some(stamp(folder)))
    }

    /// For ogb: saves what was changed since `base` and keeps what the app has saved in the meantime.
    pub fn save_changes(&self, folder: &Path, base: &Config) -> std::io::Result<()> {
        let _one_at_a_time = lock_file(folder);
        let now = std::fs::read_to_string(folder.join("config.json")).ok().and_then(|t| Config::from_json(&t));
        let merged = merge(base, now.as_ref().unwrap_or(base), self);
        let before = stamp(folder);
        merged.write(folder)?;
        // the app notices the change by the time of the file, and that only moves on every few milliseconds
        for _ in 0..100 {
            if stamp(folder) != before {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            merged.write(folder)?;
        }
        Ok(())
    }
}

/// When the settings file was last written
pub type Stamp = Option<std::time::SystemTime>;

pub fn stamp(folder: &Path) -> Stamp {
    std::fs::metadata(folder.join("config.json")).and_then(|m| m.modified()).ok()
}

/// Lets the app and ogb read and replace the settings one after the other, until it is dropped.
/// Where the file system knows no locks, it goes on without.
fn lock_file(folder: &Path) -> Option<std::fs::File> {
    std::fs::create_dir_all(folder).ok()?;
    let file = std::fs::OpenOptions::new().write(true).create(true).truncate(false).open(folder.join("config.lock")).ok()?;
    file.lock().ok()?;
    Some(file)
}

pub fn random_token() -> String {
    use std::hash::{BuildHasher, Hasher};
    // RandomState is randomly seeded by the operating system
    (0..2).map(|_| format!("{:016x}", std::collections::hash_map::RandomState::new().build_hasher().finish())).collect()
}

/// Takes over what someone else (e.g. ogb) has changed in the file since `base`,
/// and otherwise keeps our own state.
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

/// Settings folder: next to the program on Windows, otherwise according to XDG.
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

/// Uniform name of a voice program: its variants count as one.
pub fn voice_app(process: &str) -> String {
    let name = process.trim().to_lowercase();
    match name.trim_end_matches(".exe") {
        "discordcanary" | "discordptb" | "discorddevelopment" => "discord".into(),
        "ts3client_win64" | "ts3client_win32" | "ts3client_linux_amd64" | "ts3client" => "teamspeak".into(),
        "ms-teams" | "msteams" => "teams".into(),
        other => other.into(),
    }
}

pub fn can_mute(app: &str) -> bool {
    !matches!(app, "" | GAME | MUSIC | "opengamebar") && !crate::games::ALL.iter().any(|g| g.process == app)
}

pub fn app_label(app: &str) -> String {
    if let Some(game) = crate::games::ALL.iter().find(|g| g.process == app) {
        return game.name.into();
    }
    match app.trim_end_matches("-win64-shipping").trim_end_matches("-wingdk-shipping") {
        "" => tr("App in front", "Programm im Vordergrund").into(),
        "ts3client_win64" | "ts3client_win32" | "teamspeak" => "TeamSpeak".into(),
        GAME => tr("the game", "das Spiel").into(),
        MUSIC => tr("Music", "Musik").into(),
        "applemusic" => "Apple Music".into(),
        "musicbee" => "MusicBee".into(),
        "vlc" => "VLC".into(),
        crate::rocket_league::PROCESS => "Rocket League".into(),
        "youtube music" => "YouTube Music".into(),
        "amazon music" => "Amazon Music".into(),
        "itunes" => "iTunes".into(),
        "foobar2000" => "foobar2000".into(),
        "aimp" => "AIMP".into(),
        "teams" => "Microsoft Teams".into(),
        app => {
            let mut chars = app.chars();
            chars.next().map(|c| c.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_one_dictates_to_is_no_voice_chat() {
        let old = Config::from_json(r#"{"mute_on_claude": true, "mute_all": true}"#).unwrap();
        assert_eq!(old.dictation_apps, ["claude"]);
        assert_eq!(old.for_file().unwrap()["mute_on_claude"], true, "an older version still understands it");
        assert!(Config::from_json(r#"{"mute_on_claude": false}"#).unwrap().dictation_apps.is_empty());
        let mut config = Config { dictation_apps: vec!["Dragon.exe".into()], mute_apps: vec!["dragon".into(), "discord".into()], mute_all: true, ..Config::default() };
        config.clamp();
        assert_eq!((config.dictation_apps.join(""), config.mute_apps.join("")), ("dragon".into(), "discord".into()));
        assert!(!config.mutes("dragon") && config.mutes("discord"));
    }

    #[test]
    fn follows_the_player_that_runs_until_one_is_chosen() {
        let runs = |apps: &[&str]| apps.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        let mut c = Config::default();
        assert_eq!(c.other_player(&runs(&["game", "tidal"])), Some("tidal"));
        assert_eq!(c.other_player(&runs(&["spotify", "tidal"])), None, "stays while the current one runs");
        assert_eq!(c.other_player(&runs(&["chrome"])), None, "a browser is more than music");
        c.rules.push(Rule::new(When::ITalk, "vlc", 50, Only::Anytime));
        assert_eq!(c.other_player(&runs(&["vlc"])), None, "has a rule of its own");
        c.own_presets.insert("Evening".into(), vec![Rule::new(When::Playing, "tidal", 50, Only::Anytime)]);
        assert_eq!(c.other_player(&runs(&["tidal"])), None, "has a rule in a saved mix");
        c.own_presets.clear();
        c.music_player_auto = false;
        assert_eq!(c.other_player(&runs(&["tidal"])), None);
        assert!(!Config::from_json(r#"{"music_player": "spotify"}"#).unwrap().music_player_auto, "a file from before keeps its player");
        assert!(Config::from_json("{}").unwrap().music_player_auto);
    }

    #[test]
    fn any_program_with_an_open_microphone_is_a_voice_chat() {
        let c = Config { games: vec!["valorant".into()], dictation_apps: vec!["dragon".into()], ..Config::default() };
        assert!(c.is_voice_chat("mumble", false) && !c.is_voice_chat("teams", false));
        assert!(c.is_voice_chat("teams", true) && c.is_voice_chat("element", true));
        for app in ["valorant", "dragon", "obs64", "voicemeeter8x64", "chrome", "opengamebar", ""] {
            assert!(!c.is_voice_chat(app, true), "{app}");
        }
        let chosen = Config { mute_apps: vec!["obs64".into()], ..Config::default() };
        assert!(chosen.may_chat("obs64"), "a recorder the user picked opens and closes like a chat");
    }

    #[test]
    fn default_shortcuts_are_free_in_other_overlays_and_own_ones_stay() {
        let keys = |c: &Config| c.bindings.iter().map(|b| (b.mods, b.key)).collect::<Vec<_>>();
        // NVIDIA: Alt+F1, F7 to F10, F12, R, Z; Steam: F12, Ctrl+F11, Ctrl+F12; AMD: Alt+R, Alt+Z
        let taken = [(ALT, 0x70), (ALT, 0x76), (ALT, 0x77), (ALT, 0x78), (ALT, 0x79), (ALT, 0x7B), (ALT, 0x52), (ALT, 0x5A), (0, 0x7B), (CTRL, 0x7A), (CTRL, 0x7B)];
        assert!(keys(&Config::default()).iter().all(|k| !taken.contains(k)));
        let old = Config { bindings: vec![Binding::new(ALT, 0x78, Action::Screenshot, "", 5, false)], ..Config::default() };
        let back = Config::from_json(&serde_json::to_string(&old).unwrap()).unwrap();
        assert_eq!(keys(&back), [(ALT, 0x78)], "an update does not move a key one is used to");
    }

    #[test]
    fn the_state_of_the_music_does_not_appear_in_an_overlay_without_volume() {
        for (show, expected) in [(Show::Events, Show::Events), (Show::Off, Show::Off)] {
            let mut config = Config::default();
            config.overlay_items.retain(|i| i.part != Part::Status);
            config.overlay_items.reverse();
            config.overlay_items.iter_mut().filter(|i| i.part == Part::Volume).for_each(|i| i.show = show);
            config.clamp();
            let at = config.overlay_items.iter().position(|i| i.part == Part::Volume).unwrap();
            let status = &config.overlay_items[at + 1];
            assert_eq!((status.part, status.show), (Part::Status, expected));
        }
    }

    #[test]
    fn exact_combination_wins() {
        let list = vec![Binding::new(0, 0x77, Action::PlayPause, "", 5, false), Binding::new(CTRL, 0x77, Action::Next, "", 5, false)];
        assert_eq!(find(&list, 0x77, CTRL, true).unwrap().action, Action::Next);
        assert_eq!(find(&list, 0x77, 0, false).unwrap().action, Action::PlayPause);
        assert!(find(&list, 0x77, ALT, true).is_none());
    }

    #[test]
    fn crouching_only_matters_outside_the_game() {
        let list = vec![Binding::new(0, 0x77, Action::PlayPause, "", 5, false)];
        assert!(find(&list, 0x77, CTRL, true).is_some());
        assert!(find(&list, 0x77, CTRL, false).is_none());
    }

    #[test]
    fn only_in_game_and_disabled() {
        let mut list = vec![Binding::new(0, 0x21, Action::VolumeUp, "spotify", 5, true)];
        assert!(find(&list, 0x21, 0, false).is_none());
        assert!(find(&list, 0x21, 0, true).is_some());
        list[0].enabled = false;
        assert!(find(&list, 0x21, 0, true).is_none());
    }

    #[test]
    fn the_old_name_of_the_party_mode_still_works() {
        let mut old = serde_json::to_value(Config { party: true, party_rules: Preset::FiftyFifty.rules(), ..Config::default() }).unwrap();
        let all = old.as_object_mut().unwrap();
        for (old, new) in [("drunk", "party"), ("drunk_rules", "party_rules")] {
            let value = all.remove(new).unwrap();
            all.insert(old.into(), value);
        }
        all["bindings"] = serde_json::json!([{ "mods": 1, "key": 66, "action": "Drunk", "app": "", "step": 5, "enabled": true, "only_in_game": false }]);
        let config = Config::from_json(&old.to_string()).unwrap();
        assert!(config.party && config.party_rules == Preset::FiftyFifty.rules());
        assert_eq!(config.bindings.iter().map(|b| b.action).collect::<Vec<_>>(), [Action::Party]);
        assert!(!serde_json::to_string(&config).unwrap().to_lowercase().contains("drunk"));
        // and an old version understands the file of the new one
        let file = config.for_file().unwrap();
        assert!(file["drunk"] == true && file["drunk_rules"] == file["party_rules"] && file["bindings"][0]["action"] == "Drunk");
        assert_eq!(Config::from_json(&file.to_string()).unwrap(), config);
        // what only a newer version knows does not cost the other shortcuts
        let mut newer = file;
        newer["bindings"].as_array_mut().unwrap().push(serde_json::json!({ "mods": 1, "key": 67, "action": "Later" }));
        assert_eq!(Config::from_json(&newer.to_string()).unwrap().bindings, config.bindings);
    }

    /// Reported by a user: in Rocket League the music stopped for as long as the game was in front
    #[test]
    fn a_game_without_rounds_never_pauses_the_music_for_good() {
        assert_eq!(Config::default().pause_without_rounds, 100, "a new installation leaves the music alone there");
        let mut c = Config { rules: Preset::Focus.rules(), pause_without_rounds: 40, ..Config::default() };
        let guess = Situation { game: Some("rocketleague".into()), in_game: true, playing: true, guessed: true, ..Situation::default() };
        let told = Situation { guessed: false, ..guess.clone() };
        let music = |c: &Config, now: &Situation| crate::rules::mix(&c.rules_now(Some("rocketleague"), now), now).get(MUSIC).copied();
        assert_eq!((music(&c, &guess), music(&c, &told)), (Some(40), Some(0)));
        // whoever turns it up there changes this value, and the pause elsewhere stays
        c.retune(Some("rocketleague"), &guess, &["spotify", MUSIC], 55);
        assert_eq!((c.pause_without_rounds, music(&c, &guess), music(&c, &told)), (55, Some(55), Some(0)));
        let talking = Situation { i_talk: true, ..guess.clone() };
        c.retune(Some("rocketleague"), &talking, &["spotify", MUSIC], 10);
        assert_eq!((c.pause_without_rounds, c.rules[1].percent, music(&c, &talking)), (55, 10, Some(10)));
        // wanted that way: for all games, or made for this one
        assert_eq!(music(&Config { pause_without_rounds: 0, ..c.clone() }, &guess), Some(0));
        c.game_rules.insert("rocketleague".into(), Preset::Focus.rules());
        assert_eq!(music(&c, &guess), Some(0));
    }

    #[test]
    fn shipped_presets_are_valid() {
        let mut names: Vec<String> = Preset::ALL.iter().chain(&Preset::PARTY).map(|p| format!("{p:?}")).collect();
        for p in Shipped::all() {
            assert!(!p.rules.is_empty() && !p.games.is_empty() && [&p.name, &p.name_de, &p.about, &p.about_de].iter().all(|t| !t.is_empty()), "{}", p.name);
            assert!(p.games.iter().all(|g| *g == voice_app(g)), "{}: process names in lower case, without .exe", p.name);
            let mut config = Config { rules: p.rules.clone(), ..Config::default() };
            config.clamp();
            assert_eq!(config.rules, p.rules, "{}: values out of range", p.name);
            assert!(!names.contains(&p.name), "{} exists twice", p.name);
            names.push(p.name.clone());
        }
    }

    #[test]
    fn a_game_can_have_its_own_place_for_the_overlay() {
        let mut config = Config::default();
        config.overlay_games.insert("cs2".into(), Look { anchor: 2, margin: 10.0, scale: 0.9, detail: Some(Detail::Short), nudge: [0.0; 2] });
        assert_eq!(config.clone().over(Some("valorant")), config);
        assert_eq!(config.clone().over(None), config);
        let cs2 = config.over(Some("cs2"));
        assert_eq!((cs2.overlay_anchor, cs2.overlay_margin, cs2.overlay_scale), (2, 10.0, 0.9));
        assert!(cs2.overlay_items.iter().all(|i| i.detail == Detail::Short));
        // whoever wants only symbols keeps them over games too
        let status = |c: &Config| c.overlay_items.iter().find(|i| i.part == Part::Status).unwrap().detail;
        let mut symbols = Config::default();
        symbols.overlay_items.iter_mut().filter(|i| i.part == Part::Status).for_each(|i| i.detail = Detail::Icon);
        assert_eq!(status(&symbols.clone().over(Some("cs2"))), Detail::Icon);
        let saved = |version: u32| {
            let mut saved = serde_json::to_value(&symbols).unwrap();
            saved["version"] = version.into();
            status(&Config::from_json(&saved.to_string()).unwrap())
        };
        assert_eq!((saved(4), saved(5)), (Detail::Short, Detail::Icon), "until 0.10.0 they were the default");
        // a place chosen before games had their own stays, over CS2 too
        assert!(Config::from_json(r#"{"overlay_anchor": 3}"#).unwrap().overlay_games.is_empty());
        assert!(!Config::from_json("{}").unwrap().overlay_games.is_empty());
        // files from before have no detail level
        let old = Config::from_json(r#"{"overlay_items": [{"part": "Music", "show": "Off"}]}"#).unwrap();
        assert_eq!(old.overlay_items[0], Item { part: Part::Music, show: Show::Off, detail: Detail::Full });
    }

    #[test]
    fn own_presets_come_back_by_name() {
        let mut config = Config::default();
        assert!(save_preset(&mut config.own_presets, " late Evening ", &Preset::Focus.rules()));
        assert!(save_preset(&mut config.own_presets, "Late evening", &Preset::Friends.rules()));
        assert_eq!(config.own_presets.len(), 1, "the same name in other letters replaces it");
        for taken in ["standard", "Hear Footsteps", "Schritte hören", "FiftyFifty", "  "] {
            assert!(!save_preset(&mut config.own_presets, taken, &[]), "{taken}");
        }
        assert_eq!(config.named_preset("late EVENING"), Some(Preset::Friends.rules()));
        assert!(config.named_preset("Hear footsteps").is_some() && config.named_preset("nothing").is_none());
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
        assert_eq!(load(1, rule("Playing", 40), rule("SomeoneTalks", 50))[1].when, When::SomeoneTalks, "own values stay");
        assert_eq!(load(2, rule("Playing", 40), rule("SomeoneTalks", 40))[1].when, When::SomeoneTalks, "separate on purpose stays separate");
    }

    #[test]
    fn rules_and_shortcuts_follow_the_music_player() {
        // a file from 0.1.0 still names Spotify
        let mut c = Config { rules: vec![Rule::new(When::Playing, "spotify", 0, Only::Anytime)], ..Config::default() };
        c.bindings = vec![Binding::new(0, 0x21, Action::VolumeUp, "Spotify.exe", 5, true)];
        c.clamp();
        assert_eq!((c.rules[0].app.as_str(), c.rules[0].percent, c.bindings[0].app.as_str()), (MUSIC, 0, MUSIC));
        c.music_player = "VLC.exe".into();
        c.rules.push(Rule::new(When::Playing, "spotify", 0, Only::Anytime));
        c.clamp();
        assert_eq!((c.music_player.as_str(), c.rules[0].app.as_str()), ("vlc", MUSIC));
        assert_eq!((c.rules[1].app.as_str(), c.rules[1].percent), ("spotify", 5), "only the chosen player can be paused");
        c.music_player = MUSIC.into();
        c.clamp();
        assert_eq!(c.music_player, "spotify");
    }

    #[test]
    fn duplicate_shortcut() {
        let list = Config::default().bindings;
        assert_eq!(conflict(&list, &list[1].clone(), None), Some(1));
        assert_eq!(conflict(&list, &list[1].clone(), Some(1)), None);
    }

    #[test]
    fn one_broken_field_does_not_cost_everything() {
        let config = Config::from_json(r#"{"voice": 66, "loud_limit": "broken", "unknown": 1, "mute_apps": ["discord"]}"#).unwrap();
        assert!(config.voice_from_game);
        assert!(!Config::from_json(r#"{"version": 1, "voice": 66}"#).unwrap().voice_from_game, "own key from 0.1.0 stays");
        assert!(Config::from_json(r#"{"version": 1}"#).unwrap().voice_from_game);
        assert_eq!((config.voice, config.loud_limit, config.mute_apps.len()), (66, 1.0, 1));
        assert!(Config::from_json("{cut off").is_none());
    }

    #[test]
    fn the_key_for_the_last_seconds_never_takes_the_place_of_another() {
        let load = |bindings: &str| Config::from_json(&format!(r#"{{"version": 5, "bindings": {bindings}}}"#)).unwrap().bindings;
        assert_eq!(load("[]"), [replay_key()]);
        let own = Binding::new(CTRL, 0x77, Action::Mute, "discord", 5, false);
        assert_eq!(load(&serde_json::to_string(std::slice::from_ref(&own)).unwrap()), [own]);
        // removed by the user, it stays away
        assert!(Config::from_json(r#"{"version": 6, "bindings": []}"#).unwrap().bindings.is_empty());
    }

    #[test]
    fn a_part_only_a_newer_version_knows_costs_just_this_part() {
        let text = r#"{"overlay_items": [{"part":"Hologram","show":"Always"},{"part":"Music","show":"Always"}]}"#;
        let items = Config::from_json(text).unwrap().overlay_items;
        assert_eq!((items[0].part, items[0].show, items.len()), (Part::Music, Show::Always, Part::ALL.len()));
    }

    #[test]
    fn messages_are_off_after_an_update_and_the_first_program_switches_them_on() {
        let show = |c: &Config| c.overlay_items.iter().find(|i| i.part == Part::Messages).unwrap().show;
        let mut config = Config::from_json(r#"{"overlay_items": [{"part":"Music","show":"Always"}]}"#).unwrap();
        assert_eq!((show(&config), config.message_apps.len()), (Show::Off, 0));
        config.set_messages("WhatsApp", true);
        config.set_messages("whatsapp", true);
        config.set_messages(" - ", true);
        assert_eq!((show(&config), config.message_apps.as_slice()), (Show::Events, ["whatsapp".to_string()].as_slice()));
        config.set_messages("WhatsApp", false);
        assert!(config.message_apps.is_empty());
    }

    #[test]
    fn overlay_parts_are_complete_and_unique() {
        let text = r#"{"overlay_items": [{"part":"Music","show":"Always"},{"part":"Music","show":"Off"},{"part":"Performance","show":"Events"},{"part":"Loud","show":"Always"}]}"#;
        let items = Config::from_json(text).unwrap().overlay_items;
        assert_eq!(items.len(), Part::ALL.len());
        assert_eq!(items[0], Item { part: Part::Music, show: Show::Always, detail: Detail::Full });
        assert_eq!(items[1], Item { part: Part::Performance, show: Show::Always, detail: Detail::Full });
        assert_eq!(items[2], Item { part: Part::Loud, show: Show::Events, detail: Detail::Full });
    }

    #[test]
    fn every_voice_program_but_never_the_game() {
        let config = Config::from_json(r#"{"mute_apps": ["ts3client_win64", "TeamSpeak", "Mumble.exe", "cs2", "valorant", ""], "games": ["VALORANT.exe"]}"#).unwrap();
        assert_eq!(config.mute_apps, ["mumble", "teamspeak"]);
    }

    #[test]
    fn presets_leave_the_game_loud_and_exceptions_apply_per_game() {
        for p in Preset::ALL {
            assert!(p.rules().iter().all(|r| r.app == MUSIC && r.enabled), "{p:?}");
            let mut c = Config { rules: p.rules(), ..Config::default() };
            c.clamp();
            assert_eq!(c.rules, p.rules());
        }
        let mut c = Config::default();
        c.game_rules.insert("cs2".into(), Preset::Friends.rules());
        assert_eq!(c.rules_for(Some("cs2")), Preset::Friends.rules());
        assert_eq!(c.rules_for(Some("dota2")), Preset::Friends.rules());
        assert_eq!(c.rules_for(None), Preset::Friends.rules());
        assert!(c.needs(When::ITalk) && !Config { rules: Preset::Relaxed.rules(), ..Config::default() }.needs(When::ITalk));
        let relaxed = |on| Config { rules: Preset::Relaxed.rules(), music_watching: on, ..Config::default() };
        assert!(relaxed(true).needs(When::SomeoneTalks) && !relaxed(false).needs(When::SomeoneTalks), "full music makes way for the others");
    }

    #[test]
    fn hook_does_not_run_unasked() {
        assert!(Config::default().bindings.iter().all(|b| !b.enabled || !matches!(b.key, VOLUME_DOWN | VOLUME_UP)));
    }

    #[test]
    fn foreign_and_own_changes_both_stay() {
        let base = Config::default();
        let (mut ours, mut theirs) = (base.clone(), base.clone());
        ours.voice = 66;
        ours.overlay_anchor = 4;
        theirs.overlay_anchor = 2;
        theirs.mute_apps = vec!["steam".into()];
        let merged = merge(&base, &ours, &theirs);
        assert_eq!((merged.voice, merged.overlay_anchor, merged.mute_apps.len()), (66, 2, 1));
    }

    /// ogb changes something again and again while the app keeps saving: nothing may get lost on either side
    #[test]
    fn no_change_is_lost_while_the_app_is_saving() {
        let folder = std::env::temp_dir().join(format!("ogb-saving-{}", std::process::id()));
        let start = Config { gsi_token: "t".into(), ..Config::default() };
        start.write(&folder).unwrap();
        let read = |folder: &Path| Config::from_json(&std::fs::read_to_string(folder.join("config.json")).unwrap()).unwrap();
        let ogb = {
            let folder = folder.clone();
            std::thread::spawn(move || {
                for round in 0..150 {
                    let base = read(&folder);
                    let party = round % 2 == 0;
                    Config { party, ..base.clone() }.save_changes(&folder, &base).unwrap();
                    std::thread::sleep(std::time::Duration::from_micros(300 * (round % 7)));
                }
            })
        };
        // the same steps as in the engine
        let (mut ours, mut on_disk, mut seen) = (start.clone(), start, stamp(&folder));
        let mut own = 0;
        let mut follow = |ours: &mut Config| {
            if stamp(&folder) != seen {
                seen = stamp(&folder);
                let theirs = read(&folder);
                *ours = merge(&on_disk, ours, &theirs);
                on_disk = theirs;
            }
            own = (own + 1) % 100;
            ours.clip_size = own;
            if let Some(new) = ours.save_unless_changed(&folder, seen).unwrap() {
                (seen, on_disk) = (new, ours.clone());
            }
            own
        };
        while !ogb.is_finished() {
            follow(&mut ours);
        }
        ogb.join().unwrap();
        follow(&mut ours);
        let last = follow(&mut ours);
        assert!(!ours.party, "the last change of ogb has arrived in the app");
        let file = read(&folder);
        assert_eq!((file.party, file.clip_size), (false, last));
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn values_are_clamped() {
        let mut config = Config::default();
        config.bindings[0].step = 200;
        config.overlay_anchor = 99;
        config.warn_loud = true;
        let config = Config::from_json(&serde_json::to_string(&config).unwrap()).unwrap();
        assert_eq!((config.bindings[0].step, config.overlay_anchor, config.warn_loud), (50, 5, false));
    }

    #[test]
    fn an_old_version_still_running_keeps_the_overlay() {
        let mut config = Config::default();
        config.overlay_items.reverse();
        for item in &mut config.overlay_items {
            item.detail = Detail::Short;
            match item.part {
                Part::VoiceChat => item.show = Show::Always,
                Part::Messages => item.show = Show::Events,
                _ => {}
            }
        }
        let mut file = config.for_file().unwrap();
        assert_eq!(Config::from_json(&file.to_string()).unwrap(), config);
        let known = ["Loud", "MicMuted", "Volume", "Music", "TeamSpeak", "Discord", "Recording", "Performance", "Notices"];
        let names: Vec<_> = file["overlay_items"].as_array().unwrap().iter().map(|i| i["part"].as_str().unwrap()).collect();
        assert!(names.len() == known.len() && known.iter().all(|k| names.contains(k)), "{names:?}");
        // it saves only what it knows; the choice and the order survive that
        file.as_object_mut().unwrap().remove("overlay_parts");
        let back = Config::from_json(&file.to_string()).unwrap().overlay_items;
        let without = |items: &[Item]| items.iter().filter(|i| !matches!(i.part, Part::Messages | Part::Status | Part::Clock)).cloned().collect::<Vec<_>>();
        assert_eq!(without(&back), without(&config.overlay_items));
    }

    #[test]
    fn teamspeak_and_discord_became_one_part() {
        let load = |teamspeak: &str, discord: &str| {
            let item = |part: &str, show: &str| serde_json::json!({ "part": part, "show": show, "detail": "Short" });
            let file = serde_json::json!({ "overlay_items": [item("Volume", "Events"), item("TeamSpeak", teamspeak), item("Discord", discord), item("Loud", "Off")] });
            Config::from_json(&file.to_string()).unwrap().overlay_items
        };
        for (teamspeak, discord, show) in [("Always", "Off", Show::Always), ("Events", "Always", Show::Always), ("Off", "Off", Show::Off)] {
            let items = load(teamspeak, discord);
            assert_eq!(items[2], Item { part: Part::VoiceChat, show, detail: Detail::Short });
            assert_eq!((items[0].part, items[3].part, items.len()), (Part::Volume, Part::Loud, Part::ALL.len()));
        }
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
