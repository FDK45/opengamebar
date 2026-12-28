//! The page with screenshots, recordings and clips. Every access to a file happens on threads of
//! its own, because a slow disk must not hold up volume and muting.
use crate::engine::Shared;
use crate::gallery::{self, Item, Kind};
use crate::i18n::tr;
use crate::platform;
use crate::share::{self, Look};
use crate::viewer::{self, Show, Viewer};
use crate::widgets::*;
use eframe::egui::{self, Color32, ColorImage, FontId, Rect, RichText, Sense, TextureHandle, TextureOptions, Ui, pos2, vec2};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub(crate) enum Job {
    Scan(Vec<String>, Option<PathBuf>),
    Picture(PathBuf),
    Length(Item),
    Play(Item),
    /// Small pictures of these moments, with a number: an older one is no longer wanted
    Strip(Item, Vec<Duration>, u32),
    /// With at most this many MB, 0 = best quality; and whether as H.265
    Cut(Item, [Duration; 2], u32, bool, After),
    CopyNew(PathBuf),
    Open(Item),
    SaveCopy(Item),
    CopyPicture(PathBuf),
    CopyFile(Item),
}

/// What happens with a new clip
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum After {
    Nothing,
    Copy,
    /// the user uploads it on this page
    Page(&'static str),
    Link,
}

enum Done {
    Items(Vec<Item>),
    Thumb(PathBuf, Option<ColorImage>),
    Picture(PathBuf, Option<ColorImage>),
    Length(PathBuf, Result<(Duration, Look, bool), String>),
    Player(PathBuf, Result<platform::Player, String>),
    Cell(PathBuf, u32, usize, ColorImage),
    /// Something took a moment and is over
    Said(String),
    Written(String),
    /// To be copied, a new file or a link
    Copy(PathBuf),
    Page(PathBuf, &'static str),
    Link(String),
}

/// Tiles that still need a picture, in the order they are shown
type Wanted = Arc<(Mutex<Vec<Item>>, Condvar)>;

struct Workers {
    jobs: Sender<Job>,
    results: Receiver<Done>,
    wanted: Wanted,
}

pub struct Gallery {
    workers: Option<Workers>,
    items: Option<Vec<Item>>,
    /// Key of the game; None = all
    tab: Option<String>,
    kind: u8,
    /// Small pictures and when they were last on screen; None = there is none
    pub(crate) small: HashMap<PathBuf, (Option<TextureHandle>, Instant)>,
    asked: HashSet<PathBuf>,
    /// Large pictures, the newest last
    pub(crate) large: Vec<(PathBuf, Option<TextureHandle>)>,
    pub(crate) open: Option<Viewer>,
    /// what the viewer can go through
    pub(crate) list: Vec<Item>,
    pub(crate) volume: f32,
    /// number of the newest small pictures that are wanted
    pub(crate) strip: u32,
    strip_wanted: Arc<AtomicU32>,
    /// something is being written or prepared
    pub(crate) busy: usize,
    seen: Option<Instant>,
    captures: u32,
    focused: bool,
    scanning: bool,
    folder: String,
    chosen: bool,
}

impl Default for Gallery {
    fn default() -> Self {
        Gallery {
            workers: None,
            items: None,
            tab: None,
            kind: 0,
            small: HashMap::new(),
            asked: HashSet::new(),
            large: Vec::new(),
            open: None,
            list: Vec::new(),
            volume: 0.7,
            strip: 0,
            strip_wanted: Default::default(),
            busy: 0,
            seen: None,
            captures: 0,
            focused: false,
            scanning: false,
            folder: String::new(),
            chosen: false,
        }
    }
}

const SMALL: (u32, u32) = (384, 216);
/// About 40 MB
const MOST: usize = 120;
const LARGE: u32 = 2560;
const GAP: f32 = 10.0;
const CAPTION: f32 = 38.0;

fn shrink(picture: image::DynamicImage, width: u32, height: u32) -> ColorImage {
    let picture = if picture.width() > width || picture.height() > height { picture.thumbnail(width, height) } else { picture };
    let picture = picture.into_rgba8();
    ColorImage::from_rgba_unmultiplied([picture.width() as usize, picture.height() as usize], picture.as_raw())
}

fn read_picture(path: &Path) -> Option<image::DynamicImage> {
    image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.decode().ok()
}

fn small_picture(item: &Item) -> Option<ColorImage> {
    if let Some(picture) = item.preview.as_deref().and_then(read_picture) {
        return Some(shrink(picture, SMALL.0, SMALL.1));
    }
    if let Some((w, h, pixels)) = platform::thumbnail(&item.path, SMALL.0, SMALL.1) {
        return Some(ColorImage::from_rgba_unmultiplied([w, h], &pixels));
    }
    if item.kind != Kind::Picture || platform::only_online(&item.path) {
        return None;
    }
    read_picture(&item.path).map(|p| shrink(p, SMALL.0, SMALL.1))
}

fn written(result: Result<PathBuf, String>) -> Done {
    Done::Written(match result {
        Ok(path) => format!("{}: {}", tr("Clip saved", "Clip gespeichert"), path.display()),
        Err(e) => format!("{}: {e}", tr("Not saved", "Nicht gespeichert")),
    })
}

fn work(job: Job, clipboard: &mut Option<arboard::Clipboard>, ctx: &egui::Context) -> Done {
    let mut copy = |put: &mut dyn FnMut(&mut arboard::Clipboard) -> Result<(), String>, done: &str| {
        if clipboard.is_none() {
            *clipboard = arboard::Clipboard::new().ok();
        }
        let result = clipboard.as_mut().ok_or_else(String::new).and_then(put);
        Done::Said(if result.is_ok() { done.into() } else { tr("Could not be copied", "Ließ sich nicht kopieren").into() })
    };
    match job {
        Job::Scan(folders, busy) => Done::Items(gallery::all(&folders, busy.as_deref())),
        Job::Picture(path) => {
            let picture = read_picture(&path).map(|p| shrink(p, LARGE, LARGE));
            Done::Picture(path, picture)
        }
        Job::Length(item) => {
            let length = gallery::playable(&item).and_then(|p| Ok((platform::video_length(&p)?, platform::video_look(&p)?, platform::can_hevc())));
            Done::Length(item.path, length)
        }
        Job::Play(item) => {
            let ctx = ctx.clone();
            let player = gallery::playable(&item).and_then(|p| platform::Player::open(&p, move || ctx.request_repaint_of(crate::viewer::id())));
            Done::Player(item.path, player)
        }
        Job::Strip(..) => Done::Said(String::new()), // has a thread of its own
        Job::Cut(item, [start, end], size, hevc, after) => match (gallery::cut(&item, start, end, size, hevc), after) {
            (Ok(new), After::Copy) => Done::Copy(new),
            (Ok(new), After::Page(page)) => Done::Page(new, page),
            (Ok(new), After::Link) => match share::upload(&new) {
                Ok(link) => Done::Link(link),
                Err(e) => Done::Written(format!("{e}. {}: {}", tr("Clip saved", "Clip gespeichert"), new.display())),
            },
            (result, _) => written(result),
        },
        Job::CopyNew(path) => {
            copy(&mut |c| c.set().file_list(&[&path]).map_err(|e| e.to_string()), tr("Clip saved and copied, ready to paste", "Clip gespeichert und kopiert, bereit zum Einfügen"))
        }
        Job::SaveCopy(item) => written(gallery::save_copy(&item)),
        Job::Open(item) => match gallery::playable(&item) {
            Ok(path) => {
                platform::open_file(&path);
                Done::Said(String::new())
            }
            Err(e) => Done::Said(e),
        },
        Job::CopyPicture(path) => copy(
            &mut |c| {
                let p = read_picture(&path).ok_or("")?.into_rgba8();
                let (width, height) = (p.width() as usize, p.height() as usize);
                c.set_image(arboard::ImageData { width, height, bytes: p.into_raw().into() }).map_err(|e| e.to_string())
            },
            tr("Picture copied", "Bild kopiert"),
        ),
        Job::CopyFile(item) => copy(
            &mut |c| {
                let path = gallery::playable(&item)?;
                c.set().file_list(&[path]).map_err(|e| e.to_string())
            },
            tr("File copied, ready to paste", "Datei kopiert, bereit zum Einfügen"),
        ),
    }
}

impl Workers {
    fn start(ctx: &egui::Context, strip: Arc<AtomicU32>) -> Workers {
        let (jobs, todo) = channel::<Job>();
        let (done, results) = channel();
        let wanted: Wanted = Default::default();
        let (small, say, repaint) = (wanted.clone(), done.clone(), ctx.clone());
        std::thread::spawn(move || {
            platform::init_thread();
            loop {
                let item = {
                    let mut list = small.0.lock().unwrap_or_else(|e| e.into_inner());
                    while list.is_empty() {
                        list = small.1.wait(list).unwrap_or_else(|e| e.into_inner());
                    }
                    list.remove(0)
                };
                let picture = small_picture(&item);
                if say.send(Done::Thumb(item.path, picture)).is_err() {
                    return;
                }
                repaint.request_repaint();
            }
        });
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            platform::init_thread();
            gallery::tidy_copies();
            let mut clipboard = None;
            for job in todo {
                let (done, ctx) = (done.clone(), ctx.clone());
                let both = move || {
                    ctx.request_repaint();
                    ctx.request_repaint_of(crate::viewer::id());
                    ctx
                };
                match job {
                    Job::Strip(item, times, number) => {
                        let wanted = strip.clone();
                        std::thread::spawn(move || {
                            platform::init_thread();
                            let Ok(path) = gallery::playable(&item) else { return };
                            let _ = platform::video_frames(&path, &times, 240, &mut |i, data| {
                                if let Ok(picture) = image::load_from_memory(&data) {
                                    let _ = done.send(Done::Cell(item.path.clone(), number, i, shrink(picture, 240, 240)));
                                    both.clone()();
                                }
                                wanted.load(Ordering::Relaxed) == number
                            });
                        });
                    }
                    // takes long; everything else goes on meanwhile
                    Job::Cut(..) => {
                        std::thread::spawn(move || {
                            platform::init_thread();
                            let ctx = both.clone()();
                            let _ = done.send(work(job, &mut None, &ctx));
                            both();
                        });
                    }
                    job => {
                        let ctx = both.clone()();
                        if done.send(work(job, &mut clipboard, &ctx)).is_err() {
                            return;
                        }
                        both();
                    }
                }
            }
        });
        Workers { jobs, results, wanted }
    }
}

pub(crate) fn date(item: &Item) -> String {
    let [y, m, d, h, min, _] = platform::local_time(item.time);
    if matches!(crate::i18n::code(), "en" | "zh") { format!("{y}-{m:02}-{d:02} {h:02}:{min:02}") } else { format!("{d:02}.{m:02}.{y} {h:02}:{min:02}") }
}

fn size(bytes: u64) -> String {
    let mb = bytes as f64 / 1e6;
    if mb >= 1000.0 { format!("{:.1} GB", mb / 1000.0) } else { format!("{:.1} MB", mb) }
}

/// `inner` as large as it fits into `outer`, in the middle
pub(crate) fn fit(inner: egui::Vec2, outer: Rect) -> Rect {
    let scale = (outer.width() / inner.x.max(1.0)).min(outer.height() / inner.y.max(1.0));
    Rect::from_center_size(outer.center(), inner * scale)
}

/// Part of a texture that fills this rectangle without distortion
pub(crate) fn filling(texture: &TextureHandle, rect: Rect) -> Rect {
    let (have, want) = (texture.aspect_ratio(), rect.aspect_ratio());
    let part = if have > want { vec2(want / have, 1.0) } else { vec2(1.0, have / want) };
    Rect::from_center_size(pos2(0.5, 0.5), part)
}

impl Gallery {
    /// Pictures for the documentation have no files behind them.
    pub(crate) fn real(&self) -> bool {
        cfg!(not(feature = "shots"))
    }

    pub(crate) fn send(&self, job: Job) {
        if let Job::Strip(_, _, number) = &job {
            self.strip_wanted.store(*number, Ordering::Relaxed);
        }
        if let Some(workers) = &self.workers {
            let _ = workers.jobs.send(job);
        }
    }

    /// Frees the pictures when nobody has looked at the page for a while
    pub fn rest(&mut self) {
        if self.open.is_none() && self.seen.is_some_and(|t| t.elapsed() > Duration::from_secs(60)) && !(self.small.is_empty() && self.large.is_empty()) {
            self.small.clear();
            self.large.clear();
        }
    }

    pub(crate) fn receive(&mut self, ctx: &egui::Context, s: &mut Shared) {
        let Some(workers) = &self.workers else { return };
        let load = |picture: Option<ColorImage>| picture.map(|p| ctx.load_texture("gallery", p, TextureOptions::LINEAR));
        let mut again = false;
        let mut notes = Vec::new();
        let viewing = self.open.is_some();
        let mut say = |s: &mut Shared, text: String| if viewing { notes.push(text) } else { s.toast(text) };
        for done in workers.results.try_iter().collect::<Vec<_>>() {
            match done {
                Done::Items(items) => {
                    self.scanning = false;
                    self.items = Some(items);
                }
                Done::Thumb(path, picture) => {
                    self.asked.remove(&path);
                    self.small.insert(path, (load(picture), Instant::now()));
                }
                Done::Picture(path, picture) => {
                    if let Some(place) = self.large.iter_mut().find(|(p, _)| *p == path) {
                        place.1 = load(picture);
                    }
                }
                Done::Length(path, length) => {
                    if let Some(open) = viewer::of(&mut self.open, &path) {
                        open.length = Some(length);
                    }
                }
                Done::Player(path, player) => {
                    if let Some(open) = viewer::of(&mut self.open, &path) {
                        open.show = match player {
                            Ok(mut player) => {
                                player.volume(self.volume);
                                player.play();
                                Show::Ready(player)
                            }
                            Err(why) => Show::Failed(why),
                        };
                    }
                }
                Done::Cell(path, number, i, picture) => {
                    let cut = viewer::of(&mut self.open, &path).and_then(|o| o.cut.as_mut()).filter(|c| c.takes(number));
                    if let Some(cell) = cut.and_then(|c| c.cells.get_mut(i)) {
                        *cell = load(Some(picture));
                    }
                }
                Done::Said(text) => {
                    self.busy = self.busy.saturating_sub(1);
                    if !text.is_empty() {
                        say(s, text);
                    }
                }
                Done::Copy(path) => {
                    self.send(Job::CopyNew(path)); // still busy until that is done
                    again = true;
                }
                Done::Page(path, page) => {
                    self.busy = self.busy.saturating_sub(1);
                    platform::show_in_folder(&path);
                    platform::open_file(Path::new(page));
                    say(s, tr("Clip saved. Drag it from the folder onto the page", "Clip gespeichert. Zieh ihn aus dem Ordner auf die Seite").into());
                    again = true;
                }
                Done::Link(link) => {
                    self.busy = self.busy.saturating_sub(1);
                    say(s, format!("{}: {link}", tr("Link copied, it works for 3 days", "Link kopiert, er gilt 3 Tage")));
                    ctx.copy_text(link);
                    again = true;
                }
                Done::Written(text) => {
                    self.busy = self.busy.saturating_sub(1);
                    say(s, text);
                    again = true;
                }
            }
        }
        if let (Some(open), Some(text)) = (&mut self.open, notes.pop()) {
            open.note = Some((text, Instant::now()));
        }
        if again {
            self.scan(s);
        }
    }

    fn scan(&mut self, s: &Shared) {
        self.scanning = true;
        let busy = s.live.recording_file.clone().filter(|_| s.live.recording.is_some());
        self.send(Job::Scan(s.config.gallery_folders.clone(), busy));
    }

    /// Something that takes a moment and says when it is over
    pub(crate) fn act(&mut self, job: Job) {
        self.busy += 1;
        self.send(job);
    }

    #[cfg(feature = "shots")]
    pub fn demo(&mut self, ctx: &egui::Context, viewer: u8) {
        let ask = viewer > 2;
        let now = std::time::SystemTime::now();
        let kinds = [Kind::Picture, Kind::SteamClip, Kind::Picture, Kind::Video, Kind::Picture, Kind::Video, Kind::Picture];
        let games = ["Night Harbour", "Night Harbour", "Star Courier", "Star Courier", "Star Courier", "Night Harbour", ""];
        let item = |i: usize| Item {
            path: format!("demo-{i}.png").into(),
            kind: kinds[i],
            game: games[i].into(),
            source: if i == 1 { "Steam" } else { gallery::OWN },
            time: now - Duration::from_secs(5400 * i as u64),
            size: 4_200_000 * (i as u64 + 1),
            preview: None,
        };
        let paint = |i: usize| {
            let (w, h) = (384, 216);
            let pixels = (0..w * h).map(|p| {
                let (x, y) = ((p % w) as f32 / w as f32, (p / w) as f32 / h as f32);
                let hill = 0.62 + 0.12 * ((x * 5.0 + i as f32 * 1.7).sin() + 0.4 * (x * 13.0 + i as f32).sin());
                let base = [[34.0, 58.0, 92.0], [72.0, 44.0, 88.0], [22.0, 70.0, 66.0]][i % 3];
                let sun = ((x - 0.25 - 0.1 * (i % 5) as f32).powi(2) * 3.0 + (y - 0.3).powi(2)).sqrt() < 0.09;
                let light = if y > hill { 0.45 } else { 0.9 + y * 1.4 };
                let c = if sun && y < hill { [250.0, 214.0, 150.0] } else { base.map(|c: f32| c * light) };
                Color32::from_rgb(c[0] as u8, c[1] as u8, c[2] as u8)
            });
            ColorImage::new([w, h], pixels.collect())
        };
        self.workers = None;
        self.items.get_or_insert_with(|| (0..7).map(item).collect());
        self.tab.get_or_insert_with(String::new);
        self.tab = None;
        for i in 0..7 {
            let path: PathBuf = format!("demo-{i}.png").into();
            self.small.entry(path).or_insert_with(|| (Some(ctx.load_texture("demo", paint(i), TextureOptions::LINEAR)), Instant::now())).1 = Instant::now();
        }
        self.open = (viewer > 0).then(|| {
            let mut open = Viewer::new(item(3), false);
            open.length = Some(Ok((Duration::from_secs(31), Look { width: 2560, height: 1440, fps: 60.0 }, true)));
            open.at = Duration::from_secs(9);
            open.cut = (viewer > 1).then(|| {
                let mut cut = viewer::Cut::new(Duration::from_secs(31));
                (cut.range, cut.ask) = ([Duration::from_secs(4), Duration::from_secs(19)], ask);
                let cells = cut.cells.len();
                cut.cells = (0..cells).map(|i| Some(ctx.load_texture("demo", paint(3 + i / 3 * 3), TextureOptions::LINEAR))).collect();
                cut
            });
            open
        });
        self.list = (0..7).map(item).collect();
    }

    pub fn show(&mut self, ui: &mut Ui, s: &mut Shared) {
        let ctx = ui.ctx().clone();
        let real = cfg!(not(feature = "shots"));
        if self.workers.is_none() && real {
            self.workers = Some(Workers::start(&ctx, self.strip_wanted.clone()));
        }
        let focused = ctx.input(|i| i.focused);
        let away = self.seen.is_none_or(|t| t.elapsed() > Duration::from_secs(2));
        if real && !self.scanning && (away || self.captures != s.live.captures || focused && !self.focused) {
            self.captures = s.live.captures;
            self.scan(s);
        }
        (self.focused, self.seen) = (focused, Some(Instant::now()));
        self.receive(&ctx, s);

        let Some(items) = self.items.take() else {
            hint(ui, tr("Looking for screenshots and videos …", "Suche nach Bildern und Videos …"));
            return;
        };
        let games = gallery::games(&items);
        if !self.chosen {
            // start with what is being played
            self.chosen = true;
            let now = s.live.situation.game.as_deref().filter(|_| s.live.situation.in_game).map(crate::config::app_label);
            self.tab = now.map(|n| gallery::game_key(&n)).filter(|k| games.iter().any(|(key, _)| key == k));
        }
        if self.tab.as_ref().is_some_and(|t| !games.iter().any(|(key, _)| key == t)) {
            self.tab = None;
        }
        self.tabs(ui, &games);
        let shown: Vec<&Item> = items
            .iter()
            .filter(|i| self.tab.as_ref().is_none_or(|t| gallery::game_key(&i.game) == *t) && (self.kind == 0 || (i.kind == Kind::Picture) == (self.kind == 1)))
            .collect();
        ui.horizontal(|ui| {
            choice(ui, &mut self.kind, &[(0, tr("Everything", "Alles")), (1, tr("Pictures", "Bilder")), (2, "Videos")]);
            if self.busy > 0 {
                ui.spinner();
                hint(ui, tr("One moment …", "Einen Moment …"));
            }
        });
        if shown.is_empty() {
            ui.add_space(18.0);
            hint(
                ui,
                tr(
                    "Nothing here yet. Screenshots and recordings appear here, also those of Steam and other programs.",
                    "Noch nichts da. Hier erscheinen Screenshots und Aufnahmen, auch die von Steam und anderen Programmen.",
                ),
            );
        }
        let clicked = self.grid(ui, &shown);
        if let Some(i) = clicked {
            let item = shown[i].clone();
            self.list = shown.iter().map(|i| (*i).clone()).collect();
            self.look(item, false);
        }
        self.places(ui, s, &items);
        drop(shown);
        self.items = Some(items);
    }

    fn tabs(&mut self, ui: &mut Ui, games: &[(String, String)]) {
        const SIDE_BY_SIDE: usize = 7;
        if games.len() < 2 {
            return;
        }
        let unknown = tr("Without a game", "Ohne Spiel");
        let name = |(key, name): &(String, String)| if key.is_empty() { unknown.to_string() } else { name.clone() };
        let p = colors(ui);
        ui.horizontal_wrapped(|ui| {
            let tab = |ui: &mut Ui, key: Option<&String>, name: String, tab: &mut Option<String>| {
                let on = tab.as_ref() == key;
                let text = if on { bold(name, 14.0) } else { RichText::new(name).color(p.weak) };
                if ui.add(egui::Button::new(text).fill(if on { p.raised } else { Color32::TRANSPARENT })).clicked() {
                    *tab = key.cloned();
                }
            };
            tab(ui, None, tr("All games", "Alle Spiele").into(), &mut self.tab);
            // the chosen one stays visible, even if it comes from the menu
            let far = self.tab.as_ref().and_then(|t| games.iter().skip(SIDE_BY_SIDE).find(|(key, _)| key == t));
            for game in games.iter().take(SIDE_BY_SIDE).chain(far) {
                tab(ui, Some(&game.0), name(game), &mut self.tab);
            }
            if games.len() > SIDE_BY_SIDE {
                ui.menu_button(tr("More", "Mehr"), |ui| {
                    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                        for game in &games[SIDE_BY_SIDE..] {
                            if ui.button(name(game)).clicked() {
                                self.tab = Some(game.0.clone());
                                ui.close();
                            }
                        }
                    });
                });
            }
        });
    }

    /// Only the visible rows are drawn. Returns the clicked file.
    fn grid(&mut self, ui: &mut Ui, shown: &[&Item]) -> Option<usize> {
        let p = colors(ui);
        let columns = if ui.available_width() > 560.0 { 3 } else { 2 };
        let width = (ui.available_width() - GAP * (columns - 1) as f32) / columns as f32;
        let picture = width * 9.0 / 16.0;
        let step = picture + CAPTION + GAP;
        let rows = shown.len().div_ceil(columns);
        let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), step * rows as f32), Sense::hover());
        let clip = ui.clip_rect();
        let first = ((clip.top() - all.top()) / step).floor().max(0.0) as usize;
        let last = (((clip.bottom() - all.top()) / step).ceil().max(0.0) as usize).min(rows);
        let mut clicked = None;
        let mut missing: Vec<&Item> = Vec::new();
        let mut visible = HashSet::new();
        for (i, item) in shown.iter().copied().enumerate().take(last * columns).skip(first * columns) {
            let at = all.min + vec2((width + GAP) * (i % columns) as f32, step * (i / columns) as f32);
            let rect = Rect::from_min_size(at, vec2(width, picture));
            let whole = Rect::from_min_size(at, vec2(width, picture + CAPTION));
            let response = ui.interact(whole, ui.scope_id().with(&item.path), Sense::click());
            let kind = if item.kind == Kind::Picture { tr("Picture", "Bild") } else { "Video" };
            let when = date(item);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{kind}, {}, {when}", item.game)));
            let painter = ui.painter();
            painter.rect_filled(rect, 6.0, p.surface);
            let icon = if item.kind == Kind::Picture { Icon::Camera } else { Icon::Play };
            visible.insert(item.path.clone());
            match self.small.get_mut(&item.path) {
                Some((texture, seen)) => {
                    *seen = Instant::now();
                    if let Some(texture) = texture {
                        let shape = egui::epaint::RectShape::filled(rect, 6.0, Color32::WHITE).with_texture(texture.id(), filling(texture, rect));
                        painter.add(shape);
                        if item.kind != Kind::Picture {
                            let corner = rect.left_bottom() + vec2(19.0, -19.0);
                            painter.circle_filled(corner, 13.0, Color32::from_black_alpha(170));
                            icon.paint(painter, Rect::from_center_size(corner, vec2(16.0, 16.0)), Color32::WHITE);
                        }
                    }
                }
                None => missing.push(item),
            }
            if !self.small.get(&item.path).is_some_and(|(t, _)| t.is_some()) {
                icon.paint(painter, Rect::from_center_size(rect.center(), vec2(28.0, 28.0)), p.line);
            }
            let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered() || response.has_focus(), 0.1);
            if hover > 0.0 {
                painter.rect_stroke(rect, 6.0, egui::Stroke::new(2.0, p.accent.gamma_multiply(hover)), egui::StrokeKind::Inside);
            }
            let line = |y: f32, text: &str, color: Color32| {
                let mut job = egui::text::LayoutJob::simple_singleline(text.into(), FontId::proportional(12.5), color);
                job.wrap = egui::text::TextWrapping::truncate_at_width(width - 4.0);
                painter.galley(pos2(rect.left() + 2.0, rect.bottom() + y), painter.layout_job(job), color);
            };
            if self.tab.is_none() && !item.game.is_empty() {
                line(3.0, &item.game, p.text);
                line(18.0, &when, p.weak);
            } else {
                line(3.0, &when, p.weak);
            }
            if response.clicked() {
                clicked = Some(i);
            }
            let source = if item.source.is_empty() { tr("Own folder", "Eigener Ordner") } else { item.source };
            response.on_hover_text(if item.size > 0 { format!("{source}, {}", size(item.size)) } else { source.into() }).on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        if let Some(workers) = &self.workers {
            let mut wanted = workers.wanted.0.lock().unwrap_or_else(|e| e.into_inner());
            // what scrolled away can wait
            wanted.retain(|w| visible.contains(&w.path) || !self.asked.remove(&w.path));
            for item in missing {
                if self.asked.insert(item.path.clone()) {
                    wanted.push(item.clone());
                }
            }
            workers.wanted.1.notify_one();
        }
        while self.small.len() > MOST.max(visible.len()) {
            let Some(oldest) = self.small.iter().min_by_key(|(_, (_, seen))| *seen).map(|(p, _)| p.clone()) else { break };
            self.small.remove(&oldest);
        }
        clicked
    }

    fn places(&mut self, ui: &mut Ui, s: &mut Shared, items: &[Item]) {
        ui.add_space(6.0);
        egui::CollapsingHeader::new(tr("Where these come from", "Woher die Dateien kommen")).id_salt("places").show(ui, |ui| {
            let mut count: std::collections::BTreeMap<&str, usize> = Default::default();
            items.iter().filter(|i| !i.source.is_empty()).for_each(|i| *count.entry(i.source).or_default() += 1);
            for (name, n) in count {
                hint(ui, &format!("{name}: {n}"));
            }
            let mut remove = None;
            for (i, folder) in s.config.gallery_folders.iter().enumerate() {
                ui.horizontal(|ui| {
                    if icon_button(ui, Icon::Remove, tr("No longer look here. The files stay", "Hier nicht mehr suchen. Die Dateien bleiben"), 26.0).clicked() {
                        remove = Some(i);
                    }
                    hint(ui, folder);
                });
            }
            let mut changed = remove.is_some();
            if let Some(i) = remove {
                s.config.gallery_folders.remove(i);
            }
            ui.horizontal(|ui| {
                let typed = ui.add(egui::TextEdit::singleline(&mut self.folder).desired_width(360.0).hint_text(tr("Path of another folder", "Pfad eines weiteren Ordners")));
                let enter = typed.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui.button(tr("Add folder", "Ordner hinzufügen")).clicked() || enter {
                    let path = PathBuf::from(self.folder.trim().trim_matches('"'));
                    if path.is_absolute() && path.parent().is_some() && path.is_dir() {
                        s.config.gallery_folders.push(path.display().to_string());
                        s.config.clamp();
                        self.folder.clear();
                        changed = true;
                    } else {
                        s.toast(tr("This folder does not exist", "Diesen Ordner gibt es nicht"));
                    }
                }
            });
            hint(
                ui,
                tr(
                    "For other programs that save screenshots or videos. OpenGameBar only reads there.",
                    "Für andere Programme, die Bilder oder Videos speichern. OpenGameBar liest dort nur.",
                ),
            );
            if changed {
                self.scan(s);
            }
        });
    }

    pub(crate) fn look(&mut self, item: Item, full: bool) {
        self.seen = Some(Instant::now());
        if item.kind == Kind::Picture {
            self.fetch(&item.path);
        } else {
            self.send(Job::Play(item.clone()));
            self.send(Job::Length(item.clone()));
        }
        self.open = Some(Viewer::new(item, full));
    }

    /// Loads a large picture, unless it is there or on its way
    pub(crate) fn fetch(&mut self, path: &Path) {
        if !self.large.iter().any(|(p, _)| p == path) {
            self.large.push((path.to_path_buf(), None));
            if self.large.len() > 3 {
                self.large.remove(0);
            }
            self.send(Job::Picture(path.to_path_buf()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_pictures_keep_their_shape() {
        let wide = shrink(image::DynamicImage::new_rgb8(3440, 1440), 384, 216);
        assert_eq!(wide.resolution(), [384, 161]);
        assert_eq!(shrink(image::DynamicImage::new_rgb8(20, 10), 384, 216).resolution(), [20, 10]);
        let rect = fit(vec2(400.0, 100.0), Rect::from_min_size(egui::Pos2::ZERO, vec2(200.0, 200.0)));
        assert_eq!((rect.width(), rect.height(), rect.center()), (200.0, 50.0, pos2(100.0, 100.0)));
    }
}
