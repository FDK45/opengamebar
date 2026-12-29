//! Controls that both the app and the quick menu show: the music and the volume of a program.
use crate::config::When;
use crate::config::{Action, Binding, app_label};
use crate::engine::{AppVolume, Event, Live};
use crate::i18n::tr;
use crate::widgets::{Icon, VALUE, bold, colors, icon_button, lamp};
use eframe::egui::{self, Align, Layout, Rect, RichText, Sense, Ui, vec2};
use std::sync::mpsc::Sender;

/// Why the music is quieter right now
pub fn music_status(live: &Live, player: &str) -> Option<String> {
    let names = live.links.talking().join(", ");
    let talking = if names.is_empty() { tr("someone talks in voice chat", "jemand spricht im Voice-Chat").into() } else { format!("{names} {}", tr("talking", "am Reden")) };
    let why = match live.music_reason? {
        When::ITalk => tr("you are talking", "du sprichst").into(),
        When::Playing => tr("you are playing", "du spielst").into(),
        When::Tight => tr("it gets tight", "es wird eng").into(),
        When::Out => tr("you are not playing right now", "du spielst gerade nicht").into(),
        When::Watching => tr("you are watching", "du schaust zu").into(),
        When::AnyoneTalks | When::SomeoneTalks => talking,
        when => crate::rules::around(when).unwrap_or_default().into(),
    };
    let what = format!("{} {}", app_label(player), tr("is quieter", "ist leiser"));
    let mode = if live.party { format!("{} · ", tr("Party Mode", "Party-Modus")) } else { String::new() };
    Some(format!("{mode}{what}: {why}"))
}

#[derive(Clone)]
pub struct Controls(pub Sender<Event>);

pub fn percent(ui: &mut Ui, value: &mut f32, range: std::ops::RangeInclusive<f32>) -> bool {
    ui.add(
        egui::Slider::new(value, range)
            .custom_formatter(|v, _| format!("{:.0} %", v * 100.0))
            .custom_parser(|t| t.trim_end_matches(['%', ' ']).parse::<f64>().ok().map(|v| v / 100.0)),
    )
    .changed()
}

impl Controls {
    pub fn send(&self, event: Event) {
        let _ = self.0.send(event);
    }

    pub fn act(&self, action: Action) {
        self.send(Event::Run(Binding::new(0, 0, action, "", 5, false)));
    }

    pub fn volume_row(&self, ui: &mut Ui, app: &mut AppVolume, name_width: f32) {
        ui.horizontal(|ui| {
            ui.set_min_height(38.0);
            let (icon, name) = if app.muted { (Icon::Silent, tr("Unmute", "Ton an")) } else { (Icon::Sound, tr("Mute", "Stumm")) };
            if icon_button(ui, icon, name, 30.0).clicked() {
                app.muted = !app.muted;
                self.send(Event::SetMute(app.app.clone(), app.muted));
            }
            if name_width > 0.0 {
                ui.allocate_ui_with_layout(vec2(name_width, 30.0), Layout::left_to_right(Align::Center), |ui| {
                    ui.set_width(name_width);
                    ui.add(egui::Label::new(app_label(&app.app)).truncate());
                });
            }
            ui.spacing_mut().interact_size.x = VALUE;
            ui.spacing_mut().slider_width = (ui.available_width() - VALUE - ui.spacing().item_spacing.x).max(80.0);
            if app.muted {
                ui.visuals_mut().selection.bg_fill = colors(ui).line;
            }
            if percent(ui, &mut app.volume, 0.0..=1.0) {
                self.send(Event::SetVolume(app.app.clone(), app.volume));
            }
        });
    }

    /// Game on the left, voice chat on the right; in the middle both are as loud as the user set them
    pub fn fader(ui: &mut Ui, chat_mix: &mut i32) {
        ui.horizontal(|ui| {
            ui.set_min_height(38.0);
            let p = colors(ui);
            let (game, chat) = (*chat_mix <= 0, *chat_mix >= 0);
            let name = |ui: &mut Ui, text: &str, on: bool| ui.label(RichText::new(text).color(if on { p.text } else { p.weak }));
            name(ui, tr("Game", "Spiel"), game);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                name(ui, tr("Voice chat", "Voice-Chat"), chat);
                ui.spacing_mut().slider_width = ui.available_width();
                let slider = ui.add(egui::Slider::new(chat_mix, -100..=100).show_value(false).trailing_fill(false));
                // the middle has to be easy to hit
                if slider.dragged() && chat_mix.abs() < 6 || slider.double_clicked() {
                    *chat_mix = 0;
                }
            });
        });
    }

    /// Title, buttons and volume of the music player
    pub fn media(&self, ui: &mut Ui, live: &mut Live, player: &str) {
        let p = colors(ui);
        ui.horizontal(|ui| {
            let (cover, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
            ui.painter().rect_filled(cover, 5.0, p.raised);
            Icon::Music.paint(ui.painter(), Rect::from_center_size(cover.center(), vec2(28.0, 28.0)), if live.track.is_some() { p.accent } else { p.weak });
            ui.add_space(6.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(live.track.is_some(), |ui| {
                    if icon_button(ui, Icon::Next, tr("Next track", "Nächster Titel"), 36.0).clicked() {
                        self.act(Action::Next);
                    }
                    let playing = live.track.as_ref().is_some_and(|t| t.playing);
                    let (icon, name) = if playing { (Icon::Pause, "Pause") } else { (Icon::Play, tr("Play", "Abspielen")) };
                    if icon_button(ui, icon, name, 44.0).clicked() {
                        self.act(Action::PlayPause);
                    }
                    if icon_button(ui, Icon::Previous, tr("Previous track", "Voriger Titel"), 36.0).clicked() {
                        self.act(Action::Previous);
                    }
                });
                ui.with_layout(Layout::top_down(Align::Min).with_main_align(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let (title, detail) = match &live.track {
                        Some(t) if !t.title.is_empty() => (t.title.as_str(), t.artist.as_str()),
                        Some(_) => (tr("Playing", "Wiedergabe"), ""),
                        None => (tr("Nothing is playing", "Es läuft nichts"), tr("Start your music player", "Starte deinen Musik-Player")),
                    };
                    ui.add_space(if detail.is_empty() { 20.0 } else { 9.0 }); // centred next to the 64 px high picture
                    ui.add(egui::Label::new(bold(title, 18.0)).truncate());
                    if !detail.is_empty() {
                        ui.add(egui::Label::new(RichText::new(detail).color(p.weak)).truncate());
                    }
                });
            });
        });
        if let Some(app) = live.apps.iter_mut().find(|a| a.app == player) {
            ui.add_space(4.0);
            self.volume_row(ui, app, 0.0);
        }
        if let Some(why) = music_status(live, player) {
            lamp(ui, true, &why);
        }
    }
}
