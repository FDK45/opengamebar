//! Quick menu over the game: music, volumes and the switches you want without leaving it.
//! An ordinary window in front of the game; the game itself is not touched.
use crate::config::Action;
use crate::controls::Controls;
use crate::engine::{Live, State, lock};
use crate::i18n::tr;
use crate::overlay::{Opened, fit, forget, left, window as borderless};
use crate::platform;
use crate::reminders::duration;
use crate::widgets::{DARK, Icon, hint, tile};
use eframe::egui::{self, Frame, Margin, Rect, ScrollArea, Stroke, ViewportCommand, ViewportId, pos2, vec2};
use std::time::Duration;

const TITLE: &str = "OpenGameBar quick menu";
const WIDTH: f32 = 460.0;
/// Until the content has been measured
const HEIGHT: f32 = 480.0;
/// More would fill the screen; the mixer page has them all
const VOLUMES: usize = 4;

/// The menu must not be in its own screenshot
const GONE: Duration = Duration::from_millis(600);

fn opened() -> egui::Id {
    egui::Id::unique("quick menu opened")
}

fn measured() -> egui::Id {
    egui::Id::unique("quick menu height")
}

/// In the middle of the screen, never larger than it. Everything in physical pixels.
fn place(screen: Rect, height: f32, dpi: f32) -> Rect {
    let size = (vec2(WIDTH, height) * dpi).min(screen.size() - vec2(0.0, 2.0));
    Rect::from_center_size(screen.center(), size)
}

pub fn window(ctx: &egui::Context, state: &State, controls: &Controls) {
    let id = ViewportId::from_hash_of("quick menu");
    if !lock(state).live.menu {
        if ctx.data(|d| d.get_temp::<Opened>(opened())).is_some() {
            ctx.data_mut(|d| d.remove::<Opened>(opened()));
            forget(ctx, id);
        }
        return;
    }
    // eframe draws no other windows while the main one is hidden
    if ctx.input(|i| i.viewport().visible()) == Some(false) {
        ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
    }
    let [x, y, w, h] = platform::game_screen().unwrap_or([0.0, 0.0, 1920.0, 1080.0]);
    let here = Rect::from_min_size(pos2(x, y), vec2(w, h));
    let screen = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(opened(), || Opened::now(here))).screen;
    let dpi = ctx.input(|i| i.viewport().native_pixels_per_point).unwrap_or(1.0);
    let height = ctx.data(|d| d.get_temp::<f32>(measured())).unwrap_or(HEIGHT);
    let pixels = place(screen, height, dpi);
    let builder = borderless(TITLE, pixels / dpi).with_mouse_passthrough(false).with_active(true).with_window_type(egui::X11WindowType::Normal).with_override_redirect(false);
    let (state, controls) = (state.clone(), controls.clone());
    ctx.show_viewport_deferred(id, builder, move |ui, _| {
        fit(ui, pixels, dpi);
        platform::no_frame(TITLE);
        ui.ctx().request_repaint_after(Duration::from_millis(100)); // the music goes on
        // dark over the game, whatever the app itself looks like
        ui.set_style(ui.ctx().style_of(egui::Theme::Dark));
        let frame = Frame::new().fill(DARK.back).stroke(Stroke::new(1.0, DARK.line)).corner_radius(8).inner_margin(Margin::same(18));
        let alpha = ui.ctx().data(|d| d.get_temp::<Opened>(opened())).map_or(1.0, |o| o.alpha());
        ui.set_opacity(alpha);
        if alpha < 1.0 {
            ui.ctx().request_repaint();
        }
        let close = ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            let shown = frame.show(ui, |ui| content(ui, &state, &controls));
            let now = shown.response.rect.height();
            if (now - height).abs() > 1.0 {
                ui.ctx().data_mut(|d| d.insert_temp(measured(), now));
                ui.ctx().request_repaint_of(ViewportId::ROOT);
            }
            shown.inner
        });
        if close.inner || left(ui, opened()) || ui.input(|i| i.key_pressed(egui::Key::Escape) || i.viewport().close_requested()) {
            lock(&state).live.menu = false;
            ui.ctx().request_repaint_of(ViewportId::ROOT);
        }
    });
}

/// Time, playing time and batteries in one line
fn header(live: &Live) -> String {
    let played = (live.played.as_secs() >= 60).then(|| format!("{} {}", tr("You have been playing for", "Du spielst seit"), duration(live.played)));
    let batteries = live.batteries.iter().filter_map(|b| Some(format!("{} {} %", b.name, b.percent?)));
    std::iter::once(crate::overlay::clock(live)).chain(played).chain(batteries).collect::<Vec<_>>().join(" · ")
}

/// true = the choice closes the menu
fn content(ui: &mut egui::Ui, state: &State, controls: &Controls) -> bool {
    let mut shared = lock(state);
    let s = &mut *shared;
    let mut close = false;
    hint(ui, &header(&s.live));
    ui.add_space(4.0);
    controls.media(ui, &mut s.live, &s.config.music_player);
    let others = s.live.apps.iter_mut().filter(|a| a.app != s.config.music_player);
    for app in others.take(VOLUMES) {
        controls.volume_row(ui, app, 110.0);
    }
    if !s.live.chats.is_empty() || s.config.chat_mix != 0 {
        Controls::fader(ui, &mut s.config.chat_mix);
    }
    ui.add_space(6.0);
    let gap = 8.0;
    let width = ((ui.available_width() - 2.0 * gap) / 3.0).floor();
    let (c, live) = (&s.config, &s.live);
    let state_of = |on: bool| if on { tr("On", "An") } else { tr("Off", "Aus") };
    let filter = match &live.filter {
        crate::filter::Status::NeedsCable if c.noise_filter => tr("Driver missing", "Treiber fehlt"),
        crate::filter::Status::Failed(_) if c.noise_filter => tr("Not running", "Läuft nicht"),
        _ => state_of(c.noise_filter),
    };
    let warning = if c.voice_profile.is_none() {
        tr("Calibrate first", "Zuerst einmessen")
    } else if s.live.loud_rests {
        tr("From tonight", "Ab heute Nacht")
    } else {
        state_of(c.warn_loud)
    };
    let time = live.recording.map(|t| t.elapsed().as_secs());
    let recording = time.map_or(tr("Start", "Starten").into(), |t| format!("{:02}:{:02}", t / 60, t % 60));
    // icon, name, state, on, action, does it close the menu
    let tiles = [
        (Icon::Rules, tr("Mix rules", "Mix-Regeln"), state_of(c.auto_mix), c.auto_mix, Action::AutoMix, false),
        (Icon::Party, tr("Party Mode", "Party-Modus"), state_of(c.party), c.party, Action::Party, false),
        (Icon::Voice, tr("Noise filter", "Rauschfilter"), filter, c.noise_filter, Action::NoiseFilter, false),
        (Icon::Sound, tr("Too loud", "Zu laut"), warning, c.warn_loud, Action::LoudWarning, false),
        (Icon::Overlay, "Overlay", state_of(c.overlay), c.overlay, Action::Overlay, false),
        (Icon::Edit, tr("Arrange", "Anordnen"), tr("Move the overlay", "Overlay verschieben"), false, Action::Arrange, true),
        (Icon::Camera, "Screenshot", tr("Take now", "Jetzt aufnehmen"), false, Action::Screenshot, true),
        (Icon::Record, tr("Recording", "Aufnahme"), &recording, time.is_some(), Action::Record, true),
        (Icon::Settings, "OpenGameBar", tr("All settings", "Alle Einstellungen"), false, Action::Panel, true),
    ];
    ui.spacing_mut().item_spacing = vec2(gap, gap);
    if live.replay.is_some() {
        let text = format!("{} s", c.replay_seconds);
        if tile(ui, ui.available_width(), Icon::Clip, tr("Save the last seconds", "Letzte Sekunden sichern"), &text, false).clicked() {
            controls.act(Action::SaveReplay);
            close = true;
        }
    }
    for line in tiles.chunks(3) {
        ui.horizontal(|ui| {
            for (icon, name, text, on, action, closes) in line {
                if tile(ui, width, *icon, name, text, *on).clicked() {
                    close |= closes;
                    if matches!(action, Action::Screenshot | Action::Record) {
                        let (controls, action) = (controls.clone(), *action);
                        std::thread::spawn(move || {
                            std::thread::sleep(GONE);
                            controls.act(action);
                        });
                    } else {
                        controls.act(*action);
                    }
                }
            }
        });
    }
    ui.add_space(2.0);
    hint(ui, tr("Esc or a click into the game closes it", "Esc oder ein Klick ins Spiel schließt es"));
    close
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_fits_every_screen() {
        for (x, y, w, h) in [(0.0, 0.0, 1280.0, 720.0), (0.0, 0.0, 1920.0, 1080.0), (0.0, 0.0, 3840.0, 2160.0), (-1920.0, 200.0, 1920.0, 1080.0), (0.0, -1920.0, 1080.0, 1920.0)] {
            let screen = Rect::from_min_size(pos2(x, y), vec2(w, h));
            for dpi in [1.0, 1.5, 2.0, 3.0] {
                for height in [300.0, 480.0, 900.0] {
                    let placed = place(screen, height, dpi);
                    assert!(screen.expand(0.01).contains_rect(placed), "{w}x{h} {dpi} {height}: {placed:?}");
                    assert!((placed.center() - screen.center()).length() < 1.0);
                }
            }
        }
    }
}
