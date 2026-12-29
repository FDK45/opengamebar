//! Rocket League tells programs on the same computer what happens in a match, through the official
//! Stats API of Psyonix. It is off until `PacketSendRate` in an ini file of the game is above 0.
//! This module only listens. The game would also accept commands on the same port; none is ever sent.
use crate::games::{Report, Told};
use crate::i18n::tr;
use serde_json::Value;
use std::io::Read;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Program name without .exe
pub const PROCESS: &str = "rocketleague";
const PORT: u16 = 49123;
/// States per second. The moments themselves arrive at once anyway
const RATE: u32 = 5;
/// Our line above the changed one, so that only our own change is ever taken back
const MARK: &str = "; Changed by OpenGameBar, was 0";
const SECTION: &str = "[TAGame.MatchStatsExporter_TA]";
/// Without news for this long there is no match any more
const GONE: Duration = Duration::from_secs(5);
/// From a goal to its replay or the next kick-off. In free play neither follows
const CHEERING: Duration = Duration::from_secs(6);

/// Folder with the settings that the game reads
fn folder() -> Option<PathBuf> {
    let steam = crate::steam::libraries().into_iter().map(|l| l.join("steamapps/common/rocketleague"));
    steam.chain(epic()).map(|game| game.join("TAGame/Config")).find(|f| f.is_dir())
}

/// Where the Epic Games Launcher has put the game
fn epic() -> Vec<PathBuf> {
    let Some(data) = std::env::var_os("ProgramData") else { return Vec::new() };
    let Ok(files) = std::fs::read_dir(Path::new(&data).join("Epic/EpicGamesLauncher/Data/Manifests")) else { return Vec::new() };
    files.flatten().filter_map(|f| epic_folder(&std::fs::read_to_string(f.path()).ok()?)).collect()
}

fn epic_folder(manifest: &str) -> Option<PathBuf> {
    let json: Value = serde_json::from_str(manifest).ok()?;
    let ours = json["LaunchExecutable"].as_str()?.to_lowercase().contains(PROCESS);
    json["InstallLocation"].as_str().filter(|_| ours).map(Into::into)
}

pub fn found() -> bool {
    folder().is_some()
}

/// The game takes the first of these files that exists
fn file(folder: &Path) -> PathBuf {
    let own = folder.join("TAStatsAPI.ini");
    if own.is_file() { own } else { folder.join("DefaultStatsAPI.ini") }
}

fn value(ini: &str, key: &str) -> Option<f32> {
    let line = ini.lines().filter_map(|l| l.split_once('=')).find(|(k, _)| k.trim().eq_ignore_ascii_case(key))?;
    line.1.trim().parse().ok()
}

fn is_on(ini: &str) -> bool {
    value(ini, "PacketSendRate").is_some_and(|rate| rate > 0.0) && value(ini, "Port") != Some(0.0)
}

/// Switched on, with everything else as it was. None: it is on already.
fn switched_on(ini: &str) -> Option<String> {
    if is_on(ini) {
        return None;
    }
    let mut lines: Vec<String> = ini.lines().map(Into::into).collect();
    if !lines.iter().any(|l| l.trim().eq_ignore_ascii_case(SECTION)) {
        lines.push(SECTION.into());
    }
    let mut set = |key: &str, old: &[&str], new: String| {
        let at = lines.iter().position(|l| l.split_once('=').is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case(key)));
        match at {
            Some(i) => _ = lines.splice(i..=i, old.iter().map(|l| l.to_string()).chain([new])),
            None => {
                let i = lines.iter().position(|l| l.trim().eq_ignore_ascii_case(SECTION)).map_or(lines.len(), |i| i + 1);
                lines.splice(i..i, old.iter().map(|l| l.to_string()).chain([new]));
            }
        }
    };
    if value(ini, "Port").is_none_or(|p| p == 0.0) {
        set("Port", &[], format!("Port={PORT}"));
    }
    set("PacketSendRate", &[MARK], format!("PacketSendRate={RATE}"));
    lines.retain({
        // never two marks, should the game or the user have set it back to 0
        let mut marks = 0;
        move |l| {
            l != MARK || {
                marks += 1;
                marks == 1
            }
        }
    });
    Some(lines.join("\r\n") + "\r\n")
}

/// Our change taken back. None: there is none.
fn switched_off(ini: &str) -> Option<String> {
    let mark = ini.lines().position(|l| l == MARK)?;
    let lines = ini.lines().enumerate().filter(|(i, _)| *i != mark);
    Some(lines.map(|(i, l)| if i == mark + 1 && l.starts_with("PacketSendRate") { "PacketSendRate=0" } else { l }).collect::<Vec<_>>().join("\r\n") + "\r\n")
}

fn change(folder: &Path, new: fn(&str) -> Option<String>) -> Result<bool, String> {
    let path = file(folder);
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let Some(new) = new(&old) else { return Ok(false) };
    std::fs::write(&path, new).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(true)
}

/// Lets the game report its matches. true: something changed, the game reads it at its next start.
pub fn connect() -> Result<bool, String> {
    change(&folder().ok_or(tr("Rocket League was not found", "Rocket League wurde nicht gefunden"))?, switched_on)
}

/// Takes back only what `connect` changed.
pub fn disconnect() -> Result<bool, String> {
    folder().map_or(Ok(false), |f| change(&f, switched_off))
}

fn port() -> u16 {
    let ini = folder().and_then(|f| std::fs::read_to_string(file(&f)).ok()).unwrap_or_default();
    value(&ini, "Port").map(|p| p as u16).filter(|p| *p > 0).unwrap_or(PORT)
}

/// What is known about the match
#[derive(Default)]
struct Match {
    /// The last state, and when it arrived
    last: Option<(Told, Instant)>,
    /// A goal was scored, the next kick-off is still to come
    goal: Option<Instant>,
    ended: bool,
}

impl Match {
    fn event(&mut self, name: &str, data: &Value, now: Instant) {
        let watching = Told { playing: Some(false), watching: true, ..Told::default() };
        let told = match name {
            "UpdateState" => {
                let game = &data["Game"];
                if self.ended || game["bHasWinner"] == true {
                    Told { playing: Some(false), ..Told::default() }
                } else if game["bReplay"] == true {
                    watching
                } else {
                    let over = self.goal.is_some_and(|at| now.duration_since(at) < CHEERING);
                    Told { playing: Some(true), over, tight: !over && tight(game), ..Told::default() }
                }
            }
            // since autumn 2026 also sent while the replay shows the goal again
            "GoalScored" if self.last.is_some_and(|(t, _)| t.watching) => return,
            "GoalScored" => {
                self.goal = Some(now);
                Told { playing: Some(true), over: true, ..Told::default() }
            }
            "CountdownBegin" | "RoundStarted" => {
                (self.goal, self.ended) = (None, false);
                Told { playing: Some(true), ..Told::default() }
            }
            "GoalReplayStart" => watching,
            "MatchEnded" | "PodiumStart" => {
                self.ended = true;
                Told { playing: Some(false), ..Told::default() }
            }
            "MatchCreated" | "MatchInitialized" | "MatchDestroyed" => {
                *self = Match::default();
                return;
            }
            _ => return,
        };
        self.last = Some((told, now));
    }

    /// Connected but without a match, you are in the menu
    fn told(&self, now: Instant) -> Told {
        self.last.filter(|(_, at)| now.duration_since(*at) < GONE).map_or(Told { playing: Some(false), ..Told::default() }, |(t, _)| t)
    }
}

/// Overtime, or the last half minute with at most one goal between the teams
fn tight(game: &Value) -> bool {
    let score = |i: usize| game["Teams"][i]["Score"].as_i64();
    let close = matches!((score(0), score(1)), (Some(a), Some(b)) if (a - b).abs() <= 1);
    game["bOvertime"] == true || close && game["TimeSeconds"].as_f64().is_some_and(|t| t > 0.0 && t <= 30.0)
}

/// Takes the complete messages out of `data`. They follow each other without anything in between.
fn messages(data: &mut Vec<u8>) -> Vec<(String, Value)> {
    let mut all = Vec::new();
    let mut stream = serde_json::Deserializer::from_slice(data).into_iter::<Value>();
    let mut done = 0;
    let mut broken = false;
    while let Some(message) = stream.next() {
        match message {
            Ok(m) => {
                done = stream.byte_offset();
                // the data is JSON again, packed into a text
                let inner = m["Data"].as_str().and_then(|t| serde_json::from_str(t).ok()).unwrap_or_else(|| m["Data"].clone());
                all.extend(m["Event"].as_str().map(|e| (e.to_string(), inner)));
            }
            Err(e) => broken = !e.is_eof(),
        }
    }
    if broken || data.len() - done > 1_000_000 {
        data.clear();
    } else {
        data.drain(..done);
    }
    all
}

/// Listens until the game closes, `wanted` says no, or something else goes wrong.
/// Whatever changes is told at once, everything else every few seconds.
fn listen(port: u16, wanted: impl Fn() -> bool, on_state: &impl Fn(Report)) -> std::io::Result<()> {
    let mut stream = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), Duration::from_secs(1))?;
    stream.set_read_timeout(Some(Duration::from_millis(500)))?;
    let (mut game, mut data, mut buffer) = (Match::default(), Vec::new(), [0u8; 16384]);
    let mut sent: Option<(Told, Instant)> = None;
    while wanted() {
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => data.extend_from_slice(&buffer[..n]),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(e) => return Err(e),
        }
        let now = Instant::now();
        let mut tell = |told: Told| {
            if sent.is_none_or(|(before, at)| before != told || now.duration_since(at) > GONE) {
                sent = Some((told, now));
                on_state(Report { game: PROCESS.into(), told });
            }
        };
        for (name, inner) in messages(&mut data) {
            game.event(&name, &inner, now);
            tell(game.told(now));
        }
        tell(game.told(now));
    }
    Ok(())
}

/// Runs as long as the app. Connects only while the user wants it and the game is there.
pub fn watch(state: crate::engine::State, on_state: impl Fn(Report)) {
    use crate::engine::lock;
    let mut before: Option<bool> = None;
    loop {
        let (wanted, there) = {
            let s = lock(&state);
            (s.config.rocket_league, s.live.situation.game.as_deref() == Some(PROCESS))
        };
        if before != Some(wanted) {
            // an update of the game may have switched it off again
            let result = match (wanted, before) {
                (true, _) => connect(),
                (false, Some(_)) => disconnect(),
                (false, None) => Ok(false),
            };
            before = Some(wanted);
            let mut s = lock(&state);
            match result {
                Ok(true) if wanted => s.toast(tr("Connected. Restart Rocket League once", "Verbunden. Starte Rocket League einmal neu")),
                Ok(_) => {}
                Err(e) => {
                    s.config.rocket_league = false;
                    before = Some(false);
                    s.toast(e);
                }
            }
        }
        if wanted && there {
            let still = || lock(&state).config.rocket_league;
            // the first message arrives only in a match, so the open port already counts
            let _ = listen(port(), still, &|report| {
                lock(&state).live.rocket_league = true;
                on_state(report);
            });
            lock(&state).live.rocket_league = false;
        }
        std::thread::sleep(Duration::from_secs(if wanted { 2 } else { 1 }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    /// As the game brings it
    const SHIPPED: &str = "[TAGame.MatchStatsExporter_TA]\r\n\r\n; Port the client will listen for tcp connections on (must be different than WebPort, set to 0 to disable)\r\nPort=49123\r\n\r\n; Port the client will listen for web connections on (must be different than Port, set to 0 to disable)\r\nWebPort=49124\r\n\r\n; How many times per second the game sends the update state (capped at 120, 0 disables this feature)\r\nPacketSendRate=0";

    fn state(seconds: i64, score: (i64, i64), replay: bool, overtime: bool) -> Value {
        json!({ "MatchGuid": "x", "Players": [], "Game": {
            "Teams": [{ "TeamNum": 0, "Score": score.0 }, { "TeamNum": 1, "Score": score.1 }],
            "TimeSeconds": seconds, "bOvertime": overtime, "bReplay": replay, "bHasWinner": false } })
    }

    #[test]
    fn switching_on_and_off_leaves_the_rest_of_the_file_alone() {
        let on = switched_on(SHIPPED).unwrap();
        assert!(is_on(&on) && !is_on(SHIPPED) && on.contains("PacketSendRate=5") && on.contains("WebPort=49124"), "{on}");
        assert_eq!(switched_on(&on), None, "nothing to do");
        assert_eq!(switched_off(&on).unwrap().trim_end(), SHIPPED);
        assert_eq!(switched_off(SHIPPED), None);
        // another program or the user had it on before: not ours to switch off
        let theirs = SHIPPED.replace("PacketSendRate=0", "PacketSendRate=30");
        assert_eq!((switched_on(&theirs), switched_off(&theirs)), (None, None));
        // set back to 0 by hand, below our mark
        let again = switched_on(&on.replace("PacketSendRate=5", "PacketSendRate=0")).unwrap();
        assert_eq!(again.matches(MARK).count(), 1);
        assert!(is_on(&switched_on("").unwrap()) && is_on(&switched_on(&SHIPPED.replace("Port=49123", "Port=0")).unwrap()));
    }

    #[test]
    fn the_file_that_the_game_reads_is_changed() {
        let folder = std::env::temp_dir().join(format!("ogb-rl-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("DefaultStatsAPI.ini"), SHIPPED).unwrap();
        assert!(change(&folder, switched_on).unwrap() && !change(&folder, switched_on).unwrap());
        std::fs::write(folder.join("TAStatsAPI.ini"), SHIPPED).unwrap();
        assert!(change(&folder, switched_on).unwrap(), "this one comes first");
        assert!(is_on(&std::fs::read_to_string(folder.join("TAStatsAPI.ini")).unwrap()));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn only_rocket_league_counts_among_the_games_of_epic() {
        let manifest = |exe: &str| format!(r#"{{"LaunchExecutable":"{exe}","InstallLocation":"D:\\Epic\\rocketleague"}}"#);
        assert_eq!(epic_folder(&manifest("Binaries/Win64/RocketLeague.exe")), Some(PathBuf::from(r"D:\Epic\rocketleague")));
        assert_eq!((epic_folder(&manifest("FactoryGameEGS.exe")), epic_folder("broken")), (None, None));
    }

    #[test]
    fn a_match_from_kick_off_to_the_podium() {
        let start = Instant::now();
        let mut game = Match::default();
        let mut at = |second: u64, name: &str, data: Value| {
            let now = start + Duration::from_secs(second);
            game.event(name, &data, now);
            let t = crate::games::Report { game: PROCESS.into(), told: game.told(now) }.settle(false, true).told;
            (t.playing == Some(true), t.watching, t.tight)
        };
        let (menu, plays, watches, tight) = ((false, false, false), (true, false, false), (false, true, false), (true, false, true));
        assert_eq!(at(0, "MatchCreated", json!({})), menu);
        assert_eq!(at(1, "CountdownBegin", json!({})), plays);
        assert_eq!(at(2, "UpdateState", state(300, (0, 0), false, false)), plays);
        assert_eq!(at(3, "BallHit", json!({})), plays);
        assert_eq!(at(4, "GoalScored", json!({})), watches, "cheering");
        assert_eq!(at(5, "UpdateState", state(298, (1, 0), false, false)), watches);
        assert_eq!(at(7, "GoalReplayStart", json!({})), watches);
        assert_eq!(at(8, "UpdateState", state(298, (1, 0), true, false)), watches);
        assert_eq!(at(9, "GoalScored", json!({})), watches, "the replay shows it again");
        assert_eq!(at(11, "CountdownBegin", json!({})), plays);
        assert_eq!(at(12, "UpdateState", state(25, (1, 0), false, false)), tight);
        assert_eq!(at(13, "UpdateState", state(25, (4, 0), false, false)), plays, "decided");
        assert_eq!(at(14, "UpdateState", state(12, (1, 1), false, true)), tight, "overtime");
        assert_eq!(at(15, "MatchEnded", json!({ "WinnerTeamNum": 0 })), menu);
        assert_eq!(at(16, "UpdateState", state(0, (1, 1), false, true)), menu, "the podium");
        assert_eq!(at(17, "MatchDestroyed", json!({})), menu);
    }

    #[test]
    fn a_goal_in_free_play_does_not_end_the_game() {
        let start = Instant::now();
        let mut game = Match::default();
        game.event("GoalScored", &json!({}), start);
        game.event("UpdateState", &state(300, (0, 0), false, false), start + Duration::from_secs(7));
        assert_eq!(game.told(start + Duration::from_secs(7)), Told { playing: Some(true), ..Told::default() });
        assert_eq!(game.told(start + Duration::from_secs(20)).playing, Some(false), "left without a word");
    }

    #[test]
    fn messages_arrive_in_pieces_and_without_gaps() {
        let one = json!({ "Event": "GoalScored", "Data": r#"{"GoalSpeed":80.5}"# }).to_string();
        let two = json!({ "Event": "UpdateState", "Data": { "Game": { "Arena": "Zürich {" } } }).to_string();
        let all = format!("{one}{two}").into_bytes();
        for cut in 0..all.len() {
            let mut data = all[..cut].to_vec();
            let mut got = messages(&mut data);
            data.extend_from_slice(&all[cut..]);
            got.extend(messages(&mut data));
            assert_eq!(got.iter().map(|m| m.0.as_str()).collect::<Vec<_>>(), ["GoalScored", "UpdateState"], "cut at {cut}");
            assert!(got[0].1["GoalSpeed"] == 80.5 && data.is_empty());
        }
        let mut noise = b"HTTP/1.1 400".to_vec();
        assert!(messages(&mut noise).is_empty() && noise.is_empty());
    }

    #[test]
    fn listens_to_the_game_and_never_sends_anything() {
        let game = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = game.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut player, _) = game.accept().unwrap();
            for (name, data) in [("RoundStarted", json!({})), ("GoalScored", json!({})), ("GoalReplayStart", json!({}))] {
                write!(player, "{}", json!({ "Event": name, "Data": data.to_string() })).unwrap();
            }
            player.shutdown(std::net::Shutdown::Write).unwrap();
            let mut heard = Vec::new();
            let _ = player.read_to_end(&mut heard);
            heard
        });
        let told = std::sync::Mutex::new(Vec::new());
        listen(port, || true, &|r| told.lock().unwrap().push((r.told.playing, r.told.over, r.told.watching))).unwrap();
        assert_eq!(server.join().unwrap(), b"");
        let told = told.into_inner().unwrap();
        assert!(told.ends_with(&[(Some(true), false, false), (Some(true), true, false), (Some(false), false, true)]), "{told:?}");
    }
}
