//! Receives game reports (only from this computer) and sets up CS2 for it: Game State
//! Integration is Valve's official interface.
use crate::games::{self, Report, Told};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Separate port only for tests that run at the same time
pub fn port() -> u16 {
    std::env::var("OPENGAMEBAR_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(3737)
}
const LIMIT: usize = 1_000_000;
const FILE: &str = "gamestate_integration_opengamebar.cfg";

enum Request<'a> {
    Incomplete,
    Bad,
    Body(&'a [u8]),
}

fn request(data: &[u8]) -> Request<'_> {
    let Some(head) = data.windows(4).position(|w| w == b"\r\n\r\n") else {
        return if data.len() > LIMIT { Request::Bad } else { Request::Incomplete };
    };
    let header = String::from_utf8_lossy(&data[..head]).to_lowercase();
    let length = header.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse::<usize>().ok());
    match length {
        Some(length) if length <= LIMIT => match data.get(head + 4..head + 4 + length) {
            Some(body) => Request::Body(body),
            None => Request::Incomplete,
        },
        _ => Request::Bad,
    }
}

/// None: not from CS2
pub fn parse(json: &serde_json::Value) -> Option<Told> {
    if !json["auth"].is_object() {
        return None;
    }
    let player = &json["player"];
    let activity = player["activity"].as_str();
    let me = json["provider"]["steamid"].as_str();
    // While spectating after death, "player" belongs to someone else
    let mine = me.is_some() && player["steamid"].as_str() == me;
    let health = player["state"]["health"].as_i64();
    let alive = match json["map"]["phase"].as_str() {
        // At half-time and after the match nobody is alive
        Some("intermission" | "gameover") => Some(false),
        // In a match only being alive counts, even with chat or menu open
        Some(_) if mine => health.map(|h| h > 0),
        Some(_) => player["steamid"].is_string().then_some(false),
        // Files of earlier versions do not ask for the match; in the main menu there is none
        None => match activity {
            Some("playing") => Some(mine && health.unwrap_or(0) > 0),
            Some("menu") => Some(false),
            _ => None,
        },
    };
    // CS2 reports how many are still alive only to spectators. The bomb and your own life you know yourself.
    let planted = json["round"]["bomb"] == "planted" && json["round"]["phase"] == "live";
    let tight = mine && alive == Some(true) && (planted || health.is_some_and(|h| h <= 25));
    // Pauses and the main menu are not watching
    let match_runs = json["map"]["phase"].as_str().map_or(activity == Some("playing"), |p| !matches!(p, "intermission" | "gameover"));
    let watching = match_runs && alive == Some(false);
    // Modes in which you respawn right away
    let casual = json["map"]["phase"] == "warmup" || matches!(json["map"]["mode"].as_str(), Some("deathmatch" | "gungameprogressive"));
    let round = json["round"]["phase"].as_str();
    let starting = mine && alive == Some(true) && round == Some("freezetime");
    let over = match_runs && round == Some("over");
    Some(Told { playing: alive, typing: activity == Some("textinput"), tight, watching, starting, over, casual })
}

fn handle(mut stream: TcpStream, token: &str) -> Option<Report> {
    let deadline = Instant::now() + Duration::from_secs(2);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let mut data = Vec::new();
    let mut buffer = [0u8; 8192];
    while Instant::now() < deadline {
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => return None,
            Ok(n) => data.extend_from_slice(&buffer[..n]),
        }
        match request(&data) {
            Request::Incomplete => {}
            Request::Bad => return None,
            Request::Body(body) => {
                let report = games::report(body, token);
                let status = if report.is_some() { "200 OK" } else { "403 Forbidden" };
                let _ = stream.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes());
                return report;
            }
        }
    }
    None
}

pub fn serve(token: String, on_state: impl Fn(Report) + Send + 'static) -> std::io::Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", port()))?;
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            if let Some(state) = handle(stream, &token) {
                on_state(state);
            }
        }
    });
    Ok(())
}

/// Sends the running app the state of a game (for `ogb game`).
pub fn send(token: &str, game: &str, state: &str) -> std::io::Result<()> {
    let body =
        serde_json::json!({ "token": token, "game": game, "playing": matches!(state, "playing" | "starting"), "starting": state == "starting", "watching": state == "watching" })
            .to_string();
    let mut stream = TcpStream::connect(("127.0.0.1", port()))?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    write!(stream, "POST / HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n\r\n{body}", body.len())?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    if answer.starts_with("HTTP/1.1 200") { Ok(()) } else { Err(std::io::ErrorKind::PermissionDenied.into()) }
}

pub fn folder() -> Option<PathBuf> {
    let steam = PathBuf::from(crate::platform::steam_path()?);
    let libraries = std::fs::read_to_string(steam.join("steamapps/libraryfolders.vdf")).unwrap_or_default();
    let mut roots = vec![steam];
    roots.extend(libraries.lines().filter_map(|l| {
        let mut parts = l.trim().split('"').filter(|p| !p.trim().is_empty());
        (parts.next() == Some("path")).then(|| parts.next().map(|p| PathBuf::from(p.replace("\\\\", "\\"))))?
    }));
    roots.into_iter().map(|r| r.join("steamapps/common/Counter-Strike Global Offensive/game/csgo/cfg")).find(|p| p.is_dir())
}

pub fn installed(token: &str) -> bool {
    folder().and_then(|f| std::fs::read_to_string(f.join(FILE)).ok()).is_some_and(|t| t.contains(token))
}

/// Updates a file that an earlier version created. Without a connection nothing happens.
/// true: it is new, CS2 only reads it on the next start.
pub fn refresh(token: &str) -> bool {
    installed(token) && folder().and_then(|f| std::fs::read_to_string(f.join(FILE)).ok()).is_some_and(|t| t != text(token)) && install(token).is_ok()
}

/// Creates the file with which CS2 reports its state to this app.
pub fn install(token: &str) -> Result<PathBuf, String> {
    let path = folder().ok_or(crate::i18n::tr("CS2 was not found", "CS2 wurde nicht gefunden"))?.join(FILE);
    std::fs::write(&path, text(token)).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Removes the file again, but only our own.
pub fn uninstall(token: &str) -> Result<bool, String> {
    match folder() {
        Some(folder) if !token.is_empty() => remove_from(&folder, token).map_err(|e| e.to_string()),
        _ => Ok(false),
    }
}

fn remove_from(folder: &std::path::Path, token: &str) -> std::io::Result<bool> {
    let path = folder.join(FILE);
    let ours = std::fs::read_to_string(&path).is_ok_and(|t| t.contains(token));
    if ours {
        std::fs::remove_file(path)?;
    }
    Ok(ours)
}

fn text(token: &str) -> String {
    format!(
        "\"OpenGameBar\"\n{{\n    \"uri\"       \"http://127.0.0.1:{}\"\n    \"timeout\"   \"1.0\"\n    \"buffer\"    \"0.1\"\n    \"throttle\"  \"0.1\"\n    \"heartbeat\" \"10.0\"\n    \"auth\"\n    {{\n        \"token\" \"{token}\"\n    }}\n    \"data\"\n    {{\n        \"provider\"      \"1\"\n        \"map\"           \"1\"\n        \"round\"         \"1\"\n        \"player_id\"     \"1\"\n        \"player_state\"  \"1\"\n    }}\n}}\n",
        port()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(activity: &str, player: &str, health: u32) -> Vec<u8> {
        format!(r#"{{"auth":{{"token":"t"}},"provider":{{"steamid":"1"}},"player":{{"steamid":"{player}","activity":"{activity}","state":{{"health":{health}}}}}}}"#).into_bytes()
    }

    fn alive(text: &[u8], token: &str) -> Option<Option<bool>> {
        games::report(text, token).map(|r| {
            assert_eq!(r.game, "cs2");
            r.told.playing
        })
    }

    #[test]
    fn only_our_own_file_is_removed() {
        let folder = std::env::temp_dir().join(format!("ogb-gsi-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(FILE), text("mine")).unwrap();
        assert!(!remove_from(&folder, "other").unwrap() && folder.join(FILE).exists());
        assert!(remove_from(&folder, "mine").unwrap() && !folder.join(FILE).exists());
        assert!(!remove_from(&folder, "mine").unwrap());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn alive_dead_watching() {
        assert_eq!(alive(&body("playing", "1", 100), "t"), Some(Some(true)));
        assert_eq!(alive(&body("playing", "1", 0), "t"), Some(Some(false)));
        assert_eq!(alive(&body("playing", "2", 100), "t"), Some(Some(false)));
        assert_eq!(alive(&body("menu", "1", 100), "t"), Some(Some(false)));
        assert_eq!(alive(&body("textinput", "1", 100), "t"), Some(None));
        assert_eq!(alive(&body("playing", "1", 100), "wrong"), None);
    }

    #[test]
    fn warmup_half_time_and_the_end_do_not_count_as_a_round() {
        let during = |phase: &str| {
            let text = String::from_utf8(body("playing", "1", 100)).unwrap().replacen('{', &format!(r#"{{"map":{{"phase":"{phase}"}},"#), 1);
            alive(text.as_bytes(), "t")
        };
        assert_eq!(during("live"), Some(Some(true)));
        assert_eq!(during("warmup"), Some(Some(true)), "alive, but marked as casual, see scene.rs");
        for phase in ["intermission", "gameover"] {
            assert_eq!(during(phase), Some(Some(false)), "{phase}");
        }
        assert!(text("t").contains("\"map\""), "CS2 must be asked for it");
    }

    #[test]
    fn a_missing_steamid_means_not_alive() {
        let text = br#"{"auth":{"token":"t"},"player":{"activity":"playing","state":{"health":100}}}"#;
        assert_eq!(alive(text, "t"), Some(Some(false)));
    }

    #[test]
    fn split_and_huge_requests() {
        assert!(matches!(request(b"POST / HTTP/1.1\r\nContent-Le"), Request::Incomplete));
        assert!(matches!(request(b"POST / HTTP/1.1\r\nContent-Length: 4\r\n\r\nab"), Request::Incomplete));
        assert!(matches!(request(b"POST / HTTP/1.1\r\nContent-Length: 4\r\n\r\nabcd"), Request::Body(b"abcd")));
        assert!(matches!(request(b"POST / HTTP/1.1\r\nContent-Length: 18446744073709551615\r\n\r\n"), Request::Bad));
    }
}
