//! The main window.
use crate::config::{
    Action, Binding, Config, Detail, GAME, MUSIC, Only, PARTY, PLAYERS, Preset, Rule, Shipped, Show, VOICE_CHATS, VOLUME_DOWN, VOLUME_UP, When, app_label, conflict,
};
use crate::controls::{Controls, percent};
use crate::engine::{self, Cable, Capture, Event, Live, Shared, State, lock};
use crate::i18n::{self, tr};
use crate::keys::{chord_parts, key_label};
use crate::links::Link;
use crate::overlay::{self, Content};
use crate::platform;
use crate::update::{self, Status};
use crate::widgets::*;
use crate::{menu, messages};
use eframe::egui::{self, Align, Frame, Layout, Margin, Rect, RichText, Sense, Ui, ViewportBuilder, ViewportCommand, vec2};
use std::collections::VecDeque;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Home,
    Mixer,
    Shortcuts,
    Voice,
    Rules,
    Games,
    Capture,
    Overlay,
    Settings,
}

impl Page {
    const ALL: [Page; 9] = [Page::Home, Page::Mixer, Page::Rules, Page::Games, Page::Shortcuts, Page::Voice, Page::Overlay, Page::Capture, Page::Settings];

    fn name(self) -> &'static str {
        match self {
            Page::Home => tr("Home", "Start"),
            Page::Mixer => "Mixer",
            Page::Shortcuts => tr("Shortcuts", "Tastenkürzel"),
            Page::Voice => tr("Voice", "Stimme"),
            Page::Rules => tr("Mix rules", "Mix-Regeln"),
            Page::Games => tr("Games", "Spiele"),
            Page::Capture => tr("Capture", "Aufnahme"),
            Page::Overlay => "Overlay",
            Page::Settings => tr("Settings", "Einstellungen"),
        }
    }

    fn icon(self) -> Icon {
        match self {
            Page::Home => Icon::Home,
            Page::Mixer => Icon::Mixer,
            Page::Shortcuts => Icon::Keys,
            Page::Voice => Icon::Voice,
            Page::Rules => Icon::Rules,
            Page::Games => Icon::Games,
            Page::Capture => Icon::Camera,
            Page::Overlay => Icon::Overlay,
            Page::Settings => Icon::Settings,
        }
    }
}

/// A shortcut being edited; `index` None = new
struct Editor {
    index: Option<usize>,
    binding: Binding,
    recording: bool,
}

/// What the settings know about the Xbox Game Bar of Windows
#[derive(Default)]
struct Xbox {
    on: Option<bool>,
    read: Option<Instant>,
    error: Option<String>,
}

struct App {
    state: State,
    controls: Controls,
    engine: Option<std::thread::JoinHandle<()>>,
    page: Page,
    editor: Option<Editor>,
    /// Game whose rules are being edited; None = all
    rules_of: Option<String>,
    /// Game shown on the page of the games; None = all
    games_of: Option<String>,
    /// Voice keys of that game, read from its files now and then
    game_keys: Option<(Instant, String, Vec<u32>, bool)>,
    /// Page of the last picture
    page_before: Page,
    /// Voice chats shown since the start, so that switching one off does not remove its row
    seen_chats: std::collections::BTreeSet<String>,
    /// Microphone names, read when the page is opened
    microphones: Option<Vec<String>>,
    /// Waiting for the key to talk: for all games (Some(None)) or for one
    recording_voice_key: Option<Option<String>>,
    /// Voice chats that were selected when muting was turned off on the home page
    muted_before: Option<(bool, Vec<String>)>,
    /// Tab and rules that a preset replaced last
    own_mix: Option<(Option<String>, Vec<Rule>)>,
    preview: Option<Instant>,
    /// Game whose place for the overlay is being edited; None = all others
    overlay_of: Option<String>,
    no_teamspeak_key: bool,
    /// TeamSpeak 3 is set up on this computer; looked up once
    has_teamspeak: Option<bool>,
    /// Language the fonts were loaded for
    fonts_for: &'static str,
    /// Name for the preset that is about to be saved
    preset_name: Option<String>,
    autostart: bool,
    xbox: Xbox,
    gallery: Arc<Mutex<crate::gallery_ui::Gallery>>,
    visible: bool,
    /// Frames until the window is really hidden after a quiet start
    quiet: u8,
    quitting: bool,
    /// GPU, CPU, RAM of the last 30 seconds
    history: [VecDeque<f32>; 3],
    measured: Instant,
    /// How loud the user's voice sounded recently, while the page is open
    voice: VecDeque<Heard>,
    voice_at: Instant,
    /// None = not tried yet
    glass: Option<bool>,
    /// Name of another program for messages, being typed
    message_app: String,
    /// Settings of the too-loud warning that hardly anyone needs
    loud_more: bool,
    #[cfg(feature = "shots")]
    shots: usize,
}

/// 12 seconds, ten values per second
const VOICE_LENGTH: usize = 120;
const NAVIGATION: f32 = 188.0;
/// Longer lines are harder to read
const CONTENT: f32 = 760.0;

pub fn run() -> eframe::Result {
    let config = Config::load();
    i18n::set(&config.language);
    // the folder may have moved; tests and development leave the start menu alone
    if !cfg!(debug_assertions) && std::env::var_os("OPENGAMEBAR_DIR").is_none() {
        platform::set_menu_entry(config.menu_entry);
        platform::refresh_installed_version(crate::update::CURRENT);
    }
    let tray = std::env::args().any(|a| a == "--tray");
    let state: State = Arc::new(Mutex::new(Shared { config, live: Live::default() }));
    let (sender, events) = channel();
    let (shared, own) = (state.clone(), sender.clone());
    let engine = std::thread::spawn(move || engine::run(shared, own, events));
    let icon = egui::IconData { rgba: platform::icon(), width: platform::ICON_SIZE as u32, height: platform::ICON_SIZE as u32 };
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow, // only with this is the overlay reliably transparent
        viewport: ViewportBuilder::default()
            .with_inner_size([940.0, 700.0])
            .with_min_inner_size([760.0, 480.0])
            // wider would only add empty space; taller shows more
            .with_max_inner_size([NAVIGATION + CONTENT + 66.0, 4000.0])
            .with_maximize_button(false)
            .with_icon(icon)
            .with_transparent(true)
            .with_active(!tray || !platform::TRAY)
            .with_visible(!tray || !platform::TRAY),
        ..Default::default()
    };
    eframe::run_native(
        "OpenGameBar",
        options,
        Box::new(move |cc| {
            apply_style(&cc.egui_ctx);
            if tray && platform::TRAY {
                platform::cloak("OpenGameBar", true);
            }
            Ok(Box::new(App {
                state,
                controls: Controls(sender),
                engine: Some(engine),
                page: Page::Home,
                editor: None,
                rules_of: None,
                games_of: None,
                game_keys: None,
                page_before: Page::Home,
                seen_chats: Default::default(),
                microphones: None,
                recording_voice_key: None,
                muted_before: None,
                own_mix: None,
                preview: None,
                overlay_of: None,
                no_teamspeak_key: false,
                has_teamspeak: None,
                fonts_for: i18n::code(),
                preset_name: None,
                autostart: platform::autostart(),
                xbox: Xbox::default(),
                gallery: Default::default(),
                visible: !tray || !platform::TRAY,
                quiet: if tray && platform::TRAY { 5 } else { 0 },
                quitting: false,
                history: Default::default(),
                measured: Instant::now(),
                voice: VecDeque::new(),
                voice_at: Instant::now(),
                glass: None,
                message_app: String::new(),
                loud_more: false,
                #[cfg(feature = "shots")]
                shots: 0,
            }))
        }),
    )
}

/// Voice chats that are there: running, or chosen before
fn chats(config: &Config, live: &Live) -> Vec<String> {
    let running = live.apps.iter().map(|a| crate::config::voice_app(&a.app)).filter(|a| VOICE_CHATS.contains(&a.as_str()));
    let mut seen = std::collections::BTreeSet::new();
    config.mute_apps.iter().chain(&config.mute_except).cloned().chain(running).filter(|a| seen.insert(a.clone())).collect()
}

/// One switch for all voice chats, individual ones below: running ones, selected ones and all
/// that currently have a microphone open
fn voice_apps(ui: &mut Ui, config: &mut Config, live: &Live, seen: &mut std::collections::BTreeSet<String>) {
    let open = &live.mic_apps;
    let all = tr("All voice chats", "Alle Voice-Chats");
    row(ui, all, tr("Also new ones. Never the game itself", "Auch neue. Nie das Spiel selbst"), |ui| {
        switch(ui, &mut config.mute_all, all);
    });
    line(ui);
    let mut apps = chats(config, live);
    apps.extend(open.iter().cloned());
    seen.extend(apps);
    for app in seen.iter().filter(|a| config.mutable(a)).cloned().collect::<Vec<_>>() {
        let mut on = config.mutes(&app);
        let detail = if open.contains(&app) { tr("Has your microphone open", "Hat dein Mikrofon offen") } else { "" };
        row(ui, &app_label(&app), detail, |ui| {
            if switch(ui, &mut on, &app_label(&app)).changed() {
                config.set_mute(&app, on);
            }
        });
    }
}

/// Programs one talks to instead of people
fn dictation(ui: &mut Ui, config: &mut Config, open: &[String]) {
    let detail = tr("Voice chats do not hear you while such a program listens", "Voice-Chats hören dich nicht, während so ein Programm zuhört");
    row(ui, tr("Also while you dictate", "Auch beim Diktieren"), detail, |ui| {
        let mut candidates: Vec<String> = open.iter().filter(|a| !config.mute_apps.contains(a)).cloned().collect();
        candidates.retain(|a| !config.dictation_apps.contains(a));
        ui.menu_button(tr("Add program", "Programm hinzufügen"), |ui| {
            for app in candidates {
                if ui.button(app_label(&app)).clicked() {
                    config.dictation_apps.push(app);
                }
            }
            hint(ui, tr("Others appear here while they use your microphone.", "Andere erscheinen hier, während sie dein Mikrofon benutzen."));
        });
    });
    let mut remove = None;
    for app in &config.dictation_apps {
        row(ui, &app_label(app), "", |ui| {
            if icon_button(ui, Icon::Remove, tr("Remove", "Entfernen"), 28.0).clicked() {
                remove = Some(app.clone());
            }
        });
    }
    config.dictation_apps.retain(|a| Some(a) != remove.as_ref());
}

/// All games, and then each one that can differ
fn tab_bar(ui: &mut Ui, selected: &mut Option<String>, tabs: Vec<(Option<String>, String)>) {
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        let p = colors(ui);
        for (tab, name) in tabs {
            let on = *selected == tab;
            let text = if on { bold(name, 14.0) } else { RichText::new(name).color(p.weak) };
            if ui.add(egui::Button::new(text).fill(if on { p.raised } else { egui::Color32::TRANSPARENT })).clicked() {
                *selected = tab;
            }
        }
    });
}

/// What muting is doing right now, or why it does nothing
fn mute_status(config: &Config, live: &Live) -> (bool, String) {
    let apps = if config.mute_all { tr("all voice chats", "alle Voice-Chats").into() } else { config.mute_apps.iter().map(|a| app_label(a)).collect::<Vec<_>>().join(", ") };
    let keys = live.voice_keys.iter().map(|k| key_label(*k)).collect::<Vec<_>>().join(" / ");
    if live.gate.is_none() && !live.muted_apps.is_empty() {
        return (true, format!("{} · {}: {}", live.mute_reason, tr("muted", "stumm"), live.muted_apps.join(", ")));
    }
    let text = if apps.is_empty() {
        tr("Off", "Aus").into()
    } else if keys.is_empty() {
        tr("Does nothing: no voice key set", "Tut nichts: keine Sprachtaste gesetzt").into()
    } else if !live.situation.in_game {
        format!("{} ({keys} → {apps})", tr("Waiting for a game in front", "Wartet, bis ein Spiel vorne ist"))
    } else {
        format!("{} {keys}: {apps} {}", tr("Ready. While you hold", "Bereit. Solange du hältst:"), tr("go silent", "stumm"))
    };
    (false, text)
}

impl App {
    fn show_window(&mut self, ctx: &egui::Context, show: bool) {
        self.visible = show;
        if show && std::mem::take(&mut self.quiet) > 0 {
            platform::cloak("OpenGameBar", false);
        }
        ctx.send_viewport_cmd(ViewportCommand::Visible(show));
        if show {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
    }

    fn home(&mut self, ui: &mut Ui, s: &mut Shared) {
        group(ui, "", |ui| {
            self.controls.media(ui, &mut s.live, &s.config.music_player);
            // the two reasons why nothing would otherwise happen, silently
            let mut missing = |ui: &mut Ui, text: &str, button: &str, game: Option<&str>| {
                row(ui, text, "", |ui| {
                    if ui.button(button).clicked() {
                        (self.page, self.rules_of) = (if game.is_some() { Page::Games } else { Page::Rules }, None);
                        self.games_of = game.map(Into::into);
                    }
                });
            };
            let player = app_label(&s.config.music_player);
            if s.live.track.as_ref().is_some_and(|t| t.playing) && !s.live.apps.iter().any(|a| a.app == s.config.music_player) {
                let text = format!("{} {player}, {}", tr("The mix controls", "Der Mix regelt"), tr("but no sound comes from it", "von dort kommt aber kein Ton"));
                missing(ui, &text, tr("Choose player", "Player wählen"), None);
            }
            if s.config.auto_mix && !s.live.cs2_ready && s.live.situation.game.as_deref() == Some("cs2") {
                missing(ui, tr("CS2 does not report your rounds yet", "CS2 meldet deine Runden noch nicht"), tr("Connect", "Verbinden"), Some("cs2"));
            }
            if let Some(game) = s.live.game_silent.clone() {
                let text = format!("{} {}", app_label(&game), tr("is muted in the volume mixer", "ist im Lautstärkemixer stumm"));
                row(ui, &text, "", |ui| {
                    if ui.button(tr("Unmute", "Ton an")).clicked() {
                        self.controls.send(Event::SetMute(game.clone(), false));
                        if s.live.apps.iter().any(|a| a.app == game && a.volume < 0.01) {
                            self.controls.send(Event::SetVolume(game.clone(), 0.5)); // full volume at once would be a shock
                        }
                    }
                });
            }
            if s.live.alone && s.config.auto_mix && s.config.needs(When::ITalk) {
                lamp(ui, false, tr("Alone in voice chat: the music stays when you talk", "Allein im Voice-Chat: Die Musik bleibt, wenn du redest"));
            }
            if s.live.kits == crate::cs2_music::Proof::Failed {
                lamp(ui, false, tr("CS2 music kits are not muted yet: launch option missing, see Games", "CS2-Musikkits noch nicht stumm: Startoption fehlt, siehe Spiele"));
            }
        });
        let state = |on: bool, text: &'static str| if on { text } else { tr("Off", "Aus") };
        // two instead of four tiles per row in a narrow window
        let columns = if ui.available_width() < 620.0 { 2.0 } else { 4.0 };
        let width = ((ui.available_width() - 8.0 * (columns - 1.0)) / columns).floor();
        let mut go = None;
        ui.horizontal_wrapped(|ui| {
            // whatever still needs setting up leads to its page instead of silently doing nothing
            let active = s.config.rules_for(s.live.situation.game.as_deref().filter(|_| s.live.situation.in_game)).iter().filter(|r| r.enabled).count();
            let on = s.config.auto_mix && active > 0;
            let text = match active {
                0 => tr("Choose rules first", "Zuerst Regeln wählen").to_string(),
                1 => state(on, tr("1 rule active", "1 Regel aktiv")).to_string(),
                n => {
                    if on {
                        format!("{n} {}", tr("rules active", "Regeln aktiv"))
                    } else {
                        state(false, "").into()
                    }
                }
            };
            if tile(ui, width, Icon::Rules, tr("Mix rules", "Mix-Regeln"), &text, on).clicked() {
                if active > 0 { s.config.auto_mix ^= true } else { go = Some(Page::Rules) }
            }

            let on = s.config.mutes_any();
            let muted = s.live.muted_apps.join(", ");
            let text = if s.live.gate.is_some() {
                tr("Opens when you talk", "Öffnet beim Reden").to_string()
            } else if muted.is_empty() {
                if on && !s.live.voice_keys.is_empty() {
                    let keys = s.live.voice_keys.iter().map(|k| key_label(*k)).collect::<Vec<_>>().join(" / ");
                    format!("{} {keys}", tr("While you hold", "Bei Taste"))
                } else if on && !s.config.dictation_apps.is_empty() {
                    tr("While you dictate", "Beim Diktieren").to_string()
                } else {
                    state(on, tr("No voice key set", "Sprachtaste fehlt")).to_string()
                }
            } else {
                format!("{}: {muted}", tr("Muted", "Stumm"))
            };
            if tile(ui, width, Icon::Muted, tr("Mute voice chat", "Voice-Chat stumm"), &text, on).clicked() {
                if on && s.live.voice_keys.is_empty() && s.config.dictation_apps.is_empty() {
                    go = Some(Page::Games);
                } else if on {
                    // the selection comes back the next time it is turned on
                    self.muted_before = Some((std::mem::take(&mut s.config.mute_all), std::mem::take(&mut s.config.mute_apps)));
                } else {
                    (s.config.mute_all, s.config.mute_apps) = self.muted_before.take().unwrap_or((true, Vec::new()));
                }
            }

            let calibrated = s.config.voice_profile.is_some();
            let text = match &s.live.mic_error {
                Some(error) if s.config.warn_loud => error,
                _ if !calibrated => tr("Calibrate first", "Zuerst einmessen"),
                _ if s.live.loud => tr("Too loud", "Zu laut"),
                _ if s.live.loud_rests => tr("From tonight", "Ab heute Nacht"),
                _ => state(s.config.warn_loud, tr("Listening", "Hört zu")),
            };
            if tile(ui, width, Icon::Sound, tr("Too-loud warning", "Zu-laut-Warnung"), text, s.config.warn_loud).clicked() {
                if calibrated { s.config.warn_loud ^= true } else { go = Some(Page::Voice) }
            }
            let on = s.config.party;
            let text = if on && !s.live.party { tr("Waits for music", "Wartet auf Musik") } else { state(on, tr("Music first", "Musik geht vor")) };
            if tile(ui, width, Icon::Party, tr("Party Mode", "Party-Modus"), text, on).clicked() {
                s.config.party = !on;
            }
            let on = s.config.noise_filter;
            let text = match &s.live.filter {
                crate::filter::Status::NeedsCable if on => tr("Driver missing", "Treiber fehlt"),
                crate::filter::Status::Failed(_) if on => tr("Not running", "Läuft nicht"),
                _ => state(on, tr("On", "An")),
            };
            if tile(ui, width, Icon::Voice, tr("Noise filter", "Rauschfilter"), text, on).clicked() {
                if on || cfg!(not(windows)) { s.config.noise_filter = !on } else { go = Some(Page::Voice) }
            }
            let on = s.config.overlay;
            if tile(ui, width, Icon::Overlay, "Overlay", state(on, tr("On", "An")), on).clicked() {
                s.config.overlay = !on;
            }
            if tile(ui, width, Icon::Camera, "Screenshot", tr("Take now", "Jetzt aufnehmen"), false).clicked() {
                self.controls.act(Action::Screenshot);
            }
            let time = s.live.recording.map(|t| t.elapsed().as_secs());
            let text = time.map_or(tr("Start", "Starten").into(), |t| format!("{:02}:{:02}", t / 60, t % 60));
            if tile(ui, width, Icon::Record, tr("Recording", "Aufnahme"), &text, time.is_some()).clicked() {
                self.controls.act(Action::Record);
            }
        });
        if let Some(page) = go {
            self.page = page;
            self.microphones = None;
        }
        ui.add_space(6.0);
        if s.live.links.online().next().is_some() {
            group(ui, tr("Who is talking", "Wer spricht"), |ui| {
                let names = s.live.links.talking().join(", ");
                lamp(ui, !names.is_empty(), if names.is_empty() { tr("Nobody", "Niemand") } else { &names });
            });
        }
        if s.config.overlay_items.iter().all(|i| i.part != crate::config::Part::Performance || i.show == Show::Off) {
            return;
        }
        group(ui, tr("Performance", "Leistung"), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 24.0;
                if self.history.iter().all(|h| h.is_empty()) {
                    hint(ui, tr("Measuring …", "Wird gemessen …"));
                }
                let shown: Vec<_> = self.history.iter().zip(["GPU", "CPU", "RAM"]).filter(|(h, _)| !h.is_empty()).collect();
                let width = (ui.available_width() - 24.0 * (shown.len().max(1) - 1) as f32) / shown.len().max(1) as f32;
                for (values, name) in shown {
                    graph(ui, width, name, &values.iter().copied().collect::<Vec<_>>());
                }
            });
        });
    }

    fn mixer(&mut self, ui: &mut Ui, s: &mut Shared) {
        group(ui, tr("Game against voice chat", "Spiel gegen Voice-Chat"), |ui| {
            Controls::fader(ui, &mut s.config.chat_mix);
            hint(ui, tr("In the middle both are as loud as you set them", "In der Mitte sind beide so laut, wie du sie eingestellt hast"));
        });
        group(ui, "", |ui| {
            if s.live.apps.is_empty() {
                hint(ui, tr("Programs appear here as soon as they play sound.", "Programme erscheinen hier, sobald sie Ton ausgeben."));
            }
            s.live.mixer_seen = Some(Instant::now());
            let why = crate::rules::why(&s.live.situation, s.live.music_reason);
            let Live { apps, levels, mixed, .. } = &mut s.live;
            for app in apps {
                self.controls.volume_row(ui, app, 150.0);
                let level = levels.get(&app.app).copied();
                let normal = mixed.get(&crate::config::voice_app(&app.app)).or(mixed.get(&app.app)).copied();
                level_row(ui, level, normal.map(|n| (n, app.volume, why)), 196.0);
            }
        });
        hint(ui, tr("Keys and a volume wheel can control each program too, see Shortcuts", "Auch Tasten und ein Lautstärkerad können jedes Programm regeln, siehe Tastenkürzel"));
    }

    fn shortcuts(&mut self, ui: &mut Ui, s: &mut Shared) {
        ui.horizontal(|ui| {
            if primary(ui, tr("Add shortcut", "Kürzel hinzufügen")).clicked() {
                self.editor = Some(Editor { index: None, binding: Binding::new(0, 0, Action::VolumeUp, MUSIC, 5, false), recording: false });
                s.live.capture = Capture::Off;
            }
        });
        ui.add_space(6.0);
        let mut remove = None;
        group(ui, "", |ui| {
            let count = s.config.bindings.len();
            for (i, b) in s.config.bindings.iter_mut().enumerate() {
                ui.push_id(i, |ui| {
                    ui.horizontal(|ui| {
                        ui.set_min_height(44.0);
                        switch(ui, &mut b.enabled, b.action.name());
                        ui.allocate_ui_with_layout(vec2(230.0, 32.0), Layout::left_to_right(Align::Center), |ui| {
                            ui.set_min_width(230.0);
                            keycaps(ui, &chord_parts(b.mods, b.key));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icon_button(ui, Icon::Remove, tr("Delete", "Löschen"), 28.0).clicked() {
                                remove = Some(i);
                            }
                            if icon_button(ui, Icon::Edit, tr("Edit", "Ändern"), 28.0).clicked() {
                                self.editor = Some(Editor { index: Some(i), binding: b.clone(), recording: false });
                                s.live.capture = Capture::Off;
                            }
                            ui.with_layout(Layout::top_down(Align::Min).with_main_align(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                let single = !b.action.has_app() && !b.action.has_step() && !b.only_in_game;
                                ui.add_space(if single { 12.0 } else { 3.0 });
                                ui.add(egui::Label::new(b.action.name()).truncate());
                                let mut detail = Vec::new();
                                if b.action.has_app() {
                                    detail.push(app_label(&b.app));
                                }
                                if b.action.has_step() {
                                    detail.push(format!("{} %", b.step));
                                }
                                if b.only_in_game {
                                    detail.push(tr("only in a game", "nur im Spiel").into());
                                }
                                if !detail.is_empty() {
                                    hint(ui, &detail.join(" · "));
                                }
                            });
                        });
                    });
                });
                if i + 1 < count {
                    line(ui);
                }
            }
        });
        if let Some(i) = remove {
            s.config.bindings.remove(i);
        }
        group(ui, tr("Fn and special keys", "Fn und Sondertasten"), |ui| {
            hint(
                ui,
                tr(
                    "The keyboard handles Fn itself, so OpenGameBar does not see that key. For Fn combinations and extra keys, assign F13 to F24 in the software of your keyboard and record that key here.",
                    "Fn verarbeitet die Tastatur selbst, OpenGameBar sieht die Taste nicht. Lege für Fn-Kombinationen und Zusatztasten in der Software deiner Tastatur F13 bis F24 fest und nimm diese Taste hier auf.",
                ),
            );
        });
    }

    fn edit_shortcut(&mut self, ctx: &egui::Context, s: &mut Shared) {
        let Some(editor) = &mut self.editor else { return };
        if let Capture::Done(mods, key) = s.live.capture {
            (editor.binding.mods, editor.binding.key) = (mods, key);
            s.live.capture = Capture::Off;
        }
        let mut close = false;
        let mut save = false;
        let mut both = false;
        let recording = matches!(s.live.capture, Capture::Waiting(_));
        // Esc first only cancels recording; the engine may already have done that
        let was_recording = std::mem::replace(&mut editor.recording, recording);
        let b = &mut editor.binding;
        let frame = Frame::popup(&ctx.global_style()).inner_margin(Margin::same(22)).shadow(egui::Shadow::NONE);
        let modal = egui::Modal::new(egui::Id::unique("shortcut")).frame(frame).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.label(bold(if editor.index.is_some() { tr("Edit shortcut", "Kürzel ändern") } else { tr("New shortcut", "Neues Kürzel") }, 18.0));
            ui.add_space(4.0);
            row(ui, tr("Action", "Aktion"), "", |ui| {
                egui::ComboBox::from_id_salt("action").selected_text(b.action.name()).height(360.0).show_ui(ui, |ui| {
                    for action in Action::ALL {
                        ui.selectable_value(&mut b.action, action, action.name());
                    }
                });
            });
            if b.action.has_app() {
                row(ui, tr("Program", "Programm"), "", |ui| {
                    egui::ComboBox::from_id_salt("app").selected_text(app_label(&b.app)).show_ui(ui, |ui| {
                        ui.selectable_value(&mut b.app, String::new(), app_label(""));
                        let chats = chats(&s.config, &s.live);
                        let mut names: Vec<&str> = vec![MUSIC];
                        names.extend(chats.iter().map(String::as_str));
                        names.extend(s.config.bindings.iter().map(|b| b.app.as_str()).filter(|a| !a.is_empty()));
                        names.extend(s.config.games.iter().map(String::as_str));
                        names.extend(s.live.apps.iter().map(|a| a.app.as_str()).filter(|a| *a != s.config.music_player));
                        let mut seen = std::collections::BTreeSet::new();
                        for name in names.into_iter().filter(|n| seen.insert(*n)) {
                            ui.selectable_value(&mut b.app, name.to_string(), app_label(name));
                        }
                    });
                });
            }
            if b.action.has_step() {
                row(ui, tr("Step", "Schritt"), "", |ui| {
                    slider(ui, |ui| {
                        ui.add(egui::Slider::new(&mut b.step, 1..=50).suffix(" %"));
                    });
                });
            }
            row(ui, tr("Only while a game is in front", "Nur wenn ein Spiel im Vordergrund ist"), "", |ui| {
                switch(ui, &mut b.only_in_game, "Game");
            });
            line(ui);
            let waiting = matches!(s.live.capture, Capture::Waiting(_));
            ui.horizontal(|ui| {
                ui.set_min_height(40.0);
                if waiting {
                    let held = chord_parts(platform::modifiers(), 0);
                    keycaps(ui, &held);
                    ui.label(tr("Press a key or turn a volume wheel (Esc cancels)", "Taste drücken oder Lautstärkerad drehen (Esc bricht ab)"));
                } else {
                    keycaps(ui, &chord_parts(b.mods, b.key));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let button = ui.button(tr("Record keys", "Tasten aufnehmen"));
                        if button.clicked() {
                            button.surrender_focus(); // otherwise the space bar triggers the button again
                            s.live.capture_modifiers = false;
                            s.live.capture = Capture::Waiting(Instant::now());
                        }
                    });
                }
            });
            let p = colors(ui);
            let plain = b.mods == 0 && matches!(b.key, 0x20 | 0x30..=0x39 | 0x41..=0x5A);
            let clash = conflict(&s.config.bindings, b, editor.index).filter(|_| b.key != 0);
            if let Some(i) = clash {
                let other = &s.config.bindings[i];
                ui.label(RichText::new(format!("{}: {}", tr("Already used, saving replaces it", "Schon belegt, Speichern ersetzt es"), other.action.name())).color(p.warning));
            } else if b.key != 0 && s.live.voice_keys.contains(&b.key) {
                ui.label(RichText::new(tr("This is also your in-game voice key.", "Das ist auch deine Sprachtaste im Spiel.")).color(p.warning));
            } else if plain && !b.only_in_game {
                ui.label(RichText::new(tr("This also triggers while you type.", "Das löst auch beim Tippen aus.")).color(p.warning));
            }
            let wheel = matches!(b.key, VOLUME_DOWN | VOLUME_UP) && b.action.has_step() && editor.index.is_none();
            if wheel {
                hint(ui, tr("Louder and quieter are both added.", "Lauter und leiser werden beide angelegt."));
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_enabled_ui(b.key != 0 && !waiting, |ui| {
                    if primary(ui, tr("Save", "Speichern")).clicked() {
                        save = true;
                        both = wheel;
                    }
                });
                if ui.button(tr("Cancel", "Abbrechen")).clicked() {
                    close = true;
                }
            });
        });
        close |= modal.is_top_modal && !modal.any_popup_open && !recording && !was_recording && ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if save {
            let mut list = vec![b.clone()];
            if both {
                list = [(VOLUME_UP, Action::VolumeUp), (VOLUME_DOWN, Action::VolumeDown)].map(|(key, action)| Binding { key, action, ..b.clone() }).into();
            }
            let mut index = editor.index;
            for new in list {
                if let Some(i) = conflict(&s.config.bindings, &new, index) {
                    s.config.bindings.remove(i);
                    index = index.map(|own| if i < own { own - 1 } else { own });
                }
                match index.take() {
                    Some(i) => s.config.bindings[i] = new,
                    None => s.config.bindings.push(new),
                }
            }
            close = true;
        }
        if close {
            self.editor = None;
            s.live.capture = Capture::Off;
        }
    }

    fn voice(&mut self, ui: &mut Ui, s: &mut Shared) {
        group(ui, "", |ui| {
            self.microphone(ui, s);
            line(ui);
            self.noise_filter(ui, s);
            line(ui);
            Self::gate(ui, s);
        });
        self.voice_chats(ui, s);
        self.loudness(ui, s);
        self.names(ui, s);
    }

    /// Voice chats that tell who is talking. Only those the user has
    fn names(&mut self, ui: &mut Ui, s: &mut Shared) {
        let uses = |app: &str| chats(&s.config, &s.live).iter().any(|a| a == app);
        let teamspeak = uses("teamspeak") || s.live.links.teamspeak != Link::Off || !s.config.teamspeak_key.is_empty();
        let teamspeak = teamspeak || *self.has_teamspeak.get_or_insert_with(|| crate::teamspeak::find_key().is_some());
        let discord = uses("discord") || s.live.links.discord != Link::Off || s.config.discord;
        if !teamspeak && !discord {
            return;
        }
        group(ui, tr("Names of who is talking", "Namen der Sprechenden"), |ui| {
            hint(ui, tr("Without a connection the overlay only shows that someone is talking.", "Ohne Verbindung zeigt das Overlay nur, dass jemand spricht."));
            if discord {
                // the voice chats above have a row with the same name
                ui.push_id("names", |ui| self.discord(ui, &mut s.config, &s.live.links.discord));
            }
            if discord && teamspeak {
                line(ui);
            }
            if teamspeak {
                self.has_teamspeak = Some(true); // stays, also while the key is being replaced
                self.teamspeak(ui, &mut s.config, &s.live.links.teamspeak);
            }
        });
    }

    fn discord(&mut self, ui: &mut Ui, c: &mut Config, link: &Link) {
        let status = match link {
            Link::Off if c.discord => tr("Confirm the question in Discord", "Bestätige die Frage in Discord"),
            Link::Off => tr(
                "For invited testers until Discord approves OpenGameBar. Discord asks for permission once",
                "Nur für eingeladene Tester, bis Discord OpenGameBar freigibt. Discord fragt einmal um Erlaubnis",
            ),
            Link::NotRunning => tr("Discord cannot be reached. Is it running?", "Discord ist nicht erreichbar. Läuft es?"),
            Link::Refused => tr("Access was declined, or this account is not an invited tester", "Der Zugriff wurde abgelehnt, oder dieses Konto ist kein eingeladener Tester"),
            Link::NoChannel => tr("Connected, but you are in no voice channel", "Verbunden, aber du bist in keinem Sprachkanal"),
            Link::Online(_) => tr("Connected", "Verbunden"),
        };
        row(ui, "Discord", status, |ui| {
            if c.discord {
                if ui.button(tr("Disconnect", "Trennen")).clicked() {
                    c.discord = false;
                }
            } else if primary(ui, tr("Connect", "Verbinden")).clicked() {
                c.discord = true;
            }
            if ui.button(tr("Privacy", "Datenschutz")).clicked() {
                open_privacy();
            }
        });
    }

    /// Which voice chats do not hear what is said to the team
    fn voice_chats(&mut self, ui: &mut Ui, s: &mut Shared) {
        group(ui, tr("Voice chats", "Voice-Chats"), |ui| {
            hint(
                ui,
                tr(
                    "The voice chats switched on here do not hear you while you hold the voice key of the game. If you muted yourself, OpenGameBar leaves that alone.",
                    "Die hier eingeschalteten Voice-Chats hören dich nicht, solange du die Sprachtaste des Spiels hältst. Hast du dich selbst stummgeschaltet, lässt OpenGameBar das so.",
                ),
            );
            voice_apps(ui, &mut s.config, &s.live, &mut self.seen_chats);
            hint(
                ui,
                tr(
                    "Voice chats appear here as soon as they run or use your microphone. If yours is missing, join a call once.",
                    "Voice-Chats erscheinen hier, sobald sie laufen oder dein Mikrofon benutzen. Fehlt deiner, geh einmal in einen Anruf.",
                ),
            );
            line(ui);
            let names = s.live.voice_keys.iter().map(|k| key_label(*k)).collect::<Vec<_>>().join(" / ");
            let detail = match &s.live.voice_game {
                _ if names.is_empty() => tr("Without it nothing is muted while you talk in a game", "Ohne sie wird beim Sprechen im Spiel nichts stumm").to_string(),
                Some(game) => format!("{}: {names}", app_label(game)),
                None => names.clone(),
            };
            row(ui, tr("Voice key in the game", "Sprachtaste im Spiel"), &detail, |ui| {
                if ui.button(if names.is_empty() { tr("Choose", "Wählen") } else { tr("Change", "Ändern") }).clicked() {
                    (self.page, self.games_of) = (Page::Games, s.live.voice_game.clone());
                }
            });
            line(ui);
            dictation(ui, &mut s.config, &s.live.mic_users);
            if s.config.mute_all || !s.config.mute_apps.is_empty() || !s.live.muted_apps.is_empty() {
                line(ui);
                let (on, text) = mute_status(&s.config, &s.live);
                lamp(ui, on, &text);
            }
        });
    }

    /// The too-loud warning: calibrate the voice, set the limit
    fn loudness(&mut self, ui: &mut Ui, s: &mut Shared) {
        group(ui, tr("Am I too loud?", "Bin ich zu laut?"), |ui| {
            hint(
                ui,
                tr(
                    "Goes by the sound of your voice, not by the level. Moving closer to the microphone does not set it off. Nothing is recorded or sent.",
                    "Achtet auf den Klang deiner Stimme, nicht auf den Pegel. Näher ans Mikro gehen löst nichts aus. Es wird nichts aufgenommen oder gesendet.",
                ),
            );
            if let Some(since) = s.live.calibration {
                ui.label(bold(tr("Talk normally, the way you talk while playing", "Sprich normal, so wie du beim Spielen redest"), 18.0));
                let part = ui.ctx().animate_value_with_time(ui.scope_id().with("learned"), s.live.learned, 0.2);
                ui.add(egui::ProgressBar::new(part).desired_height(8.0).fill(colors(ui).accent));
                let slow = since.elapsed().as_secs() >= 8 && s.live.learned < 0.3;
                hint(
                    ui,
                    if slow {
                        tr("Hardly anything arrives. Is the right microphone chosen above?", "Es kommt kaum etwas an. Ist oben das richtige Mikrofon gewählt?")
                    } else {
                        tr("Pauses are fine. It is done when the bar is full.", "Pausen sind kein Problem. Fertig, wenn der Balken voll ist.")
                    },
                );
                if let Some(error) = &s.live.mic_error {
                    ui.label(RichText::new(error).color(colors(ui).danger));
                }
                if ui.button(tr("Cancel", "Abbrechen")).clicked() {
                    self.controls.send(Event::CancelCalibration);
                }
                return;
            }
            let calibrated = s.config.voice_profile.is_some();
            if calibrated {
                row(ui, tr("Warn me", "Warne mich"), "", |ui| {
                    switch(ui, &mut s.config.warn_loud, tr("Warn me", "Warne mich"));
                });
                if s.config.warn_loud {
                    // shown and changed is what applies right now; at night that is less than what is set
                    let lower = if s.live.night { s.config.loud_night } else { 0.0 };
                    let (low, high) = crate::voice::LIMITS.into_inner();
                    let before = (s.config.loud_limit - lower).max(low);
                    let mut limit = before;
                    voice_graph(ui, &self.voice, VOICE_LENGTH, &mut limit, low..=high - lower);
                    if limit != before {
                        s.config.loud_limit = limit + lower;
                    }
                    let peak = self.voice.iter().map(|h| h.score).fold(0.0, f32::max);
                    let (on, text) = if s.live.loud {
                        (true, tr("Too loud, the warning is on", "Zu laut, die Warnung läuft"))
                    } else if s.live.alarm > 0.0 {
                        (true, tr("Quieter again, the warning fades", "Wieder leiser, die Warnung klingt aus"))
                    } else if s.live.speaking {
                        (true, tr("Fine, no warning", "In Ordnung, keine Warnung"))
                    } else {
                        (false, tr("Say something, also loudly, and watch the bars", "Sag etwas, ruhig auch laut, und schau auf die Balken"))
                    };
                    lamp(ui, on, text);
                    ui.horizontal(|ui| {
                        let heard = peak > 0.02;
                        for (fine, text) in [(true, tr("That was still fine", "Das war noch okay")), (false, tr("That was too loud", "Das war zu laut"))] {
                            if ui.add_enabled(heard, egui::Button::new(text)).clicked() {
                                s.config.loud_limit = (crate::voice::judged(limit, peak, fine) + lower).min(high);
                                self.voice.clear();
                            }
                        }
                    });
                    hint(ui, tr("Drag the line, or talk and then say how it was", "Zieh die Linie, oder sprich und sag danach, wie es war"));
                }
                let levels = [
                    (1.3, 0.2, tr("Late: only when you are very loud", "Spät: nur wenn du sehr laut bist")),
                    (1.0, 0.3, tr("Normal: when you are loud", "Normal: wenn du laut bist")),
                    (0.7, 0.3, tr("Early: when you get louder", "Früh: wenn du lauter wirst")),
                    (0.45, 0.25, tr("Very early: just above your normal voice", "Sehr früh: knapp über deiner normalen Stimme")),
                ];
                row(ui, tr("When to warn", "Wann warnen"), "", |ui| {
                    let c = &mut s.config;
                    let current =
                        levels.iter().find(|h| (h.0 - c.loud_limit).abs() < 0.01 && (h.1 - c.loud_night).abs() < 0.01).map_or(tr("Adjusted by you", "Selbst angepasst"), |h| h.2);
                    egui::ComboBox::from_id_salt("level").width(270.0).selected_text(current).truncate().show_ui(ui, |ui| {
                        for (limit, night, name) in levels {
                            if ui.selectable_label(name == current, name).clicked() {
                                (c.loud_limit, c.loud_night) = (limit, night);
                            }
                        }
                    });
                });
                row(ui, tr("Only at night", "Nur nachts"), tr("Never warns by day", "Tagsüber warnt es nie"), |ui| {
                    switch(ui, &mut s.config.loud_only_at_night, tr("Only at night", "Nur nachts"));
                });
                if s.config.loud_only_at_night {
                    night_hours(ui, &mut s.config);
                }
                let detail = tr(
                    "Low voices go through walls more easily, so they count more and high ones less",
                    "Tiefe Stimmen dringen eher durch Wände, darum zählen sie mehr und hohe weniger",
                );
                row(ui, tr("Neighbours behind a wall", "Nachbarn hinter der Wand"), detail, |ui| {
                    switch(ui, &mut s.config.loud_walls, tr("Neighbours behind a wall", "Nachbarn hinter der Wand"));
                });
                if self.loud_more {
                    let dark = s.live.night && s.config.loud_night > 0.0;
                    let detail = if dark {
                        tr("Night right now, so it warns earlier", "Gerade ist Nacht, deshalb warnt es früher")
                    } else {
                        tr("0 = the same all day", "0 = den ganzen Tag gleich")
                    };
                    row(ui, tr("Stricter at night", "Nachts strenger"), detail, |ui| {
                        let mut value = s.config.loud_night / 2.0;
                        slider(ui, |ui| {
                            if ui.add(egui::Slider::new(&mut value, 0.0..=0.5).fixed_decimals(2)).changed() {
                                s.config.loud_night = value * 2.0;
                            }
                        });
                    });
                    if s.config.loud_night > 0.0 && !s.config.loud_only_at_night {
                        night_hours(ui, &mut s.config);
                    }
                    row(
                        ui,
                        tr("Red glow", "Rotes Leuchten"),
                        tr("Starts thin at the edge and grows until you are quieter", "Beginnt schmal am Rand und wächst, bis du leiser bist"),
                        |ui| {
                            switch(ui, &mut s.config.flash, "Glow");
                        },
                    );
                    if s.config.flash {
                        row(ui, tr("On every screen", "Auf allen Bildschirmen"), "", |ui| {
                            switch(ui, &mut s.config.flash_everywhere, tr("On every screen", "Auf allen Bildschirmen"));
                        });
                        row(ui, tr("Glow strength", "Stärke des Leuchtens"), "", |ui| {
                            slider(ui, |ui| {
                                percent(ui, &mut s.config.flash_strength, 0.2..=1.0);
                            });
                        });
                        row(
                            ui,
                            tr("Fills the screen after", "Füllt den Bildschirm nach"),
                            tr("Much faster when you are much too loud", "Viel schneller, wenn du viel zu laut bist"),
                            |ui| {
                                slider(ui, |ui| {
                                    ui.add(egui::Slider::new(&mut s.config.loud_growth, 2.0..=30.0).suffix(" s").max_decimals(0));
                                });
                            },
                        );
                    }
                    row(ui, tr("Short beep", "Kurzer Ton"), "", |ui| {
                        switch(ui, &mut s.config.warn_beep, "Beep");
                    });
                }
            }
            ui.horizontal(|ui| {
                let start = if calibrated { ui.button(tr("Calibrate again", "Neu einmessen")) } else { primary(ui, tr("Calibrate", "Einmessen")) };
                if start.clicked() {
                    self.controls.send(Event::Calibrate);
                }
                if ui.button(tr("Show warning", "Warnung zeigen")).clicked() {
                    self.preview = Some(Instant::now());
                }
                let text = if self.loud_more { tr("Fewer settings", "Weniger Einstellungen") } else { tr("More settings", "Mehr Einstellungen") };
                if calibrated && ui.button(text).clicked() {
                    self.loud_more ^= true;
                }
            });
        });
    }

    /// The microphone opens in voice chat only while the user talks
    fn gate(ui: &mut Ui, s: &mut Shared) {
        let detail = tr("Closed while you are silent, open as soon as you talk", "Zu, solange du still bist. Offen, sobald du sprichst");
        row(ui, tr("Open by talking", "Durch Reden öffnen"), detail, |ui| {
            switch(ui, &mut s.config.voice_gate, tr("Open by talking", "Durch Reden öffnen"));
        });
        if s.config.voice_gate {
            line(ui);
            let text = match s.live.gate {
                Some(true) => tr("Open, the others hear you", "Offen, die anderen hören dich"),
                Some(false) => tr("Closed until you talk", "Zu, bis du sprichst"),
                None if !s.live.muted_apps.is_empty() => tr("Closed while you talk in game or dictate", "Zu, während du im Spiel sprichst oder diktierst"),
                None if s.live.chatting && !s.live.chat_hears => tr("You muted yourself in the voice chat", "Du bist im Voice-Chat selbst stummgeschaltet"),
                None if s.live.chatting && !s.live.gated => {
                    tr("The program using your microphone is not selected below, it stays open", "Das Programm an deinem Mikrofon ist unten nicht ausgewählt, es bleibt offen")
                }
                None if s.live.chatting && !s.live.listening => tr("Cannot hear your microphone, so it stays open", "Hört dein Mikrofon nicht, deshalb bleibt es offen"),
                None => tr("Waits for a voice chat", "Wartet auf einen Voice-Chat"),
            };
            lamp(ui, s.live.gate == Some(true), text);
        }
    }

    /// Which microphone, and whether the app is listening
    fn microphone(&mut self, ui: &mut Ui, s: &mut Shared) {
        let detail = match &s.live.mic_error {
            Some(error) => error.as_str(),
            None if s.live.listening && s.live.speaking => tr("Hears you talking right now", "Hört dich gerade sprechen"),
            None if s.live.listening => tr("Listening, nobody is talking", "Hört zu, gerade spricht niemand"),
            None if s.live.filter == crate::filter::Status::Running => tr("In use by the noise filter", "Wird vom Rauschfilter benutzt"),
            None => tr("Not in use. Only opened for what you turn on", "Wird nicht benutzt. Nur offen für das, was du einschaltest"),
        };
        let names = self.microphones.get_or_insert_with(crate::filter::microphones);
        row(ui, tr("Microphone", "Mikrofon"), detail, |ui| {
            let standard = tr("System default", "Standard des Systems");
            if names.is_empty() {
                // on Linux the microphone is chosen in the system
                if cfg!(windows) {
                    ui.label(RichText::new(tr("No microphone found", "Kein Mikrofon gefunden")).color(colors(ui).warning));
                } else {
                    ui.label(standard);
                }
                return;
            }
            let current = if s.config.microphone.is_empty() { standard } else { &s.config.microphone }.to_string();
            egui::ComboBox::from_id_salt("microphone").width(260.0).selected_text(current).truncate().show_ui(ui, |ui| {
                ui.selectable_value(&mut s.config.microphone, String::new(), standard);
                for name in names.iter() {
                    ui.selectable_value(&mut s.config.microphone, name.clone(), name);
                }
            });
        });
    }

    fn noise_filter(&mut self, ui: &mut Ui, s: &mut Shared) {
        use crate::filter::Status;
        let detail = tr("Removes fans, typing, blowing and whistling from your microphone", "Entfernt Lüfter, Tippen, Pusten und Pfeifen aus deinem Mikrofon");
        row(ui, tr("Clean up my microphone", "Mein Mikrofon säubern"), detail, |ui| {
            switch(ui, &mut s.config.noise_filter, tr("Noise filter", "Rauschfilter"));
        });
        if s.config.noise_filter {
            line(ui);
            let levels = [(false, tr("Normal", "Normal")), (true, tr("Strong", "Stark"))];
            let detail = tr(
                "Strong removes more: also key clicks, breathing and vacuum cleaners. Uses more of the processor",
                "Stark entfernt mehr: auch Klicks von Tasten, Atmen und Staubsauger. Braucht mehr Prozessor",
            );
            row(ui, tr("Filter level", "Stufe des Filters"), detail, |ui| {
                let strong = &mut s.config.noise_filter_strong;
                egui::ComboBox::from_id_salt("filter level").width(120.0).selected_text(levels[usize::from(*strong)].1).show_ui(ui, |ui| {
                    for (level, name) in levels {
                        ui.selectable_value(strong, level, name);
                    }
                });
            });
            if s.live.filter_too_slow && s.config.noise_filter_strong {
                hint(ui, tr("This computer is too slow for the strong level, so the normal one runs", "Dieser PC ist zu langsam für die starke Stufe, deshalb läuft die normale"));
            }
            line(ui);
        }
        match &s.live.filter {
            _ if !s.config.noise_filter => {}
            Status::Running => {
                let title = format!(
                    "{} “{}”",
                    tr("In your voice chat and in the game, choose the microphone", "Wähle im Voice-Chat und im Spiel das Mikrofon"),
                    s.live.virtual_microphone.as_deref().unwrap_or(crate::filter::OUTPUT_NAME)
                );
                row(ui, &title, tr("The filter is running. Other sound is not rerouted", "Der Filter läuft. Anderer Ton wird nicht umgeleitet"), |_| {});
            }
            Status::NeedsCable => {
                let title = tr("One step is missing: the virtual microphone", "Ein Schritt fehlt: das virtuelle Mikrofon");
                let detail = tr(
                    "OpenGameBar sets it up in the background; Windows asks for permission once",
                    "OpenGameBar richtet es im Hintergrund ein; Windows fragt einmal um Erlaubnis",
                );
                row(ui, title, detail, |ui| {
                    if ui.add_enabled(s.live.cable != Cable::Working, egui::Button::new(tr("Set up", "Einrichten"))).clicked() {
                        crate::cable::start(&self.state, true);
                    }
                });
                hint(
                    ui,
                    tr(
                        "Uses the driver VB-CABLE by VB-Audio. It is donationware: if it helps you, support them at www.vb-cable.com",
                        "Nutzt den Treiber VB-CABLE von VB-Audio. Er ist Donationware: Wenn er dir hilft, unterstütze sie auf www.vb-cable.com",
                    ),
                );
            }
            Status::Failed(error) => {
                ui.label(RichText::new(error).color(colors(ui).danger));
            }
            Status::Off => hint(ui, tr("Starting …", "Startet …")),
        }
        match &s.live.cable {
            Cable::Idle => {}
            Cable::Working => hint(ui, tr("One moment, Windows is working on the driver …", "Einen Moment, Windows arbeitet am Treiber …")),
            Cable::Restart => {
                hint(ui, tr("Almost done. Restart the PC once so that Windows can finish it", "Fast fertig. Starte den PC einmal neu, damit Windows es abschließen kann"))
            }
            Cable::Failed(error) => {
                ui.label(RichText::new(error).color(colors(ui).danger));
            }
        }
        if s.live.output.as_deref().is_some_and(crate::filter::swallows_sound) {
            line(ui);
            let text = tr("Your sound goes into the virtual device, so you hear nothing", "Dein Ton läuft ins virtuelle Gerät, darum hörst du nichts");
            row(
                ui,
                text,
                tr("Pick your headset or speakers in the list and click “Set Default”", "Wähle in der Liste dein Headset oder deine Lautsprecher und klicke auf „Als Standard“"),
                |ui| {
                    if ui.button(tr("Show devices", "Geräte zeigen")).clicked() {
                        platform::open_sound_settings();
                    }
                },
            );
        }
        if s.config.cable_by_us && !matches!(s.live.cable, Cable::Working | Cable::Restart) && s.live.filter != Status::NeedsCable {
            line(ui);
            row(ui, tr("Virtual microphone", "Virtuelles Mikrofon"), tr("Set up by OpenGameBar", "Von OpenGameBar eingerichtet"), |ui| {
                if ui.button(tr("Remove", "Entfernen")).clicked() {
                    crate::cable::start(&self.state, false);
                }
            });
        }
    }

    /// A rule as a sentence with selectable parts. false = delete
    fn rule(ui: &mut Ui, r: &mut Rule, apps: &[String]) -> bool {
        let mut keep = true;
        fn pick<T: PartialEq + Clone>(ui: &mut Ui, id: &str, value: &mut T, all: &[(T, String)]) {
            let current = all.iter().find(|(v, _)| v == value).map_or("", |(_, n)| n);
            egui::ComboBox::from_id_salt(id).width(0.0).selected_text(current).show_ui(ui, |ui| {
                for (option, name) in all {
                    ui.selectable_value(value, option.clone(), name);
                }
            });
        }
        ui.horizontal(|ui| {
            ui.set_min_height(76.0);
            switch(ui, &mut r.enabled, r.when.name());
            ui.add_space(6.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                keep = !icon_button(ui, Icon::Remove, tr("Delete", "Löschen"), 28.0).clicked();
                ui.with_layout(Layout::top_down(Align::Min).with_main_align(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    ui.horizontal(|ui| {
                        ui.label(tr("When", "Wenn"));
                        let before = r.when;
                        pick(ui, "when", &mut r.when, &When::ALL.map(|w| (w, w.name().to_string())));
                        let possible = r.when.restrictions();
                        if r.when != before && !possible.contains(&r.only) {
                            r.only = Only::Anytime;
                        }
                        pick(ui, "only", &mut r.only, &possible.iter().map(|o| (*o, o.name().to_string())).collect::<Vec<_>>());
                    });
                    ui.horizontal(|ui| {
                        ui.label(tr("then", "dann"));
                        let names: Vec<_> = apps.iter().map(|a| (a.clone(), app_label(a))).collect();
                        pick(ui, "app", &mut r.app, &names);
                        let mut pause = r.percent == 0;
                        if r.app == MUSIC {
                            choice(ui, &mut pause, &[(true, tr("pause", "pausieren")), (false, tr("lower to", "leiser auf"))]);
                        } else {
                            ui.label(tr("to", "auf"));
                            pause = false;
                        }
                        r.percent = if pause { 0 } else { if r.percent == 0 { 30 } else { r.percent } };
                        if !pause {
                            ui.spacing_mut().slider_width = 90.0;
                            ui.add(egui::Slider::new(&mut r.percent, 5..=100).suffix(" %"));
                        }
                    });
                });
            });
        });
        keep
    }

    fn rules(&mut self, ui: &mut Ui, s: &mut Shared) {
        let now = s.live.situation.clone();
        group(ui, "", |ui| {
            let detail = tr("Rules, shortcuts and the overlay control this one", "Regeln, Tasten und Overlay steuern diesen");
            row(ui, tr("Music player", "Musik-Player"), detail, |ui| {
                let c = &mut s.config;
                let before = c.music_player.clone();
                let automatic = tr("Automatic", "Automatisch");
                let shown = if c.music_player_auto { format!("{automatic}: {}", app_label(&before)) } else { app_label(&before) };
                egui::ComboBox::from_id_salt("player").selected_text(shown).show_ui(ui, |ui| {
                    if ui.selectable_label(c.music_player_auto, automatic).clicked() {
                        c.music_player_auto = true;
                    }
                    let mut running: Vec<&str> = s.live.apps.iter().map(|a| a.app.as_str()).filter(|a| !c.games.iter().any(|g| g == a)).collect();
                    running.sort_by_key(|a| !PLAYERS.contains(a));
                    let mut seen = std::collections::BTreeSet::new();
                    for name in std::iter::once(before.as_str()).chain(running).chain(PLAYERS).filter(|n| seen.insert(*n)) {
                        if ui.selectable_label(!c.music_player_auto && c.music_player == name, app_label(name)).clicked() {
                            (c.music_player, c.music_player_auto) = (name.into(), false);
                        }
                    }
                });
            });
            line(ui);
            row(
                ui,
                tr("Adjust volumes automatically", "Lautstärken automatisch anpassen"),
                tr("Afterwards everything goes back to how you set it", "Danach ist alles wieder so, wie du es eingestellt hast"),
                |ui| {
                    switch(ui, &mut s.config.auto_mix, tr("Mix rules", "Mix-Regeln"));
                },
            );
            line(ui);
            let detail = tr(
                "While anyone talks, the game gets just loud enough to stay as audible as before",
                "Spricht jemand, wird das Spiel gerade so viel lauter, dass du es so gut hörst wie vorher",
            );
            row(ui, tr("Keep the game audible", "Spiel gleich gut hörbar halten"), detail, |ui| {
                switch(ui, &mut s.config.balance, "Balance");
            });
            line(ui);
            row(
                ui,
                tr("Back to normal after", "Zurück auf normal nach"),
                tr("From the last word until everything is as loud as before", "Vom letzten Wort, bis alles wieder so laut ist wie vorher"),
                |ui| {
                    slider(ui, |ui| {
                        ui.add(egui::Slider::new(&mut s.config.restore_seconds, 0.3..=5.0).suffix(" s").fixed_decimals(1));
                    });
                },
            );
        });
        let night = s.config.rules.iter().chain(s.config.game_rules.values().flatten()).chain(&s.config.party_rules).any(|r| r.enabled && r.only == Only::AtNight);
        let pauses = s.config.pause_without_rounds > 0 && s.config.rules.iter().any(|r| r.enabled && r.pauses_the_round());
        if night || pauses {
            group(ui, "", |ui| {
                if pauses {
                    let detail = tr(
                        "Music volume there instead of the pause, which would last as long as the game is open",
                        "So laut ist die Musik dort statt der Pause, die sonst dauern würde, solange das Spiel offen ist",
                    );
                    row(ui, tr("Games that do not report rounds", "Spiele, die keine Runden melden"), detail, |ui| {
                        slider(ui, |ui| {
                            ui.add(egui::Slider::new(&mut s.config.pause_without_rounds, 5..=100).suffix(" %"));
                        });
                    });
                }
                if night && pauses {
                    line(ui);
                }
                if night {
                    night_hours(ui, &mut s.config);
                }
            });
        }
        let mut apps: Vec<String> = [MUSIC, GAME].map(String::from).into();
        apps.extend(chats(&s.config, &s.live));
        apps.extend(
            s.live
                .apps
                .iter()
                .map(|a| crate::config::voice_app(&a.app))
                .chain(s.config.rules.iter().chain(s.config.game_rules.values().flatten()).chain(&s.config.party_rules).map(|r| r.app.clone())),
        );
        let mut seen = std::collections::BTreeSet::new();
        apps.retain(|a| *a != s.config.music_player && seen.insert(a.clone()));
        // Tabs: general rules or the exception for one game
        if self.rules_of.as_ref().is_some_and(|g| g != PARTY && !s.config.games.contains(g)) {
            self.rules_of = None;
        }
        let tabs: Vec<(Option<String>, String)> = [(None, tr("All games", "Alle Spiele").to_string()), (Some(PARTY.into()), tr("Party Mode", "Party-Modus").into())]
            .into_iter()
            .chain(s.config.games.iter().map(|g| (Some(g.clone()), app_label(g))))
            .collect();
        tab_bar(ui, &mut self.rules_of, tabs);
        let party = self.rules_of.as_deref() == Some(PARTY);
        if party {
            group(ui, "", |ui| {
                let detail = tr("Replaces all other rules while music plays", "Ersetzt alle anderen Regeln, solange Musik läuft");
                row(ui, tr("Party Mode", "Party-Modus"), detail, |ui| {
                    switch(ui, &mut s.config.party, tr("Party Mode", "Party-Modus"));
                });
            });
        }
        if !party && s.live.party {
            hint(ui, tr("Party Mode is on. These rules rest while your music plays.", "Der Party-Modus ist an. Diese Regeln ruhen, solange deine Musik läuft."));
        }
        let own = party || self.rules_of.as_ref().is_none_or(|g| s.config.game_rules.contains_key(g));
        if let (false, Some(game)) = (own, &self.rules_of) {
            group(ui, "", |ui| {
                row(
                    ui,
                    tr("Uses the rules for all games", "Nutzt die Regeln für alle Spiele"),
                    tr("Change something only for this game", "Nur für dieses Spiel etwas ändern"),
                    |ui| {
                        if ui.button(tr("Customise", "Anpassen")).clicked() {
                            s.config.game_rules.insert(game.clone(), s.config.rules.clone());
                        }
                    },
                );
            });
        } else {
            let game = self.rules_of.clone();
            let presets: &[Preset] = if party { &Preset::PARTY } else { &Preset::ALL };
            let rules = match &game {
                Some(_) if party => &mut s.config.party_rules,
                Some(g) => s.config.game_rules.entry(g.clone()).or_default(),
                None => &mut s.config.rules,
            };
            let mut back = false;
            let own_presets = &mut s.config.own_presets;
            group(ui, "", |ui| {
                for pair in presets.chunks(2) {
                    ui.horizontal(|ui| {
                        let width = (ui.available_width() - 8.0) / 2.0;
                        for &preset in pair {
                            let selected = *rules == preset.rules();
                            let p = colors(ui);
                            let mut text = egui::text::LayoutJob::default();
                            let (color, weak) = if selected { (p.back, p.back) } else { (p.text, p.weak) };
                            let align = egui::Align::Center;
                            bold(preset.name(), 14.0).color(color).append_to(&mut text, ui.style(), egui::FontSelection::Default, align);
                            RichText::new(format!("\n{}", preset.short())).size(12.0).color(weak).append_to(&mut text, ui.style(), egui::FontSelection::Default, align);
                            text.halign = align;
                            let button = egui::Button::new(text).fill(if selected { p.text } else { p.raised }).min_size(vec2(width, 48.0));
                            if ui.add(button).on_hover_text(preset.detail()).clicked() {
                                if presets.iter().all(|p| *rules != p.rules()) {
                                    self.own_mix = Some((game.clone(), rules.clone()));
                                }
                                *rules = preset.rules();
                            }
                        }
                    });
                }
                // made for this game, or saved by the user
                let shipped = Shipped::all().iter().filter(|p| game.as_ref().is_some_and(|g| p.games.contains(g)));
                let named: Vec<(String, Vec<Rule>, Option<&str>)> =
                    shipped.map(|p| (p.title().to_string(), p.rules.clone(), Some(p.detail()))).chain(own_presets.iter().map(|(n, r)| (n.clone(), r.clone(), None))).collect();
                let builtin = presets.iter().find(|p| *rules == p.rules()).map(|p| p.detail());
                let known = builtin.or_else(|| named.iter().find(|(_, r, _)| r == rules).map(|(_, _, detail)| detail.unwrap_or(tr("Your preset", "Dein Preset"))));
                if !named.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        for (name, preset, detail) in &named {
                            let p = colors(ui);
                            let selected = preset == rules;
                            let text = bold(name, 13.0).color(if selected { p.back } else { p.text });
                            let button = ui.add(egui::Button::new(text).fill(if selected { p.text } else { p.raised }));
                            if button.on_hover_text(detail.unwrap_or(tr("Your preset", "Dein Preset"))).clicked() {
                                if known.is_none() {
                                    self.own_mix = Some((game.clone(), rules.clone()));
                                }
                                *rules = preset.clone();
                            }
                            if detail.is_none() && icon_button(ui, Icon::Remove, tr("Delete this preset", "Dieses Preset löschen"), 24.0).clicked() {
                                own_presets.remove(name);
                            }
                        }
                    });
                }
                hint(ui, known.unwrap_or(tr("Your own mix", "Deine eigene Mischung")));
                if let Some(name) = &mut self.preset_name {
                    let mut done = false;
                    ui.horizontal(|ui| {
                        let field = ui.add(
                            egui::TextEdit::singleline(name).hint_text(tr("Name, for example Late evening", "Name, zum Beispiel Später Abend")).char_limit(30).desired_width(240.0),
                        );
                        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        let taken = crate::config::shipped_name(name);
                        let valid = !name.trim().is_empty() && !taken;
                        if (ui.add_enabled(valid, egui::Button::new(tr("Save", "Speichern"))).clicked() || enter) && valid {
                            done = crate::config::save_preset(own_presets, name, rules);
                        }
                        done |= ui.button(tr("Cancel", "Abbrechen")).clicked();
                        if taken {
                            hint(ui, tr("This name is already used", "Den Namen gibt es schon"));
                        }
                    });
                    if done {
                        self.preset_name = None;
                    }
                } else if known.is_none() && ui.button(tr("Save as preset", "Als Preset speichern")).clicked() {
                    self.preset_name = Some(String::new());
                }
                ui.add_space(4.0);
                line(ui);
                let count = rules.len();
                let mut i = 0;
                rules.retain_mut(|r| {
                    let keep = ui.push_id(i, |ui| App::rule(ui, r, &apps)).inner;
                    i += 1;
                    if i < count {
                        line(ui);
                    }
                    keep
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.menu_button(tr("Add rule", "Regel hinzufügen"), |ui| {
                        for (name, when, app, percent, only) in [
                            (tr("Pause for videos", "Pause bei Videos"), When::Video, MUSIC, 0, Only::Anytime),
                            (tr("Pause while recording or streaming", "Pause bei Aufnahme und Stream"), When::Recording, MUSIC, 0, Only::Anytime),
                            (tr("Music quieter at night", "Musik nachts leiser"), When::Always, MUSIC, 50, Only::AtNight),
                            (tr("Game quieter at night", "Spiel nachts leiser"), When::Always, GAME, 60, Only::AtNight),
                            (tr("Music quieter outside games", "Musik außerhalb von Spielen leiser"), When::Desktop, MUSIC, 60, Only::Anytime),
                            (tr("Music quieter while watching", "Musik beim Zuschauen leiser"), When::Watching, MUSIC, 60, Only::Anytime),
                            (tr("Something else", "Etwas anderes"), When::AnyoneTalks, MUSIC, 40, Only::Anytime),
                        ] {
                            let there = when != When::AnyoneTalks && rules.iter().any(|r| (r.when, r.app.as_str(), r.only) == (when, app, only));
                            if ui.add_enabled(!there, egui::Button::new(name)).clicked() {
                                rules.push(Rule { enabled: true, ..Rule::new(when, app, percent, only) });
                            }
                        }
                    });
                    if self.own_mix.as_ref().is_some_and(|(of, _)| *of == game) && ui.button(tr("Restore my mix", "Meine Mischung zurückholen")).clicked() {
                        *rules = self.own_mix.take().map(|(_, own)| own).unwrap_or_default();
                    }
                    back = game.is_some() && !party && ui.button(tr("Use the rules for all games", "Regeln für alle Spiele nutzen")).clicked();
                });
            });
            if let (true, Some(g)) = (back, &game) {
                s.config.game_rules.remove(g);
            }
        }
        group(ui, tr("Right now", "Gerade jetzt"), |ui| {
            let game = now.game.as_deref().filter(|_| now.in_game || now.playing).map_or(tr("No game", "Kein Spiel").into(), app_label);
            for (name, on) in [
                (game.as_str(), now.in_game),
                (tr("You are playing", "Du spielst"), now.playing),
                (tr("Others talk in voice chat", "Andere sprechen im Voice-Chat"), now.someone_talks),
                (tr("You are talking", "Du sprichst"), now.i_talk),
            ] {
                lamp(ui, on, name);
            }
            for (when, on) in [(When::Video, now.video), (When::Recording, now.recording)] {
                if let Some(name) = crate::rules::around(when).filter(|_| s.config.needs(when)) {
                    lamp(ui, on, name);
                }
            }
            hint(
                ui,
                tr(
                    "Voice and talking are only checked while a rule needs them. Your microphone is only listened to while a voice chat uses it.",
                    "Voice-Chat und Sprechen werden nur geprüft, solange eine Regel sie braucht. Bei dir hört die App nur mit, solange ein Voice-Chat dein Mikrofon benutzt.",
                ),
            );
        });
    }

    /// Everything about games: what applies to all of them, and what is different in one
    fn games(&mut self, ui: &mut Ui, s: &mut Shared) {
        if self.games_of.as_ref().is_some_and(|g| !s.config.games.contains(g)) {
            self.games_of = None;
        }
        let tabs = std::iter::once((None, tr("All games", "Alle Spiele").to_string())).chain(s.config.games.iter().map(|g| (Some(g.clone()), app_label(g)))).collect();
        tab_bar(ui, &mut self.games_of, tabs);
        self.record_voice_key(s);
        if let Some(game) = self.games_of.clone() {
            self.game(ui, s, &game);
            return;
        }
        group(ui, "", |ui| {
            let key = Some(s.config.voice).filter(|k| *k != 0).map(key_label).unwrap_or_default();
            let detail = tr("The key you hold to talk. A game can have its own", "Die Taste, die du zum Sprechen hältst. Ein Spiel kann eine eigene haben");
            row(ui, tr("Voice key in games", "Sprachtaste in Spielen"), detail, |ui| self.voice_key(ui, s, None, &key));
            line(ui);
            let known = crate::games::ALL.iter().map(|g| g.name).collect::<Vec<_>>().join(", ");
            let detail = format!("{} {known}", tr("Read from the settings of the game. So far:", "Aus den Einstellungen des Spiels gelesen. Bisher:"));
            row(ui, tr("Take the key from the game if possible", "Taste aus dem Spiel übernehmen, wenn möglich"), &detail, |ui| {
                switch(ui, &mut s.config.voice_from_game, tr("Voice key from the game", "Taste aus dem Spiel"));
            });
        });
        group(ui, "", |ui| {
            row(
                ui,
                tr("Recognise games automatically", "Spiele automatisch erkennen"),
                tr("From any launcher, or none. Remove what is not a game", "Aus jedem Launcher und ohne. Entferne, was kein Spiel ist"),
                |ui| {
                    switch(ui, &mut s.config.detect_games, "Detect");
                },
            );
            line(ui);
            let (mut open, mut remove) = (None, None);
            for game in &s.config.games {
                let reports =
                    s.config.rocket_league && game == crate::rocket_league::PROCESS || s.live.cs2_ready && crate::games::ALL.iter().any(|g| g.process == game && g.parse.is_some());
                let detail = if reports {
                    tr("Reports your rounds itself", "Meldet deine Runden selbst")
                } else {
                    tr("You are playing while it is in front", "Du spielst, solange es im Vordergrund ist")
                };
                row(ui, &app_label(game), detail, |ui| {
                    // from right to left, like in the list of shortcuts
                    if icon_button(ui, Icon::Remove, tr("Remove", "Entfernen"), 28.0).clicked() {
                        remove = Some(game.clone());
                    }
                    if icon_button(ui, Icon::Edit, tr("Settings of this game", "Einstellungen dieses Spiels"), 28.0).clicked() {
                        open = Some(game.clone());
                    }
                });
            }
            if let Some(game) = remove {
                s.config.game_rules.remove(&game);
                s.config.game_voice.remove(&game);
                s.config.overlay_games.remove(&game);
                s.config.set_game(&game, false);
            }
            if open.is_some() {
                self.games_of = open;
            }
            let candidates: Vec<&str> = s.live.apps.iter().map(|a| a.app.as_str()).filter(|a| !s.config.games.iter().any(|g| g == a)).collect();
            ui.menu_button(tr("Add a running program", "Laufendes Programm hinzufügen"), |ui| {
                if candidates.is_empty() {
                    hint(ui, tr("Start the game first; it must play sound", "Starte zuerst das Spiel; es muss Ton ausgeben"));
                }
                for app in candidates {
                    if ui.button(app_label(app)).clicked() {
                        s.config.set_game(app, true);
                    }
                }
            });
        });
    }

    /// What is different in one game
    fn game(&mut self, ui: &mut Ui, s: &mut Shared, game: &str) {
        group(ui, "", |ui| {
            // from its files, so not in every frame
            if self.game_keys.as_ref().is_none_or(|(at, of, ..)| of != game || at.elapsed() > Duration::from_secs(2)) {
                let (keys, only_here) = crate::games::voice_keys(&s.config, Some(game));
                self.game_keys = Some((Instant::now(), game.into(), keys, only_here.is_some()));
            }
            let keys = self.game_keys.as_ref().map(|(_, _, keys, _)| keys.iter().map(|k| key_label(*k)).collect::<Vec<_>>().join(" / ")).unwrap_or_default();
            let own = s.config.game_voice.contains_key(game);
            let told = self.game_keys.as_ref().is_some_and(|k| k.3);
            let detail = match () {
                _ if own => tr("Only for this game", "Nur für dieses Spiel"),
                _ if told => tr("Read from the settings of the game", "Aus den Einstellungen des Spiels gelesen"),
                _ => tr("Same as in all games", "Wie in allen Spielen"),
            };
            row(ui, tr("Voice key", "Sprachtaste"), detail, |ui| {
                self.voice_key(ui, s, Some(game), &keys);
                if own && icon_button(ui, Icon::Remove, tr("No own key", "Keine eigene Taste"), 28.0).clicked() {
                    s.config.game_voice.remove(game);
                    self.game_keys = None;
                }
            });
            line(ui);
            if game == "cs2" {
                let detail = if s.live.port_busy {
                    tr("Port 3737 is in use. Close the other program, then restart OpenGameBar", "Port 3737 ist belegt. Schließe das andere Programm und starte OpenGameBar neu")
                } else if s.live.cs2_ready {
                    tr("Connected. If nothing arrives, restart CS2 once", "Verbunden. Kommt nichts an, starte CS2 einmal neu")
                } else {
                    tr(
                        "Until then you are playing while it is in front. Needs one small file in the game's cfg folder",
                        "Bis dahin spielst du, solange es im Vordergrund ist. Braucht eine kleine Datei im cfg-Ordner des Spiels",
                    )
                };
                row(ui, tr("Know when you are alive", "Erkennen, ob du lebst"), detail, |ui| {
                    if !s.live.cs2_ready && !s.live.port_busy && primary(ui, tr("Connect", "Verbinden")).clicked() {
                        self.controls.send(Event::SetupCs2);
                    }
                });
                hint(
                    ui,
                    tr(
                        "“It gets tight” means here: the bomb is planted or you have 25 health or less.",
                        "„Es wird eng“ heißt hier: Die Bombe liegt oder du hast höchstens 25 Leben.",
                    ),
                );
            } else if game == crate::rocket_league::PROCESS {
                let detail = if s.live.rocket_league {
                    tr("Connected", "Verbunden")
                } else if s.config.rocket_league {
                    tr("Switched on. If nothing arrives, restart Rocket League once", "Eingeschaltet. Kommt nichts an, starte Rocket League einmal neu")
                } else {
                    tr(
                        "Music comes back for goals, replays and the menu. Uses the game's official Stats API; changes one line in its settings",
                        "Bei Toren, Wiederholungen und im Menü kommt die Musik zurück. Nutzt die offizielle Stats API des Spiels und ändert dafür eine Zeile in dessen Einstellungen",
                    )
                };
                row(ui, tr("Know when a match is on", "Erkennen, wann gespielt wird"), detail, |ui| {
                    switch(ui, &mut s.config.rocket_league, "Rocket League");
                });
                hint(
                    ui,
                    tr(
                        "“It gets tight” means here: overtime, or the last 30 seconds with at most one goal between the teams.",
                        "„Es wird eng“ heißt hier: Verlängerung oder die letzten 30 Sekunden bei höchstens einem Tor Unterschied.",
                    ),
                );
            } else {
                let detail = tr("You are playing while it is in front", "Du spielst, solange es im Vordergrund ist");
                row(ui, tr("When you are playing", "Wann du spielst"), detail, |_| {});
            }
            line(ui);
            let own = s.config.game_rules.contains_key(game);
            row(ui, tr("Mix rules", "Mix-Regeln"), if own { tr("Only for this game", "Nur für dieses Spiel") } else { tr("Same as in all games", "Wie in allen Spielen") }, |ui| {
                if ui.button(if own { tr("Change", "Ändern") } else { tr("Customise", "Anpassen") }).clicked() {
                    (self.page, self.rules_of) = (Page::Rules, Some(game.into()));
                }
            });
            line(ui);
            let own = s.config.overlay_games.contains_key(game);
            row(
                ui,
                tr("Place of the overlay", "Platz des Overlays"),
                if own { tr("Only for this game", "Nur für dieses Spiel") } else { tr("Same as in all games", "Wie in allen Spielen") },
                |ui| {
                    if ui.button(if own { tr("Change", "Ändern") } else { tr("Customise", "Anpassen") }).clicked() {
                        (self.page, self.overlay_of) = (Page::Overlay, Some(game.into()));
                    }
                },
            );
        });
        let known = crate::games::ALL.iter().any(|g| g.process == game && g.parse.is_some());
        if known || s.live.rounds && s.live.situation.game.as_deref() == Some(game) {
            Self::rounds(ui, s);
        }
        if game == "cs2" {
            self.music_kits(ui, s);
        }
    }

    /// The music in games that tell when a round begins and ends
    fn rounds(ui: &mut Ui, s: &mut Shared) {
        group(ui, tr("Music during the rounds", "Musik in den Runden"), |ui| {
            let between = tr(
                "Gets quieter slowly before the round starts, and is back once it is decided",
                "Wird vor dem Rundenstart langsam leiser und ist da, sobald die Runde entschieden ist",
            );
            row(ui, tr("Music between rounds", "Musik zwischen den Runden"), between, |ui| {
                switch(ui, &mut s.config.music_between_rounds, "Between rounds");
            });
            line(ui);
            let casual = tr(
                "Off: where nothing is at stake, such as warmup, the music does not jump every time you die. Talking always lowers it",
                "Aus: Wo es um nichts geht, etwa beim Aufwärmen, springt die Musik nicht bei jedem Tod. Beim Reden wird sie immer leiser",
            );
            row(ui, tr("Round rules in casual modes too", "Rundenregeln auch in lockeren Modi"), casual, |ui| {
                switch(ui, &mut s.config.casual_rounds, "Casual");
            });
            line(ui);
            let detail = tr(
                "When you are out of the round, the music fades up. When someone talks, it drops",
                "Bist du aus der Runde, blendet die Musik auf. Spricht jemand, wird sie leiser",
            );
            row(ui, tr("Music up while watching", "Musik beim Zuschauen aufdrehen"), detail, |ui| {
                let c = &mut s.config;
                switch(ui, &mut c.music_watching, tr("Music while watching", "Musik beim Zuschauen"));
                if c.music_watching {
                    ui.spacing_mut().slider_width = 90.0;
                    percent(ui, &mut c.music_watching_volume, 0.0..=1.0);
                }
            });
        });
    }

    /// The music that Counter-Strike 2 plays itself
    fn music_kits(&self, ui: &mut Ui, s: &mut Shared) {
        group(ui, tr("Music of the game", "Musik des Spiels"), |ui| {
            let detail = tr(
                "Muted from the start of CS2 if your music player is open by then; CS2 cannot switch it during the game. Bomb and 10-second music stay. The Party Mode always mutes the kits",
                "Gilt ab dem Start von CS2, wenn dein Musikplayer dann offen ist; im laufenden Spiel kann CS2 nicht umschalten. Bomben- und 10-Sekunden-Musik bleiben. Der Party-Modus schaltet die Kits immer stumm",
            );
            row(ui, tr("Mute music kits for your own music", "Musikkits stumm für eigene Musik"), detail, |ui| {
                switch(ui, &mut s.config.cs2_kits_off, "Kits");
            });
            if s.config.cs2_kits_off || s.config.party {
                if let Some(error) = &s.live.kits_error {
                    ui.label(RichText::new(error).color(colors(ui).danger));
                }
                line(ui);
                match s.live.kits {
                    crate::cs2_music::Proof::Muted => return lamp(ui, true, tr("Checked: CS2 has muted the music kits", "Geprüft: CS2 hat die Musikkits stummgeschaltet")),
                    crate::cs2_music::Proof::Open => {
                        let text = tr(
                            "Set up. Quit CS2 once after playing with music, then it says here whether it worked",
                            "Eingerichtet. Beende CS2 einmal nach einem Spiel mit Musik, dann steht hier, ob es geklappt hat",
                        );
                        return hint(ui, text);
                    }
                    crate::cs2_music::Proof::Failed => lamp(ui, false, tr("The music kits still play", "Die Musikkits spielen noch")),
                }
                let detail = tr(
                    "Add this in Steam under CS2, Properties, Launch options, then restart CS2",
                    "Trag das in Steam bei CS2 unter Eigenschaften, Startoptionen ein und starte CS2 neu",
                );
                row(ui, &format!("{}: {}", tr("Launch option", "Startoption"), crate::cs2_music::LAUNCH_OPTION), detail, |ui| {
                    if ui.button(tr("Copy", "Kopieren")).clicked() {
                        ui.ctx().copy_text(crate::cs2_music::LAUNCH_OPTION.into());
                    }
                });
            }
        });
    }

    /// Button that shows a voice key and waits for a new one
    fn voice_key(&mut self, ui: &mut Ui, s: &mut Shared, game: Option<&str>, name: &str) {
        let waiting = self.recording_voice_key.as_ref().is_some_and(|of| of.as_deref() == game);
        let text = match name {
            _ if waiting => tr("Press a key (Esc cancels)", "Taste drücken (Esc bricht ab)"),
            "" => tr("Choose", "Wählen"),
            name => name,
        };
        let button = ui.button(text);
        if button.clicked() {
            button.surrender_focus();
            self.recording_voice_key = Some(game.map(Into::into));
            s.live.capture_modifiers = true;
            s.live.capture = Capture::Waiting(Instant::now());
        }
    }

    fn record_voice_key(&mut self, s: &mut Shared) {
        let Some(game) = &self.recording_voice_key else { return };
        if *game != self.games_of {
            // another tab: nothing there says that a key is awaited
            self.recording_voice_key = None;
            (s.live.capture, s.live.capture_modifiers) = (Capture::Off, false);
            return;
        }
        match s.live.capture {
            Capture::Done(_, key) => {
                match game {
                    Some(game) => _ = s.config.game_voice.insert(game.clone(), key),
                    None => s.config.voice = key,
                }
                s.live.capture = Capture::Off;
                (self.recording_voice_key, self.game_keys) = (None, None);
            }
            Capture::Off => self.recording_voice_key = None,
            Capture::Waiting(_) => {}
        }
        s.live.capture_modifiers = self.recording_voice_key.is_some();
    }

    /// Names of who is talking, from the one voice chat that tells
    fn teamspeak(&mut self, ui: &mut Ui, c: &mut Config, link: &Link) {
        let status = match link {
            Link::Off if c.teamspeak_key.is_empty() => tr("Reads only whether you are muted and who is talking", "Liest nur, ob du stumm bist und wer spricht"),
            Link::Off => tr("Connecting …", "Verbindet …"),
            Link::NotRunning => tr("TeamSpeak 3 is not running", "TeamSpeak 3 läuft nicht"),
            Link::Refused => tr("TeamSpeak rejects the access. Connect again", "TeamSpeak lehnt den Zugriff ab. Verbinde es neu"),
            Link::NoChannel => tr("Connected, but you are on no server", "Verbunden, aber du bist auf keinem Server"),
            Link::Online(_) => tr("Connected", "Verbunden"),
        };
        row(ui, "TeamSpeak 3", status, |ui| {
            if !c.teamspeak_key.is_empty() {
                if ui.button(tr("Disconnect", "Trennen")).clicked() {
                    c.teamspeak_key.clear();
                }
            } else if primary(ui, tr("Connect", "Verbinden")).clicked() {
                match crate::teamspeak::find_key() {
                    Some(key) => c.teamspeak_key = key,
                    None => self.no_teamspeak_key = true,
                }
            }
        });
        if self.no_teamspeak_key || *link == Link::Refused {
            let detail = tr(
                "No access found. Start TeamSpeak 3 once with the ClientQuery addon, or enter its key yourself: Tools > Options > Addons > ClientQuery > Settings",
                "Kein Zugang gefunden. Starte TeamSpeak 3 einmal mit dem Addon ClientQuery, oder trag seinen Schlüssel selbst ein: Extras > Optionen > Addons > ClientQuery > Einstellungen",
            );
            row(ui, tr("API key", "API-Schlüssel"), detail, |ui| {
                ui.add(egui::TextEdit::singleline(&mut c.teamspeak_key).password(true).desired_width(220.0));
            });
        }
    }

    fn capture(&mut self, ui: &mut Ui, s: &mut Shared) {
        let keys = |action| s.config.bindings.iter().find(|b| b.enabled && b.action == action).map(|b| chord_parts(b.mods, b.key));
        let (shot, record, last) = (keys(Action::Screenshot), keys(Action::Record), keys(Action::SaveReplay));
        let running = s.live.recording.is_some();
        group(ui, "", |ui| {
            for (video, name, button, action, chord, detail) in [
                (
                    false,
                    "Screenshot",
                    tr("Take now", "Jetzt aufnehmen"),
                    Action::Screenshot,
                    shot,
                    tr("Saves the screen with the game as PNG", "Speichert den Bildschirm mit dem Spiel als PNG"),
                ),
                (
                    true,
                    tr("Video", "Video"),
                    if running { tr("Stop", "Stoppen") } else { tr("Record", "Aufnehmen") },
                    Action::Record,
                    record,
                    tr("60 fps, with everything you hear", "60 Bilder pro Sekunde, mit allem, was du hörst"),
                ),
            ] {
                if video {
                    line(ui);
                }
                row(ui, name, detail, |ui| {
                    if primary(ui, button).clicked() {
                        self.controls.act(action);
                    }
                    if ui.button(tr("Folder", "Ordner")).clicked() {
                        platform::open_folder(video);
                    }
                    if let Some(chord) = &chord {
                        keycaps(ui, chord);
                    }
                    if let (true, Some(since)) = (video, s.live.recording) {
                        let t = since.elapsed().as_secs();
                        ui.label(RichText::new(format!("{:02}:{:02}", t / 60, t % 60)).strong().color(colors(ui).danger));
                    }
                });
            }
            line(ui);
            let name = tr("Last seconds", "Letzte Sekunden");
            let detail =
                tr("Save a moment after it happened. Until then it is only in memory", "Einen Moment sichern, nachdem er passiert ist. Bis dahin liegt er nur im Arbeitsspeicher");
            row(ui, name, detail, |ui| {
                switch(ui, &mut s.config.replay, name);
            });
            if s.config.replay {
                line(ui);
                let state = match s.live.replay {
                    Some((seconds, size)) => format!("{seconds:.0} s, {} MB", size / 1_000_000),
                    None => tr("Begins as soon as a game is in front", "Beginnt, sobald ein Spiel vorne ist").into(),
                };
                row(ui, tr("How much to keep", "Wie viel bleibt"), &state, |ui| {
                    let options = [(15, "15 s"), (30, "30 s"), (60, "1 min"), (120, "2 min"), (300, "5 min")];
                    choice(ui, &mut s.config.replay_seconds, &options);
                    if let Some(chord) = &last {
                        keycaps(ui, chord);
                    }
                });
            }
            line(ui);
            let detail = tr(
                "Also while your voice chat is muted. If the noise filter is on, it cleans your voice here too",
                "Auch während dein Voice-Chat stumm ist. Mit Rauschfilter wird deine Stimme auch hier gesäubert",
            );
            row(ui, tr("My microphone in videos", "Mein Mikrofon im Video"), detail, |ui| {
                switch(ui, &mut s.config.record_voice, tr("My microphone in videos", "Mein Mikrofon im Video"));
            });
        });
        self.gallery.lock().unwrap_or_else(|e| e.into_inner()).show(ui, s);
    }

    /// Small screen for clicking the position
    fn position(&self, ui: &mut Ui, anchor: &mut u8) {
        let p = colors(ui);
        let (screen, _) = ui.allocate_exact_size(vec2(240.0, 135.0), Sense::hover());
        ui.painter().rect_filled(screen, 5.0, p.back);
        let names = [
            tr("Top left", "Oben links"),
            tr("Top centre", "Oben Mitte"),
            tr("Top right", "Oben rechts"),
            tr("Bottom left", "Unten links"),
            tr("Bottom centre", "Unten Mitte"),
            tr("Bottom right", "Unten rechts"),
        ];
        for (i, name) in names.iter().enumerate() {
            let cell = Rect::from_min_size(screen.min + vec2(80.0 * (i % 3) as f32, 67.5 * (i / 3) as f32), vec2(80.0, 67.5));
            let selected = *anchor == i as u8;
            let response = ui.interact(cell, ui.scope_id().with(("anchor", i)), Sense::click()).on_hover_text(*name);
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, *name));
            let x = [cell.left() + 7.0, cell.center().x - 22.0, cell.right() - 51.0][i % 3];
            let y = if i < 3 { cell.top() + 7.0 } else { cell.bottom() - 33.0 };
            let color = if selected {
                p.accent
            } else if response.hovered() || response.has_focus() {
                p.weak
            } else {
                p.line
            };
            ui.painter().rect_filled(Rect::from_min_size(egui::pos2(x, y), vec2(44.0, 26.0)), 3.0, color);
            if response.clicked() {
                *anchor = i as u8;
            }
        }
    }

    fn overlay(&mut self, ui: &mut Ui, s: &mut Shared) {
        let c = &mut s.config;
        group(ui, "", |ui| {
            row(ui, tr("Show overlay", "Overlay anzeigen"), tr("Lies over the game and lets every click through", "Liegt über dem Spiel und lässt jeden Klick durch"), |ui| {
                switch(ui, &mut c.overlay, "Overlay");
            });
            line(ui);
            let detail = tr("Song, voice chat and performance stay hidden on the desktop", "Titel, Voice-Chat und Leistung erscheinen nicht auf dem Desktop");
            row(ui, tr("Only over games", "Nur über Spielen"), detail, |ui| {
                switch(ui, &mut c.overlay_only_in_game, tr("Only over games", "Nur über Spielen"));
            });
        });
        group(ui, tr("What it shows", "Was es zeigt"), |ui| {
            let mut swap = None;
            let last = c.overlay_items.len() - 1;
            for (i, item) in c.overlay_items.iter_mut().enumerate() {
                ui.push_id(item.part.name(), |ui| {
                    ui.horizontal(|ui| {
                        ui.set_min_height(42.0);
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let left = ui.cursor().left();
                        ui.add_space(58.0);
                        let y = row_center(ui, item.part.name(), item.part.detail(), |ui| {
                            let mut options = vec![(Show::Off, tr("Off", "Aus"))];
                            if item.part.has_events() {
                                options.push((Show::Events, if item.part.has_always() { tr("On events", "Bei Ereignis") } else { tr("On", "An") }));
                            }
                            if item.part.has_always() {
                                options.push((Show::Always, tr("Always", "Immer")));
                            }
                            choice(ui, &mut item.show, &options);
                        });
                        // the arrows last: only now is the centre of the row known
                        for (k, icon, name, possible) in [(0, Icon::Up, tr("Move up", "Nach oben"), i > 0), (1, Icon::Down, tr("Move down", "Nach unten"), i < last)] {
                            let rect = Rect::from_center_size(egui::pos2(left + 12.0 + 24.0 * k as f32, y), vec2(24.0, 24.0));
                            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                                ui.add_enabled_ui(possible, |ui| {
                                    if icon_button(ui, icon, name, 24.0).clicked() {
                                        swap = Some((i, if k == 0 { i - 1 } else { i + 1 }));
                                    }
                                });
                            });
                        }
                    });
                });
                if i < last {
                    line(ui);
                }
            }
            if let Some((a, b)) = swap {
                c.overlay_items.swap(a, b);
            }
            line(ui);
            let before = c.common_detail();
            let mut detail = before;
            row(ui, tr("Detail", "Umfang"), "", |ui| {
                choice(ui, &mut detail, &Detail::ALL.map(|d| (Some(d), d.name())));
            });
            if let Some(detail) = detail.filter(|_| detail != before) {
                c.set_detail(detail);
            }
        });
        self.overlay_place(ui, s);
        Self::reminders(ui, &mut s.config);
        self.messages(ui, s);
    }

    /// Where the overlay is, how it looks, and a preview
    fn overlay_place(&mut self, ui: &mut Ui, s: &mut Shared) {
        let c = &mut s.config;
        group(ui, tr("Position and look", "Position und Aussehen"), |ui| {
            if self.overlay_of.as_ref().is_some_and(|g| !c.games.contains(g)) {
                self.overlay_of = None;
            }
            ui.horizontal_wrapped(|ui| {
                let p = colors(ui);
                for game in std::iter::once(None).chain(c.games.iter().map(Some)) {
                    let selected = self.overlay_of.as_ref() == game;
                    let name = game.map_or(tr("Everywhere", "Überall").to_string(), |g| app_label(g));
                    let text = if selected { bold(name, 14.0) } else { RichText::new(name).color(p.weak) };
                    if ui.add(egui::Button::new(text).fill(if selected { p.raised } else { egui::Color32::TRANSPARENT })).clicked() {
                        self.overlay_of = game.cloned();
                    }
                }
            });
            let general = c.look();
            if let Some(game) = &self.overlay_of
                && !c.overlay_games.contains_key(game)
            {
                row(ui, tr("Same place as everywhere", "Gleicher Platz wie überall"), "", |ui| {
                    if ui.button(tr("Customise", "Anpassen")).clicked() {
                        c.overlay_games.insert(game.clone(), general);
                    }
                });
                return;
            }
            let mut look = self.overlay_of.as_ref().and_then(|g| c.overlay_games.get(g)).copied().unwrap_or(general);
            ui.horizontal(|ui| {
                let before = look.anchor;
                self.position(ui, &mut look.anchor);
                if look.anchor != before {
                    look.nudge = [0.0; 2];
                }
                ui.add_space(16.0);
                ui.vertical(|ui| {
                    let slider = |ui: &mut Ui, name: &str, add: &mut dyn FnMut(&mut Ui)| {
                        ui.horizontal(|ui| {
                            ui.allocate_ui_with_layout(vec2(105.0, 30.0), Layout::left_to_right(Align::Center), |ui| {
                                ui.set_width(105.0);
                                ui.label(name);
                            });
                            ui.spacing_mut().interact_size.x = VALUE;
                            ui.spacing_mut().slider_width = (ui.available_width() - 70.0).clamp(60.0, 190.0);
                            add(ui);
                        });
                    };
                    slider(ui, tr("Edge distance", "Randabstand"), &mut |ui| {
                        ui.add(egui::Slider::new(&mut look.margin, 0.0..=300.0).max_decimals(0));
                    });
                    slider(ui, tr("Size", "Größe"), &mut |ui| {
                        percent(ui, &mut look.scale, 0.7..=1.6);
                    });
                    slider(ui, tr("Background", "Hintergrund"), &mut |ui| {
                        percent(ui, &mut c.overlay_opacity, 0.3..=1.0);
                    });
                });
            });
            if let Some(game) = self.overlay_of.clone() {
                row(ui, tr("Detail over this game", "Umfang über diesem Spiel"), "", |ui| {
                    let mut options = vec![(None, tr("As set above", "Wie oben"))];
                    options.extend(Detail::ALL.map(|d| (Some(d), d.name())));
                    choice(ui, &mut look.detail, &options);
                });
                c.set_look(Some(&game), look);
                if ui.button(tr("Use the general place again", "Wieder den allgemeinen Platz nehmen")).clicked() {
                    c.overlay_games.remove(&game);
                }
            } else {
                c.set_look(None, look);
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if primary(ui, tr("Arrange with the mouse", "Mit der Maus anordnen")).clicked() {
                    s.live.arranging = Some(self.overlay_of.clone());
                }
                if ui.button(tr("Try it on the screen", "Auf dem Bildschirm testen")).clicked() {
                    self.preview = Some(Instant::now());
                }
            });
            hint(ui, tr("In a game: bind “Arrange the overlay” to a key under Shortcuts", "Im Spiel: Lege „Overlay anordnen“ unter Tastenkürzel auf eine Taste"));
        });
        group(ui, tr("Preview", "Vorschau"), |ui| {
            let c = &c.clone().over(self.overlay_of.as_deref());
            let sample = Content::sample(c);
            if sample.is_empty() {
                hint(ui, tr("Everything is switched off.", "Es ist alles ausgeschaltet."));
            } else {
                sample.show(ui, c);
            }
        });
        hint(
            ui,
            tr(
                "Set your game to borderless or “fullscreen windowed”. Exclusive fullscreen hides overlays.",
                "Stelle dein Spiel auf randlos oder „Vollbild im Fenster“. Exklusives Vollbild blendet Overlays aus.",
            ),
        );
    }

    /// Breaks and batteries
    fn reminders(ui: &mut Ui, c: &mut Config) {
        group(ui, tr("Reminders", "Erinnerungen"), |ui| {
            let off = tr("Off", "Aus");
            let detail = tr("Says how long you have been playing, after a round if possible", "Sagt, wie lange du schon spielst, möglichst nach einer Runde");
            row(ui, tr("Time for a break", "Zeit für eine Pause"), detail, |ui| {
                choice(ui, &mut c.break_after, &[(0, off), (60, "1 h"), (120, "2 h"), (180, "3 h")]);
            });
            line(ui);
            let detail = if cfg!(windows) {
                tr("Of a laptop or an Xbox controller", "Bei Laptop und Xbox-Controller")
            } else {
                tr("Of a laptop or a wireless device", "Bei Laptop und kabellosen Geräten")
            };
            row(ui, tr("Weak battery", "Schwacher Akku"), detail, |ui| {
                choice(ui, &mut c.battery_warning, &[(0, off), (10, "10 %"), (15, "15 %"), (25, "25 %")]);
            });
        });
    }

    /// Which messengers the overlay shows
    fn messages(&mut self, ui: &mut Ui, s: &mut Shared) {
        let c = &mut s.config;
        group(ui, tr("Messages over the game", "Nachrichten über dem Spiel"), |ui| {
            let mut apps: Vec<String> = messages::KNOWN.iter().map(|(app, _)| app.to_string()).collect();
            apps.extend(c.message_apps.iter().filter(|a| !messages::KNOWN.iter().any(|(k, _)| k == a)).cloned());
            hint(
                ui,
                tr(
                    "From these programs. Messages stay on this computer and are not saved.",
                    "Von diesen Programmen. Nachrichten bleiben auf diesem Computer und werden nicht gespeichert.",
                ),
            );
            ui.horizontal_wrapped(|ui| {
                for app in apps {
                    let on = c.message_apps.contains(&app);
                    if chip(ui, on, &messages::label(&app)).clicked() {
                        c.set_messages(&app, !on);
                    }
                }
            });
            row(ui, tr("Another program", "Anderes Programm"), tr("The name its notifications show", "Der Name, den seine Benachrichtigungen zeigen"), |ui| {
                let add = ui.button(tr("Add", "Hinzufügen")).clicked();
                let field = ui.add(egui::TextEdit::singleline(&mut self.message_app).desired_width(160.0));
                if add || field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    c.set_messages(&std::mem::take(&mut self.message_app), true);
                }
            });
            if c.message_apps.is_empty() {
                return;
            }
            line(ui);
            let text = tr("Show the text", "Text anzeigen");
            row(ui, text, tr("Off: only who writes", "Aus: nur, wer schreibt"), |ui| {
                switch(ui, &mut c.message_text, text);
            });
            let detail = tr(
                "With OpenGameBar, OBS and similar programs. A screen shared in Discord is not noticed",
                "Mit OpenGameBar, OBS und ähnlichen Programmen. Bildschirmteilen in Discord wird nicht erkannt",
            );
            let text = tr("Hide while recording and streaming", "Bei Aufnahme und Stream verbergen");
            row(ui, text, detail, |ui| {
                switch(ui, &mut c.message_private, text);
            });
            if s.live.messages_blocked && cfg!(windows) {
                let detail = tr(
                    "Allow desktop apps to access notifications in the Windows settings, and do not run OpenGameBar as administrator",
                    "Erlaube Desktop-Apps in den Windows-Einstellungen den Zugriff auf Benachrichtigungen und starte OpenGameBar nicht als Administrator",
                );
                row(ui, tr("Windows blocks this", "Windows blockiert das"), detail, |ui| {
                    if primary(ui, tr("Open settings", "Einstellungen öffnen")).clicked() {
                        platform::open_notification_settings();
                    }
                });
            } else if s.live.messages_blocked {
                hint(ui, tr("Not possible: the program dbus-monitor or the session bus is missing", "Nicht möglich: Das Programm dbus-monitor oder der Sitzungsbus fehlt"));
            }
        });
    }

    fn xbox_row(&mut self, ui: &mut Ui, c: &mut Config) {
        let x = &mut self.xbox;
        // also changed by `ogb` and in the Windows settings
        if x.read.is_none_or(|at| at.elapsed() > Duration::from_secs(1)) {
            (x.on, x.read) = (crate::xbox_bar::is_on(), Some(Instant::now()));
        }
        let Some(mut on) = x.on else { return };
        line(ui);
        let detail = tr(
            "Off: it records nothing in the background and the controller button does not open it. Win+G still does",
            "Aus: Sie nimmt nichts im Hintergrund auf, und die Controller-Taste öffnet sie nicht. Win+G öffnet sie weiterhin",
        );
        row(ui, tr("Xbox Game Bar of Windows", "Xbox Game Bar von Windows"), detail, |ui| {
            if switch(ui, &mut on, "Xbox Game Bar").changed() {
                x.error = crate::xbox_bar::set(on, &mut c.xbox_bar_saved).err();
                x.read = None;
            }
        });
        if let Some(error) = &x.error {
            ui.label(format!("{}{error}", tr("That did not work: ", "Das hat nicht geklappt: ")));
        }
    }

    fn settings(&mut self, ui: &mut Ui, s: &mut Shared) {
        let c = &mut s.config;
        group(ui, "", |ui| {
            let select = |ui: &mut Ui, id: &str, value: &mut String, options: &[(&str, &str)]| {
                let current = options.iter().find(|(v, _)| v == value).map_or("", |(_, n)| n);
                egui::ComboBox::from_id_salt(id).selected_text(current).show_ui(ui, |ui| {
                    for (option, name) in options {
                        ui.selectable_value(value, option.to_string(), *name);
                    }
                });
            };
            let ai = tr(
                "This translation was made by AI and not checked by a native speaker yet. Corrections are welcome on GitHub",
                "Diese Übersetzung stammt von einer KI und ist noch nicht von Muttersprachlern geprüft. Korrekturen gern auf GitHub",
            );
            row(ui, tr("Language", "Sprache"), if i18n::checked() { "" } else { ai }, |ui| {
                let mut languages = vec![("auto", tr("Same as system", "Wie das System"))];
                languages.extend(i18n::LANGUAGES);
                // its own characters are only loaded while it is chosen
                if i18n::code() != "zh" {
                    languages.pop();
                    if has_chinese() {
                        languages.push(("zh", "Chinese (Simplified)"));
                    }
                }
                select(ui, "language", &mut c.language, &languages);
            });
            line(ui);
            row(ui, tr("Appearance", "Darstellung"), "", |ui| {
                select(ui, "theme", &mut c.theme, &[("auto", tr("Same as system", "Wie das System")), ("light", tr("Light", "Hell")), ("dark", tr("Dark", "Dunkel"))]);
            });
            i18n::set(&c.language);
        });
        group(ui, "", |ui| {
            row(
                ui,
                tr("Start with the system", "Mit dem System starten"),
                if platform::TRAY { tr("Starts quietly next to the clock", "Startet unauffällig neben der Uhr") } else { "" },
                |ui| {
                    if switch(ui, &mut self.autostart, "Autostart").changed() {
                        platform::set_autostart(self.autostart);
                        self.autostart = platform::autostart();
                    }
                },
            );
            self.xbox_row(ui, c);
            line(ui);
            row(ui, tr("Show in the start menu", "Im Startmenü anzeigen"), "", |ui| {
                if switch(ui, &mut c.menu_entry, tr("Start menu", "Startmenü")).changed() {
                    platform::set_menu_entry(c.menu_entry);
                }
            });
            if platform::TRAY {
                line(ui);
                row(
                    ui,
                    tr("Keep running when closed", "Beim Schließen weiterlaufen"),
                    tr("Quit from the icon next to the clock", "Beenden über das Symbol neben der Uhr"),
                    |ui| {
                        switch(ui, &mut c.close_to_tray, "Tray");
                    },
                );
            }
            ui.add_space(4.0);
            if ui.button(tr("Quit OpenGameBar", "OpenGameBar beenden")).clicked() {
                self.quitting = true;
                ui.ctx().send_viewport_cmd(ViewportCommand::Close);
            }
        });
        group(ui, tr("Privacy", "Datenschutz"), |ui| {
            let detail = tr("Your voice and settings stay on this computer", "Deine Stimme und deine Einstellungen bleiben auf diesem Computer");
            row(ui, tr("What OpenGameBar reads and keeps", "Was OpenGameBar liest und behält"), detail, |ui| {
                if ui.button(tr("Read", "Lesen")).clicked() {
                    open_privacy();
                }
            });
        });
        group(ui, tr("Updates", "Updates"), |ui| {
            row(
                ui,
                tr("Update automatically", "Automatisch aktualisieren"),
                tr("Asks GitHub for a new version, never during a game", "Fragt GitHub nach einer neuen Version, nie im Spiel"),
                |ui| {
                    switch(ui, &mut c.auto_update, "Update");
                },
            );
            line(ui);
            let detail = match &s.live.update {
                Status::Idle => String::new(),
                Status::Checking => tr("Looking for a new version …", "Suche nach neuer Version …").into(),
                Status::Newest => tr("This is the newest version", "Das ist die neueste Version").into(),
                Status::Ready(tag) => format!("{tag} {}", tr("is ready", "ist bereit")),
                Status::Failed(error) => error.clone(),
            };
            row(ui, &format!("OpenGameBar {}", update::CURRENT), &detail, |ui| match &s.live.update {
                Status::Ready(_) => {
                    if ui.button(tr("Restart now", "Jetzt neu starten")).clicked() {
                        update::RESTART.store(true, std::sync::atomic::Ordering::Relaxed);
                        self.quitting = true;
                        ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                    }
                }
                status => {
                    if ui.add_enabled(*status != Status::Checking, egui::Button::new(tr("Check now", "Jetzt suchen"))).clicked() {
                        update::CHECK_NOW.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                }
            });
        });
    }
}

/// Opens the privacy policy in the browser.
fn open_privacy() {
    platform::open_file(std::path::Path::new("https://github.com/FDK45/opengamebar/blob/main/PRIVACY.md"));
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let (open, quit) = platform::take_tray();
        let (toggle, theme, to_tray) = {
            let mut s = lock(&self.state);
            (std::mem::take(&mut s.live.toggle_panel), s.config.theme.clone(), s.config.close_to_tray)
        };
        ctx.set_theme(match theme.as_str() {
            "light" => egui::ThemePreference::Light,
            "dark" => egui::ThemePreference::Dark,
            _ => egui::ThemePreference::System,
        });
        if quit {
            self.quitting = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        } else if open {
            self.show_window(ctx, true);
        } else if toggle {
            // in front: hide, otherwise bring to the front
            let front = self.visible && ctx.input(|i| i.viewport().focused == Some(true));
            self.show_window(ctx, !front);
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting && to_tray && platform::TRAY {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.show_window(ctx, false);
            if !std::mem::replace(&mut lock(&self.state).config.tray_explained, true) {
                platform::tray_hint(
                    tr("OpenGameBar keeps running", "OpenGameBar läuft weiter"),
                    tr("Click the icon next to the clock to open it. Right-click to quit.", "Klick auf das Symbol neben der Uhr öffnet es wieder. Rechtsklick zum Beenden."),
                );
            }
        }
        // eframe always shows its window after the first frame. On a quiet start it is cloaked until then
        // and hidden again right away.
        if self.quiet > 0 {
            self.quiet -= 1;
            if self.quiet > 0 {
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            } else {
                platform::cloak("OpenGameBar", false);
            }
        }
        if self.page == Page::Voice && self.visible && self.voice_at.elapsed() > Duration::from_millis(100) {
            if self.voice_at.elapsed() > Duration::from_secs(2) {
                self.voice.clear(); // the page was closed, these are no longer the last seconds
            }
            self.voice_at = Instant::now();
            let s = lock(&self.state);
            self.voice.push_back(Heard { score: s.live.score, speaking: s.live.speaking });
            drop(s);
            if self.voice.len() > VOICE_LENGTH {
                self.voice.pop_front();
            }
        }
        if self.measured.elapsed() > Duration::from_millis(500) {
            self.measured = Instant::now();
            let u = lock(&self.state).live.perf;
            for (list, value) in self.history.iter_mut().zip([u.gpu, Some(u.cpu), Some(u.ram)]) {
                list.extend(value);
                if list.len() > 60 {
                    list.pop_front();
                }
            }
        }
        if self.glass.is_none() && self.visible {
            self.glass = Some(platform::glass("OpenGameBar"));
        }
        if self.preview.is_some_and(|t| t.elapsed() > overlay::PREVIEW) {
            self.preview = None;
        }
        if std::mem::replace(&mut self.fonts_for, i18n::code()) != i18n::code() {
            renew_fonts(ctx);
        }
        overlay::windows(ctx, &self.state, self.preview, self.overlay_of.as_deref().filter(|_| self.page == Page::Overlay));
        menu::window(ctx, &self.state, &self.controls);
        ctx.request_repaint_after(Duration::from_millis(if self.visible { 50 } else { 100 }));
        self.gallery.lock().unwrap_or_else(|e| e.into_inner()).rest();
        crate::viewer::window(ctx, &self.gallery, &self.state);
        #[cfg(feature = "shots")]
        self.take_shots(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        if !self.visible {
            return; // only the overlay is visible, `logic` takes care of its windows
        }
        let p = colors(ui);
        let state = self.state.clone();
        let mut shared = lock(&state);
        let s = &mut *shared;
        #[cfg(feature = "shots")]
        {
            self.demo(s);
            let mut gallery = self.gallery.lock().unwrap_or_else(|e| e.into_inner());
            if gallery.open.is_some() {
                return gallery.viewer(ui, s);
            }
        }
        // Mica shines through only slightly, the content always stays on solid ground
        let side = if self.glass == Some(true) { p.back.gamma_multiply(0.72) } else { p.surface };
        let mut shown = 1.0; // a page fades in when it is chosen
        egui::Panel::left("navigation").exact_size(NAVIGATION).resizable(false).show_separator_line(false).frame(Frame::new().fill(side).inner_margin(Margin::same(12))).show(
            ui,
            |ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    logo(ui, 26.0);
                    ui.label(bold("OpenGameBar", 16.0));
                });
                ui.add_space(14.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                for page in Page::ALL {
                    let selected = self.page == page;
                    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
                    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, selected, page.name()));
                    let chosen = ui.ctx().animate_bool_with_time(response.id.with("chosen"), selected, 0.12);
                    let near = ui.ctx().animate_bool_with_time(response.id.with("near"), response.hovered() || response.has_focus(), 0.1);
                    if selected {
                        shown = chosen;
                    }
                    ui.painter().rect_filled(rect, 5.0, p.raised.gamma_multiply(chosen.max(near * 0.5)));
                    let color = p.weak.lerp_to_gamma(p.text, chosen);
                    page.icon().paint(ui.painter(), Rect::from_center_size(rect.left_center() + vec2(20.0, 0.0), vec2(18.0, 18.0)), p.weak.lerp_to_gamma(p.accent, chosen));
                    ui.painter().text(rect.left_center() + vec2(40.0, 0.0), egui::Align2::LEFT_CENTER, page.name(), egui::FontId::proportional(14.0), color);
                    if response.clicked() {
                        self.page = page;
                        self.microphones = None;
                        s.live.capture = Capture::Off;
                    }
                }
            },
        );
        egui::CentralPanel::default().frame(Frame::new().fill(p.back).inner_margin(Margin::symmetric(28, 22))).show(ui, |ui| {
            // measure before the scrollbar, otherwise the width jumps between pages
            let width = (ui.available_width() - 16.0).min(CONTENT);
            // every page keeps its own scroll position
            egui::ScrollArea::vertical().id_salt(self.page.name()).auto_shrink([false, false]).show(ui, |ui| {
                ui.set_opacity(0.25 + 0.75 * shown);
                ui.set_max_width(width);
                ui.label(bold(self.page.name(), 24.0));
                if s.live.stopped {
                    ui.label(
                        RichText::new(tr("The background service stopped. Please restart OpenGameBar.", "Der Hintergrunddienst ist ausgefallen. Bitte starte OpenGameBar neu."))
                            .color(p.danger),
                    );
                }
                if !platform::SUPPORTED {
                    ui.label(
                        RichText::new(tr(
                            "Volume, keys and capture are not available on this system yet.",
                            "Lautstärke, Tasten und Aufnahme gibt es auf diesem System noch nicht.",
                        ))
                        .color(p.warning),
                    );
                }
                ui.add_space(6.0);
                if self.page != std::mem::replace(&mut self.page_before, self.page) {
                    self.has_teamspeak = self.has_teamspeak.filter(|found| *found); // look again
                    if self.recording_voice_key.take().is_some() {
                        (s.live.capture, s.live.capture_modifiers) = (Capture::Off, false);
                    }
                }
                match self.page {
                    Page::Home => self.home(ui, s),
                    Page::Mixer => self.mixer(ui, s),
                    Page::Shortcuts => self.shortcuts(ui, s),
                    Page::Voice => self.voice(ui, s),
                    Page::Rules => self.rules(ui, s),
                    Page::Games => self.games(ui, s),
                    Page::Capture => self.capture(ui, s),
                    Page::Overlay => self.overlay(ui, s),
                    Page::Settings => self.settings(ui, s),
                }
            });
        });
        let ctx = ui.ctx().clone();
        self.edit_shortcut(&ctx, s);
        if let Some((text, since)) = &s.live.toast {
            let left = 5.0 - since.elapsed().as_secs_f32();
            if left > 0.0 {
                egui::Area::new(egui::Id::unique("toast")).anchor(egui::Align2::CENTER_BOTTOM, vec2(94.0, -24.0)).interactable(false).show(&ctx, |ui| {
                    ui.set_opacity((left / 0.4).min(1.0));
                    Frame::new().fill(p.text).corner_radius(egui::CornerRadius::same(5)).inner_margin(Margin::symmetric(14, 9)).show(ui, |ui| {
                        ui.label(RichText::new(text).color(p.back));
                    });
                });
            }
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        lock(&self.state).live.quit = true;
        if let Some(thread) = self.engine.take() {
            let _ = thread.join();
        }
        platform::remove_tray();
    }
}

/// Development: save every page as a picture in light and dark, then quit.
/// From when to when it is night
fn night_hours(ui: &mut Ui, c: &mut Config) {
    row(ui, tr("Night from, until", "Nacht von, bis"), "", |ui| {
        // laid out from right to left
        ui.add(egui::DragValue::new(&mut c.loud_night_to).range(0..=23).suffix(":00"));
        ui.add(egui::DragValue::new(&mut c.loud_night_from).range(0..=23).suffix(":00"));
    });
}

#[cfg(feature = "shots")]
impl App {
    /// Sample values, so the pictures show something without running programs
    fn demo(&mut self, s: &mut Shared) {
        s.live.track = Some(engine::Track { title: "Night Drive".into(), artist: "The Example Band".into(), playing: true });
        s.live.apps = [("spotify", 0.32, false), ("cs2", 0.8, false), ("discord", 0.65, false), ("firefox", 0.5, true)]
            .map(|(app, volume, muted)| engine::AppVolume { app: app.into(), volume, muted })
            .into();
        s.live.levels = [("spotify", 0.03), ("cs2", 0.35), ("discord", 0.12), ("firefox", 0.0)].map(|(app, level)| (app.to_string(), level)).into();
        s.live.mixed = [("spotify".to_string(), 0.8)].into();
        s.config.own_presets.insert(tr("Late evening", "Später Abend").into(), Preset::Friends.rules());
        s.config.discord = true;
        s.live.links.discord = Link::Online(crate::links::Status { talking: vec!["Alex".into(), "Kim".into()], ..Default::default() });
        s.live.situation = crate::rules::Situation { game: Some("cs2".into()), in_game: true, playing: true, ..Default::default() };
        for (i, h) in self.history.iter_mut().enumerate() {
            h.clear();
            h.extend((0..60).map(|x| [62.0, 34.0, 48.0][i] + ((x * (i + 3)) as f32 * 0.31).sin() * [14.0, 9.0, 2.0][i]));
        }
    }

    fn take_shots(&mut self, ctx: &egui::Context) {
        if let Some(game) = std::env::var_os("OPENGAMEBAR_SHOT_OVERLAY") {
            self.page = Page::Overlay;
            self.overlay_of = game.into_string().ok(); // whose place for the overlay to show
            self.preview.get_or_insert_with(Instant::now); // only the overlay, the test takes the picture
            return;
        }
        const WAIT: usize = 12;
        let number = self.shots / WAIT;
        let pages = Page::ALL.len();
        if number > 2 * pages + 9 {
            self.quitting = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        lock(&self.state).config.theme = if number < pages { "dark" } else { "light" }.into();
        self.page = Page::ALL[number % pages];
        (self.rules_of, self.games_of) = (None, None);
        if number == 2 * pages + 1 {
            self.editor = None;
            self.page = Page::Games;
            self.games_of = Some("cs2".into());
            lock(&self.state).config.cs2_kits_off = true;
            lock(&self.state).config.noise_filter = true;
        }
        if number == 2 * pages + 2 {
            self.page = Page::Rules;
            self.rules_of = Some(PARTY.into());
            lock(&self.state).config.party = true;
            lock(&self.state).config.voice_gate = true;
        }
        if number == 2 * pages + 4 {
            self.page = Page::Home;
            let mut s = lock(&self.state);
            s.config.music_player = "vlc".into();
            s.live.cs2_found = true;
        }
        if number == 2 * pages + 3 {
            self.page = Page::Voice;
            let mut s = lock(&self.state);
            s.config.voice_profile = Some([0.0; crate::effort::COUNT]);
            s.config.warn_loud = true;
            self.voice = (0..VOICE_LENGTH)
                .map(|i| {
                    let score = (i as f32 * 0.09).sin().max(0.0) * (0.75 + 0.6 * (i as f32 / 40.0).sin().abs() + 0.12 * (i as f32 * 2.1).sin());
                    Heard { score, speaking: i % 40 > 6 }
                })
                .collect();
        }
        self.gallery.lock().unwrap_or_else(|e| e.into_inner()).demo(ctx, (number as i32 - 2 * pages as i32 - 6).clamp(0, 3) as u8);
        self.overlay_of = (number > 2 * pages + 4).then(|| "cs2".into());
        if number > 2 * pages + 4 {
            // the long pages from top to bottom
            self.page = if number == 2 * pages + 5 { Page::Overlay } else { Page::Voice };
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(940.0, 1650.0)));
        }
        if number > 2 * pages + 6 {
            self.page = Page::Capture;
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(940.0, 700.0)));
        }
        if number == 2 * pages {
            self.page = Page::Shortcuts;
            self.editor.get_or_insert(Editor { index: None, binding: Binding::new(crate::config::CTRL, VOLUME_UP, Action::VolumeUp, "discord", 5, false), recording: false });
        }
        if self.shots % WAIT == WAIT - 4 {
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |image| {
                let [w, h] = image.resolution();
                let mut data = format!("P6\n{w} {h}\n255\n").into_bytes();
                image.pixels().iter().for_each(|c| data.extend([c.r(), c.g(), c.b()]));
                let _ = std::fs::write(crate::config::file(&format!("shot-{number:02}.ppm")), data);
            })));
        }
        self.shots += 1;
        ctx.request_repaint();
    }
}
