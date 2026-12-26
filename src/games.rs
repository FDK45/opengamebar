//! Anbindung von Spielen. Alles andere in der App kennt nur "ein Spiel ist vorne" und
//! "der Spieler ist gerade aktiv"; was ein bestimmtes Spiel dafuer braucht, steht hier.
//!
//! Neues Spiel anbinden: einen Eintrag in `ALL` ergaenzen. Meldet das Spiel seinen Zustand selbst
//! per HTTP, wird `parse` gesetzt. Fuer alles andere gibt es das offene Format aus `parse_open`,
//! das Skripte und Mods direkt schicken koennen.
use serde_json::Value;

type Parse = fn(&Value) -> Option<Told>;

/// Was ein Spiel ueber den Spieler meldet
#[derive(Default, Debug, PartialEq, Clone, Copy)]
pub struct Told {
    /// Er spielt gerade aktiv, lebt zum Beispiel; None: Meldung ohne Aussage
    pub playing: Option<bool>,
    /// Es wird gerade geschrieben, Tasten sind also Buchstaben
    pub typing: bool,
    /// Es wird eng
    pub tight: bool,
    /// Er ist aus der Runde und schaut den anderen zu
    pub watching: bool,
    /// Es geht um nichts, zum Beispiel Warmup oder Deathmatch
    pub casual: bool,
}

pub struct Game {
    /// Programmname ohne .exe
    pub process: &'static str,
    pub name: &'static str,
    /// Ist das Spiel auf diesem Rechner installiert?
    pub installed: fn() -> bool,
    /// Liest die Meldung des Spiels; None = sie gehoert nicht zu diesem Spiel
    pub parse: Option<Parse>,
    /// Tasten, mit denen man im Spiel spricht, aus dessen Einstellungen gelesen; leer = unbekannt
    pub voice_keys: fn() -> Vec<u32>,
}

pub const ALL: &[Game] =
    &[Game { process: "cs2", name: "Counter-Strike 2", installed: || crate::gsi::folder().is_some(), parse: Some(crate::gsi::parse), voice_keys: crate::cs2_keys::voice_keys }];

/// Was ueber das vorderste Fenster bekannt ist. Dafuer wird der Prozess nicht angefasst.
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Front {
    pub app: String,
    /// Pfad des Programms, soweit lesbar
    pub path: String,
    /// bedeckt den ganzen Bildschirm
    pub fullscreen: bool,
    /// steht in der Spieleliste, die Windows selbst fuehrt
    pub listed: bool,
}

/// Ordner, in denen Launcher ihre Spiele ablegen
const FOLDERS: [&str; 14] = [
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
];

/// Nie ein Spiel, auch wenn sie in Spieleordnern liegen oder im Vollbild laufen
const NEVER: [&str; 34] = [
    "steam",
    "steamwebhelper",
    "epicgameslauncher",
    "epicwebhelper",
    "riotclient",
    "leagueclient",
    "galaxyclient",
    "battle.net",
    "upc",
    "ubisoftconnect",
    "eadesktop",
    "rockstarservice",
    "rockstar games launcher",
    "minecraftlauncher",
    "wallpaper",
    "ui32",
    "obs",
    "vrserver",
    "vrmonitor",
    "chrome",
    "firefox",
    "msedge",
    "opera",
    "brave",
    "vivaldi",
    "vlc",
    "mpv",
    "mpc-",
    "spotify",
    "discord",
    "netflix",
    "explorer",
    "opengamebar",
    "powerpnt",
];

/// Ist das ein Spiel? `busy`: Die Grafikkarte arbeitet seit einigen Sekunden deutlich.
pub fn detect(front: &Front, busy: bool) -> bool {
    let app = front.app.as_str();
    // kurze Namen muessen genau passen, sonst faellt "steamworld" unter "steam"
    let never = NEVER.iter().any(|n| app == *n || (app.starts_with(n) && ["leagueclient", "riotclient", "wallpaper", "obs", "mpc-", "epic"].iter().any(|p| n.starts_with(p))));
    if app.is_empty() || never || app.contains("launcher") || app.contains("setup") || app.contains("crash") {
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
    /// Geht es um nichts, zaehlt das Leben nicht: Wer im Deathmatch alle paar Sekunden stirbt, soll
    /// die Musik nicht springen hoeren. `rules`: Der Nutzer will die Regeln trotzdem.
    pub fn settle(mut self, rules: bool) -> Self {
        if self.told.casual && !rules {
            self.told = Told { playing: Some(false), tight: false, watching: false, ..self.told };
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
        casual: is("casual").unwrap_or(false),
    };
    (!game.is_empty()).then_some(Report { game, told })
}

/// Prueft das Geheimnis und ordnet die Meldung einem Spiel zu.
pub fn report(body: &[u8], token: &str) -> Option<Report> {
    let json: Value = serde_json::from_slice(body).ok()?;
    let given = json["token"].as_str().or(json["auth"]["token"].as_str())?;
    if token.is_empty() || given != token {
        return None;
    }
    let own = ALL.iter().find_map(|g| (g.parse?)(&json).map(|told| Report { game: g.process.into(), told }));
    own.or_else(|| parse_open(&json))
}

/// Nach so viel Stille gilt ein Spiel als beendet
pub fn silence(game: &str) -> std::time::Duration {
    if ALL.iter().any(|g| g.process == game && g.parse.is_some()) { crate::scene::HEARTBEAT } else { std::time::Duration::from_secs(25) }
}

/// Ist der Spieler gerade aktiv? Meldet ein Spiel nichts, zaehlt, ob es im Vordergrund ist.
/// Fuer Spiele, die sich melden koennten, wird nicht geraten.
pub fn playing(front_game: Option<&str>, last: Option<&Report>) -> bool {
    match (last, front_game) {
        (Some(report), _) => report.told.playing == Some(true),
        (None, Some(game)) => !ALL.iter().any(|g| g.process == game && g.parse.is_some()),
        (None, None) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offenes_format_fuer_jedes_spiel() {
        let text = br#"{"token":"t","game":"Dota2.exe","playing":true}"#;
        assert_eq!(report(text, "t"), Some(Report { game: "dota2".into(), told: Told { playing: Some(true), ..Told::default() } }));
        assert_eq!(report(text, "x"), None);
        assert_eq!(report(br#"{"token":"","game":"a","playing":true}"#, ""), None);
        assert_eq!(report(br#"{"token":"t"}"#, "t"), None);
        assert_eq!(report(b"kaputt", "t"), None);
    }

    #[test]
    fn erkennt_spiele_mit_und_ohne_launcher() {
        let front = |app: &str, path: &str| Front { app: app.into(), path: path.into(), ..Front::default() };
        for (app, path) in [
            ("dota2", r"D:\SteamLibrary\steamapps\common\dota 2 beta\game\bin\win64\dota2.exe"),
            ("fortniteclient-win64-shipping", r"C:\Program Files\Epic Games\Fortnite\x.exe"),
            ("valorant-win64-shipping", r"C:\Riot Games\VALORANT\live\x.exe"),
            ("steamworld", r"C:\GOG Games\SteamWorld\steamworld.exe"),
            ("hl2_linux", "/home/a/.local/share/Steam/steamapps/common/Half-Life 2/hl2_linux"),
        ] {
            assert!(detect(&front(app, path), false), "{app}");
        }
        for (app, path) in [
            ("leagueclientux", r"C:\Riot Games\League of Legends\LeagueClientUx.exe"),
            ("wallpaper64", r"C:\Steam\steamapps\common\wallpaper_engine\wallpaper64.exe"),
            ("epicgameslauncher", r"C:\Program Files\Epic Games\Launcher\x.exe"),
            ("code", r"C:\Programs\VS Code\code.exe"),
            ("", ""),
        ] {
            assert!(!detect(&Front { listed: app.starts_with("league"), ..front(app, path) }, false), "{app}");
        }
        // ohne Launcher: Windows kennt es, oder es laeuft im Vollbild mit Last
        let own = front("indie", r"C:\Users\a\Desktop\indie.exe");
        assert!(!detect(&own, true));
        assert!(detect(&Front { listed: true, ..own.clone() }, false));
        assert!(!detect(&Front { fullscreen: true, ..own.clone() }, false));
        assert!(detect(&Front { fullscreen: true, ..own }, true));
        // Video im Vollbild
        assert!(!detect(&Front { fullscreen: true, ..front("chrome", "") }, true));
    }

    #[test]
    fn ohne_meldung_zaehlt_der_vordergrund() {
        let alive = |playing| Report { game: "cs2".into(), told: Told { playing, ..Told::default() } };
        assert!(playing(Some("cs2"), Some(&alive(Some(true)))));
        assert!(!playing(Some("cs2"), Some(&alive(Some(false)))));
        assert!(!playing(Some("cs2"), None)); // CS2 meldet sich selbst
        assert!(playing(Some("valorant"), None));
        assert!(!playing(None, None));
    }
}
