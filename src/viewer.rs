//! Pictures and videos in a window of their own: look, play, cut and share.
use crate::engine::{Shared, State, lock};
use crate::gallery::{self, Item, Kind, SHORTEST, show_time};
use crate::gallery_ui::{After, Gallery, Job, date, filling, fit};
use crate::i18n::tr;
use crate::platform::{self, Player};
use crate::share::{self, Look};
use crate::widgets::*;
use eframe::egui::{
    self, Align, Color32, Frame, Key, Layout, Margin, Pos2, Rect, RichText, Sense, TextureHandle, Ui, Vec2, ViewportBuilder, ViewportCommand, ViewportId, pos2, vec2,
};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// Small pictures in the timeline
pub(crate) const CELLS: usize = 14;
const WHOLE: Rect = Rect { min: Pos2::ZERO, max: Pos2 { x: 1.0, y: 1.0 } };
/// How long a message or the controls over a full screen stay
const STAY: Duration = Duration::from_millis(2500);

pub(crate) enum Show {
    Loading,
    Ready(Player),
    Failed(String),
}

#[derive(Clone, Copy, PartialEq)]
enum Grip {
    Start,
    End,
    Head,
    /// an arrow to an end outside of the timeline; the click has done its work
    Arrow,
}

pub(crate) struct Cut {
    pub range: [Duration; 2],
    text: [Option<String>; 2],
    /// the user is told where the clip goes before it is sent
    pub ask: bool,
    /// the part of the video that the timeline shows, and since when
    view: [Duration; 2],
    moved: Instant,
    /// small pictures and the part of the video each stands for: first those of the whole video,
    /// then closer ones that lie on top
    cells: Vec<([Duration; 2], TextureHandle)>,
    /// the part that the small pictures belong to, and their number
    asked: Option<([Duration; 2], u32)>,
    grip: Option<Grip>,
    /// the moment that was shown last
    head: Duration,
}

impl Cut {
    pub fn new(length: Duration) -> Cut {
        let all = [Duration::ZERO, length];
        Cut { range: all, text: [None, None], ask: false, view: all, moved: Instant::now(), cells: Vec::new(), asked: None, grip: None, head: Duration::ZERO }
    }

    pub fn takes(&self, number: u32) -> bool {
        self.asked.is_some_and(|(_, n)| n == number)
    }

    /// Small picture number `i` of the part that was asked for last
    pub fn add(&mut self, i: usize, picture: TextureHandle) {
        let ([from, to], i) = (self.asked.map_or(self.view, |(view, _)| view), i as u32);
        let one = (to - from) / CELLS as u32;
        self.cells.push(([from + one * i, from + one * (i + 1)], picture));
        if self.cells.len() > 5 * CELLS {
            drop(self.cells.remove(CELLS));
        }
    }

    fn show(&mut self, view: [Duration; 2]) {
        if self.view != view {
            (self.view, self.moved) = (view, Instant::now());
        }
    }
}

pub(crate) struct Viewer {
    pub item: Item,
    /// Length, picture, and whether this computer can write H.265
    pub length: Option<Result<(Duration, Look, bool), String>>,
    pub show: Show,
    pub frame: Option<TextureHandle>,
    pub cut: Option<Cut>,
    pub note: Option<(String, Instant)>,
    /// the moment shown while nothing can play
    pub at: Duration,
    zoom: f32,
    shift: Vec2,
    full: bool,
    touched: Instant,
    /// it played before the user took hold of the bar
    resume: bool,
}

impl Viewer {
    pub fn new(item: Item, full: bool) -> Viewer {
        let (at, shift) = Default::default();
        Viewer { item, length: None, show: Show::Loading, frame: None, cut: None, note: None, at, zoom: 1.0, shift, full, touched: Instant::now(), resume: false }
    }

    fn position(&self) -> Duration {
        if let Show::Ready(player) = &self.show { player.position() } else { self.at }
    }

    fn length(&self) -> Duration {
        match (&self.length, &self.show) {
            (Some(Ok((length, ..))), _) => *length,
            (_, Show::Ready(player)) => player.length(),
            _ => Duration::ZERO,
        }
    }

    fn seek(&mut self, to: Duration) {
        // the very last moment has no picture
        self.at = to.min(self.length().saturating_sub(Duration::from_millis(50)));
        if let Show::Ready(player) = &mut self.show {
            player.seek(self.at);
        }
    }

    /// The user holds the bar: it stops and shows the moment under the pointer.
    fn drag(&mut self, to: Duration) {
        if let Show::Ready(player) = &mut self.show
            && player.playing()
        {
            player.pause();
            self.resume = true;
        }
        if self.at != to {
            self.seek(to);
            self.at = to;
        }
    }

    /// While cutting only the chosen part plays.
    fn toggle(&mut self) {
        let at = self.position();
        let end = self.length().saturating_sub(Duration::from_millis(120));
        let Show::Ready(player) = &mut self.show else { return };
        if player.playing() {
            return player.pause();
        }
        let part = self.cut.as_ref().map(|c| c.range).filter(|[start, stop]| at + Duration::from_millis(80) < *start || at + Duration::from_millis(120) >= *stop);
        if let Some([start, _]) = part {
            player.seek(start);
        } else if at >= end {
            player.seek(Duration::ZERO);
        }
        player.play();
    }

    /// Moves by single pictures or longer, and stops for that.
    fn step(&mut self, seconds: f64) {
        if let Show::Ready(player) = &mut self.show
            && self.cut.is_some()
        {
            player.pause();
        }
        self.seek(Duration::from_secs_f64((self.position().as_secs_f64() + seconds).max(0.0)));
    }

    fn picture_length(&self) -> f64 {
        if let Some(Ok((_, look, _))) = &self.length { 1.0 / f64::from(look.fps.max(1.0)) } else { 1.0 / 30.0 }
    }

    fn mark(&mut self, side: usize) {
        let (at, length) = (self.position(), self.length());
        if let Some(cut) = &mut self.cut {
            set(cut, side, at, length);
        }
    }
}

pub fn id() -> ViewportId {
    ViewportId::from_hash_of("viewer")
}

fn hold(gallery: &Mutex<Gallery>) -> MutexGuard<'_, Gallery> {
    gallery.lock().unwrap_or_else(|e| e.into_inner())
}

fn name(item: &Item) -> String {
    if item.game.is_empty() { date(item) } else { item.game.clone() }
}

/// Keeps the window there as long as something is open.
pub fn window(ctx: &egui::Context, gallery: &Arc<Mutex<Gallery>>, state: &State) {
    static ICON: OnceLock<Arc<egui::IconData>> = OnceLock::new();
    let title = match &hold(gallery).open {
        Some(open) if cfg!(not(feature = "shots")) => format!("{} – OpenGameBar", name(&open.item)),
        _ => return,
    };
    let icon = ICON.get_or_init(|| Arc::new(egui::IconData { rgba: platform::icon(), width: platform::ICON_SIZE as u32, height: platform::ICON_SIZE as u32 }));
    let builder = ViewportBuilder::default().with_title(title).with_inner_size([1180.0, 820.0]).with_min_inner_size([720.0, 520.0]).with_icon(icon.clone());
    let (gallery, state) = (gallery.clone(), state.clone());
    ctx.show_viewport_deferred(id(), builder, move |ui, _| {
        let mut s = lock(&state);
        let mut gallery = hold(&gallery);
        gallery.viewer(ui, &mut s);
        if gallery.open.is_none() {
            ui.ctx().request_repaint_of(ViewportId::ROOT);
        }
    });
}

impl Gallery {
    pub fn viewer(&mut self, ui: &mut Ui, s: &mut Shared) {
        // pictures look best on dark, whatever the app itself looks like
        ui.set_style(ui.ctx().style_of(egui::Theme::Dark));
        let ctx = ui.ctx().clone();
        self.receive(&ctx, s);
        let Some(mut open) = self.open.take() else { return };
        let mut leave = ctx.input(|i| i.viewport().close_requested());
        self.follow(&ctx, &mut open);
        let go = self.keys(&ctx, &mut open, &mut leave);
        let p = colors(ui);
        let bars = !open.full || open.cut.is_some();
        let mut step = None;
        let back = Frame::new().fill(p.back).inner_margin(Margin::symmetric(16, 10));
        if bars {
            egui::Panel::top("viewer title").show_separator_line(false).frame(back).show(ui, |ui| step = self.title(ui, &mut open));
            egui::Panel::bottom("viewer controls").show_separator_line(false).frame(back).show(ui, |ui| self.controls(ui, &mut open, &mut s.config));
        }
        let ground = if open.full { Color32::BLACK } else { p.back };
        egui::CentralPanel::default().frame(Frame::new().fill(ground).inner_margin(Margin::symmetric(if open.full { 0 } else { 16 }, 0))).show(ui, |ui| self.stage(ui, &mut open));
        if ctx.input(|i| i.pointer.delta() != Vec2::ZERO || i.pointer.any_down()) {
            open.touched = Instant::now();
        }
        if !bars && open.touched.elapsed() < STAY {
            egui::Area::new(egui::Id::unique("viewer over")).anchor(egui::Align2::CENTER_BOTTOM, vec2(0.0, 0.0)).show(&ctx, |ui| {
                back.fill(p.back.gamma_multiply(0.85)).show(ui, |ui| {
                    ui.set_width(ctx.content_rect().width() - 32.0);
                    self.controls(ui, &mut open, &mut s.config);
                });
            });
            ctx.request_repaint_after(STAY);
        }
        if leave {
            return;
        }
        let place = self.list.iter().position(|i| i.path == open.item.path);
        match step.or(go).and_then(|by| Some((by, place?.checked_add_signed(by)?))).filter(|(_, i)| *i < self.list.len()) {
            Some((by, next)) => {
                let full = open.full;
                drop(open);
                self.look(self.list[next].clone(), full);
                // and the one after it, so that it is there at once
                if let Some(after) = next.checked_add_signed(by).and_then(|i| self.list.get(i)).filter(|i| i.kind == Kind::Picture && !platform::only_online(&i.path)) {
                    self.fetch(&after.path.clone());
                }
                ctx.request_repaint();
            }
            None => self.open = Some(open),
        }
    }

    /// Takes over the newest picture of the video.
    fn follow(&mut self, ctx: &egui::Context, open: &mut Viewer) {
        let volume = self.volume;
        let Show::Ready(player) = &mut open.show else { return };
        if player.failed() {
            open.show = Show::Failed(
                tr("This video cannot be played here. Another program may be able to", "Dieses Video lässt sich hier nicht abspielen. Ein anderes Programm kann es vielleicht")
                    .into(),
            );
            return;
        }
        if let Some(picture) = player.picture() {
            match &mut open.frame {
                Some(texture) => texture.set(picture, egui::TextureOptions::LINEAR),
                None => {
                    player.volume(volume);
                    open.frame = Some(ctx.load_texture("video", picture, egui::TextureOptions::LINEAR));
                }
            }
        }
        if player.waiting() {
            ctx.request_repaint_after(Duration::from_millis(20));
        }
        if player.playing() {
            if let Some(cut) = &open.cut
                && player.position() >= cut.range[1]
            {
                player.pause();
                player.seek(cut.range[1].saturating_sub(Duration::from_millis(50)));
            }
            ctx.request_repaint_after(Duration::from_millis(33));
        }
    }

    fn keys(&mut self, ctx: &egui::Context, open: &mut Viewer, leave: &mut bool) -> Option<isize> {
        if ctx.egui_wants_keyboard_input() {
            return None;
        }
        let pressed = |key| ctx.input(|i| i.key_pressed(key));
        if pressed(Key::F) || pressed(Key::F11) {
            self.fill(ctx, open);
        }
        if pressed(Key::Escape) {
            if open.full {
                self.fill(ctx, open);
            } else if open.cut.is_some() {
                open.cut = None;
            } else {
                *leave = true;
            }
        }
        if open.item.kind != Kind::Picture {
            if pressed(Key::Space) {
                open.toggle();
            }
            let by = ctx.input(|i| steps(&i.events, if open.cut.is_some() { open.picture_length() } else { 5.0 }));
            if by != 0.0 {
                open.step(by);
            }
            for (key, side) in [(Key::I, 0), (Key::O, 1)] {
                if pressed(key) {
                    open.mark(side);
                }
            }
        }
        if open.cut.is_some() {
            return None;
        }
        let picture = open.item.kind == Kind::Picture;
        if pressed(Key::PageDown) || picture && pressed(Key::ArrowRight) {
            Some(1)
        } else if pressed(Key::PageUp) || picture && pressed(Key::ArrowLeft) {
            Some(-1)
        } else {
            None
        }
    }

    fn fill(&self, ctx: &egui::Context, open: &mut Viewer) {
        open.full = !open.full;
        open.touched = Instant::now();
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(open.full));
    }

    fn title(&mut self, ui: &mut Ui, open: &mut Viewer) -> Option<isize> {
        let mut go = None;
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let place = self.list.iter().position(|i| i.path == open.item.path);
                if open.cut.is_none() && self.list.len() > 1 {
                    for (step, icon, name) in [(1, Icon::Next, tr("Older", "Älter")), (-1, Icon::Previous, tr("Newer", "Neuer"))] {
                        let there = place.is_some_and(|i| i.checked_add_signed(step).is_some_and(|i| i < self.list.len()));
                        ui.add_enabled_ui(there, |ui| {
                            if icon_button(ui, icon, name, 30.0).clicked() {
                                go = Some(step);
                            }
                        });
                    }
                    if let Some(i) = place {
                        hint(ui, &format!("{} / {}", i + 1, self.list.len()));
                    }
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(egui::Label::new(bold(name(&open.item), 16.0)).truncate());
                    if !open.item.game.is_empty() {
                        hint(ui, &date(&open.item));
                    }
                });
            });
        });
        go
    }

    /// The picture or the video itself
    fn stage(&mut self, ui: &mut Ui, open: &mut Viewer) {
        let p = colors(ui);
        let video = open.item.kind != Kind::Picture;
        let (area, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let small = self.small.get(&open.item.path).and_then(|(t, _)| t.as_ref());
        let large = self.large.iter().find(|(p, _)| *p == open.item.path).and_then(|(_, t)| t.as_ref());
        let texture = open.frame.as_ref().or(large).or(small);
        let shape = match (&open.length, texture) {
            (Some(Ok((_, look, _))), _) => vec2(look.width as f32, look.height as f32),
            (_, Some(t)) => t.resolution_vec2(),
            _ => vec2(16.0, 9.0),
        };
        let whole = fit(shape, area);
        if !video {
            // the wheel enlarges what is under the pointer
            let (wheel, closer) = if response.hovered() { ui.input(|i| (i.smooth_scroll_delta().y, i.zoom_delta())) } else { (0.0, 1.0) };
            let before = open.zoom;
            open.zoom = (open.zoom * closer * (wheel / 300.0).exp()).clamp(1.0, 12.0);
            if let Some(at) = ui.input(|i| i.pointer.hover_pos()).filter(|_| open.zoom != before) {
                let from = at - area.center() - open.shift;
                open.shift -= from * (open.zoom / before - 1.0);
            }
            open.shift += response.drag_delta();
            let room = ((whole.size() * open.zoom - area.size()) / 2.0).max(Vec2::ZERO);
            open.shift = open.shift.clamp(-room, room);
        }
        let rect = Rect::from_center_size(area.center() + open.shift, whole.size() * open.zoom);
        let painter = ui.painter().with_clip_rect(area);
        match texture {
            Some(texture) => drop(painter.image(texture.id(), rect, WHOLE, Color32::WHITE)),
            None => drop(painter.rect_filled(rect, 4.0, p.surface)),
        }
        let playing = matches!(&open.show, Show::Ready(player) if player.playing());
        if video {
            match &open.show {
                Show::Loading if self.real() => egui::Spinner::new().paint_at(ui, Rect::from_center_size(area.center(), vec2(32.0, 32.0))),
                Show::Failed(why) => {
                    let text = painter.layout(why.clone(), egui::FontId::proportional(15.0), Color32::WHITE, area.width() - 60.0);
                    let place = egui::Align2::CENTER_CENTER.anchor_size(area.center(), text.size());
                    painter.rect_filled(place.expand(12.0), 6.0, Color32::from_black_alpha(190));
                    painter.galley(place.min, text, Color32::WHITE);
                }
                _ if !playing => {
                    painter.circle_filled(area.center(), 32.0, Color32::from_black_alpha(150));
                    Icon::Play.paint(&painter, Rect::from_center_size(area.center(), vec2(36.0, 36.0)), Color32::WHITE);
                }
                _ => {}
            }
        }
        let twice = response.double_clicked();
        if twice && !video && !open.full && open.zoom == 1.0 {
            let real = shape.x / ui.ctx().pixels_per_point() / whole.width();
            open.zoom = real.clamp(2.0, 12.0);
            if let Some(at) = response.interact_pointer_pos() {
                open.shift = -(at - area.center()) * (open.zoom - 1.0);
            }
        } else if twice && !video && open.zoom > 1.0 {
            (open.zoom, open.shift) = (1.0, Vec2::ZERO);
        } else if twice {
            let ctx = ui.ctx().clone();
            open.toggle(); // takes back what the first click did
            self.fill(&ctx, open);
        } else if response.clicked() && video {
            open.toggle();
        }
        let label = if video { tr("Play or pause", "Abspielen oder anhalten") } else { tr("Picture", "Bild") };
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, label));
        if let Some((text, _)) = open.note.as_ref().filter(|(_, since)| since.elapsed() < STAY * 2) {
            let text = painter.layout(text.clone(), egui::FontId::proportional(14.0), p.text, area.width() - 60.0);
            let place = egui::Align2::CENTER_BOTTOM.anchor_size(area.center_bottom() - vec2(0.0, 22.0), text.size());
            painter.rect_filled(place.expand2(vec2(14.0, 9.0)), 6.0, p.raised);
            painter.galley(place.min, text, p.text);
            ui.ctx().request_repaint_after(STAY);
        }
    }

    fn controls(&mut self, ui: &mut Ui, open: &mut Viewer, config: &mut crate::config::Config) {
        ui.spacing_mut().item_spacing.y = 8.0;
        if open.cut.is_some() {
            return self.cutting(ui, open, config);
        }
        let video = open.item.kind != Kind::Picture;
        if video {
            let length = open.length();
            match scrubber(ui, open.position(), length) {
                Some(to) => open.drag(to),
                None if std::mem::take(&mut open.resume) => open.toggle(),
                None => {}
            }
        }
        ui.horizontal(|ui| {
            if video {
                self.transport(ui, open);
                ui.add_space(8.0);
                let ready = matches!(open.length, Some(Ok(_)));
                if ui.add_enabled_ui(ready, |ui| primary(ui, tr("Cut and share", "Zuschneiden und teilen"))).inner.clicked() {
                    open.cut = Some(Cut::new(open.length()));
                    if let Show::Ready(player) = &mut open.show {
                        player.pause();
                    }
                }
            }
            if ui.button(tr("Copy", "Kopieren")).clicked() {
                self.act(if video { Job::CopyFile(open.item.clone()) } else { Job::CopyPicture(open.item.path.clone()) });
            }
            ui.menu_button(tr("More", "Mehr"), |ui| {
                if ui.button(tr("Show in folder", "Im Ordner zeigen")).clicked() {
                    platform::show_in_folder(&open.item.path);
                }
                if open.item.kind == Kind::SteamClip && ui.button(tr("Save as MP4", "Als MP4 speichern")).clicked() {
                    self.act(Job::SaveCopy(open.item.clone()));
                }
                if ui.button(tr("Open in another program", "In anderem Programm öffnen")).clicked() {
                    if let Show::Ready(player) = &mut open.show {
                        player.pause();
                    }
                    self.act(Job::Open(open.item.clone()));
                }
            });
            if self.busy > 0 {
                ui.spinner();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, Icon::Full, tr("Full screen (F)", "Vollbild (F)"), 30.0).clicked() {
                    let ctx = ui.ctx().clone();
                    self.fill(&ctx, open);
                }
                if video {
                    self.loudness(ui, open);
                }
            });
        });
    }

    fn transport(&mut self, ui: &mut Ui, open: &mut Viewer) {
        let playing = matches!(&open.show, Show::Ready(player) if player.playing());
        let (icon, name) = if playing { (Icon::Pause, tr("Pause", "Anhalten")) } else { (Icon::Play, tr("Play", "Abspielen")) };
        ui.add_enabled_ui(matches!(open.show, Show::Ready(_)) || !self.real(), |ui| {
            if icon_button(ui, icon, name, 34.0).clicked() {
                open.toggle();
            }
        });
        let text = format!("{} / {}", show_time(open.position()), show_time(open.length()));
        ui.add_sized([120.0, 20.0], egui::Label::new(RichText::new(text).monospace().size(13.0)));
    }

    fn loudness(&mut self, ui: &mut Ui, open: &mut Viewer) {
        ui.spacing_mut().slider_width = 90.0;
        let changed = ui.add(egui::Slider::new(&mut self.volume, 0.0..=1.0).show_value(false)).on_hover_text(tr("Volume", "Lautstärke")).changed();
        let (icon, name) = if self.volume > 0.0 { (Icon::Sound, tr("Mute", "Stumm schalten")) } else { (Icon::Silent, tr("Sound on", "Ton an")) };
        let toggled = icon_button(ui, icon, name, 30.0).clicked();
        if toggled {
            self.volume = if self.volume > 0.0 { 0.0 } else { 0.7 };
        }
        if let Show::Ready(player) = &mut open.show
            && (changed || toggled)
        {
            player.volume(self.volume);
        }
    }

    fn cutting(&mut self, ui: &mut Ui, open: &mut Viewer, config: &mut crate::config::Config) {
        let p = colors(ui);
        let Some(Ok((length, look, hevc))) = open.length.clone() else { return };
        let head = open.position();
        let Some(cut) = &mut open.cut else { return };
        self.fill_cells(ui.ctx(), &open.item, cut);
        // the line stays in sight while it plays or moves by keys, unless the user looks somewhere else
        if cut.head != head && cut.grip.is_none() && (cut.view[0]..=cut.view[1]).contains(&cut.head) {
            cut.show(following(cut.view, head, length));
        }
        cut.head = head;
        let to = timeline(ui, cut, head, length);
        overview(ui, cut, head, length);
        if let Some(to) = to {
            open.drag(to);
            open.resume = false;
        }
        ui.horizontal(|ui| {
            self.transport(ui, open);
            for side in 0..2 {
                ui.add_space(10.0);
                let (name, tip) = [
                    (tr("Start here", "Hier anfangen"), tr("The clip starts at the moment you see (I)", "Der Clip beginnt bei dem Moment, den du siehst (I)")),
                    (tr("End here", "Hier enden"), tr("The clip ends at the moment you see (O)", "Der Clip endet bei dem Moment, den du siehst (O)")),
                ][side];
                if ui.button(name).on_hover_text(tip).clicked() {
                    open.mark(side);
                }
                let Some(cut) = &mut open.cut else { return };
                let mut text = cut.text[side].clone().unwrap_or_else(|| show_time(cut.range[side]));
                let field = ui.add(egui::TextEdit::singleline(&mut text).desired_width(64.0).background_color(p.surface));
                let label = [tr("Start", "Anfang"), tr("End", "Ende")][side];
                field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, label));
                if field.has_focus() {
                    cut.text[side] = Some(text);
                } else if let Some(time) = cut.text[side].take().and_then(|t| gallery::parse_time(&t)) {
                    set(cut, side, time, length);
                    let to = cut.range[side];
                    open.seek(to);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.loudness(ui, open));
        });
        let Some(cut) = &mut open.cut else { return };
        let [start, end] = cut.range;
        let new = hevc && config.clip_hevc;
        let shape = (config.clip_size > 0).then(|| share::shape(look, end - start, config.clip_size, new));
        ui.horizontal(|ui| {
            ui.label(tr("Size", "Größe"));
            let size = &mut config.clip_size;
            choice(ui, size, &[(0, tr("Best quality", "Beste Qualität")), (10, "10 MB"), (20, "20 MB"), (50, "50 MB")]);
            if *size > 0 {
                let own = ui.add(egui::DragValue::new(size).range(2..=2000).suffix(" MB"));
                own.widget_info(|| egui::WidgetInfo::labeled(egui::Role::SpinButton, true, tr("Size", "Größe")));
            }
            if hevc {
                ui.add_space(8.0);
                ui.label(tr("Format", "Format"));
                choice(ui, &mut config.clip_hevc, &[(false, "H.264"), (true, "H.265")]);
            }
            match &shape {
                Some(Err(e)) => drop(ui.label(RichText::new(e).small().color(p.warning))),
                Some(Ok(s)) => hint(ui, &format!("{} × {}, {:.0} fps", s.look.width, s.look.height, s.look.fps)),
                None => {}
            }
        });
        if new {
            hint(
                ui,
                tr(
                    "H.265 looks better at the same size, but some browsers and older devices cannot play it.",
                    "H.265 sieht bei gleicher Größe besser aus, aber manche Browser und ältere Geräte können es nicht abspielen.",
                ),
            );
        }
        let possible = !matches!(shape, Some(Err(_)));
        let (mut leave, mut save) = (false, None);
        if cut.ask {
            save = sharing(ui, cut, config, possible);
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
                leave = ui.button(tr("Back", "Zurück")).clicked();
                if self.busy > 0 {
                    ui.spinner();
                }
                hint(ui, &format!("{} {}. {}", tr("Length", "Länge"), show_time(end - start), tr("The original stays as it is", "Das Original bleibt, wie es ist")));
            });
        }
        if let Some(after) = save {
            open.note = Some((tr("The clip is being written …", "Der Clip wird geschrieben …").into(), Instant::now()));
            self.act(Job::Cut(open.item.clone(), [start, end], config.clip_size, new, after));
            leave = true;
        }
        if leave {
            open.cut = None;
        }
    }

    /// Asks for new small pictures once the timeline has come to rest.
    fn fill_cells(&mut self, ctx: &egui::Context, item: &Item, cut: &mut Cut) {
        if !self.real() || cut.asked.is_some_and(|(view, _)| view == cut.view) {
            return;
        }
        let rest = Duration::from_millis(250);
        if cut.asked.is_some() && cut.moved.elapsed() < rest {
            return ctx.request_repaint_after(rest);
        }
        self.strip += 1;
        cut.asked = Some((cut.view, self.strip));
        let [from, to] = cut.view;
        let times = (0..CELLS as u32).map(|i| from + (to - from) * (2 * i + 1) / (2 * CELLS as u32)).collect();
        self.send(Job::Strip(item.clone(), times, self.strip));
    }
}

/// The user learns where the clip goes before it is sent.
fn sharing(ui: &mut Ui, cut: &mut Cut, config: &mut crate::config::Config, possible: bool) -> Option<After> {
    let mut save = None;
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
        let name = if page.is_some() { tr("Save and open page", "Speichern und Seite öffnen") } else { tr("Upload and copy link", "Hochladen und Link kopieren") };
        if ui.add_enabled_ui(possible, |ui| primary(ui, name)).inner.clicked() {
            save = Some(page.map_or(After::Link, After::Page));
        }
        if ui.button(tr("Cancel", "Abbrechen")).clicked() {
            cut.ask = false;
        }
    });
    save
}

/// How many seconds the arrow keys go: `one` each, or a second with Shift. A quick finger presses more
/// than once between two pictures, and may have let go of Shift already.
fn steps(events: &[egui::Event], one: f64) -> f64 {
    let step = |event: &egui::Event| match event {
        egui::Event::Key { key: key @ (Key::ArrowLeft | Key::ArrowRight), pressed: true, modifiers, .. } => {
            let by = if modifiers.shift { 1.0 } else { one };
            if *key == Key::ArrowLeft { -by } else { by }
        }
        _ => 0.0,
    };
    events.iter().map(step).sum()
}

/// Moves one end; the other one is never crossed.
fn set(cut: &mut Cut, side: usize, time: Duration, length: Duration) {
    cut.range[side] = if side == 0 { time.min(cut.range[1].saturating_sub(SHORTEST)) } else { time.clamp((cut.range[0] + SHORTEST).min(length), length) };
}

/// Shows less or more of the video; `at` stays where it is on the screen.
fn zoomed(view: [Duration; 2], at: Duration, by: f64, length: Duration) -> [Duration; 2] {
    let [from, to] = view.map(|t| t.as_secs_f64());
    let (at, length) = (at.as_secs_f64(), length.as_secs_f64());
    let wide = ((to - from) * by).clamp(2f64.min(length), length);
    let share = if to > from { (at - from) / (to - from) } else { 0.5 };
    let from = (at - share * wide).clamp(0.0, length - wide);
    // nobody hits the very edge with the pointer
    let near = wide * 0.02;
    let from = if from < near {
        0.0
    } else if from + wide > length - near {
        length - wide
    } else {
        from
    };
    [from, from + wide].map(Duration::from_secs_f64)
}

/// Goes `by` seconds further, but not beyond the video.
fn moved(view: [Duration; 2], by: f64, length: Duration) -> [Duration; 2] {
    let [from, to] = view.map(|t| t.as_secs_f64());
    let from = (from + by).clamp(0.0, (length.as_secs_f64() - (to - from)).max(0.0));
    let from = Duration::from_secs_f64(from);
    [from, (from + (view[1] - view[0])).min(length)]
}

/// Goes to where `at` lies in the middle.
fn centered(view: [Duration; 2], at: Duration, length: Duration) -> [Duration; 2] {
    moved(view, at.as_secs_f64() - (view[0].as_secs_f64() + view[1].as_secs_f64()) / 2.0, length)
}

/// Turns the page if `at` is no longer in sight.
fn following(view: [Duration; 2], at: Duration, length: Duration) -> [Duration; 2] {
    let wide = (view[1] - view[0]).as_secs_f64();
    if at < view[0] {
        moved(view, at.as_secs_f64() - view[0].as_secs_f64() - wide * 0.9, length)
    } else if at > view[1] {
        moved(view, at.as_secs_f64() - view[0].as_secs_f64() - wide * 0.1, length)
    } else {
        view
    }
}

/// The whole video as a bar with the part that the timeline shows, and buttons to see more or less of it
fn overview(ui: &mut Ui, cut: &mut Cut, head: Duration, length: Duration) {
    let p = colors(ui);
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 28.0), Layout::right_to_left(Align::Center), |ui| {
        let whole = cut.view == [Duration::ZERO, length];
        let middle = if (cut.view[0]..=cut.view[1]).contains(&head) { head } else { (cut.view[0] + cut.view[1]) / 2 };
        if ui.add_enabled(!whole, egui::Button::new(tr("Show all", "Alles zeigen"))).clicked() {
            cut.show([Duration::ZERO, length]);
        }
        let closest = cut.view[1] - cut.view[0] <= Duration::from_millis(2001).min(length);
        for (icon, name, by, possible) in [(Icon::Closer, tr("Zoom in", "Vergrößern"), 0.5, !closest), (Icon::Further, tr("Zoom out", "Verkleinern"), 2.0, !whole)] {
            if ui.add_enabled_ui(possible, |ui| icon_button(ui, icon, name, 28.0)).inner.clicked() {
                cut.show(zoomed(cut.view, middle, by, length));
            }
        }
        let (outer, response) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::click_and_drag());
        let bar = Rect::from_center_size(outer.center(), vec2(outer.width() - 24.0, 8.0));
        let total = length.as_secs_f64().max(0.001);
        let x = |t: Duration| bar.left() + bar.width() * (t.as_secs_f64() / total) as f32;
        if let Some(at) = response.interact_pointer_pos().filter(|_| response.is_pointer_button_down_on()) {
            let there = Duration::from_secs_f64(f64::from(((at.x - bar.left()) / bar.width()).clamp(0.0, 1.0)) * total);
            // a click beside the visible part goes there, everything else pushes it
            if ui.input(|i| i.pointer.any_pressed()) && !(cut.view[0]..=cut.view[1]).contains(&there) {
                cut.show(centered(cut.view, there, length));
            }
            cut.show(moved(cut.view, f64::from(response.drag_delta().x / bar.width()) * total, length));
        }
        let painter = ui.painter();
        painter.rect_filled(bar, 3.0, p.raised);
        painter.rect_filled(Rect::from_x_y_ranges(x(cut.range[0])..=x(cut.range[1]).max(x(cut.range[0]) + 2.0), bar.y_range()), 3.0, p.accent.gamma_multiply(0.75));
        painter.vline(x(head), bar.y_range(), egui::Stroke::new(2.0, Color32::WHITE));
        let mut seen = Rect::from_x_y_ranges(x(cut.view[0])..=x(cut.view[1]), outer.y_range()).shrink2(vec2(0.0, 1.0));
        if seen.width() < 10.0 {
            seen = Rect::from_center_size(seen.center(), vec2(10.0, seen.height()));
        }
        if !whole {
            let bright = response.hovered() || response.dragged();
            painter.rect(
                seen,
                4.0,
                Color32::from_white_alpha(if bright { 45 } else { 25 }),
                egui::Stroke::new(1.5, if bright { p.text } else { p.weak }),
                egui::StrokeKind::Inside,
            );
        }
        response.widget_info(|| egui::WidgetInfo::slider(true, cut.view[0].as_secs_f64(), tr("Visible part of the video", "Sichtbarer Teil des Videos")));
        if !whole {
            response.on_hover_cursor(egui::CursorIcon::Grab);
        }
    });
}

/// Where the user is in the video. Returns where they want to go.
fn scrubber(ui: &mut Ui, at: Duration, length: Duration) -> Option<Duration> {
    let p = colors(ui);
    let (outer, response) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::click_and_drag());
    let total = length.as_secs_f64().max(0.001);
    let rect = Rect::from_center_size(outer.center(), vec2(outer.width() - 12.0, if response.hovered() || response.dragged() { 6.0 } else { 4.0 }));
    let x = rect.left() + rect.width() * (at.as_secs_f64() / total).min(1.0) as f32;
    ui.painter().rect_filled(rect, 3.0, p.raised);
    ui.painter().rect_filled(rect.with_max_x(x), 3.0, p.accent);
    ui.painter().circle_filled(pos2(x, rect.center().y), 6.0, p.accent);
    response.widget_info(|| egui::WidgetInfo::slider(true, at.as_secs_f64(), tr("Place in the video", "Stelle im Video")));
    let to = response.interact_pointer_pos().filter(|_| response.is_pointer_button_down_on() || response.clicked());
    response.on_hover_cursor(egui::CursorIcon::PointingHand);
    to.map(|to| Duration::from_secs_f64(f64::from(((to.x - rect.left()) / rect.width()).clamp(0.0, 1.0)) * total))
}

/// The nearest end of the clip that lies before (0) or after (1) the visible part, if there is one
fn arrow(cut: &Cut, side: usize) -> Option<Duration> {
    let [start, end] = cut.range;
    // the handle of an end right at the edge is still there
    let a_bit = (cut.view[1] - cut.view[0]) / 500;
    if side == 0 { [end, start].into_iter().find(|t| *t + a_bit < cut.view[0]) } else { [start, end].into_iter().find(|t| *t > cut.view[1] + a_bit) }
}

/// The video as a strip of pictures with a handle at each end of the clip. Returns the moment to show.
fn timeline(ui: &mut Ui, cut: &mut Cut, head: Duration, length: Duration) -> Option<Duration> {
    const EDGE: f32 = 12.0;
    let p = colors(ui);
    let (outer, response) = ui.allocate_exact_size(vec2(ui.available_width(), 74.0), Sense::click_and_drag());
    let rect = Rect::from_min_max(outer.min + vec2(EDGE, 0.0), outer.max - vec2(EDGE, 16.0));
    // the wheel moves along the video, with Ctrl it shows less or more of it
    if let Some(at) = response.hover_pos() {
        let (wheel, closer) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta()));
        let [from, to] = cut.view.map(|t| t.as_secs_f64());
        if closer != 1.0 {
            let under = from + f64::from((at.x - rect.left()) / rect.width()).clamp(0.0, 1.0) * (to - from);
            cut.show(zoomed(cut.view, Duration::from_secs_f64(under.max(0.0)), 1.0 / f64::from(closer), length));
        } else if wheel != Vec2::ZERO {
            cut.show(moved(cut.view, f64::from(-2.0 * (wheel.x + wheel.y) / rect.width()) * (to - from), length));
        }
    }
    let [from, to] = cut.view.map(|t| t.as_secs_f64());
    let wide = (to - from).max(0.001);
    let x = |t: Duration| rect.left() + rect.width() * ((t.as_secs_f64() - from) / wide) as f32;
    let mut show = None;
    if let Some(at) = response.interact_pointer_pos().filter(|_| response.is_pointer_button_down_on() || response.dragged()) {
        // where the button went down: a quick hand is already further
        let at_first = ui.input(|i| i.pointer.press_origin()).unwrap_or(at);
        let grip = cut.grip.unwrap_or_else(|| {
            let (start, end) = (x(cut.range[0]), x(cut.range[1]));
            // the handles lie outside of the chosen part, so both can be grabbed however short it is
            if arrow(cut, 0).is_some() && at_first.x < rect.left() || arrow(cut, 1).is_some() && at_first.x > rect.right() {
                Grip::Arrow
            } else if (start - EDGE - 4.0..start + 4.0).contains(&at_first.x) {
                Grip::Start
            } else if (end - 4.0..end + EDGE + 4.0).contains(&at_first.x) {
                Grip::End
            } else {
                Grip::Head
            }
        });
        if grip == Grip::Arrow
            && cut.grip.is_none()
            && let Some(there) = arrow(cut, usize::from(at_first.x > rect.right()))
        {
            cut.show(centered(cut.view, there, length));
        }
        cut.grip = Some(grip);
        // held beyond the edge, the video moves along
        let beyond = if at.x < rect.left() { at.x - rect.left() + EDGE + 2.0 } else { at.x - rect.right() - EDGE - 2.0 };
        if grip != Grip::Arrow && (at.x < rect.left() && beyond < 0.0 || at.x > rect.right() && beyond > 0.0) {
            let speed = f64::from((beyond / 40.0).clamp(-1.5, 1.5)) + f64::from(beyond.signum()) * 0.2;
            cut.show(moved(cut.view, speed * wide * f64::from(ui.input(|i| i.stable_dt).min(0.1)), length));
            ui.ctx().request_repaint();
        }
        let time = Duration::from_secs_f64((from + f64::from((at.x - rect.left()) / rect.width()).clamp(0.0, 1.0) * wide).max(0.0));
        match grip {
            Grip::Arrow => {}
            Grip::Head => show = Some(time),
            Grip::Start | Grip::End => {
                let side = usize::from(grip == Grip::End);
                set(cut, side, time, length);
                show = Some(cut.range[side]);
            }
        }
    } else {
        cut.grip = None;
    }
    let painter = ui.painter().with_clip_rect(outer);
    painter.rect_filled(rect, 4.0, p.surface);
    let inner = painter.with_clip_rect(rect);
    for ([start, end], texture) in &cut.cells {
        let place = Rect::from_x_y_ranges(x(*start)..=x(*end), rect.y_range());
        if place.intersects(rect) {
            inner.image(texture.id(), place, filling(texture, place), Color32::WHITE);
        }
    }
    let (start, end) = (x(cut.range[0]), x(cut.range[1]));
    for dark in [rect.with_max_x(start.clamp(rect.left(), rect.right())), rect.with_min_x(end.clamp(rect.left(), rect.right()))] {
        inner.rect_filled(dark, 0.0, Color32::from_black_alpha(170));
    }
    for y in [rect.top() + 1.5, rect.bottom() - 1.5] {
        inner.hline(start..=end, y, egui::Stroke::new(3.0, p.accent));
    }
    for (side, at) in [(0, start), (1, end)] {
        if !(rect.left() - 1.0..=rect.right() + 1.0).contains(&at) {
            continue;
        }
        let handle = if side == 0 { Rect::from_x_y_ranges(at - EDGE..=at, rect.y_range()) } else { Rect::from_x_y_ranges(at..=at + EDGE, rect.y_range()) };
        painter.rect_filled(handle, 3.0, p.accent);
        painter.vline(handle.center().x, rect.center().y - 9.0..=rect.center().y + 9.0, egui::Stroke::new(2.0, p.back));
    }
    // an end that is out of sight: where it is
    for side in 0..2 {
        if arrow(cut, side).is_some() {
            let (edge, tip) = if side == 0 { (rect.left() - 2.0, -8.0) } else { (rect.right() + 2.0, 8.0) };
            let y = rect.center().y;
            painter.add(egui::Shape::convex_polygon(vec![pos2(edge, y - 9.0), pos2(edge + tip, y), pos2(edge, y + 9.0)], p.accent, egui::Stroke::NONE));
        }
    }
    let line = x(head);
    if rect.x_range().contains(line) {
        painter.vline(line, rect.y_range(), egui::Stroke::new(4.0, Color32::from_black_alpha(150)));
        painter.vline(line, rect.y_range(), egui::Stroke::new(2.0, Color32::WHITE));
    }
    let small = egui::FontId::proportional(11.5);
    let below = rect.bottom() + 2.0;
    let help = if cut.view == [Duration::ZERO, length] {
        tr("Drag the ends. Ctrl + mouse wheel zooms in", "Zieh an den Enden. Strg + Mausrad vergrößert")
    } else {
        tr("The mouse wheel moves, with Ctrl it zooms", "Das Mausrad verschiebt, mit Strg vergrößert es")
    };
    painter.text(pos2(rect.left(), below), egui::Align2::LEFT_TOP, show_time(cut.view[0]), small.clone(), p.weak);
    painter.text(pos2(rect.right(), below), egui::Align2::RIGHT_TOP, show_time(cut.view[1]), small.clone(), p.weak);
    painter.text(pos2(rect.center().x, below), egui::Align2::CENTER_TOP, help, small, p.weak);
    let near = response.hover_pos().is_some_and(|at| (start - EDGE..start + 4.0).contains(&at.x) || (end - 4.0..end + EDGE).contains(&at.x));
    response.widget_info(|| egui::WidgetInfo::slider(true, head.as_secs_f64(), tr("Place in the video", "Stelle im Video")));
    response.on_hover_cursor(if near || matches!(cut.grip, Some(Grip::Start | Grip::End)) { egui::CursorIcon::ResizeHorizontal } else { egui::CursorIcon::PointingHand });
    show
}

/// What belongs to this path and is still wanted
pub(crate) fn of<'a>(open: &'a mut Option<Viewer>, path: &PathBuf) -> Option<&'a mut Viewer> {
    open.as_mut().filter(|o| o.item.path == *path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ends_of_a_clip_never_cross() {
        let s = Duration::from_secs;
        let mut cut = Cut { range: [s(2), s(8)], ..Cut::new(s(10)) };
        set(&mut cut, 0, s(9), s(10));
        assert_eq!(cut.range, [s(8) - SHORTEST, s(8)]);
        set(&mut cut, 1, s(1), s(10));
        assert_eq!(cut.range, [s(8) - SHORTEST, s(8)]);
        set(&mut cut, 1, s(99), s(10));
        set(&mut cut, 0, s(0), s(10));
        assert_eq!(cut.range, [s(0), s(10)]);
    }

    #[test]
    fn zooming_keeps_the_place_and_stays_inside() {
        let s = Duration::from_secs;
        assert_eq!(zoomed([s(0), s(100)], s(50), 0.5, s(100)), [s(25), s(75)]);
        assert_eq!(zoomed([s(0), s(100)], s(0), 0.5, s(100)), [s(0), s(50)]);
        assert_eq!(zoomed([s(25), s(75)], s(50), 10.0, s(100)), [s(0), s(100)], "never more than there is");
        assert_eq!(zoomed([s(0), s(100)], Duration::from_millis(200), 0.5, s(100)), [s(0), s(50)], "the beginning stays in sight");
        assert_eq!(zoomed([s(80), s(100)], s(100), 2.0, s(100)), [s(60), s(100)]);
        let close = zoomed([s(0), s(100)], s(30), 0.0001, s(100));
        assert!(((close[1] - close[0]).as_secs_f64() - 2.0).abs() < 1e-6 && close[0] < s(30) && close[1] > s(30));
        assert_eq!(zoomed([s(0), s(1)], s(0), 0.1, s(1)), [s(0), s(1)], "shorter than the smallest part");
    }

    #[test]
    fn quick_arrow_keys_all_count() {
        let key = |key, shift, pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers { shift, ..Default::default() } };
        assert_eq!(steps(&[key(Key::ArrowRight, true, true), key(Key::ArrowRight, false, false)], 0.25), 1.0, "Shift is up again");
        assert_eq!(steps(&[key(Key::ArrowRight, false, true), key(Key::ArrowRight, false, true), key(Key::ArrowLeft, true, true)], 0.25), -0.5);
        assert_eq!(steps(&[key(Key::Space, false, true)], 5.0), 0.0);
    }

    #[test]
    fn moving_along_stops_at_the_ends() {
        let s = Duration::from_secs;
        assert_eq!(moved([s(10), s(20)], 5.0, s(100)), [s(15), s(25)]);
        assert_eq!(moved([s(10), s(20)], -50.0, s(100)), [s(0), s(10)]);
        assert_eq!(moved([s(10), s(20)], 500.0, s(100)), [s(90), s(100)]);
        assert_eq!(moved([s(0), s(100)], 5.0, s(100)), [s(0), s(100)], "there is nothing more to see");
        assert_eq!(centered([s(0), s(10)], s(50), s(100)), [s(45), s(55)]);
    }

    #[test]
    fn the_line_never_leaves_the_visible_part() {
        let s = Duration::from_secs;
        assert_eq!(following([s(10), s(20)], s(15), s(100)), [s(10), s(20)]);
        assert_eq!(following([s(10), s(20)], s(21), s(100)), [s(20), s(30)]);
        assert_eq!(following([s(10), s(20)], s(5), s(100)), [s(0), s(10)]);
        assert_eq!(following([s(10), s(20)], s(100), s(100)), [s(90), s(100)]);
    }

    #[test]
    fn an_end_out_of_sight_is_pointed_at() {
        let s = Duration::from_secs;
        let at = |view: [u64; 2], range: [u64; 2]| {
            let cut = Cut { range: range.map(s), view: view.map(s), ..Cut::new(s(100)) };
            [0, 1].map(|side| arrow(&cut, side).map(|t| t.as_secs()))
        };
        assert_eq!(at([0, 100], [0, 100]), [None, None]);
        assert_eq!(at([40, 60], [0, 100]), [Some(0), Some(100)]);
        assert_eq!(at([40, 60], [45, 100]), [None, Some(100)]);
        assert_eq!(at([40, 60], [10, 20]), [Some(20), None], "the nearer one");
        assert_eq!(at([40, 60], [70, 80]), [None, Some(70)]);
    }
}
