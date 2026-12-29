//! The display on top of the game: normal, click-through windows. Nothing is injected into the game.
use crate::config::{Config, Detail, Part, Show, When, app_label};
use crate::engine::{AppVolume, Live, State, Track, lock};
use crate::hearing::{Change, What};
use crate::i18n::tr;
use crate::links::{Link, Links, Status};
use crate::messages::{self, Message};
use crate::platform::{self, Usage};
use crate::reminders;
use crate::rules::{self, Alarm};
use crate::voice::Grade;
use crate::widgets::{DARK, Icon, bold};
use eframe::egui::{self, Align, Color32, CornerRadius, Frame, Layout, Margin, Mesh, Rect, RichText, Stroke, Ui, Vec2, ViewportBuilder, ViewportCommand, ViewportId, pos2, vec2};
use std::time::{Duration, Instant};

const WIDTH: f32 = 280.0;
const HEIGHT: f32 = 460.0;
pub const PREVIEW: Duration = Duration::from_secs(9);

#[derive(Clone, PartialEq, Debug)]
enum Row {
    /// Icon and its colour, title, detail
    Text(Icon, Color32, String, String),
    /// Program and volume, plus the reason if the app changed it itself
    Volume(AppVolume, &'static str),
    Usage(Usage),
    /// Icon and its colour, title, detail; all in one line
    Line(Icon, Color32, String, String),
    /// Only the icon, with a value if there is one
    Icon(Icon, Color32, String),
}

/// Rows with their opacity: short notices fade in and out.
#[derive(Clone, PartialEq, Debug)]
pub struct Content(Vec<(Row, f32)>);

/// The same row with less in it
fn shorten(row: Row, detail: Detail) -> Row {
    let volume = |v: &AppVolume| if v.muted { tr("muted", "stumm").to_string() } else { format!("{:.0} %", v.volume * 100.0) };
    let sign = |v: &AppVolume| if v.muted { (Icon::Silent, DARK.warning) } else { (Icon::Sound, DARK.accent) };
    match (detail, row) {
        (Detail::Full, row) | (_, row @ (Row::Usage(_) | Row::Line(..) | Row::Icon(..))) => row,
        // a notice says nothing without its words
        (_, Row::Text(icon @ (Icon::Notice | Icon::Camera), color, title, more)) => Row::Text(icon, color, title, more),
        (Detail::Short, Row::Text(icon, color, title, more)) => Row::Line(icon, color, title, more),
        (Detail::Short, Row::Volume(v, why)) => Row::Line(sign(&v).0, sign(&v).1, format!("{} {}", app_label(&v.app), volume(&v)), why.into()),
        (Detail::Icon, Row::Text(icon, color, ..)) => Row::Icon(icon, color, String::new()),
        (Detail::Icon, Row::Volume(v, _)) => Row::Icon(sign(&v).0, sign(&v).1, volume(&v)),
    }
}

const FADE: f32 = 0.18;

/// Opacity of a notice that is `age` seconds old and stays for `life` seconds
fn fade(age: f32, life: f32) -> f32 {
    (age / FADE).min((life - age) / FADE).clamp(0.0, 1.0)
}

fn recent<T: Clone>(event: &Option<(T, Instant)>, millis: u64) -> Option<(T, f32)> {
    let life = millis as f32 / 1000.0;
    event.as_ref().map(|(v, t)| (v, t.elapsed().as_secs_f32())).filter(|(_, age)| *age < life).map(|(v, age)| (v.clone(), fade(age, life).max(0.01)))
}

/// Whoever is talking comes first; the program's name only when it is about its state.
fn told(app: &str, s: &Status, always: bool) -> Option<Row> {
    let name = app_label(app);
    let talking = s.talking.join(", ");
    let row = |icon, color, title: &str, detail: String| Some(Row::Text(icon, color, title.into(), detail));
    if !always {
        // what stays muted is no event; only who can be heard is
        return if talking.is_empty() || s.sound_muted { None } else { row(Icon::Voice, DARK.accent, &talking, String::new()) };
    }
    match (s.sound_muted, s.mic_muted) {
        (true, _) => row(Icon::Silent, DARK.warning, &format!("{name}: {}", tr("sound off", "Ton aus")), talking),
        (_, true) => row(Icon::Muted, DARK.warning, &format!("{name}: {}", tr("mic off", "Mikro aus")), talking),
        _ if !talking.is_empty() => row(Icon::Voice, DARK.accent, &talking, String::new()),
        _ => row(Icon::Voice, DARK.weak, &name, String::new()),
    }
}

/// Local time
pub fn clock(live: &Live) -> String {
    format!("{:02}:{:02}", live.clock.0, live.clock.1)
}

/// Who writes, below it where and what. `hidden`: others can see the screen
fn message(m: &Message, hidden: bool) -> Row {
    let app = messages::label(&m.app);
    if hidden {
        return Row::Text(Icon::Message, DARK.accent, app, tr("New message", "Neue Nachricht").into());
    }
    let (title, detail) = match (m.from.is_empty(), m.text.is_empty()) {
        (true, _) => (app, m.text.clone()),
        (_, true) => (m.from.clone(), app),
        _ => (m.from.clone(), format!("{app}: {}", m.text)),
    };
    Row::Text(Icon::Message, DARK.accent, title, detail)
}

/// Is the music turned down, why, and in which mode? As symbols next to each other, or in words.
/// Without `always` only while there is something to say.
fn status(config: &Config, live: &Live, always: bool, detail: Detail) -> Vec<Row> {
    let player = live.apps.iter().find(|a| a.app == config.music_player);
    let muted = player.is_some_and(|a| a.muted);
    let there = player.is_some() && !muted;
    // a rule alone says nothing: the music may be off, or the user has started it again
    let quieter = there && live.music_heard && live.mixed.contains_key(&config.music_player);
    let why = live.music_reason.filter(|_| quieter || live.music_held).map(|when| match when {
        When::ITalk => (Icon::Voice, tr("You are talking", "Du sprichst")),
        When::Playing if live.situation.starting => (Icon::Round, tr("The round is about to start", "Die Runde beginnt gleich")),
        When::Playing => (Icon::Round, tr("You are playing", "Du spielst")),
        When::Tight => (Icon::Tight, tr("It gets tight", "Es wird eng")),
        When::Out => (Icon::Watching, tr("Not playing right now", "Gerade nicht am Spielen")),
        When::Watching => (Icon::Watching, tr("You are watching", "Du schaust zu")),
        When::AnyoneTalks | When::SomeoneTalks => (Icon::Person, tr("Someone is talking", "Jemand spricht")),
        when => {
            let icon = match when {
                When::Video => Icon::Play,
                When::Recording => Icon::Record,
                When::Desktop => Icon::Home,
                _ => Icon::Rules,
            };
            (icon, rules::around(when).unwrap_or_default())
        }
    });
    if why.is_none() && !live.party && !(always && there && live.music_heard) {
        return Vec::new();
    }
    let (icon, color, title) = match why {
        Some(_) if live.music_held => (Icon::Pause, DARK.accent, tr("Music paused", "Musik pausiert")),
        Some(_) => (Icon::Quieter, DARK.accent, tr("Music quieter", "Musik leiser")),
        None if muted => (Icon::Silent, DARK.weak, tr("Music muted", "Musik stumm")),
        None => (Icon::Music, DARK.weak, tr("Music plays", "Musik läuft")),
    };
    let party = live.party.then(|| (Icon::Party, tr("Party Mode", "Party-Modus")));
    let more = why.into_iter().chain(party);
    if detail == Detail::Icon {
        return std::iter::once((icon, color)).chain(more.map(|(icon, _)| (icon, DARK.text))).map(|(icon, color)| Row::Icon(icon, color, String::new())).collect();
    }
    let words = more.map(|(_, text)| text).collect::<Vec<_>>().join(" · ");
    vec![shorten(Row::Text(icon, color, title.into(), words), detail)]
}

/// The voice chat that is about right now: where someone talks, else where you are with others.
/// Names are only known from the chats that are connected.
fn voice_chat(live: &Live, always: bool) -> Option<Row> {
    if let Some((app, status)) = live.links.online().find(|(_, s)| !s.talking.is_empty() && !s.sound_muted) {
        return told(app, status, always);
    }
    if let Some(app) = live.heard_from.iter().find(|app| live.links.of(app).is_none()) {
        return Some(Row::Text(Icon::Voice, DARK.accent, app_label(app), tr("Someone is talking", "Jemand spricht").into()));
    }
    if !always {
        return None;
    }
    let app = current_chat(live)?;
    if let Some(status) = live.links.of(&app) {
        return told(&app, status, always);
    }
    match live.chats.get(&app) {
        _ if live.gate.is_some() => None, // the part for the microphone shows it
        Some(true) => Some(Row::Text(Icon::Muted, DARK.warning, app_label(&app), tr("Mic off", "Mikro aus").into())),
        _ => Some(Row::Text(Icon::Voice, DARK.weak, app_label(&app), String::new())),
    }
}

fn current_chat(live: &Live) -> Option<String> {
    if let Some((app, _)) = live.links.online().find(|(_, s)| !s.alone) {
        return Some(app.into());
    }
    // alone there and in a call elsewhere: then that one counts
    let other = live.chats.keys().find(|app| live.links.of(app).is_none()).or(live.chats.keys().next());
    other.cloned().or(live.links.online().next().map(|(app, _)| app.into()))
}

/// Is the new state shown in a row of its own anyway?
fn lasts(config: &Config, live: &Live, change: &Change, playing: bool) -> bool {
    let shown = config.overlay_items.iter().any(|i| i.part == Part::VoiceChat && i.show == Show::Always && (playing || !i.part.only_in_game()));
    let current = current_chat(live).map(|app| app_label(&app));
    change.muted && shown && change.apps.iter().all(|app| Some(app) == current.as_ref())
}

/// Briefly show what has just been muted or unmuted
fn switched(change: Change) -> Row {
    let (icon, color, text) = match (change.what, change.muted) {
        (What::Mic, true) => (Icon::Muted, DARK.warning, tr("Mic off", "Mikro aus")),
        (What::Mic, false) => (Icon::Voice, DARK.accent, tr("Mic on again", "Mikro wieder an")),
        (What::Sound, true) => (Icon::Silent, DARK.warning, tr("Sound off", "Ton aus")),
        (What::Sound, false) => (Icon::Sound, DARK.accent, tr("Sound on again", "Ton wieder an")),
    };
    Row::Text(icon, color, change.apps.join(", "), text.into())
}

/// What the mix is changing by itself: each program with name and target, the reason once below
fn automatic(config: &Config, live: &Live, always: bool) -> Option<Vec<(Row, f32)>> {
    if recent(&live.volume_event, 2500).is_some() {
        return None; // the user is adjusting it, that takes priority
    }
    let ((apps, why), alpha) = recent(&live.mix_event, 3000)?;
    let last = apps.len().min(3) - 1;
    let row = |(i, v): (usize, AppVolume)| {
        let alpha = if always && v.app == config.music_player { 1.0 } else { alpha };
        (Row::Volume(v, if i == last { why } else { "" }), alpha)
    };
    Some(apps.into_iter().take(3).enumerate().map(row).collect())
}

impl Content {
    pub fn new(config: &Config, live: &Live) -> Self {
        Self::build(config, live, false)
    }

    /// `all`: also what gives way to another row, for the preview
    fn build(config: &Config, live: &Live, all: bool) -> Self {
        let playing = live.over_game(config);
        let rows = config.overlay_items.iter().filter(|i| i.show != Show::Off && (playing || !i.part.only_in_game())).flat_map(|item| {
            let always = item.show == Show::Always;
            if item.part == Part::Volume
                && playing
                && let Some(rows) = automatic(config, live, always)
            {
                return rows.into_iter().map(|(row, alpha)| (shorten(row, item.detail), alpha)).collect::<Vec<_>>();
            }
            if item.part == Part::Messages {
                // a program that was just switched off disappears at once
                let shown = live.messages.iter().filter(|(m, _)| config.message_apps.contains(&m.app));
                let hidden = config.message_private && live.watched;
                let rows = shown.filter_map(|(m, at)| recent(&Some((message(m, hidden), *at)), messages::STAYS.as_millis() as u64));
                return rows.map(|(row, alpha)| (shorten(row, item.detail), alpha)).collect();
            }
            if item.part == Part::Status {
                // the row for the volume is just saying the same in more words
                let music = |((apps, _), _): &((Vec<AppVolume>, _), _)| apps.iter().any(|a| a.app == config.music_player);
                let told = !all
                    && !live.music_held
                    && config.overlay_items.iter().any(|i| i.part == Part::Volume && i.show != Show::Off)
                    && live.mix_event.as_ref().is_some_and(music)
                    && automatic(config, live, false).is_some();
                return if told { Vec::new() } else { status(config, live, always, item.detail).into_iter().map(|row| (row, 1.0)).collect() };
            }
            let steady = |row: Row| (row, 1.0);
            let row = match item.part {
                Part::Loud => (live.alarm > 0.0).then(|| {
                    let title = match live.grade {
                        Some(Grade::Extreme) => tr("Extremely loud", "Extrem laut"),
                        Some(Grade::Much) => tr("Much too loud", "Viel zu laut"),
                        _ => tr("A bit too loud", "Etwas zu laut"),
                    };
                    (Row::Text(Icon::Sound, DARK.danger, title.into(), String::new()), (live.alarm / Alarm::START).clamp(0.01, 1.0))
                }),
                // silence is not enough; whoever talks sees that they can be heard
                Part::MicMuted if live.gate.is_some() => {
                    (live.gate == Some(true)).then(|| steady(Row::Text(Icon::Voice, DARK.accent, tr("Mic open", "Mikro offen").into(), String::new())))
                }
                Part::MicMuted if !live.muted_apps.is_empty() => Some(steady(Row::Text(Icon::Muted, DARK.warning, live.muted_apps.join(", "), live.mute_reason.clone()))),
                Part::MicMuted => recent(&live.mute_event, 2500).filter(|(change, _)| !lasts(config, live, change, playing)).map(|(change, alpha)| (switched(change), alpha)),
                Part::Volume => {
                    let player = || live.apps.iter().find(|a| a.app == config.music_player).cloned();
                    match recent(&live.volume_event, 2500) {
                        // stays afterwards anyway
                        Some((v, _)) if always && v.app == config.music_player => Some((Row::Volume(v, ""), 1.0)),
                        Some((v, alpha)) => Some((Row::Volume(v, ""), alpha)),
                        None => always.then(player).flatten().map(|v| steady(Row::Volume(v, ""))),
                    }
                }
                Part::Music => {
                    let track = if always { live.track.clone().map(|t| (t, 1.0)) } else { recent(&live.track_event, 5000) };
                    track.map(|(t, alpha)| {
                        let (icon, color) = if t.playing { (Icon::Music, DARK.accent) } else { (Icon::Pause, DARK.weak) };
                        (Row::Text(icon, color, t.title, t.artist), alpha)
                    })
                }
                Part::VoiceChat => voice_chat(live, always).map(steady),
                Part::Status => None, // above, it consists of several symbols
                Part::Recording => live.recording.map(|t| steady(recording(t.elapsed()))),
                Part::Clock => Some(steady(Row::Line(Icon::Clock, DARK.weak, clock(live), reminders::duration(live.played)))),
                Part::Performance => Some(steady(Row::Usage(live.perf))),
                Part::Notices => recent(&live.toast, 3500).map(|(text, alpha)| (notice(text), alpha)),
                Part::Messages => None, // above, there can be several
            };
            row.into_iter().map(|(row, alpha)| (shorten(row, item.detail), alpha)).collect()
        });
        Content(rows.collect())
    }

    /// Sample values for the preview, with the configured selection and order
    pub fn sample(config: &Config) -> Self {
        let now = Instant::now();
        let track = Track { title: tr("Song title", "Songtitel").into(), artist: tr("Artist", "Künstler").into(), playing: true };
        let volume = AppVolume { app: config.music_player.clone(), volume: 0.45, muted: false };
        let text = if config.message_text { tr("Are you coming?", "Kommst du?").into() } else { String::new() };
        let message = config.message_apps.first().map(|app| (Message { app: app.clone(), from: "Ben".into(), text }, now));
        // the chats the user chose, not somebody else's
        let mut chosen: Vec<String> = config.mute_apps.iter().take(2).map(|a| app_label(a)).collect();
        if chosen.is_empty() {
            chosen.push(tr("Voice chat", "Voice-Chat").into());
        }
        let first = chosen[0].clone();
        let named = config.discord || !config.teamspeak_key.is_empty();
        let key = if config.voice == 0 { String::new() } else { format!(" ({})", crate::keys::key_label(config.voice)) };
        let live = Live {
            alarm: 0.5,
            muted_apps: chosen,
            mute_reason: format!("{}{key}", tr("You are talking in game", "Du sprichst im Spiel")),
            apps: vec![volume.clone()],
            mixed: [(config.music_player.clone(), 1.0)].into(),
            music_heard: true,
            music_reason: Some(When::Playing),
            mix_event: Some(((vec![volume], tr("You are playing", "Du spielst")), now)),
            track_event: Some((track.clone(), now)),
            track: Some(track),
            situation: crate::rules::Situation { in_game: true, ..Default::default() },
            links: if named { Links { discord: Link::Online(Status { talking: vec!["Anna".into()], ..Status::default() }), ..Links::default() } } else { Links::default() },
            heard_from: if named { Vec::new() } else { vec![config.mute_apps.first().cloned().unwrap_or_else(|| tr("Voice chat", "Voice-Chat").into())] },
            mute_event: Some((Change { apps: vec![first], what: What::Mic, muted: true }, now)),
            recording: Some(now),
            clock: (21, 43),
            played: Duration::from_secs(80 * 60),
            perf: Usage { cpu: 38.0, ram: 52.0, gpu: Some(71.0) },
            toast: Some((tr("Screenshot saved", "Screenshot gespeichert").into(), now)),
            messages: message.into_iter().collect(),
            ..Live::default()
        };
        // a still image, so no fading
        Content(Content::build(config, &live, true).0.into_iter().map(|(row, _)| (row, 1.0)).collect())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// As opaque as the most visible row
    fn alpha(&self) -> f32 {
        self.0.iter().map(|(_, alpha)| *alpha).fold(0.0, f32::max)
    }

    pub fn show(&self, ui: &mut Ui, config: &Config) -> egui::Response {
        let scale = config.overlay_scale;
        let fill = Color32::from_rgba_unmultiplied(18, 18, 19, (config.overlay_opacity * 255.0) as u8);
        // thin light edge so the panel stays visible on a dark game picture
        let edge = Stroke::new(1.0, Color32::from_white_alpha(22));
        ui.multiply_opacity(self.alpha());
        let margin = Margin::symmetric((12.0 * scale) as i8, (10.0 * scale) as i8);
        let frame = Frame::new().fill(fill).stroke(edge).corner_radius(CornerRadius::same(6)).inner_margin(margin);
        frame
            .show(ui, |ui| {
                // as wide as needed; only a slider needs the full width
                let width = (WIDTH - 26.0) * scale;
                ui.set_max_width(width);
                if self.0.iter().any(|(row, _)| matches!(row, Row::Volume(..))) {
                    ui.set_width(width);
                }
                ui.spacing_mut().item_spacing = vec2(10.0, 8.0) * scale;
                ui.spacing_mut().interact_size.y = 0.0;
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    // icons next to each other, everything else below each other
                    for group in self.0.chunk_by(|(a, _), (b, _)| matches!((a, b), (Row::Icon(..), Row::Icon(..)))) {
                        // one height for all, otherwise the icons climb down like stairs
                        ui.spacing_mut().interact_size.y = if matches!(group[0].0, Row::Icon(..)) { 22.0 * scale } else { 0.0 };
                        ui.horizontal(|ui| {
                            for (row, alpha) in group {
                                ui.scope(|ui| {
                                    ui.multiply_opacity(alpha / self.alpha());
                                    self.row(ui, row, scale);
                                });
                            }
                        });
                    }
                });
            })
            .response
    }

    fn row(&self, ui: &mut Ui, row: &Row, scale: f32) {
        let title = |ui: &mut Ui, text: &str| ui.add(egui::Label::new(bold(text, 14.5 * scale).color(DARK.text)).truncate());
        let small = |text: &str| RichText::new(text).size(12.5 * scale).color(DARK.weak);
        // one column for the icons, all text starts on the same line
        ui.horizontal(|ui| match row {
            Row::Text(icon, color, text, detail) => {
                icon.show(ui, 20.0 * scale, *color);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    if *icon == Icon::Notice || *icon == Icon::Camera {
                        // hints are only read once, they must not be cut off
                        ui.add(egui::Label::new(bold(text, 14.5 * scale).color(DARK.text)).wrap());
                    } else {
                        title(ui, text);
                    }
                    if !detail.is_empty() {
                        ui.add(egui::Label::new(small(detail)).truncate());
                    }
                });
            }
            Row::Volume(v, why) => {
                if v.muted { Icon::Silent } else { Icon::Sound }.show(ui, 20.0 * scale, if v.muted { DARK.warning } else { DARK.accent });
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 5.0 * scale;
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            title(ui, &if v.muted { tr("muted", "stumm").to_string() } else { format!("{:.0} %", v.volume * 100.0) });
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| title(ui, &app_label(&v.app)));
                        });
                    });
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0 * scale), egui::Sense::hover());
                    ui.painter().rect_filled(rect, 2.0 * scale, Color32::from_white_alpha(40));
                    if !v.muted && v.volume > 0.0 {
                        ui.painter().rect_filled(rect.with_max_x(rect.left() + rect.width() * v.volume.min(1.0)), 2.0 * scale, DARK.accent);
                    }
                    if !why.is_empty() {
                        ui.add(egui::Label::new(small(why)).truncate());
                    }
                });
            }
            Row::Line(icon, color, text, detail) => {
                icon.show(ui, 17.0 * scale, *color);
                ui.add_space(3.0 * scale); // same column as below the larger icons
                title(ui, text);
                if !detail.is_empty() {
                    ui.add(egui::Label::new(small(detail)).truncate());
                }
            }
            Row::Icon(icon, color, value) => {
                icon.show(ui, 20.0 * scale, *color);
                if !value.is_empty() {
                    ui.spacing_mut().item_spacing.x = 6.0 * scale;
                    ui.label(bold(value, 14.5 * scale).color(DARK.text));
                }
            }
            Row::Usage(u) => {
                Icon::Load.show(ui, 20.0 * scale, DARK.weak);
                for (i, (name, value)) in [("GPU", u.gpu), ("CPU", Some(u.cpu)), ("RAM", Some(u.ram))].into_iter().filter_map(|(n, v)| Some((n, v?))).enumerate() {
                    if i > 0 {
                        ui.add_space(4.0 * scale);
                    }
                    ui.spacing_mut().item_spacing.x = 5.0 * scale;
                    ui.label(small(name));
                    ui.label(bold(format!("{value:.0} %"), 13.0 * scale).color(DARK.text));
                }
            }
        });
    }
}

/// No file path over the game: it is long and reveals the user's name on stream.
fn notice(text: String) -> Row {
    let text = match text.split_once(": ") {
        Some((what, path)) if std::path::Path::new(path).is_absolute() => what.to_string(),
        _ => text,
    };
    let icon = if text.starts_with("Screenshot") || text.starts_with(tr("Screenshot saved", "Screenshot gespeichert")) { Icon::Camera } else { Icon::Notice };
    Row::Text(icon, DARK.weak, text, String::new())
}

fn recording(time: Duration) -> Row {
    let seconds = time.as_secs();
    Row::Text(Icon::Record, DARK.danger, format!("{:02}:{:02}", seconds / 60, seconds % 60), String::new())
}

// ---------------------------------------------------------------- Warning

/// What the glow looks like at one moment.
#[derive(Debug, PartialEq, Clone, Copy)]
struct Glow {
    /// Share of half the screen height that the edge reaches
    reach: f32,
    edge: f32,
    center: f32,
}

/// `level` grows from 0 to 1 the longer you are too loud: a thin edge first, finally the
/// whole screen. It pulses less than once a second; fast flashing can
/// trigger seizures.
fn glow(level: f32, strength: f32, time: f32) -> Glow {
    let pulse = 0.5 - 0.5 * (time * std::f32::consts::TAU / 1.1).cos();
    // at the end it fades out instead of vanishing
    let edge = strength * (0.55 + 0.4 * level) * pulse * (level / Alarm::START).min(1.0);
    Glow { reach: 0.10 + 0.90 * level, edge, center: edge * 0.5 * ((level - 0.6) / 0.4).clamp(0.0, 1.0) }
}

/// Timeline of the preview: seven seconds too loud, then quiet
fn preview_level(time: f32) -> f32 {
    if time < 7.0 { (time / 6.0).clamp(0.08, 1.0) } else { (1.0 - (time - 7.0) / 1.5).max(0.0) }
}

/// How strongly a point glows: 1 at the edge, 0 from `reach` away from it. In the corners
/// both edges blend into each other without a seam.
fn falloff(x: f32, y: f32, reach: f32) -> f32 {
    let near = |distance: f32| (1.0 - distance / reach).clamp(0.0, 1.0).powi(2);
    1.0 - (1.0 - near(x)) * (1.0 - near(y))
}

fn paint_glow(ui: &Ui, g: Glow) {
    const STEPS: usize = 14;
    let area = ui.max_rect();
    let half = area.size() / 2.0;
    let reach = half.x.min(half.y) * g.reach;
    // lines are dense where something changes
    let lines = |size: f32| -> Vec<f32> {
        let side = (0..=STEPS).map(|i| reach * i as f32 / STEPS as f32);
        side.clone().chain(side.rev().map(|d| size - d)).collect()
    };
    let (columns, rows) = (lines(area.width()), lines(area.height()));
    let mut mesh = Mesh::default();
    for y in &rows {
        for x in &columns {
            let alpha = g.center + (g.edge - g.center) * falloff(x.min(area.width() - x), y.min(area.height() - y), reach);
            mesh.colored_vertex(area.min + vec2(*x, *y), Color32::from_rgba_unmultiplied(235, 50, 45, (alpha.clamp(0.0, 1.0) * 255.0) as u8));
        }
    }
    let width = columns.len() as u32;
    for row in 0..rows.len() as u32 - 1 {
        for column in 0..width - 1 {
            let a = row * width + column;
            mesh.add_triangle(a, a + 1, a + width);
            mesh.add_triangle(a + 1, a + width + 1, a + width);
        }
    }
    ui.painter().add(mesh);
}

// ---------------------------------------------------------------- Windows

const OVERLAY: &str = "OpenGameBar Overlay";
const GLOW: &str = "OpenGameBar Warning";
const ARRANGE: &str = "OpenGameBar arranging";

pub(crate) fn window(title: &str, rect: Rect) -> ViewportBuilder {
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
        // bypass the window manager: the overlay can never take focus from the game (X11 only)
        .with_override_redirect(true)
}

/// On high screens the overlay grows too, even if the system does not scale.
fn grow(height: f32, dpi: f32) -> f32 {
    (height / 1200.0 / dpi).clamp(1.0, 2.5)
}

/// What a moved overlay is measured in: a part of the screen, so that it does not depend on the
/// scaling of the screen the main window happens to be on.
fn unit(screen: Rect) -> f32 {
    screen.height() / 1080.0
}

/// Position of the overlay in physical pixels. It always fits entirely on the screen.
/// Also returns how much the content has to shrink for that.
fn place(screen: Rect, dpi: f32, config: &Config) -> (Rect, f32) {
    let margin = (config.overlay_margin * dpi).min(screen.width().min(screen.height()) / 8.0);
    let space = screen.shrink(margin);
    let wanted = vec2(WIDTH, HEIGHT) * config.overlay_scale * dpi;
    let shrink = (space.width() / wanted.x).min(1.0);
    let size = vec2(wanted.x * shrink, wanted.y.min(space.height()));
    let free: Vec2 = space.size() - size;
    let (column, bottom) = (config.overlay_anchor % 3, config.overlay_anchor >= 3);
    let mut place = Rect::from_min_size(space.min + vec2(free.x * column as f32 / 2.0, if bottom { free.y } else { 0.0 }), size);
    let [x, y] = config.overlay_nudge.map(|n| n * unit(screen));
    if (x, y) != (0.0, 0.0) {
        // moved with the mouse; whatever the screen is now, it stays on it
        place = place.translate(vec2(x.clamp(screen.left() - place.left(), screen.right() - place.right()), 0.0));
        let least = (100.0 * dpi).min(screen.height());
        if bottom {
            let edge = (place.bottom() + y).clamp(screen.top() + least, screen.bottom());
            place = Rect::from_x_y_ranges(place.x_range(), (edge - size.y).max(screen.top())..=edge);
        } else {
            let edge = (place.top() + y).clamp(screen.top(), screen.bottom() - least);
            place = Rect::from_x_y_ranges(place.x_range(), edge..=(edge + size.y).min(screen.bottom()));
        }
    }
    (place, shrink)
}

/// Where the overlay was dropped: the nearest corner and the distance from it, so that it sits
/// in the same spot when it grows or the screen changes. `shown` in physical pixels.
fn settle(screen: Rect, shown: Rect, dpi: f32, margin: f32) -> (u8, [f32; 2]) {
    let margin = (margin * dpi).min(screen.width().min(screen.height()) / 8.0);
    let space = screen.shrink(margin);
    let column = (((shown.center().x - screen.left()) / screen.width() * 3.0) as u8).min(2);
    let bottom = shown.center().y > screen.center().y;
    let x = [shown.left() - space.left(), shown.center().x - screen.center().x, shown.right() - space.right()][column as usize];
    let y = if bottom { shown.bottom() - space.bottom() } else { shown.top() - space.top() };
    // close to the usual place it snaps in
    (column + if bottom { 3 } else { 0 }, [x, y].map(|d| d / unit(screen)).map(|d| if d.abs() < 10.0 { 0.0 } else { d }))
}

/// A window over the game that takes the mouse: the screen it was opened on and since when,
/// and when it last had the focus
#[derive(Clone, Copy)]
pub(crate) struct Opened {
    pub screen: Rect,
    since: Instant,
    focused: Option<Instant>,
}

impl Opened {
    pub fn now(screen: Rect) -> Self {
        Opened { screen, since: Instant::now(), focused: None }
    }

    /// Opacity while it fades in
    pub fn alpha(&self) -> f32 {
        (self.since.elapsed().as_secs_f32() / 0.12).min(1.0)
    }
}

fn arranging_now() -> egui::Id {
    egui::Id::unique("arranging now")
}

/// Has the user gone to another window? Then ours must not stay over it.
pub(crate) fn left(ui: &Ui, opened: egui::Id) -> bool {
    let Some(mut now) = ui.ctx().data(|d| d.get_temp::<Opened>(opened)) else { return false };
    ui.ctx().request_repaint_after(Duration::from_millis(200));
    // at first the focus still moves around and egui remembers that of the last time
    if now.since.elapsed() < Duration::from_millis(500) {
        return false;
    }
    if ui.input(|i| i.focused) {
        now.focused = Some(Instant::now());
        ui.ctx().data_mut(|d| d.insert_temp(opened, now));
    }
    now.focused.is_some_and(|t| t.elapsed() > Duration::from_millis(500))
}

/// Arranging with the mouse: the overlay with sample content over the darkened game.
fn arrange(ctx: &egui::Context, state: &State, game: Option<String>, screen: Rect, dpi: f32) {
    // one pixel less so Windows does not treat it as full screen
    let pixels = Rect::from_min_size(screen.min, screen.size() - vec2(0.0, 1.0));
    let id = ViewportId::from_hash_of("arrange");
    // unlike the overlay this window takes the mouse and the keyboard, that is what it is for
    let builder = window(ARRANGE, pixels / dpi).with_mouse_passthrough(false).with_active(true).with_window_type(egui::X11WindowType::Normal).with_override_redirect(false);
    let state = state.clone();
    ctx.show_viewport_deferred(id, builder, move |ui, _| {
        fit(ui, pixels, dpi);
        platform::no_frame(ARRANGE);
        ui.style_mut().interaction.selectable_labels = false; // dragging moves, it does not mark text
        let mut s = lock(&state);
        let game = game.as_deref();
        let before = s.config.look_for(game);
        let mut look = before;
        let mut view = s.config.clone().over(game);
        let content = Content::sample(&view);
        view.overlay_scale *= grow(screen.height(), dpi);
        let (place, shrink) = place(screen, dpi, &view);
        view.overlay_scale *= shrink;
        let points = ui.ctx().pixels_per_point();
        let all = ui.max_rect();
        ui.painter().rect_filled(all, 0.0, Color32::from_black_alpha(120));

        let align = [Align::Min, Align::Center, Align::Max][(view.overlay_anchor % 3) as usize];
        let area = place.translate(-screen.min.to_vec2()) / points;
        let known = egui::Id::unique("arranged height");
        let height = ui.ctx().data(|d| d.get_temp::<f32>(known)).unwrap_or(0.0);
        let shown = ui
            .scope_builder(egui::UiBuilder::new().max_rect(area).layout(Layout::top_down(align)), |ui| {
                if view.overlay_anchor >= 3 {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.add_space((area.height() - height).max(0.0));
                }
                content.show(ui, &view).rect
            })
            .inner;
        if (shown.height() - height).abs() > 0.5 {
            ui.ctx().data_mut(|d| d.insert_temp(known, shown.height()));
            ui.ctx().request_discard("arranged height");
        }
        // The whole window listens and the place of the press decides: a quick hand has left the
        // overlay again before the next frame.
        let frame = shown.expand(6.0);
        let hold = ui.interact(all, egui::Id::unique("arranged"), egui::Sense::drag());
        let held = egui::Id::unique("overlay held");
        if hold.drag_started() {
            let hit = ui.input(|i| i.pointer.press_origin()).is_some_and(|p| frame.contains(p));
            ui.ctx().data_mut(|d| d.insert_temp(held, hit));
        }
        let grabbed = (hold.dragged() || hold.drag_stopped()) && ui.ctx().data(|d| d.get_temp(held)).unwrap_or(false);
        let near = grabbed || hold.hover_pos().is_some_and(|p| frame.contains(p));
        if near {
            ui.ctx().set_cursor_icon(if grabbed { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
        }
        ui.painter().rect_stroke(frame, 8.0, egui::Stroke::new(if near { 2.5 } else { 1.5 }, DARK.accent), egui::StrokeKind::Outside);
        if grabbed {
            let moved = hold.drag_delta() * points / unit(screen);
            look.nudge = [look.nudge[0] + moved.x, look.nudge[1] + moved.y];
        }
        if grabbed && hold.drag_stopped() {
            let dropped = (shown * points).translate(screen.min.to_vec2());
            (look.anchor, look.nudge) = settle(screen, dropped, dpi, look.margin);
        }
        let wheel = ui.input(|i| i.smooth_scroll_delta.y);
        if wheel != 0.0 {
            look.scale = (look.scale * (1.0 + wheel * 0.001)).clamp(0.7, 1.6);
        }

        let mut done = left(ui, arranging_now()) || ui.input(|i| i.key_pressed(egui::Key::Escape) || i.key_pressed(egui::Key::Enter) || i.viewport().close_requested());
        egui::Area::new(egui::Id::unique("arrange help")).anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(ui.ctx(), |ui| {
            egui::Frame::new().fill(DARK.surface).corner_radius(8).inner_margin(egui::Margin::same(18)).show(ui, |ui| {
                ui.set_max_width(360.0);
                let place = game.map_or(tr("Everywhere", "Überall").to_string(), app_label);
                ui.label(bold(format!("{}: {place}", tr("Arrange the overlay", "Overlay anordnen")), 17.0).color(DARK.text));
                ui.label(
                    RichText::new(tr("Drag it where you want it. The mouse wheel changes its size.", "Zieh es, wohin du willst. Das Mausrad ändert die Größe.")).color(DARK.weak),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let button = |text, fill, color| egui::Button::new(bold(text, 14.0).color(color)).fill(fill);
                    done |= ui.add(button(tr("Done", "Fertig"), DARK.text, DARK.back)).clicked();
                    if ui.add(button(tr("Reset", "Zurücksetzen"), DARK.raised, DARK.text)).clicked() {
                        let start = Config::default().over(game);
                        look = crate::config::Look { detail: look.detail, ..start.look() };
                    }
                });
            });
        });
        if look != before {
            s.config.set_look(game, look);
            ui.ctx().request_repaint();
        }
        if done {
            s.live.arranging = None;
            ui.ctx().request_repaint_of(ViewportId::ROOT);
        }
    });
}

/// On a screen with different scaling the size is wrong after opening;
/// here it is corrected once using the actual scaling.
pub(crate) fn fit(ui: &Ui, pixels: Rect, assumed: f32) {
    let ctx = ui.ctx();
    let dpi = ctx.input(|i| i.viewport().native_pixels_per_point).unwrap_or(assumed);
    let id = fitted(ctx.viewport_id());
    let known = ctx.data(|d| d.get_temp::<(Rect, f32, f32)>(id)).unwrap_or((pixels, assumed, assumed));
    let now = (pixels, dpi, assumed);
    if known != now {
        ctx.data_mut(|d| d.insert_temp(id, now));
        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pixels.min / dpi));
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(pixels.size() / dpi));
    }
}

/// The windows only exist while there is something to see; otherwise they cost nothing in game.
/// Windows plays an animation for every new window, in the middle of the game. So the
/// windows stay there and are only cloaked; X11 has no such animation.
const KEEP: bool = cfg!(windows);
/// How long the glow stays ready after it was last needed
const GLOW_KEEPS: Duration = Duration::from_secs(60);

#[derive(Clone, Copy)]
struct Stage {
    /// Start; the new window's animation runs while there is nothing in it yet
    born: Instant,
    shown: bool,
}

fn stage(id: ViewportId) -> egui::Id {
    egui::Id::unique("stage").with(id)
}

/// Position and scalings the window was last fitted for
fn fitted(id: ViewportId) -> egui::Id {
    egui::Id::unique("fitted").with(id)
}

/// The window is gone; the next one with this name starts from scratch
pub(crate) fn forget(ctx: &egui::Context, id: ViewportId) {
    ctx.data_mut(|d| {
        d.remove::<Stage>(stage(id));
        d.remove::<(Rect, f32, f32)>(fitted(id));
    });
}

/// At the end of a frame: uncloaks the window once there is something in it. false = draw nothing yet
fn on_stage(ctx: &egui::Context, title: &str, wanted: bool) -> bool {
    if !KEEP {
        return wanted;
    }
    let key = stage(ctx.viewport_id());
    let new = ctx.data(|d| d.get_temp::<Stage>(key));
    let mut now = new.unwrap_or(Stage { born: Instant::now(), shown: true });
    let ready = now.born.elapsed() > Duration::from_millis(350);
    if wanted && !ready {
        ctx.request_repaint_after(Duration::from_millis(50));
    }
    if wanted && ready && !now.shown {
        platform::cloak(title, false);
        now.shown = true;
    } else if new.is_none() {
        platform::cloak(title, true);
        now.shown = false;
    }
    ctx.data_mut(|d| d.insert_temp(key, now));
    wanted && ready
}

/// Cloaks a window that is not needed right now. It draws once empty first, so that
/// no old picture flashes up next time.
fn rest(ctx: &egui::Context, id: ViewportId, title: &str) {
    let (key, cleared) = (stage(id), egui::Id::unique("cleared").with(id));
    let Some(now) = ctx.data(|d| d.get_temp::<Stage>(key)).filter(|s| s.shown) else { return };
    if ctx.data_mut(|d| std::mem::replace(d.get_temp_mut_or_default::<bool>(cleared), true)) {
        platform::cloak(title, true);
        ctx.data_mut(|d| {
            d.insert_temp(key, Stage { shown: false, ..now });
            d.insert_temp(cleared, false);
        });
    } else {
        ctx.request_repaint_of(id);
    }
}

/// `of`: the game whose settings the preview shows
pub fn windows(ctx: &egui::Context, state: &State, preview: Option<Instant>, of: Option<&str>) {
    let (config, content, alarm, arranging) = {
        let s = lock(state);
        let game = if preview.is_some() { of } else { s.live.situation.game.as_deref().filter(|_| s.live.situation.in_game) };
        let config = s.config.clone().over(game);
        let content = if preview.is_some() { Content::sample(&config) } else { Content::new(&config, &s.live) };
        (config, content, s.live.alarm_since.filter(|_| s.config.flash).is_some(), s.live.arranging.clone())
    };
    let glowing = alarm || preview.is_some() && config.flash;
    let visible = (config.overlay || preview.is_some()) && !content.is_empty() && arranging.is_none();
    let used = egui::Id::unique("glow used");
    if glowing {
        ctx.data_mut(|d| d.insert_temp(used, Instant::now()));
    }
    let glow_stays = glowing || KEEP && ctx.data(|d| d.get_temp::<Instant>(used)).is_some_and(|t| t.elapsed() < GLOW_KEEPS);
    let overlay_stays = visible || KEEP && config.overlay;
    let id = ViewportId::from_hash_of("overlay");
    if !overlay_stays {
        forget(ctx, id);
    }
    let missing = overlay_stays && KEEP && ctx.data(|d| d.get_temp::<Stage>(stage(id))).is_none();
    // If the main window is minimised or in the tray, eframe would not draw other windows either.
    if (glowing || visible || missing || arranging.is_some()) && ctx.input(|i| i.viewport().visible()) == Some(false) {
        ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
    }
    if !glow_stays {
        (0..16).for_each(|i| forget(ctx, ViewportId::from_hash_of(("glow", i))));
    }
    let window_there = egui::Id::unique("arrange window");
    if arranging.is_none() && ctx.data_mut(|d| std::mem::take(d.get_temp_mut_or_default::<bool>(window_there))) {
        forget(ctx, ViewportId::from_hash_of("arrange"));
        ctx.data_mut(|d| d.remove::<Opened>(arranging_now()));
    }
    if !glow_stays && !overlay_stays && arranging.is_none() {
        return;
    }
    let dpi = ctx.input(|i| i.viewport().native_pixels_per_point).unwrap_or(1.0);
    let [x, y, w, h] = platform::game_screen().unwrap_or([0.0, 0.0, 1920.0, 1080.0]);
    let screen = Rect::from_min_size(pos2(x, y), vec2(w, h));

    if let Some(game) = arranging {
        ctx.data_mut(|d| d.insert_temp(window_there, true));
        // it stays on the screen it began on, whichever window comes to the front meanwhile
        let start = Opened::now(screen);
        let begun = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(arranging_now(), || start));
        arrange(ctx, state, game, begun.screen, dpi);
    }
    if glow_stays {
        let mut screens = if config.flash_everywhere { platform::screens() } else { Vec::new() };
        if screens.is_empty() {
            screens.push([x, y, w, h]);
        }
        // a screen can turn off and come back
        (screens.len()..16).for_each(|i| forget(ctx, ViewportId::from_hash_of(("glow", i))));
        for (i, [x, y, w, h]) in screens.into_iter().enumerate().take(16) {
            // one pixel less so Windows does not treat it as full screen
            let pixels = Rect::from_min_size(pos2(x, y), vec2(w, h - 1.0));
            let state = state.clone();
            // each window needs its own title, `no_frame` recognises it by that
            let title = if i == 0 { GLOW.to_string() } else { format!("{GLOW} {}", i + 1) };
            let id = ViewportId::from_hash_of(("glow", i));
            if glowing {
                ctx.request_repaint_of(id);
            } else {
                rest(ctx, id, &title);
            }
            ctx.show_viewport_deferred(id, window(&title, pixels / dpi), move |ui, _| {
                fit(ui, pixels, dpi);
                platform::no_frame(&title);
                if !on_stage(ui.ctx(), &title, glowing) {
                    return;
                }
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
    }

    if overlay_stays {
        let mut config = config;
        config.overlay_scale *= grow(h, dpi);
        let (pixels, shrink) = place(screen, dpi, &config);
        config.overlay_scale *= shrink;
        let align = [Align::Min, Align::Center, Align::Max][(config.overlay_anchor % 3) as usize];
        let bottom = config.overlay_anchor >= 3;
        if !visible {
            rest(ctx, id, OVERLAY);
        }
        // the window only draws on request; without it, old content would stay
        let last = egui::Id::unique("overlay content");
        let now = (content.clone(), pixels, config.overlay_opacity);
        if ctx.data(|d| d.get_temp::<(Content, Rect, f32)>(last)).as_ref() != Some(&now) {
            ctx.data_mut(|d| d.insert_temp(last, now));
            ctx.request_repaint_of(id);
        }
        if content.0.iter().any(|(_, alpha)| *alpha < 1.0) {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
        ctx.show_viewport_deferred(id, window(OVERLAY, pixels / dpi), move |ui, _| {
            fit(ui, pixels, dpi);
            platform::no_frame(OVERLAY);
            if !on_stage(ui.ctx(), OVERLAY, visible) {
                return;
            }
            ui.with_layout(Layout::top_down(align), |ui| {
                // bottom of the screen: push down by the previous height
                let known = egui::Id::unique("overlay height");
                let height = ui.ctx().data(|d| d.get_temp::<f32>(known)).unwrap_or(0.0);
                if bottom {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.add_space((ui.available_height() - height).max(0.0));
                }
                let now = content.show(ui, &config).rect.height();
                if (now - height).abs() > 0.5 {
                    ui.ctx().data_mut(|d| d.insert_temp(known, now));
                    // this frame would be wrong, draw again right away instead of showing it
                    ui.ctx().request_discard("overlay height");
                    ui.ctx().request_repaint();
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grows_with_the_screen() {
        assert_eq!([grow(1080.0, 1.0), grow(720.0, 1.0), grow(2160.0, 1.8)], [1.0; 3]);
        assert!((grow(2160.0, 1.0) - 1.8).abs() < 0.01 && grow(1440.0, 1.0) > 1.15);
    }

    #[test]
    fn overlay_fits_every_screen() {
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
            // second screen to the left, above, portrait, Steam Deck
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
                        // sits on the correct side
                        assert_eq!(anchor >= 3, r.center().y > screen.center().y + 0.5 || (anchor >= 3 && (r.center().y - screen.center().y).abs() < 1.0));
                    }
                }
            }
        }
    }

    #[test]
    fn warning_starts_thin_and_ends_filling_the_screen() {
        let peak = |level| (0..110).map(|i| glow(level, 1.0, i as f32 / 100.0)).max_by(|a, b| a.edge.total_cmp(&b.edge)).unwrap();
        let (start, middle, end) = (peak(0.08), peak(0.5), peak(1.0));
        assert!(start.reach < 0.2 && start.center == 0.0);
        assert!(start.reach < middle.reach && middle.reach < end.reach && start.edge < end.edge);
        assert!(end.reach >= 1.0 && end.center > 0.3);
        // the game is still visible
        assert!(end.center < 0.6 && end.edge < 1.0);
    }

    #[test]
    fn the_glow_has_no_seams_and_fades_out() {
        // no jump anywhere along the diagonal or across it
        for i in 0..200 {
            let d = i as f32 / 100.0;
            let step = (falloff(d, d, 1.0) - falloff(d + 0.01, d + 0.01, 1.0)).abs().max((falloff(d, 0.5, 1.0) - falloff(d + 0.01, 0.5, 1.0)).abs());
            assert!(step < 0.045, "{d}: {step}");
        }
        assert_eq!((falloff(0.0, 5.0, 1.0), falloff(1.0, 1.0, 1.0)), (1.0, 0.0));
        assert!(glow(0.002, 1.0, 0.55).edge < 0.05);
    }

    #[test]
    fn notices_hide_file_paths_but_keep_reasons() {
        let path = std::env::temp_dir().join("a.png");
        assert!(matches!(notice(format!("Screenshot saved: {}", path.display())), Row::Text(Icon::Camera, _, t, _) if t == "Screenshot saved"));
        assert!(matches!(notice("Recording failed: no disk".into()), Row::Text(Icon::Notice, _, t, _) if t == "Recording failed: no disk"));
    }

    #[test]
    fn messages_come_and_go_softly() {
        assert!(Content::sample(&Config::default()).0.iter().all(|(_, alpha)| *alpha == 1.0));
        assert_eq!([fade(0.0, 2.5), fade(1.0, 2.5), fade(2.5, 2.5)], [0.0, 1.0, 0.0]);
        assert!((fade(FADE / 2.0, 2.5) - 0.5).abs() < 0.01);
    }

    #[test]
    fn where_it_is_dropped_it_stays() {
        let screen = Rect::from_min_size(pos2(-1920.0, 100.0), vec2(1920.0, 1080.0));
        for dpi in [1.0, 1.5] {
            for (x, y) in [(0.0, 0.0), (300.0, 200.0), (800.0, 500.0), (1300.0, 40.0), (900.0, 700.0), (1400.0, 640.0)] {
                let mut config = Config::default();
                let size = vec2(WIDTH, 200.0) * dpi;
                let dropped = Rect::from_min_size(screen.min + vec2(x, y), size).intersect(screen);
                (config.overlay_anchor, config.overlay_nudge) = settle(screen, dropped, dpi, config.overlay_margin);
                let (now, _) = place(screen, dpi, &config);
                assert!(screen.expand(0.1).contains_rect(now), "{now:?}");
                let bottom = config.overlay_anchor >= 3;
                let off = if bottom { now.bottom() - dropped.bottom() } else { now.top() - dropped.top() };
                assert!(off.abs() < 10.0 * dpi + 0.1, "{x} {y} at {dpi}: {off}");
                if dropped.width() == size.x {
                    assert!((now.left() - dropped.left()).abs() < 10.0 * dpi + 0.1, "{x} {y} at {dpi}: {now:?} {dropped:?}");
                }
            }
        }
        // the main window on a screen with other scaling does not move it
        let config = Config { overlay_nudge: [300.0, 200.0], overlay_margin: 0.0, ..Config::default() };
        assert_eq!(place(screen, 1.0, &config).0.min, place(screen, 1.5, &config).0.min);
        // a smaller screen later: still fully visible
        let config = Config { overlay_nudge: [1500.0, 900.0], ..Config::default() };
        let small = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0));
        assert!(small.expand(0.1).contains_rect(place(small, 1.0, &config).0));
    }

    #[test]
    fn less_detail_keeps_what_matters() {
        crate::i18n::set("en");
        let spotify = |muted| Row::Volume(AppVolume { app: "spotify".into(), volume: 0.32, muted }, "You are playing");
        assert_eq!(shorten(spotify(false), Detail::Full), spotify(false));
        assert_eq!(shorten(spotify(false), Detail::Short), Row::Line(Icon::Sound, DARK.accent, "Spotify 32 %".into(), "You are playing".into()));
        assert_eq!(shorten(spotify(false), Detail::Icon), Row::Icon(Icon::Sound, DARK.accent, "32 %".into()));
        assert_eq!(shorten(spotify(true), Detail::Icon), Row::Icon(Icon::Silent, DARK.warning, "muted".into()));
        let muted = Row::Text(Icon::Muted, DARK.warning, "Discord".into(), "why".into());
        assert_eq!(shorten(muted, Detail::Icon), Row::Icon(Icon::Muted, DARK.warning, String::new()));
        let notice = notice("Screenshot saved".into());
        assert_eq!(shorten(notice.clone(), Detail::Icon), notice, "useless without words");
    }

    #[test]
    fn the_overlay_says_who_is_talking() {
        let status = Status { talking: vec!["Anna".into(), "Ben".into()], ..Status::default() };
        assert!(matches!(told("discord", &status, false), Some(Row::Text(Icon::Voice, _, title, _)) if title == "Anna, Ben"));
    }

    #[test]
    fn warning_never_flashes_faster_than_once_a_second() {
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
    fn messages_only_over_a_game_and_only_from_chosen_programs() {
        crate::i18n::set("en");
        let new = |app: &str, from: &str| (Message { app: app.into(), from: from.into(), text: "Hi".into() }, Instant::now());
        let mut live = Live { messages: vec![new("signal", "Ben"), new("whatsapp", "Anna")], ..Live::default() };
        let mut config = Config::default();
        config.set_messages("signal", true);
        assert!(Content::new(&config, &live).is_empty(), "the desktop has its own notifications");
        live.situation.in_game = true;
        let row = Row::Text(Icon::Message, DARK.accent, "Ben".into(), "Signal: Hi".into());
        assert_eq!(Content::new(&config, &live).0.into_iter().map(|(r, _)| r).collect::<Vec<_>>(), [row]);
        config.set_messages("whatsapp", true);
        assert_eq!(Content::new(&config, &live).0.len(), 2);
        live.watched = true;
        let hidden = format!("{:?}", Content::new(&config, &live).0);
        assert!(hidden.contains("Signal") && !hidden.contains("Ben") && !hidden.contains("Hi"), "others can see the screen: {hidden}");
        config.message_private = false;
        assert!(format!("{:?}", Content::new(&config, &live).0).contains("Ben"));
        live.messages[0].1 = Instant::now() - messages::STAYS;
        assert_eq!(Content::new(&config, &live).0.len(), 1);
    }

    #[test]
    fn selection_and_order_decide_the_content() {
        crate::i18n::set("en");
        let mut config = Config::default();
        assert!(Content::new(&config, &Live::default()).is_empty());
        config.overlay_items.iter_mut().for_each(|i| i.show = Show::Off);
        assert!(Content::sample(&config).is_empty());
        config.overlay_items.iter_mut().filter(|i| matches!(i.part, Part::VoiceChat | Part::Volume)).for_each(|i| i.show = Show::Events);
        assert_eq!(Content::sample(&config).0.len(), 2);
        assert!(matches!(Content::sample(&config).0[0].0, Row::Volume(..)));
    }

    #[test]
    fn automatic_changes_say_which_app_and_why() {
        let config = Config::default();
        let app = |app: &str, volume| AppVolume { app: app.into(), volume, muted: false };
        let mut live = Live { situation: crate::rules::Situation { in_game: true, ..Default::default() }, ..Live::default() };
        let rows = |live: &Live| Content::new(&config, live).0.into_iter().map(|(row, _)| row).collect::<Vec<_>>();
        live.mix_event = Some(((vec![app("spotify", 0.4), app("cs2", 0.45)], "why"), Instant::now()));
        assert_eq!(rows(&live), [Row::Volume(app("spotify", 0.4), ""), Row::Volume(app("cs2", 0.45), "why")]);
        // whoever adjusts it themselves sees only that
        live.volume_event = Some((app("discord", 0.7), Instant::now()));
        assert_eq!(rows(&live), [Row::Volume(app("discord", 0.7), "")]);
        live.volume_event = None;
        live.situation.in_game = false;
        assert!(rows(&live).is_empty(), "not on the desktop");
    }

    #[test]
    fn muting_and_unmuting_is_shown() {
        let config = Config::default();
        let mut live = Live { situation: crate::rules::Situation { in_game: true, ..Default::default() }, ..Live::default() };
        let long_ago = |ms| Instant::now().checked_sub(Duration::from_millis(ms)).unwrap();
        let rows = |live: &Live| Content::new(&config, live).0.into_iter().map(|(row, _)| row).collect::<Vec<_>>();
        live.muted_apps = vec!["Discord".into()];
        assert!(matches!(&rows(&live)[..], [Row::Text(Icon::Muted, ..)]), "stays while muted");
        live.muted_apps.clear();
        let on = Change { apps: vec!["Discord".into()], what: What::Mic, muted: false };
        live.mute_event = Some((on.clone(), long_ago(400)));
        assert!(matches!(&rows(&live)[..], [Row::Text(Icon::Voice, _, app, _)] if app == "Discord"));
        live.mute_event = Some((on, long_ago(2_600)));
        assert!(rows(&live).is_empty(), "and then it is gone");
        // microphone opens when talking
        live.muted_apps = vec!["Discord".into()];
        live.gate = Some(false);
        assert!(rows(&live).is_empty());
        live.muted_apps.clear();
        live.gate = Some(true);
        assert!(matches!(&rows(&live)[..], [Row::Text(Icon::Voice, ..)]));
        live.gate = None;
        // in TeamSpeak too it shows briefly and then goes away, the state is no event
        live.mute_event = Some((Change { apps: vec!["TeamSpeak".into()], what: What::Mic, muted: true }, long_ago(400)));
        live.links.teamspeak = Link::Online(Status { mic_muted: true, ..Status::default() });
        assert!(matches!(&rows(&live)[..], [Row::Text(Icon::Muted, _, app, _)] if app == "TeamSpeak"));
        live.mute_event = Some((Change { apps: vec!["TeamSpeak".into()], what: What::Mic, muted: true }, long_ago(2_600)));
        live.chats.insert("teamspeak".into(), true);
        assert!(rows(&live).is_empty(), "nothing stays on the screen");
        // whoever wants it all the time gets it once, not twice
        let mut config = Config::default();
        config.overlay_items.iter_mut().filter(|i| i.part == Part::VoiceChat).for_each(|i| i.show = Show::Always);
        let rows = |live: &Live| Content::new(&config, live).0.into_iter().map(|(row, _)| row).collect::<Vec<_>>();
        live.mute_event = Some((Change { apps: vec!["TeamSpeak".into()], what: What::Mic, muted: true }, long_ago(400)));
        live.links.teamspeak = Link::Online(Status { mic_muted: true, ..Status::default() });
        assert_eq!(rows(&live).len(), 1);
        // it is missing on the desktop, so the short notice appears
        live.situation.in_game = false;
        assert!(matches!(&rows(&live)[..], [Row::Text(Icon::Muted, ..)]));
    }

    #[test]
    fn a_small_line_says_whether_the_music_is_turned_down() {
        crate::i18n::set("en");
        let config = Config::default();
        let line = |live: &Live, always| match &status(&config, live, always, Detail::Full)[..] {
            [Row::Text(_, _, title, detail)] => format!("{title}|{detail}"),
            _ => String::new(),
        };
        let icons = |live: &Live| -> Vec<Icon> {
            status(&config, live, false, Detail::Icon).into_iter().filter_map(|row| if let Row::Icon(icon, ..) = row { Some(icon) } else { None }).collect()
        };
        let mut live = Live { situation: crate::rules::Situation { in_game: true, ..Default::default() }, ..Live::default() };
        assert_eq!((line(&live, false), line(&live, true)), (String::new(), String::new()), "no player");
        live.music_reason = Some(When::Playing);
        assert_eq!(line(&live, false), "", "nothing to turn down");
        live.apps = vec![AppVolume { app: config.music_player.clone(), volume: 0.4, muted: false }];
        assert_eq!(line(&live, false), "", "the rule applies, but the music is off");
        live.music_heard = true;
        assert_eq!(line(&live, false), "", "started again by the user at its own volume");
        live.mixed = [(config.music_player.clone(), 1.0)].into();
        assert_eq!(line(&live, false), "Music quieter|You are playing");
        live.apps[0].muted = true;
        assert_eq!(line(&live, false), "", "nothing can be heard");
        live.apps[0].muted = false;
        live.situation.starting = true;
        assert_eq!(line(&live, false), "Music quieter|The round is about to start");
        live.situation.starting = false;
        live.party = true;
        live.music_reason = Some(When::SomeoneTalks);
        assert_eq!(line(&live, false), "Music quieter|Someone is talking · Party Mode");
        assert_eq!(icons(&live), [Icon::Quieter, Icon::Person, Icon::Party]);
        live.music_reason = None;
        assert_eq!(line(&live, false), "Music plays|Party Mode");
        live.party = false;
        assert_eq!((line(&live, false).as_str(), line(&live, true).as_str()), ("", "Music plays|"));
        live.apps.clear();
        (live.music_held, live.music_reason) = (true, Some(When::Playing));
        assert_eq!(line(&live, false), "Music paused|You are playing", "some players then disappear from the mixer");

        // one line by default, and not twice while the volume is changing
        let rows = |live: &Live| Content::new(&config, live).0.into_iter().map(|(row, _)| row).collect::<Vec<_>>();
        assert!(matches!(&rows(&live)[..], [Row::Line(Icon::Pause, _, title, more)] if title == "Music paused" && more == "You are playing"));
        let volume = AppVolume { app: config.music_player.clone(), volume: 0.4, muted: false };
        live.music_held = false;
        (live.apps, live.music_heard) = (vec![volume.clone()], true);
        live.mix_event = Some(((vec![volume], "You are playing"), Instant::now()));
        assert!(matches!(rows(&live)[..], [Row::Volume(..)]));
        // only the game changes: that says nothing about the music
        let game = AppVolume { app: "cs2".into(), volume: 0.3, muted: false };
        live.mix_event = Some(((vec![game], "Someone is talking"), Instant::now()));
        assert!(rows(&live).iter().any(|row| matches!(row, Row::Line(Icon::Quieter, ..))));
    }

    #[test]
    fn shows_the_voice_chat_in_use() {
        crate::i18n::set("en");
        let title = |live: &Live, always| match voice_chat(live, always) {
            Some(Row::Text(_, _, title, detail)) => format!("{title}|{detail}"),
            _ => String::new(),
        };
        let teamspeak = |talking: &[&str], alone| Link::Online(Status { alone, talking: talking.iter().map(|s| s.to_string()).collect(), ..Status::default() });
        let mut live = Live::default();
        assert_eq!((title(&live, false), title(&live, true)), (String::new(), String::new()));
        live.chats.insert("discord".into(), false);
        assert_eq!((title(&live, false).as_str(), title(&live, true).as_str()), ("", "Discord|"));
        live.heard_from = vec!["discord".into()];
        assert_eq!(title(&live, false), "Discord|Someone is talking");
        live.heard_from = vec!["mumble".into()];
        assert_eq!(title(&live, false), "Mumble|Someone is talking", "any program");
        // without a key TeamSpeak is known by its sound like the others
        live.heard_from = vec!["teamspeak".into()];
        assert_eq!(title(&live, false), "TeamSpeak|Someone is talking");
        live.links.teamspeak = teamspeak(&["Anna"], false);
        assert_eq!(title(&live, false), "Anna|");
        // with a key it knows better: that was only a sound of the program
        live.links.teamspeak = teamspeak(&[], false);
        assert_eq!(title(&live, false), "");
        assert_eq!(title(&live, true), "TeamSpeak|", "with others there");
        live.heard_from.clear();
        live.links.teamspeak = teamspeak(&[], true);
        assert_eq!(title(&live, true), "Discord|", "alone in TeamSpeak, so the call counts");
        live.chats.insert("discord".into(), true);
        assert_eq!(title(&live, true), "Discord|Mic off");
        // connected, Discord tells names as well
        live.links.discord = teamspeak(&["Ben"], false);
        assert_eq!(title(&live, false), "Ben|");
        live.links.discord = teamspeak(&[], false);
        live.heard_from = vec!["discord".into()];
        assert_eq!((title(&live, false).as_str(), title(&live, true).as_str()), ("", "Discord|"), "only a sound of the program");
    }

    #[test]
    fn a_chat_only_when_there_is_something() {
        let online = |mic_muted, talking: &[&str]| Status { mic_muted, sound_muted: false, i_talk: false, alone: false, talking: talking.iter().map(|s| s.to_string()).collect() };
        assert!(told("teamspeak", &online(false, &[]), false).is_none());
        assert!(told("teamspeak", &online(false, &[]), true).is_some());
        assert!(told("teamspeak", &online(true, &[]), false).is_none(), "being muted is a state, not an event");
        assert!(told("teamspeak", &online(true, &[]), true).is_some());
        assert!(matches!(told("teamspeak", &online(true, &["Anna"]), false), Some(Row::Text(Icon::Voice, _, name, _)) if name == "Anna"));
        assert!(told("teamspeak", &online(false, &["Anna"]), false).is_some());
    }
}
