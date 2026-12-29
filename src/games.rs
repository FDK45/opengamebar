//! Game integration. Everything else in the app only knows "a game is in front" and
//! "the player is active"; what a specific game needs for that is here.
//!
//! To add a new game: add an entry to `ALL`. If the game reports its state itself
//! via HTTP, set `parse`. For everything else there is the open format of `parse_open`,
//! which scripts and mods can send directly.
use serde_json::Value;

type Parse = fn(&Value) -> Option<Told>;

/// What a game reports about the player
#[derive(Default, Debug, PartialEq, Clone, Copy)]
pub struct Told {
    /// They are actively playing, alive for example; None: report says nothing about it
    pub playing: Option<bool>,
    /// They are typing, so keys are letters
    pub typing: bool,
    /// It gets tight
    pub tight: bool,
    /// They are out of the round and watching the others
    pub watching: bool,
    /// The round has not begun yet, for example the freeze time in CS2
    pub starting: bool,
    /// The round is decided; being alive no longer matters
    pub over: bool,
    /// Nothing is at stake, for example warmup or deathmatch
    pub casual: bool,
}

pub struct Game {
    /// Program name without .exe
    pub process: &'static str,
    pub name: &'static str,
    /// Is the game installed on this computer?
    pub installed: fn() -> bool,
    /// Reads the game's report; None = it does not belong to this game
    pub parse: Option<Parse>,
    /// Keys used to talk in the game, read from its settings; empty = unknown
    pub voice_keys: fn() -> Vec<u32>,
}

pub const ALL: &[Game] =
    &[Game { process: "cs2", name: "Counter-Strike 2", installed: || crate::gsi::folder().is_some(), parse: Some(crate::gsi::parse), voice_keys: crate::cs2_keys::voice_keys }];

/// Keys to talk in this game, and the game if they hold only there: its own, else what the game
/// says, else the one for all games. Without a game, what an installed one says, so that the
/// settings already show it.
pub fn voice_keys(config: &crate::config::Config, game: Option<&str>) -> (Vec<u32>, Option<String>) {
    if let Some((game, key)) = game.and_then(|g| Some((g, config.game_voice.get(g)?))) {
        return (vec![*key], Some(game.into()));
    }
    let known = ALL.iter().find(|g| config.voice_from_game && game.is_none_or(|now| now == g.process) && (g.installed)());
    let told = known.map(|g| ((g.voice_keys)(), Some(g.process.to_string()))).filter(|(keys, _)| !keys.is_empty());
    told.unwrap_or_else(|| (Some(config.voice).filter(|k| *k != 0).into_iter().collect(), None))
}

/// What is known about the front window. The process is not touched for this.
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Front {
    pub app: String,
    /// Path of the program, as far as readable
    pub path: String,
    /// covers the whole screen
    pub fullscreen: bool,
    /// is in the list of games that Windows itself keeps
    pub listed: bool,
}

/// Folders where launchers put their games
const FOLDERS: [&str; 22] = [
    "/steamapps/common/",
    "/epic games/",
    "/riot games/",
    "/gog galaxy/games/",
    "/gog games/",
    "/xboxgames/",
    "/ubisoft game launcher/games/",
    "/ea games/",
    "/origin games/",
    "/battlestate games/",
    "/rockstar games/",
    "/roblox/versions/",
    "/games/",
    "/lutris/",
    "/heroic/",
    "/hoyoplay/",
    "/world of warcraft/",
    "/overwatch/",
    "/diablo iv/",
    "/call of duty/",
    "/prismlauncher/",
    "/.minecraft/",
];

/// Never a game, even if they are in game folders or run in full screen
const NEVER: [&str; 47] = [
    "steam",
    "steamwebhelper",
    "heroic",
    "hyp",
    "prismlauncher",
    "epicgameslauncher",
    "epicwebhelper",
    "galaxyclient",
    "battle.net",
    "upc",
    "ubisoftconnect",
    "eadesktop",
    "rockstarservice",
    "rockstar games launcher",
    "minecraftlauncher",
    "ui32",
    "obs",
    "obs64",
    "obs32",
    "vrserver",
    "vrmonitor",
    "mpv",
    "kodi",
    "plex",
    "netflix",
    "twitch",
    "explorer",
    "opengamebar",
    "powerpnt",
    // tools that Steam also installs, or that run in full screen and keep the graphics card busy
    "blender",
    "krita",
    "aseprite",
    "soundpad",
    "voicemod",
    "resolve",
    "adobe premiere pro",
    "afterfx",
    "photoshop",
    "unity",
    "unrealeditor",
    "godot",
    "code",
    "devenv",
    "teams",
    "slack",
    "element",
    "telegram",
];
/// The same for everything whose name begins like this
const NEVER_BEGINS: [&str; 5] = ["leagueclient", "riotclient", "wallpaper", "mpc-", "epicgames"];
/// Helpers that come with games
const HELPERS: [&str; 8] = ["_eac", "start_protected_game", "launcher", "setup", "crashhandler", "crashreport", "crashpad", "crashsender"];

/// Is this a game? `busy`: the graphics card has been working noticeably for a few seconds.
pub fn detect(front: &Front, busy: bool) -> bool {
    let app = front.app.as_str();
    // short names must match exactly, otherwise "steamworld" would fall under "steam"
    let known = |list: &[&str]| list.contains(&app);
    let never = known(&NEVER) || known(&crate::config::BROWSERS) || known(&crate::config::PLAYERS) || known(&crate::config::VOICE_CHATS);
    if app.is_empty() || never || NEVER_BEGINS.iter().any(|n| app.starts_with(n)) || HELPERS.iter().any(|h| app.contains(h)) {
        return false;
    }
    let path = front.path.replace('\\', "/").to_lowercase();
    front.listed || FOLDERS.iter().any(|f| path.contains(f)) || front.fullscreen && busy
}

#[derive(Debug, PartialEq, Clone)]
pub struct Report {
    pub game: String,
    pub told: Told,
}

impl Report {
    /// If nothing is at stake, being alive does not count: whoever dies every few seconds in deathmatch
    /// should not hear the music jump. `rules`: the user wants the rules anyway. `between`: the
    /// music eases down before a round and is back as soon as it is decided.
    pub fn settle(mut self, rules: bool, between: bool) -> Self {
        if self.told.casual && !rules {
            self.told = Told { playing: Some(false), tight: false, watching: false, starting: false, over: false, ..self.told };
        } else if !between {
            self.told = Told { starting: false, over: false, ..self.told };
        } else if self.told.over && self.told.playing.is_some() {
            self.told = Told { playing: Some(false), tight: false, watching: true, ..self.told };
        }
        self
    }
}

/// {"token": "...", "game": "dota2", "playing": true}
fn parse_open(json: &Value) -> Option<Report> {
    let game = json["game"].as_str()?.trim().trim_end_matches(".exe").to_lowercase();
    let is = |key: &str| json[key].as_bool();
    let told = Told {
        playing: is("playing"),
        typing: is("typing").unwrap_or(false),
        tight: is("tight").unwrap_or(false),
        watching: is("watching").unwrap_or(false),
        starting: is("starting").unwrap_or(false),
        over: is("over").unwrap_or(false),
        casual: is("casual").unwrap_or(false),
    };
    (!game.is_empty()).then_some(Report { game, told })
}

/// Checks the secret and assigns the report to a game.
pub fn report(body: &[u8], token: &str) -> Option<Report> {
    let json: Value = serde_json::from_slice(body).ok()?;
    let given = json["token"].as_str().or(json["auth"]["token"].as_str())?;
    if token.is_empty() || given != token {
        return None;
    }
    let own = ALL.iter().find_map(|g| (g.parse?)(&json).map(|told| Report { game: g.process.into(), told }));
    own.or_else(|| parse_open(&json))
}

/// After this much silence a game counts as closed
pub fn silence(game: &str) -> std::time::Duration {
    if ALL.iter().any(|g| g.process == game && g.parse.is_some()) { crate::scene::HEARTBEAT } else { std::time::Duration::from_secs(25) }
}

/// Is the player active right now? If a game reports nothing, being in front counts.
/// For games that were set up to report, there is no guessing.
pub fn playing(front_game: Option<&str>, last: Option<&Report>, connected: bool) -> bool {
    match (last, front_game) {
        (Some(report), _) => report.told.playing == Some(true),
        (None, Some(game)) => !connected || !ALL.iter().any(|g| g.process == game && g.parse.is_some()),
        (None, None) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_can_have_its_own_voice_key() {
        let mut config = crate::config::Config { voice: 0x56, voice_from_game: false, ..Default::default() };
        config.game_voice.insert("valorant".into(), 0x58);
        assert_eq!(voice_keys(&config, Some("valorant")), (vec![0x58], Some("valorant".into())));
        assert_eq!(voice_keys(&config, Some("dota2")), (vec![0x56], None));
        assert_eq!(voice_keys(&config, None), (vec![0x56], None));
        config.voice = 0;
        assert!(voice_keys(&config, Some("dota2")).0.is_empty());
    }

    #[test]
    fn open_format_for_every_game() {
        let text = br#"{"token":"t","game":"Dota2.exe","playing":true}"#;
        assert_eq!(report(text, "t"), Some(Report { game: "dota2".into(), told: Told { playing: Some(true), ..Told::default() } }));
        assert_eq!(report(text, "x"), None);
        assert_eq!(report(br#"{"token":"","game":"a","playing":true}"#, ""), None);
        assert_eq!(report(br#"{"token":"t"}"#, "t"), None);
        assert_eq!(report(b"broken", "t"), None);
    }

    #[test]
    fn detects_games_with_and_without_a_launcher() {
        let front = |app: &str, path: &str| Front { app: app.into(), path: path.into(), ..Front::default() };
        for (app, path) in [
            ("dota2", r"D:\SteamLibrary\steamapps\common\dota 2 beta\game\bin\win64\dota2.exe"),
            ("fortniteclient-win64-shipping", r"C:\Program Files\Epic Games\Fortnite\x.exe"),
            ("valorant-win64-shipping", r"C:\Riot Games\VALORANT\live\x.exe"),
            ("observer", r"D:\SteamLibrary\steamapps\common\Observer\observer.exe"),
            ("crashbandicoot4", r"D:\SteamLibrary\steamapps\common\Crash\x.exe"),
            ("steamworld", r"C:\GOG Games\SteamWorld\steamworld.exe"),
            ("hl2_linux", "/home/a/.local/share/Steam/steamapps/common/Half-Life 2/hl2_linux"),
        ] {
            assert!(detect(&front(app, path), false), "{app}");
        }
        for (app, path) in [
            ("leagueclientux", r"C:\Riot Games\League of Legends\LeagueClientUx.exe"),
            ("wallpaper64", r"C:\Steam\steamapps\common\wallpaper_engine\wallpaper64.exe"),
            ("heroic", "/opt/Heroic/heroic"),
            ("hyp", r"C:\Program Files\HoYoPlay\HYP.exe"),
            ("unitycrashhandler64", r"D:\SteamLibrary\steamapps\common\Indie\x.exe"),
            ("rocketleague_eac", r"D:\SteamLibrary\steamapps\common\rocketleague\Binaries\Win64\RocketLeague_EAC.exe"),
            ("blender", r"D:\SteamLibrary\steamapps\common\Blender\blender.exe"),
            ("epicgameslauncher", r"C:\Program Files\Epic Games\Launcher\x.exe"),
            ("code", r"C:\Programs\VS Code\code.exe"),
            ("", ""),
        ] {
            assert!(!detect(&Front { listed: app.starts_with("league"), ..front(app, path) }, false), "{app}");
        }
        // without a launcher: Windows knows it, or it runs in full screen under load
        let own = front("indie", r"C:\Users\a\Desktop\indie.exe");
        assert!(!detect(&own, true));
        assert!(detect(&Front { listed: true, ..own.clone() }, false));
        assert!(!detect(&Front { fullscreen: true, ..own.clone() }, false));
        assert!(detect(&Front { fullscreen: true, ..own }, true));
        // video in full screen
        assert!(!detect(&Front { fullscreen: true, ..front("chrome", "") }, true));
    }

    #[test]
    fn without_a_report_the_foreground_counts() {
        let alive = |playing| Report { game: "cs2".into(), told: Told { playing, ..Told::default() } };
        assert!(playing(Some("cs2"), Some(&alive(Some(true))), true));
        assert!(!playing(Some("cs2"), Some(&alive(Some(false))), true));
        assert!(!playing(Some("cs2"), None, true)); // CS2 reports itself
        assert!(playing(Some("cs2"), None, false));
        assert!(playing(Some("valorant"), None, true));
        assert!(!playing(None, None, true));
    }
}
