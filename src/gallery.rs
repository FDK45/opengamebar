//! Screenshots, recordings and clips per game: those of this app and those that Steam and other
//! programs saved on this computer. Files of others are only read.
use crate::steam::{self, Names};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Picture,
    Video,
    /// Steam keeps a clip as a folder of small pieces
    SteamClip,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    pub path: PathBuf,
    pub kind: Kind,
    /// "" = not known
    pub game: String,
    pub source: &'static str,
    pub time: SystemTime,
    pub size: u64,
    /// small picture that is there already
    pub preview: Option<PathBuf>,
}

/// Where the name of the game stands
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Naming {
    /// in the first folder below
    Folder,
    /// in front of the date in the file name
    File,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Source {
    pub name: &'static str,
    pub folder: PathBuf,
    pub naming: Naming,
}

pub const OWN: &str = "OpenGameBar";
const DEPTH: u8 = 3;
/// so that a wrong folder does not keep the app busy forever
const MOST: usize = 20_000;

/// Folders of the user, as the system names them
#[derive(Default, Clone, Debug)]
pub struct Places {
    pub videos: Option<PathBuf>,
    pub pictures: Option<PathBuf>,
    pub documents: Option<PathBuf>,
    /// where the Xbox Game Bar saves
    pub captures: Option<PathBuf>,
}

/// All known places that exist here, and those the user added
pub fn sources(places: &Places, own: &[String]) -> Vec<Source> {
    use Naming::*;
    let (videos, pictures, documents) = (&places.videos, &places.pictures, &places.documents);
    let known: [(&'static str, &Option<PathBuf>, &str, Naming); 10] = [
        (OWN, videos, "OpenGameBar", Folder),
        (OWN, pictures, "OpenGameBar", Folder),
        ("Xbox Game Bar", &places.captures, "", File),
        ("NVIDIA", videos, "NVIDIA", Folder),
        ("AMD", videos, "Radeon ReLive", Folder),
        ("Outplayed", videos, "Overwolf/Outplayed", Folder),
        ("Ubisoft Connect", pictures, "UbisoftConnect", Folder),
        ("Ubisoft Connect", pictures, "Ubisoft Connect", Folder),
        ("Ubisoft Connect", pictures, "Uplay", Folder),
        ("GOG Galaxy", documents, "GOG Galaxy/Screenshots", Folder),
    ];
    let mut all: Vec<Source> = known.iter().filter_map(|(name, base, below, naming)| Some(Source { name, folder: base.as_ref()?.join(below), naming: *naming })).collect();
    if cfg!(windows) {
        all.push(Source { name: "Medal", folder: "C:/Medal".into(), naming: Folder });
    }
    all.extend(own.iter().map(|f| Source { name: "", folder: f.into(), naming: Folder }));
    all.retain(|s| s.folder.is_dir());
    all
}

fn kind_of(path: &Path) -> Option<Kind> {
    match path.extension()?.to_str()?.to_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "bmp" => Some(Kind::Picture),
        "mp4" | "mkv" | "mov" | "webm" => Some(Kind::Video),
        _ => None, // so "Open" can never start a program
    }
}

/// "Some Game 2026-01-01 22-34-17.mp4" and similar: what stands in front of the date
fn name_before_date(file: &str) -> &str {
    let bytes = file.as_bytes();
    let year = |i: usize| {
        let four = bytes.get(i..i + 4).is_some_and(|b| b.iter().all(u8::is_ascii_digit) && b.starts_with(b"20"));
        four && bytes.get(i + 4).is_some_and(|c| b"-._ ".contains(c)) && bytes.get(i + 5).is_some_and(u8::is_ascii_digit)
    };
    // some languages write the day first: "01.02.2026"
    let day = |i: usize| {
        let two = |at: usize| bytes.get(at..at + 2).is_some_and(|b| b.iter().all(u8::is_ascii_digit));
        let separator = |at: usize| bytes.get(at).is_some_and(|c| b"-._".contains(c));
        two(i) && separator(i + 2) && two(i + 3) && separator(i + 5) && two(i + 6)
    };
    match (1..bytes.len()).find(|&i| b" _-".contains(&bytes[i - 1]) && (year(i) || day(i))) {
        Some(at) => file[..at].trim_end_matches([' ', '_', '-']),
        None => "",
    }
}

/// What someone is looking for: the same game has one tab, however a program spells it.
pub fn game_key(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// A name for a folder that every system accepts
pub fn folder_name(game: &str) -> String {
    let plain: String = game.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { ' ' } else { c }).collect();
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    let plain: String = plain.trim_matches(['.', ' ']).chars().take(80).collect();
    let plain = plain.trim_end_matches(['.', ' ']);
    let first = plain.split('.').next().unwrap_or("").to_uppercase();
    let device = matches!(first.as_str(), "CON" | "PRN" | "AUX" | "NUL") || first.len() == 4 && (first.starts_with("COM") || first.starts_with("LPT"));
    if device { format!("{plain}_") } else { plain.to_string() }
}

/// Goes through the folder of a source. Links are not followed, so it cannot go in circles.
fn collect(source: &Source, folder: &Path, game: Option<&str>, depth: u8, busy: Option<&Path>, found: &mut Vec<Item>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        if found.len() >= MOST {
            return;
        }
        let Ok(kind) = entry.file_type() else { continue };
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        // unfinished files, and small pictures that belong to others
        if name.starts_with('.') || name.contains(".part.") || kind.is_dir() && matches!(name.to_lowercase().as_str(), "tmp" | "temp" | "thumbnails" | ".thumbnails") {
            continue;
        }
        if kind.is_dir() && depth > 0 {
            let game = game.unwrap_or(if source.naming == Naming::Folder { &name } else { "" });
            collect(source, &path, Some(game), depth - 1, busy, found);
        } else if kind.is_file()
            && busy != Some(&path)
            && let (Some(kind), Ok(data)) = (kind_of(&path), entry.metadata())
        {
            let game = if source.naming == Naming::File { name_before_date(&name) } else { game.unwrap_or("") };
            let time = data.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            found.push(Item { path, kind, game: game.into(), source: source.name, time, size: data.len(), preview: None });
        }
    }
}

fn subfolders(folder: PathBuf) -> impl Iterator<Item = (String, PathBuf)> {
    let all = std::fs::read_dir(folder).into_iter().flatten().flatten();
    all.filter(|f| f.file_type().is_ok_and(|t| t.is_dir())).map(|f| (f.file_name().to_string_lossy().into_owned(), f.path()))
}

fn steam_items(account: &Path, names: &mut Names) -> Vec<Item> {
    let mut all = Vec::new();
    let mut ids = Vec::new();
    for (name, path) in subfolders(account.join("gamerecordings/clips")) {
        let Some(id) = name.strip_prefix("clip_").and_then(|n| n.split('_').next()).and_then(|i| i.parse().ok()) else { continue };
        if names.of_id(id).is_none()
            && let Some(title) = std::fs::read(path.join("clip.pb")).ok().and_then(|d| steam::title_in_clip(&d))
        {
            names.learn(id, title);
        }
        let time = std::fs::metadata(&path).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
        let preview = Some(path.join("thumbnail.jpg")).filter(|p| p.is_file());
        all.push(Item { path, kind: Kind::SteamClip, game: String::new(), source: "Steam", time, size: 0, preview });
        ids.push(id);
    }
    for (name, path) in subfolders(account.join("760/remote")) {
        let Ok(id) = name.parse::<u64>() else { continue };
        let folder = path.join("screenshots");
        for file in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let Ok(data) = file.metadata() else { continue };
            let path = file.path();
            if data.is_file() && kind_of(&path) == Some(Kind::Picture) {
                let preview = Some(folder.join("thumbnails").join(file.file_name())).filter(|p| p.is_file());
                let time = data.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                all.push(Item { path, kind: Kind::Picture, game: String::new(), source: "Steam", time, size: data.len(), preview });
                ids.push(id as u32);
            }
        }
    }
    for (item, id) in all.iter_mut().zip(ids) {
        item.game = names.of_id(id).map_or_else(|| format!("Steam {id}"), String::from);
    }
    all
}

/// Everything that is there, the newest first. `busy`: the recording that is being written
pub fn scan(sources: &[Source], steam: Option<&Path>, busy: Option<&Path>) -> Vec<Item> {
    let mut all = Vec::new();
    for source in sources {
        let mut found = Vec::new();
        collect(source, &source.folder, None, DEPTH, busy, &mut found);
        all.extend(found);
    }
    if let Some(steam) = steam {
        let mut names = Names::read(&steam::libraries_of(steam));
        all.extend(steam::accounts(steam).iter().flat_map(|a| steam_items(a, &mut names)));
    }
    // a folder that the user added can lie inside a known one
    let mut seen = std::collections::HashSet::new();
    all.retain(|i| seen.insert(i.path.clone()));
    all.sort_by(|a, b| b.time.cmp(&a.time).then_with(|| b.path.cmp(&a.path)));
    all
}

/// Everything on this computer, for the page and for `ogb gallery`
pub fn all(own: &[String], busy: Option<&Path>) -> Vec<Item> {
    let steam = crate::platform::steam_path().map(PathBuf::from);
    scan(&sources(&crate::platform::places(), own), steam.as_deref(), busy)
}

/// Games with the key of their tab, the one with the newest file first; files without a game last
pub fn games(items: &[Item]) -> Vec<(String, String)> {
    let mut seen = BTreeMap::new();
    let mut all: Vec<(String, String)> = Vec::new();
    for item in items {
        let key = game_key(&item.game);
        if seen.insert(key.clone(), ()).is_none() {
            all.push((key, item.game.clone()));
        }
    }
    all.sort_by_key(|(key, _)| key.is_empty());
    all
}

/// Name of a game for its folder: as Steam calls it, otherwise by its program
pub fn title(app: &str, path: &str, names: &Names) -> String {
    names.of_path(path).map_or_else(|| crate::config::app_label(app), String::from)
}

/// "75", "1:15" or "1:15.5"
pub fn parse_time(text: &str) -> Option<Duration> {
    let mut all = 0.0;
    for part in text.trim().replace(',', ".").split(':') {
        let part: f64 = part.parse().ok().filter(|p: &f64| p.is_finite() && *p >= 0.0)?;
        all = all * 60.0 + part;
    }
    Duration::try_from_secs_f64(all).ok()
}

pub fn show_time(time: Duration) -> String {
    let tenths = (time.as_secs_f64() * 10.0).round() as u64;
    format!("{}:{:02}.{}", tenths / 600, tenths / 10 % 60, tenths % 10)
}

pub const SHORTEST: Duration = Duration::from_millis(500);

/// A part that really lies in the video, or why it does not
fn part(start: Duration, end: Duration, length: Duration) -> Result<(Duration, Duration), String> {
    let end = end.min(length);
    if start + SHORTEST > end {
        return Err(crate::i18n::tr("The clip has to be at least half a second long", "Der Clip muss mindestens eine halbe Sekunde lang sein").into());
    }
    Ok((start, end))
}

/// Our own copies of Steam clips, until they are a day old
fn copies() -> PathBuf {
    std::env::temp_dir().join("opengamebar-clips")
}

pub fn tidy_copies() {
    for file in std::fs::read_dir(copies()).into_iter().flatten().flatten() {
        let old = file.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|t| t > Duration::from_secs(86400)));
        if old && file.path().extension().is_some_and(|e| e == "mp4") {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

/// Writes to a file next to `target` first, so that no half one is ever seen
fn finish(target: &Path, write: impl FnOnce(&Path) -> Result<(), String>) -> Result<(), String> {
    let half = target.with_extension("part.mp4");
    let done = write(&half).and_then(|()| std::fs::rename(&half, target).map_err(|e| e.to_string()));
    if done.is_err() {
        let _ = std::fs::remove_file(&half);
    }
    done
}

/// A file that players can open; for a Steam clip a copy as MP4
pub fn playable(item: &Item) -> Result<PathBuf, String> {
    if item.kind != Kind::SteamClip {
        return Ok(item.path.clone());
    }
    let name = item.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let copy = copies().join(format!("{name}.mp4"));
    if !copy.is_file() {
        std::fs::create_dir_all(copies()).map_err(|e| e.to_string())?;
        finish(&copy, |half| crate::steam_clip::join(&item.path, half))?;
    }
    Ok(copy)
}

/// A name that is still free, in our folder of that game
fn new_file(item: &Item) -> Result<PathBuf, String> {
    let folder = crate::platform::target_folder(true, Some(&item.game).filter(|g| !g.is_empty()).map(String::as_str))?;
    let [y, m, d, h, min, s] = crate::platform::local_time(SystemTime::now());
    let name = format!("{y:04}-{m:02}-{d:02} {h:02}-{min:02}-{s:02} clip");
    let free = (1..).map(|n| folder.join(if n == 1 { format!("{name}.mp4") } else { format!("{name} {n}.mp4") })).find(|p| !p.exists());
    free.ok_or_else(|| "no name".into())
}

/// Writes a part as a new file into our folder, with at most this many MB (0 = best quality).
/// The original stays as it is.
pub fn cut(item: &Item, start: Duration, end: Duration, megabytes: u32, hevc: bool) -> Result<PathBuf, String> {
    let source = playable(item)?;
    let length = crate::platform::video_length(&source)?;
    let (start, end) = part(start, end, length)?;
    let most = if megabytes == 0 { u64::MAX } else { crate::share::bytes(megabytes) };
    let size = |file: &Path| std::fs::metadata(file).map(|m| m.len()).map_err(|e| e.to_string());
    let mp4 = source.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp4"));
    if mp4 && start.is_zero() && end == length && size(&source)? <= most {
        return save_copy(item); // nothing to do, and copying loses nothing
    }
    let mut shape = match megabytes {
        0 => None,
        n => Some(crate::share::shape(crate::platform::video_look(&source)?, end - start, n, hevc)?),
    };
    let target = new_file(item)?;
    finish(&target, |half| {
        for _ in 0..4 {
            crate::platform::cut_video(&source, start, end, half, shape.as_ref(), hevc)?;
            let (Some(shape), size) = (&mut shape, size(half)?) else { return Ok(()) };
            if size <= most {
                return Ok(());
            }
            // the encoder took more than it was given
            shape.video = (f64::from(shape.video) * (most as f64 / size as f64) * 0.93) as u32;
        }
        Err(crate::i18n::tr("Too long for this size. Choose a larger one or a shorter part", "Zu lang für diese Größe. Wähle eine größere oder einen kürzeren Teil").into())
    })?;
    Ok(target)
}

/// Keeps a Steam clip as MP4
pub fn save_copy(item: &Item) -> Result<PathBuf, String> {
    let (source, target) = (playable(item)?, new_file(item)?);
    finish(&target, |half| std::fs::copy(source, half).map(|_| ()).map_err(|e| e.to_string()))?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("ogb-gallery-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Folder(path)
        }
        fn file(&self, path: &str, age: u64) -> PathBuf {
            let path = self.0.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let file = std::fs::File::create(&path).unwrap();
            file.set_modified(SystemTime::now() - Duration::from_secs(age)).unwrap();
            path
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn finds_what_programs_saved_and_who_played() {
        let f = Folder::new("scan");
        f.file("Videos/OpenGameBar/Some Game/2026-01-01 20-00-00.mp4", 10);
        f.file("Videos/OpenGameBar/old one.mp4", 500);
        f.file("Videos/OpenGameBar/Some Game/now.part.mp4", 0);
        let busy = f.file("Videos/OpenGameBar/Some Game/running.mp4", 0);
        f.file("Videos/OpenGameBar/Some Game/virus.exe", 0);
        f.file("Pictures/OpenGameBar/Some Game/shot.PNG", 5);
        f.file("Captures/Other Game 2026-01-01 20-00-00.mp4", 20);
        f.file("Captures/Other Game_ Part 2 01.02.2026 20_00_00.png", 21);
        f.file("Videos/Overwolf/Outplayed/Third/Third_1-2-2026/Third.mp4", 30);
        f.file("Videos/Overwolf/Outplayed/tmp/x.mp4", 0);
        f.file("Steam/userdata/1/760/remote/730/screenshots/1.jpg", 40);
        f.file("Steam/userdata/1/760/remote/730/screenshots/thumbnails/1.jpg", 40);
        f.file("Steam/userdata/1/gamerecordings/clips/clip_44_20260101_200000/thumbnail.jpg", 50);
        f.file("Steam/userdata/1/gamerecordings/video/bg_44_20260101_200000/session.mpd", 0);
        f.file("Steam/steamapps/appmanifest_730.acf", 0);
        std::fs::write(f.0.join("Steam/steamapps/appmanifest_730.acf"), "\"appid\" \"730\"\n\"name\" \"Counter-Strike 2\"\n\"installdir\" \"cs\"").unwrap();

        let places = Places { videos: Some(f.0.join("Videos")), pictures: Some(f.0.join("Pictures")), documents: None, captures: Some(f.0.join("Captures")) };
        let mut sources = sources(&places, &[f.0.join("Videos/OpenGameBar").display().to_string(), f.0.join("not there").display().to_string()]);
        sources.retain(|s| s.folder.starts_with(&f.0));
        let items = scan(&sources, Some(&f.0.join("Steam")), Some(&busy));
        let plain: Vec<_> = items.iter().filter(|i| i.kind != Kind::SteamClip).map(|i| (i.path.file_name().unwrap().to_str().unwrap(), i.game.as_str(), i.source)).collect();
        assert_eq!(
            plain,
            [
                ("shot.PNG", "Some Game", OWN),
                ("2026-01-01 20-00-00.mp4", "Some Game", OWN),
                ("Other Game 2026-01-01 20-00-00.mp4", "Other Game", "Xbox Game Bar"),
                ("Other Game_ Part 2 01.02.2026 20_00_00.png", "Other Game_ Part 2", "Xbox Game Bar"),
                ("Third.mp4", "Third", "Outplayed"),
                ("1.jpg", "Counter-Strike 2", "Steam"),
                ("old one.mp4", "", OWN),
            ]
        );
        let clips: Vec<_> = items.iter().filter(|i| i.kind == Kind::SteamClip).collect();
        assert_eq!((clips.len(), clips[0].game.as_str(), clips[0].preview.is_some()), (1, "Steam 44", true));
        assert!(items.iter().any(|i| i.game == "Counter-Strike 2" && i.preview.is_some()));
        let games = games(&items);
        assert_eq!(games.last().unwrap(), &(String::new(), String::new()));
        assert_eq!(games.iter().filter(|(_, name)| name == "Some Game").count(), 1);
    }

    #[test]
    fn a_folder_of_any_game_stays_below_ours() {
        for (game, folder) in [
            ("Call of Duty: Black Ops II", "Call of Duty Black Ops II"),
            ("../../secret", "secret"),
            ("..", ""),
            ("", ""),
            ("CON", "CON_"),
            ("com1.txt", "com1.txt_"),
            ("S.T.A.L.K.E.R.", "S.T.A.L.K.E.R"),
            ("原神", "原神"),
            ("a/b\\c", "a b c"),
        ] {
            assert_eq!(folder_name(game), folder);
        }
        assert!(folder_name(&"x".repeat(300)).len() <= 80);
        assert_eq!(game_key("Call of Duty: Black Ops II"), game_key(&folder_name("Call of Duty: Black Ops II")));
        assert_ne!(game_key("Portal"), game_key("Portal 2"));
    }

    #[test]
    fn parts_of_a_video() {
        let s = Duration::from_secs_f64;
        assert_eq!((parse_time("75"), parse_time("1:15.5"), parse_time("1:00:00")), (Some(s(75.0)), Some(s(75.5)), Some(s(3600.0))));
        assert_eq!((parse_time("-1"), parse_time("a"), parse_time(""), parse_time("1:")), (None, None, None, None));
        assert_eq!((show_time(s(75.55)), show_time(s(0.0)), show_time(s(59.97))), ("1:15.6".into(), "0:00.0".into(), "1:00.0".into()));
        assert_eq!(part(s(1.0), s(9.0), s(5.0)), Ok((s(1.0), s(5.0))));
        for (start, end) in [(4.0, 2.0), (6.0, 9.0), (1.0, 1.2)] {
            assert!(part(s(start), s(end), s(5.0)).is_err());
        }
    }

    #[test]
    fn reading_changes_nothing() {
        let f = Folder::new("same");
        f.file("760/remote/730/screenshots/1.jpg", 40);
        f.file("gamerecordings/clips/clip_44_1_2/clip.pb", 50);
        let list = || {
            let (mut all, mut open) = (Vec::new(), vec![f.0.clone()]);
            while let Some(folder) = open.pop() {
                for e in std::fs::read_dir(folder).unwrap().flatten() {
                    let m = e.metadata().unwrap();
                    // Windows itself updates the time of a new folder a little later
                    all.push((e.path(), m.len(), m.is_file().then(|| m.modified().unwrap())));
                    if m.is_dir() {
                        open.push(e.path());
                    }
                }
            }
            all.sort();
            all
        };
        let before = list();
        assert_eq!(steam_items(&f.0, &mut Names::default()).len(), 2);
        assert_eq!(list(), before);
    }

    #[test]
    fn thousands_of_files_and_a_missing_folder() {
        let f = Folder::new("many");
        for i in 0..2000 {
            f.file(&format!("Game {}/{i}.png", i % 7), i);
        }
        let source = |folder: PathBuf| Source { name: OWN, folder, naming: Naming::Folder };
        let start = std::time::Instant::now();
        let items = scan(&[source(f.0.clone()), source(f.0.join("gone"))], None, None);
        println!("2000 files in {:?}", start.elapsed());
        assert_eq!((items.len(), games(&items).len()), (2000, 7));
        assert!(items.windows(2).all(|w| w[0].time >= w[1].time));
    }
}
