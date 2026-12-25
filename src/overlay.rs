//! Die Anzeige ueber dem Spiel: normale, durchklickbare Fenster. Nichts wird ins Spiel eingeschleust.
use crate::config::{Config, Part, Show, app_label};
use crate::engine::{AppVolume, Live, State, Track, lock};
use crate::i18n::tr;
use crate::platform::{self, Usage};
use crate::teamspeak::{Link, Status};
use crate::voice::Grade;
use crate::widgets::{DARK, bold};
use eframe::egui::{
    self, Align, Color32, CornerRadius, Frame, Layout, Margin, Mesh, Pos2, Rect, RichText, Stroke, Ui, Vec2, ViewportBuilder, ViewportCommand, ViewportId, pos2, vec2,
};
use std::time::{Duration, Instant};

const WIDTH: f32 = 280.0;
const HEIGHT: f32 = 460.0;
pub const PREVIEW: Duration = Duration::from_secs(9);

enum Row {
    /// Farbe des Balkens, Titel, Zusatz
    Text(Color32, String, String),
    Volume(AppVolume),
    Usage(Usage),
}

pub struct Content(Vec<Row>);

fn recent<T: Clone>(event: &Option<(T, Instant)>, millis: u64) -> Option<T> {
    event.as_ref().filter(|(_, t)| t.elapsed() < Duration::from_millis(millis)).map(|(v, _)| v.clone())
}

fn teamspeak(link: &Link, always: bool) -> Option<Row> {
    let Link::Online(s) = link else {
        return (always && *link == Link::NoServer).then(|| Row::Text(DARK.weak, "TeamSpeak".into(), tr("Not connected to a server", "Mit keinem Server verbunden").into()));
    };
    let title = match (s.sound_muted, s.mic_muted) {
        (true, _) => tr("TeamSpeak: sound off", "TeamSpeak: Ton aus"),
        (_, true) => tr("TeamSpeak: mic off", "TeamSpeak: Mikro aus"),
        _ => "TeamSpeak",
    };
    let muted = s.mic_muted || s.sound_muted;
    if !always && !muted && s.talking.is_empty() {
        return None;
    }
    let detail = if s.talking.is_empty() { String::new() } else { format!("{}: {}", tr("Talking", "Spricht"), s.talking.join(", ")) };
    Some(Row::Text(
        if muted {
            DARK.warning
        } else if s.talking.is_empty() {
            DARK.weak
        } else {
            DARK.accent
        },
        title.into(),
        detail,
    ))
}

impl Content {
    pub fn new(config: &Config, live: &Live) -> Self {
        let playing = live.situation.in_game || live.situation.playing || !config.overlay_only_in_game;
        let rows = config.overlay_items.iter().filter(|i| i.show != Show::Off && (playing || !i.part.only_in_game())).filter_map(|item| {
            let always = item.show == Show::Always;
            match item.part {
                Part::Loud => (live.alarm > 0.0).then(|| {
                    Row::Text(
                        DARK.danger,
                        match live.grade {
                            Some(Grade::Extreme) => tr("Extremely loud", "Extrem laut"),
                            Some(Grade::Much) => tr("Much too loud", "Viel zu laut"),
                            _ => tr("A bit too loud", "Etwas zu laut"),
                        }
                        .into(),
                        tr("Lower your voice", "Sprich leiser").into(),
                    )
                }),
                Part::MicMuted => (!live.muted_apps.is_empty())
                    .then(|| Row::Text(DARK.warning, format!("{}: {}", tr("Mic muted", "Mikro stumm"), live.muted_apps.join(", ")), live.mute_reason.clone())),
                Part::Volume => {
                    let player = || live.apps.iter().find(|a| a.app == config.music_player).cloned();
                    recent(&live.volume_event, 2500).or_else(|| always.then(player).flatten()).map(Row::Volume)
                }
                Part::Music => {
                    let track = if always { live.track.clone() } else { recent(&live.track_event, 5000) };
                    track.map(|t| {
                        let state = if t.playing { t.artist } else { format!("{} · {}", tr("Paused", "Pausiert"), t.artist) };
                        Row::Text(if t.playing { DARK.accent } else { DARK.weak }, t.title, state)
                    })
                }
                Part::TeamSpeak => teamspeak(&live.teamspeak, always),
                Part::Discord => match live.discord {
                    Some(true) => Some(Row::Text(DARK.warning, tr("Discord: mic muted", "Discord: Mikro stumm").into(), String::new())),
                    Some(false) if always => Some(Row::Text(DARK.accent, tr("Discord uses your mic", "Discord benutzt dein Mikro").into(), String::new())),
                    _ => None,
                },
                Part::Recording => live.recording.map(|t| recording(t.elapsed())),
                Part::Performance => Some(Row::Usage(live.perf)),
                Part::Notices => recent(&live.toast, 3500).map(|t| Row::Text(DARK.weak, t, String::new())),
            }
        });
        Content(rows.collect())
    }

    /// Beispielwerte fuer die Vorschau, in der eingestellten Auswahl und Reihenfolge
    pub fn sample(config: &Config) -> Self {
        let now = Instant::now();
        let track = Track { title: tr("Song title", "Songtitel").into(), artist: tr("Artist", "Künstler").into(), playing: true };
        let volume = AppVolume { app: config.music_player.clone(), volume: 0.45, muted: false };
        let live = Live {
            alarm: 0.5,
            muted_apps: vec!["Discord".into(), "TeamSpeak".into()],
            mute_reason: format!("{} ({})", tr("You are talking in game", "Du sprichst im Spiel"), crate::keys::key_name(config.voice)),
            volume_event: Some((volume, now)),
            track_event: Some((track.clone(), now)),
            track: Some(track),
            situation: crate::rules::Situation { in_game: true, ..Default::default() },
            teamspeak: Link::Online(Status { talking: vec!["Anna".into()], ..Status::default() }),
            discord: Some(true),
            recording: Some(now),
            perf: Usage { cpu: 38.0, ram: 52.0, gpu: Some(71.0) },
            toast: Some((tr("Screenshot saved", "Screenshot gespeichert").into(), now)),
            ..Live::default()
        };
        Content::new(config, &live)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn show(&self, ui: &mut Ui, config: &Config) {
        let scale = config.overlay_scale;
        let fill = Color32::from_rgba_unmultiplied(18, 18, 19, (config.overlay_opacity * 255.0) as u8);
        // duenne helle Kante, damit die Flaeche auch auf dunklem Spielbild erkennbar bleibt
        let edge = Stroke::new(1.0, Color32::from_white_alpha(22));
        Frame::new().fill(fill).stroke(edge).corner_radius(CornerRadius::same(6)).inner_margin(Margin::same((12.0 * scale) as i8)).show(ui, |ui| {
            ui.set_width((WIDTH - 26.0) * scale);
            ui.spacing_mut().item_spacing = vec2(8.0, 9.0) * scale;
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                for row in &self.0 {
                    self.row(ui, row, scale);
                }
            });
        });
    }

    fn row(&self, ui: &mut Ui, row: &Row, scale: f32) {
        let title = |ui: &mut Ui, text: &str| ui.add(egui::Label::new(bold(text, 14.5 * scale).color(DARK.text)).truncate());
        match row {
            Row::Text(color, text, detail) => {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(3.0, if detail.is_empty() { 18.0 } else { 36.0 }) * scale, egui::Sense::hover());
                    ui.painter().rect_filled(rect, 1.0, *color);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        title(ui, text);
                        if !detail.is_empty() {
                            ui.add(egui::Label::new(RichText::new(detail).size(12.5 * scale).color(DARK.weak)).truncate());
                        }
                    });
                });
            }
            Row::Volume(v) => {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 5.0 * scale;
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            title(ui, &if v.muted { tr("muted", "stumm").to_string() } else { format!("{:.0} %", v.volume * 100.0) });
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| title(ui, &app_label(&v.app)));
                        });
                    });
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0 * scale), egui::Sense::hover());
                    ui.painter().rect_filled(rect, 1.0, Color32::from_white_alpha(40));
                    if !v.muted {
                        ui.painter().rect_filled(rect.with_max_x(rect.left() + rect.width() * v.volume), 1.0, DARK.accent);
                    }
                });
            }
            Row::Usage(u) => {
                ui.horizontal(|ui| {
                    for (name, value) in [("GPU", u.gpu), ("CPU", Some(u.cpu)), ("RAM", Some(u.ram))] {
                        if let Some(value) = value {
                            ui.label(RichText::new(name).size(12.5 * scale).color(DARK.weak));
                            ui.label(bold(format!("{value:.0} %"), 13.0 * scale).color(DARK.text));
                        }
                    }
                });
            }
        }
    }
}

fn recording(time: Duration) -> Row {
    let seconds = time.as_secs();
    Row::Text(DARK.danger, format!("{} {:02}:{:02}", tr("Recording", "Aufnahme"), seconds / 60, seconds % 60), String::new())
}

// ---------------------------------------------------------------- Warnung

/// Wie das Leuchten in einem Moment aussieht.
#[derive(Debug, PartialEq, Clone, Copy)]
struct Glow {
    /// Anteil der halben Bildschirmhoehe, bis zu dem der Rand reicht
    reach: f32,
    edge: f32,
    center: f32,
}

/// `level` waechst von 0 auf 1, je laenger man zu laut ist: erst ein schmaler Rand, zuletzt der
/// ganze Bildschirm. Es pulsiert mit weniger als einem Impuls je Sekunde; schnelles Blitzen kann
/// Anfaelle ausloesen.
fn glow(level: f32, strength: f32, time: f32) -> Glow {
    let pulse = 0.5 - 0.5 * (time * std::f32::consts::TAU / 1.1).cos();
    let edge = strength * (0.55 + 0.4 * level) * pulse;
    Glow { reach: 0.10 + 0.90 * level, edge, center: edge * 0.5 * ((level - 0.6) / 0.4).clamp(0.0, 1.0) }
}

/// Ablauf der Vorschau: sieben Sekunden zu laut, danach ruhig
fn preview_level(time: f32) -> f32 {
    if time < 7.0 { (time / 6.0).clamp(0.08, 1.0) } else { (1.0 - (time - 7.0) / 1.5).max(0.0) }
}

fn paint_glow(ui: &Ui, g: Glow) {
    let outer = ui.max_rect();
    let inner = outer.shrink(outer.height().min(outer.width()) / 2.0 * g.reach * 0.98);
    let color = |alpha: f32| Color32::from_rgba_unmultiplied(235, 50, 45, (alpha.clamp(0.0, 1.0) * 255.0) as u8);
    let (edge, center) = (color(g.edge), color(g.center));
    let mut mesh = Mesh::default();
    let corners = |r: Rect| [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()];
    corners(outer).into_iter().for_each(|p: Pos2| mesh.colored_vertex(p, edge));
    corners(inner).into_iter().for_each(|p: Pos2| mesh.colored_vertex(p, center));
    for i in 0..4 {
        let next = (i + 1) % 4;
        mesh.add_triangle(i, next, 4 + next);
        mesh.add_triangle(i, 4 + next, 4 + i);
    }
    mesh.add_triangle(4, 5, 6);
    mesh.add_triangle(4, 6, 7);
    ui.painter().add(mesh);
}

// ---------------------------------------------------------------- Fenster

const OVERLAY: &str = "OpenGameBar Overlay";
const GLOW: &str = "OpenGameBar Warning";

fn window(title: &str, rect: Rect) -> ViewportBuilder {
    ViewportBuilder::default()
        .with_title(title)
        .with_position(rect.min)
        .with_inner_size(rect.size())
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_mouse_passthrough(true)
        .with_taskbar(false)
        .with_has_shadow(false)
        .with_active(false)
        .with_resizable(false)
        .with_window_type(egui::X11WindowType::Notification)
        // am Fenstermanager vorbei: das Overlay kann dem Spiel nie den Fokus nehmen (nur X11)
        .with_override_redirect(true)
}

/// Auf hohen Bildschirmen waechst das Overlay mit, auch wenn das System nicht vergroessert.
fn grow(height: f32, dpi: f32) -> f32 {
    (height / 1200.0 / dpi).clamp(1.0, 2.5)
}

/// Lage des Overlays in echten Pixeln. Es passt immer ganz auf den Bildschirm.
/// Gibt zusaetzlich zurueck, wie stark der Inhalt dafuer verkleinert werden muss.
fn place(screen: Rect, dpi: f32, config: &Config) -> (Rect, f32) {
    let margin = (config.overlay_margin * dpi).min(screen.width().min(screen.height()) / 8.0);
    let space = screen.shrink(margin);
    let wanted = vec2(WIDTH, HEIGHT) * config.overlay_scale * dpi;
    let shrink = (space.width() / wanted.x).min(1.0);
    let size = vec2(wanted.x * shrink, wanted.y.min(space.height()));
    let free: Vec2 = space.size() - size;
    let (column, bottom) = (config.overlay_anchor % 3, config.overlay_anchor >= 3);
    let position = space.min + vec2(free.x * column as f32 / 2.0, if bottom { free.y } else { 0.0 });
    (Rect::from_min_size(position, size), shrink)
}

/// Auf einem Bildschirm mit anderer Skalierung stimmt die Groesse nach dem Oeffnen nicht;
/// hier wird sie anhand der tatsaechlichen Skalierung einmal nachgezogen.
fn fit(ui: &Ui, pixels: Rect, assumed: f32) {
    let ctx = ui.ctx();
    let dpi = ctx.input(|i| i.viewport().native_pixels_per_point).unwrap_or(assumed);
    let id = egui::Id::unique("fitted").with(ctx.viewport_id());
    let known = ctx.data(|d| d.get_temp::<(Rect, f32)>(id)).unwrap_or((pixels, assumed));
    if known != (pixels, dpi) {
        ctx.data_mut(|d| d.insert_temp(id, (pixels, dpi)));
        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pixels.min / dpi));
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(pixels.size() / dpi));
    }
}

/// Die Fenster gibt es nur, solange etwas zu sehen ist; sonst kosten sie im Spiel nichts.
pub fn windows(ctx: &egui::Context, state: &State, preview: Option<Instant>) {
    let (config, content, alarm) = {
        let s = lock(state);
        let content = if preview.is_some() { Content::sample(&s.config) } else { Content::new(&s.config, &s.live) };
        (s.config.clone(), content, s.live.alarm_since.filter(|_| s.config.flash).is_some())
    };
    let glowing = alarm || preview.is_some() && config.flash;
    let visible = (config.overlay || preview.is_some()) && !content.is_empty();
    if !glowing && !visible {
        return;
    }
    // Ist das Hauptfenster minimiert oder im Infobereich, zeichnet eframe sonst auch keine anderen Fenster.
    if ctx.input(|i| i.viewport().visible()) == Some(false) {
        ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
    }
    let dpi = ctx.input(|i| i.viewport().native_pixels_per_point).unwrap_or(1.0);
    let [x, y, w, h] = platform::game_screen().unwrap_or([0.0, 0.0, 1920.0, 1080.0]);
    let screen = Rect::from_min_size(pos2(x, y), vec2(w, h));

    if glowing {
        // ein Pixel weniger, damit Windows es nicht als Vollbild behandelt
        let pixels = Rect::from_min_size(screen.min, screen.size() - vec2(0.0, 1.0));
        let state = state.clone();
        ctx.show_viewport_deferred(ViewportId::from_hash_of("glow"), window(GLOW, pixels / dpi), move |ui, _| {
            fit(ui, pixels, dpi);
            platform::no_frame(GLOW);
            let (level, since, strength) = {
                let s = lock(&state);
                match preview {
                    Some(t) => (preview_level(t.elapsed().as_secs_f32()), t, s.config.flash_strength),
                    None => (s.live.alarm, s.live.alarm_since.unwrap_or_else(Instant::now), s.config.flash_strength),
                }
            };
            if level > 0.0 {
                paint_glow(ui, glow(level, strength, since.elapsed().as_secs_f32()));
            }
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        });
    }

    if visible {
        let mut config = config;
        config.overlay_scale *= grow(h, dpi);
        let (pixels, shrink) = place(screen, dpi, &config);
        config.overlay_scale *= shrink;
        let align = [Align::Min, Align::Center, Align::Max][(config.overlay_anchor % 3) as usize];
        let bottom = config.overlay_anchor >= 3;
        ctx.show_viewport_deferred(ViewportId::from_hash_of("overlay"), window(OVERLAY, pixels / dpi), move |ui, _| {
            fit(ui, pixels, dpi);
            platform::no_frame(OVERLAY);
            let layout = if bottom { Layout::bottom_up(align) } else { Layout::top_down(align) };
            ui.with_layout(layout, |ui| content.show(ui, &config));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waechst_mit_dem_bildschirm() {
        assert_eq!([grow(1080.0, 1.0), grow(720.0, 1.0), grow(2160.0, 1.8)], [1.0; 3]);
        assert!((grow(2160.0, 1.0) - 1.8).abs() < 0.01 && grow(1440.0, 1.0) > 1.15);
    }

    #[test]
    fn overlay_passt_auf_jeden_bildschirm() {
        let screens = [
            (0.0, 0.0, 1280.0, 720.0),
            (0.0, 0.0, 1024.0, 768.0),
            (0.0, 0.0, 1280.0, 960.0),
            (0.0, 0.0, 1366.0, 768.0),
            (0.0, 0.0, 1920.0, 1080.0),
            (0.0, 0.0, 1920.0, 1200.0),
            (0.0, 0.0, 2560.0, 1440.0),
            (0.0, 0.0, 3440.0, 1440.0),
            (0.0, 0.0, 5120.0, 1440.0),
            (0.0, 0.0, 3840.0, 2160.0),
            // zweiter Bildschirm links, darueber, hochkant, Steam Deck
            (-1920.0, 0.0, 1920.0, 1080.0),
            (0.0, -1440.0, 2560.0, 1440.0),
            (2560.0, -300.0, 1080.0, 1920.0),
            (0.0, 0.0, 1280.0, 800.0),
        ];
        for (x, y, w, h) in screens {
            let screen = Rect::from_min_size(pos2(x, y), vec2(w, h));
            for dpi in [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0] {
                for anchor in 0..6 {
                    for (scale, margin) in [(0.7, 0.0), (1.0, 24.0), (1.6, 300.0)] {
                        let config = Config { overlay_anchor: anchor, overlay_scale: scale, overlay_margin: margin, ..Config::default() };
                        let (r, shrink) = place(screen, dpi, &config);
                        assert!(screen.expand(0.01).contains_rect(r), "{w}x{h} {dpi} {anchor}: {r:?}");
                        assert!(r.width() > 100.0 && r.height() > 100.0 && shrink > 0.3);
                        // sitzt auf der richtigen Seite
                        assert_eq!(anchor >= 3, r.center().y > screen.center().y + 0.5 || (anchor >= 3 && (r.center().y - screen.center().y).abs() < 1.0));
                    }
                }
            }
        }
    }

    #[test]
    fn warnung_beginnt_schmal_und_fuellt_am_ende_den_bildschirm() {
        let peak = |level| (0..110).map(|i| glow(level, 1.0, i as f32 / 100.0)).max_by(|a, b| a.edge.total_cmp(&b.edge)).unwrap();
        let (start, middle, end) = (peak(0.08), peak(0.5), peak(1.0));
        assert!(start.reach < 0.2 && start.center == 0.0);
        assert!(start.reach < middle.reach && middle.reach < end.reach && start.edge < end.edge);
        assert!(end.reach >= 1.0 && end.center > 0.3);
        // man sieht das Spiel immer noch
        assert!(end.center < 0.6 && end.edge < 1.0);
    }

    #[test]
    fn warnung_blitzt_nie_schneller_als_einmal_je_sekunde() {
        let values: Vec<f32> = (0..1000).map(|i| glow(1.0, 1.0, i as f32 / 100.0).edge).collect();
        let peaks = values.windows(3).filter(|w| w[1] > w[0] && w[1] >= w[2]).count();
        assert!((5..=10).contains(&peaks), "{peaks} in 10 s");
    }

    #[test]
    fn on_the_desktop_only_what_concerns_the_user_right_now() {
        let track = Track { title: "Song".into(), artist: "Band".into(), playing: true };
        let mut live = Live { track_event: Some((track, Instant::now())), muted_apps: vec!["Discord".into()], ..Live::default() };
        let mut config = Config::default();
        assert_eq!(Content::new(&config, &live).0.len(), 1);
        live.situation.in_game = true;
        assert_eq!(Content::new(&config, &live).0.len(), 2);
        live.situation.in_game = false;
        config.overlay_only_in_game = false;
        assert_eq!(Content::new(&config, &live).0.len(), 2);
    }

    #[test]
    fn auswahl_und_reihenfolge_bestimmen_den_inhalt() {
        crate::i18n::set("en");
        let mut config = Config::default();
        assert!(Content::new(&config, &Live::default()).is_empty());
        config.overlay_items.iter_mut().for_each(|i| i.show = Show::Off);
        assert!(Content::sample(&config).is_empty());
        config.overlay_items.iter_mut().filter(|i| matches!(i.part, Part::TeamSpeak | Part::Volume)).for_each(|i| i.show = Show::Events);
        assert_eq!(Content::sample(&config).0.len(), 2);
        assert!(matches!(Content::sample(&config).0[0], Row::Volume(_)));
    }

    #[test]
    fn teamspeak_nur_wenn_es_etwas_gibt() {
        let online = |mic_muted, talking: &[&str]| Link::Online(Status { mic_muted, sound_muted: false, i_talk: false, talking: talking.iter().map(|s| s.to_string()).collect() });
        assert!(teamspeak(&online(false, &[]), false).is_none());
        assert!(teamspeak(&online(false, &[]), true).is_some());
        assert!(teamspeak(&online(true, &[]), false).is_some());
        assert!(teamspeak(&online(false, &["Anna"]), false).is_some());
        assert!(teamspeak(&Link::NotRunning, true).is_none());
    }
}
