//! The page with screenshots, recordings and clips. Every access to a file happens on threads of
//! its own, because a slow disk must not hold up volume and muting.
use crate::engine::Shared;
use crate::gallery::{self, Item, Kind, SHORTEST, show_time};
use crate::i18n::tr;
use crate::platform;
use crate::share::{self, Look};
use crate::widgets::*;
use eframe::egui::{self, Align, Align2, Color32, ColorImage, FontId, Frame, Layout, Margin, Pos2, Rect, RichText, Sense, TextureHandle, TextureOptions, Ui, pos2, vec2};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

enum Job {
    Scan(Vec<String>, Option<PathBuf>),
    Picture(PathBuf),
    Length(Item),
    Frame(Item, usize, Duration),
    /// With at most this many MB, 0 = best quality
    Cut(Item, [Duration; 2], u32, After),
    CopyNew(PathBuf),
    Open(Item),
    SaveCopy(Item),
    CopyPicture(PathBuf),
    CopyFile(Item),
}

/// What happens with a new clip
#[derive(Clone, Copy, PartialEq)]
enum After {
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
    Length(PathBuf, Result<(Duration, Look), String>),
    Frame(PathBuf, usize, Duration, Option<ColorImage>),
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

struct Cut {
    range: [Duration; 2],
    /// the moments whose pictures are shown, and those being fetched
    shown: [Option<(Duration, Option<TextureHandle>)>; 2],
    asked: [Option<Duration>; 2],
    text: [Option<String>; 2],
    /// the user is told where the clip goes before it is sent
    ask: bool,
}

impl Cut {
    fn new() -> Cut {
        Cut { range: [Duration::ZERO; 2], shown: [None, None], asked: [None; 2], text: [None, None], ask: false }
    }
}

struct Viewer {
    item: Item,
    length: Option<Result<(Duration, Look), String>>,
    cut: Option<Cut>,
}

#[derive(Default)]
pub struct Gallery {
    workers: Option<Workers>,
    items: Option<Vec<Item>>,
    /// Key of the game; None = all
    tab: Option<String>,
    kind: u8,
    /// Small pictures and when they were last on screen; None = there is none
    small: HashMap<PathBuf, (Option<TextureHandle>, Instant)>,
    asked: HashSet<PathBuf>,
    /// Large pictures, the newest last
    large: Vec<(PathBuf, Option<TextureHandle>)>,
    open: Option<Viewer>,
    /// something is being written or prepared
    busy: usize,
    seen: Option<Instant>,
    captures: u32,
    focused: bool,
    scanning: bool,
    folder: String,
    chosen: bool,
}

const SMALL: (u32, u32) = (384, 216);
/// About 40 MB
const MOST: usize = 120;
const LARGE: u32 = 1600;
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

fn frame(item: &Item, at: Duration) -> Option<ColorImage> {
    let data = gallery::playable(item).and_then(|p| platform::video_frame(&p, at, 640)).ok()?;
    image::load_from_memory(&data).ok().map(|p| shrink(p, 640, 640))
}

fn written(result: Result<PathBuf, String>) -> Done {
    Done::Written(match result {
        Ok(path) => format!("{}: {}", tr("Clip saved", "Clip gespeichert"), path.display()),
        Err(e) => format!("{}: {e}", tr("Not saved", "Nicht gespeichert")),
    })
}

fn work(job: Job, clipboard: &mut Option<arboard::Clipboard>) -> Done {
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
            let length = gallery::playable(&item).and_then(|p| Ok((platform::video_length(&p)?, platform::video_look(&p)?)));
            Done::Length(item.path, length)
        }
        Job::Frame(item, side, at) => {
            let picture = frame(&item, at);
            Done::Frame(item.path, side, at, picture)
        }
        Job::Cut(item, [start, end], size, after) => match (gallery::cut(&item, start, end, size), after) {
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
    fn start(ctx: &egui::Context) -> Workers {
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
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            platform::init_thread();
            gallery::tidy_copies();
            let mut clipboard = None;
            for job in todo {
                if matches!(job, Job::Cut(..)) {
                    // takes long; everything else goes on meanwhile
                    let (done, repaint) = (done.clone(), repaint.clone());
                    std::thread::spawn(move || {
                        platform::init_thread();
                        let _ = done.send(work(job, &mut None));
                        repaint.request_repaint();
                    });
                } else if done.send(work(job, &mut clipboard)).is_err() {
                    return;
                }
                repaint.request_repaint();
            }
        });
        Workers { jobs, results, wanted }
    }
}

fn date(item: &Item) -> String {
    let [y, m, d, h, min, _] = platform::local_time(item.time);
    if matches!(crate::i18n::code(), "en" | "zh") { format!("{y}-{m:02}-{d:02} {h:02}:{min:02}") } else { format!("{d:02}.{m:02}.{y} {h:02}:{min:02}") }
}

fn size(bytes: u64) -> String {
    let mb = bytes as f64 / 1e6;
    if mb >= 1000.0 { format!("{:.1} GB", mb / 1000.0) } else { format!("{:.1} MB", mb) }
}

/// `inner` as large as it fits into `outer`, in the middle
fn fit(inner: egui::Vec2, outer: Rect) -> Rect {
    let scale = (outer.width() / inner.x.max(1.0)).min(outer.height() / inner.y.max(1.0));
    Rect::from_center_size(outer.center(), inner * scale)
}

/// Part of a texture that fills 16:9 without distortion
fn filling(texture: &TextureHandle, rect: Rect) -> Rect {
    let (have, want) = (texture.aspect_ratio(), rect.aspect_ratio());
    let part = if have > want { vec2(want / have, 1.0) } else { vec2(1.0, have / want) };
    Rect::from_center_size(pos2(0.5, 0.5), part)
}

impl Gallery {
    fn send(&self, job: Job) {
        if let Some(workers) = &self.workers {
            let _ = workers.jobs.send(job);
        }
    }

    /// Frees the pictures when nobody has looked at the page for a while
    pub fn rest(&mut self) {
        if self.seen.is_some_and(|t| t.elapsed() > Duration::from_secs(60)) && !(self.small.is_empty() && self.large.is_empty()) {
            self.small.clear();
            self.large.clear();
        }
    }

    fn receive(&mut self, ctx: &egui::Context, s: &mut Shared) {
        let Some(workers) = &self.workers else { return };
        let load = |picture: Option<ColorImage>| picture.map(|p| ctx.load_texture("gallery", p, TextureOptions::LINEAR));
        let mut again = false;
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
                    if let Some(open) = self.open.as_mut().filter(|o| o.item.path == path) {
                        open.length = Some(length);
                    }
                }
                Done::Frame(path, side, at, picture) => {
                    if let Some(cut) = self.open.as_mut().filter(|o| o.item.path == path).and_then(|o| o.cut.as_mut()) {
                        cut.asked[side] = None;
                        cut.shown[side] = Some((at, load(picture)));
                    }
                }
                Done::Said(text) => {
                    self.busy = self.busy.saturating_sub(1);
                    if !text.is_empty() {
                        s.toast(text);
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
                    s.toast(tr("Clip saved. Drag it from the folder onto the page", "Clip gespeichert. Zieh ihn aus dem Ordner auf die Seite"));
                    again = true;
                }
                Done::Link(link) => {
                    self.busy = self.busy.saturating_sub(1);
                    s.toast(format!("{}: {link}", tr("Link copied, it works for 3 days", "Link kopiert, er gilt 3 Tage")));
                    ctx.copy_text(link);
                    again = true;
                }
                Done::Written(text) => {
                    self.busy = self.busy.saturating_sub(1);
                    s.toast(text);
                    again = true;
                }
            }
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
    fn act(&mut self, job: Job) {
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
            let half = |i: usize| Some((Duration::from_secs(4 + 9 * i as u64), Some(ctx.load_texture("demo", paint(3 + i), TextureOptions::LINEAR))));
            let range = [Duration::from_secs(4), Duration::from_secs(13)];
            Viewer {
                item: item(3),
                length: Some(Ok((Duration::from_secs(31), Look { width: 2560, height: 1440, fps: 60.0 }))),
                cut: (viewer > 1).then(|| Cut { range, shown: [half(0), half(1)], ask, ..Cut::new() }),
            }
        });
    }

    pub fn show(&mut self, ui: &mut Ui, s: &mut Shared) {
        let ctx = ui.ctx().clone();
        let real = cfg!(not(feature = "shots"));
        if self.workers.is_none() && real {
            self.workers = Some(Workers::start(&ctx));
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
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| hint(ui, &shown.len().to_string()));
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
        if let Some((i, twice)) = clicked {
            let item = shown[i].clone();
            if twice && item.kind != Kind::Picture {
                self.open = None;
                self.act(Job::Open(item));
            } else {
                self.look(item);
            }
        }
        self.places(ui, s, &items);
        self.viewer(&ctx, &shown, &mut s.config);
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

    /// Only the visible rows are drawn. Returns the clicked file and whether it was a double click.
    fn grid(&mut self, ui: &mut Ui, shown: &[&Item]) -> Option<(usize, bool)> {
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
            if response.clicked() || response.double_clicked() {
                clicked = Some((i, response.double_clicked()));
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

    fn look(&mut self, item: Item) {
        if item.kind == Kind::Picture {
            self.fetch(&item.path);
        }
        self.open = Some(Viewer { item, length: None, cut: None });
    }

    /// Loads a large picture, unless it is there or on its way
    fn fetch(&mut self, path: &Path) {
        if !self.large.iter().any(|(p, _)| p == path) {
            self.large.push((path.to_path_buf(), None));
            if self.large.len() > 3 {
                self.large.remove(0);
            }
            self.send(Job::Picture(path.to_path_buf()));
        }
    }

    fn viewer(&mut self, ctx: &egui::Context, shown: &[&Item], config: &mut crate::config::Config) {
        let Some(mut open) = self.open.take() else { return };
        let screen = ctx.content_rect();
        let width = (screen.width() - 90.0).clamp(420.0, 1000.0);
        let height = (screen.height() - 190.0).clamp(200.0, 700.0);
        let style = ctx.global_style();
        let frame = Frame::popup(&style).inner_margin(Margin::same(16)).shadow(egui::Shadow::NONE);
        let place = shown.iter().position(|i| i.path == open.item.path);
        let mut go: Option<isize> = None;
        let mut close = false;
        let modal = egui::Modal::new(egui::Id::unique("viewer")).frame(frame).show(ctx, |ui| {
            ui.set_width(width);
            ui.horizontal(|ui| {
                let name = if open.item.game.is_empty() { date(&open.item) } else { open.item.game.clone() };
                ui.add(egui::Label::new(bold(name, 16.0)).truncate());
                if !open.item.game.is_empty() {
                    hint(ui, &date(&open.item));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close |= icon_button(ui, Icon::Remove, tr("Close", "Schließen"), 28.0).clicked();
                });
            });
            if open.cut.is_some() {
                self.cutting(ui, &mut open, width, config);
                return;
            }
            let small = self.small.get(&open.item.path).and_then(|(t, _)| t.as_ref());
            let large = self.large.iter().find(|(p, _)| *p == open.item.path).and_then(|(_, t)| t.as_ref());
            let shape = large.or(small).map_or(vec2(16.0, 9.0), |t| t.resolution_vec2());
            let area = fit(shape, Rect::from_min_size(Pos2::ZERO, vec2(width, height))).size();
            let (rect, response) = ui.allocate_exact_size(vec2(width, area.y), Sense::click());
            let rect = Rect::from_center_size(rect.center(), area);
            let p = colors(ui);
            match large.or(small) {
                Some(texture) => {
                    ui.painter().add(egui::epaint::RectShape::filled(rect, 4.0, Color32::WHITE).with_texture(texture.id(), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0))));
                }
                None => {
                    ui.painter().rect_filled(rect, 4.0, p.back);
                }
            }
            let video = open.item.kind != Kind::Picture;
            if video {
                ui.painter().circle_filled(rect.center(), 30.0, Color32::from_black_alpha(170));
                Icon::Play.paint(ui.painter(), Rect::from_center_size(rect.center(), vec2(34.0, 34.0)), Color32::WHITE);
                if response.on_hover_text(tr("Play", "Abspielen")).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.act(Job::Open(open.item.clone()));
                }
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if primary(ui, if video { tr("Play", "Abspielen") } else { tr("Open", "Öffnen") }).clicked() {
                    self.act(Job::Open(open.item.clone()));
                }
                if video && ui.button(tr("Cut and share", "Zuschneiden und teilen")).clicked() {
                    open.cut = Some(Cut::new());
                    self.send(Job::Length(open.item.clone()));
                }
                if ui.button(tr("Copy", "Kopieren")).clicked() {
                    self.act(if video { Job::CopyFile(open.item.clone()) } else { Job::CopyPicture(open.item.path.clone()) });
                }
                if open.item.kind == Kind::SteamClip && ui.button(tr("Save as MP4", "Als MP4 speichern")).clicked() {
                    self.act(Job::SaveCopy(open.item.clone()));
                }
                if ui.button(tr("Show in folder", "Im Ordner zeigen")).clicked() {
                    platform::show_in_folder(&open.item.path);
                }
                if self.busy > 0 {
                    ui.spinner();
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    for (step, icon, name) in [(1, Icon::Next, tr("Older", "Älter")), (-1, Icon::Previous, tr("Newer", "Neuer"))] {
                        let there = place.is_some_and(|i| i.checked_add_signed(step).is_some_and(|i| i < shown.len()));
                        ui.add_enabled_ui(there, |ui| {
                            if icon_button(ui, icon, name, 30.0).clicked() {
                                go = Some(step);
                            }
                        });
                    }
                });
            });
        });
        let cutting = open.cut.is_some();
        if modal.is_top_modal && !modal.any_popup_open {
            ctx.input(|i| {
                if !cutting && i.key_pressed(egui::Key::ArrowRight) {
                    go = Some(1);
                } else if !cutting && i.key_pressed(egui::Key::ArrowLeft) {
                    go = Some(-1);
                }
            });
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                if cutting { open.cut = None } else { close = true }
            }
            close |= !cutting && modal.backdrop_response.clicked();
        }
        if close {
            return;
        }
        match go.and_then(|step| place?.checked_add_signed(step)).filter(|i| *i < shown.len()) {
            Some(next) => {
                self.look(shown[next].clone());
                // and the one after it, so that it is there at once
                let after = next.checked_add_signed(go.unwrap_or(1)).and_then(|i| shown.get(i));
                if let Some(item) = after.filter(|i| i.kind == Kind::Picture && !platform::only_online(&i.path)) {
                    self.fetch(&item.path);
                }
            }
            None => self.open = Some(open),
        }
    }

    fn cutting(&mut self, ui: &mut Ui, open: &mut Viewer, width: f32, config: &mut crate::config::Config) {
        let p = colors(ui);
        let size = &mut config.clip_size;
        let back = |ui: &mut Ui| ui.button(tr("Back", "Zurück")).clicked();
        let (length, look) = match &open.length {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    hint(ui, tr("Reading the video …", "Video wird gelesen …"));
                });
                if back(ui) {
                    open.cut = None;
                }
                return;
            }
            Some(Err(e)) => {
                ui.label(RichText::new(e).color(p.warning));
                ui.horizontal(|ui| {
                    if back(ui) {
                        open.cut = None;
                    }
                    if primary(ui, tr("Play", "Abspielen")).clicked() {
                        self.act(Job::Open(open.item.clone()));
                    }
                });
                return;
            }
            Some(Ok(found)) => *found,
        };
        let Some(cut) = &mut open.cut else { return };
        if cut.range[1].is_zero() {
            cut.range[1] = length;
        }
        let half = (width - GAP) / 2.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for side in 0..2 {
                ui.vertical(|ui| {
                    ui.set_width(half);
                    let (rect, _) = ui.allocate_exact_size(vec2(half, half * 9.0 / 16.0), Sense::hover());
                    ui.painter().rect_filled(rect, 4.0, p.back);
                    if let Some((_, Some(texture))) = &cut.shown[side] {
                        ui.painter().image(texture.id(), fit(texture.resolution_vec2(), rect), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
                    }
                    let name = [tr("Start", "Anfang"), tr("End", "Ende")][side];
                    ui.horizontal(|ui| {
                        ui.label(bold(name, 14.0));
                        let mut text = cut.text[side].clone().unwrap_or_else(|| show_time(cut.range[side]));
                        let field = ui.add(egui::TextEdit::singleline(&mut text).desired_width(64.0));
                        field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, name));
                        if field.has_focus() {
                            cut.text[side] = Some(text);
                        } else if let Some(time) = cut.text[side].take().and_then(|t| gallery::parse_time(&t)) {
                            set(cut, side, time, length);
                        }
                        for (label, step) in [("−1 s", -1.0), ("−0.1", -0.1), ("+0.1", 0.1), ("+1 s", 1.0f64)] {
                            if ui.add(egui::Button::new(RichText::new(label).size(12.5)).min_size(vec2(0.0, 26.0))).clicked() {
                                let time = (cut.range[side].as_secs_f64() + step).max(0.0);
                                set(cut, side, Duration::from_secs_f64(time), length);
                            }
                        }
                    });
                });
            }
        });
        bar(ui, cut, length);
        for side in 0..2 {
            // the very last moment has no picture
            let at = cut.range[side].min(length.saturating_sub(Duration::from_millis(100)));
            if cut.asked[side].is_none() && cut.shown[side].as_ref().is_none_or(|(shown, _)| *shown != at) && self.workers.is_some() {
                cut.asked[side] = Some(at);
                self.send(Job::Frame(open.item.clone(), side, at));
            }
        }
        let [start, end] = cut.range;
        let shape = (*size > 0).then(|| share::shape(look, end - start, *size));
        ui.horizontal(|ui| {
            ui.label(tr("Size", "Größe"));
            choice(ui, size, &[(0, tr("Best quality", "Beste Qualität")), (10, "10 MB"), (20, "20 MB"), (50, "50 MB")]);
            if *size > 0 {
                let own = ui.add(egui::DragValue::new(size).range(2..=2000).suffix(" MB"));
                own.widget_info(|| egui::WidgetInfo::labeled(egui::Role::SpinButton, true, tr("Size", "Größe")));
            }
            match &shape {
                None => {}
                Some(Ok(s)) => hint(ui, &format!("{} × {}, {:.0} fps", s.look.width, s.look.height, s.look.fps)),
                Some(Err(e)) => drop(ui.label(RichText::new(e).small().color(p.warning))),
            }
        });
        let possible = !matches!(shape, Some(Err(_)));
        let (mut leave, mut save) = (false, None);
        if cut.ask {
            let mut to = share::SERVICES.iter().position(|(key, ..)| *key == config.share_with).unwrap_or(0);
            let names: Vec<(usize, &str)> = share::SERVICES.iter().enumerate().map(|(i, (_, name, _))| (i, *name)).collect();
            ui.horizontal(|ui| {
                ui.label(tr("Share with", "Teilen über"));
                choice(ui, &mut to, &names);
            });
            let (key, _, page) = share::SERVICES[to];
            if key != config.share_with {
                config.share_with = key.into();
            }
            let text = match page {
                Some(_) => tr(
                    "Saves the clip, opens the upload page in your browser and shows you the file. Drag it onto the page. There you decide who can watch it.",
                    "Speichert den Clip, öffnet die Upload-Seite in deinem Browser und zeigt dir die Datei. Zieh sie auf die Seite. Dort entscheidest du, wer den Clip sehen kann.",
                ),
                None => tr(
                    "The clip goes to litterbox.catbox.moe, a free service that is not part of OpenGameBar. Anyone with the link can watch it. It is deleted there after 3 days, and you cannot delete it earlier.",
                    "Der Clip geht an litterbox.catbox.moe, einen kostenlosen Dienst, der nicht zu OpenGameBar gehört. Jeder mit dem Link kann ihn ansehen. Dort wird er nach 3 Tagen gelöscht, früher löschen kannst du ihn nicht.",
                ),
            };
            hint(ui, text);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled_ui(possible, |ui| {
                        primary(ui, if page.is_some() { tr("Save and open page", "Speichern und Seite öffnen") } else { tr("Upload and copy link", "Hochladen und Link kopieren") })
                    })
                    .inner
                    .clicked()
                {
                    save = Some(page.map_or(After::Link, After::Page));
                }
                if ui.button(tr("Cancel", "Abbrechen")).clicked() {
                    cut.ask = false;
                }
            });
        } else {
            ui.horizontal(|ui| {
                ui.add_enabled_ui(possible, |ui| {
                    if primary(ui, tr("Save clip", "Clip speichern")).clicked() {
                        save = Some(After::Nothing);
                    }
                    if ui
                        .button(tr("Save and copy", "Speichern und kopieren"))
                        .on_hover_text(tr("Then paste it into any chat", "Danach in einen beliebigen Chat einfügen"))
                        .clicked()
                    {
                        save = Some(After::Copy);
                    }
                    cut.ask = ui.button(tr("Share", "Teilen")).clicked();
                });
                leave |= back(ui);
                hint(ui, &format!("{} {}. {}", tr("Length", "Länge"), show_time(end - start), tr("The original stays as it is", "Das Original bleibt, wie es ist")));
            });
        }
        if let Some(after) = save {
            self.act(Job::Cut(open.item.clone(), [start, end], *size, after));
            leave = true;
        }
        if leave {
            open.cut = None;
        }
    }
}

/// Moves one end; the other one is never crossed.
fn set(cut: &mut Cut, side: usize, time: Duration, length: Duration) {
    cut.range[side] = if side == 0 { time.min(cut.range[1].saturating_sub(SHORTEST)) } else { time.clamp((cut.range[0] + SHORTEST).min(length), length) };
}

/// The whole video with a handle at each end of the clip
fn bar(ui: &mut Ui, cut: &mut Cut, length: Duration) {
    let p = colors(ui);
    let (outer, response) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click_and_drag());
    let rect = outer.shrink2(vec2(7.0, 6.0));
    let total = length.as_secs_f64().max(0.001);
    let x = |t: Duration| rect.left() + rect.width() * (t.as_secs_f64() / total) as f32;
    let id = response.id.with("side");
    if let Some(at) = response.interact_pointer_pos() {
        let started = response.drag_started() || response.clicked() || response.is_pointer_button_down_on() && !response.dragged();
        if started {
            let near = usize::from((at.x - x(cut.range[1])).abs() < (at.x - x(cut.range[0])).abs());
            ui.data_mut(|d| d.insert_temp(id, near));
        }
        let side = ui.data(|d| d.get_temp::<usize>(id)).unwrap_or(0);
        let time = f64::from(((at.x - rect.left()) / rect.width()).clamp(0.0, 1.0)) * total;
        set(cut, side, Duration::from_secs_f64(time), length);
    }
    let painter = ui.painter();
    painter.rect_filled(rect, 4.0, p.back);
    let (from, to) = (x(cut.range[0]), x(cut.range[1]));
    painter.rect_filled(Rect::from_x_y_ranges(from..=to, rect.y_range()), 0.0, p.accent.gamma_multiply(0.35));
    for at in [from, to] {
        painter.rect_filled(Rect::from_center_size(pos2(at, outer.center().y), vec2(8.0, 30.0)), 3.0, p.accent);
    }
    painter.text(rect.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, show_time(length), FontId::proportional(12.0), p.weak);
    response.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ends_of_a_clip_never_cross() {
        let s = Duration::from_secs;
        let mut cut = Cut { range: [s(2), s(8)], ..Cut::new() };
        set(&mut cut, 0, s(9), s(10));
        assert_eq!(cut.range, [s(8) - SHORTEST, s(8)]);
        set(&mut cut, 1, s(1), s(10));
        assert_eq!(cut.range, [s(8) - SHORTEST, s(8)]);
        set(&mut cut, 1, s(99), s(10));
        set(&mut cut, 0, s(0), s(10));
        assert_eq!(cut.range, [s(0), s(10)]);
    }

    #[test]
    fn small_pictures_keep_their_shape() {
        let wide = shrink(image::DynamicImage::new_rgb8(3440, 1440), 384, 216);
        assert_eq!(wide.resolution(), [384, 161]);
        assert_eq!(shrink(image::DynamicImage::new_rgb8(20, 10), 384, 216).resolution(), [20, 10]);
        let rect = fit(vec2(400.0, 100.0), Rect::from_min_size(Pos2::ZERO, vec2(200.0, 200.0)));
        assert_eq!((rect.width(), rect.height(), rect.center()), (200.0, 50.0, pos2(100.0, 100.0)));
    }
}
