//! Die Steuerung im Hintergrund: nimmt Ereignisse an und fuehrt sie aus.
use crate::config::{self, Action, Binding, Config, MUSIC, VOLUME_DOWN, VOLUME_UP, When, app_label, file};
use crate::filter::{self, Filter};
use crate::i18n::{self, tr};
use crate::keys::key_name;
use crate::platform::{self, Native};
use crate::rules::{self, Alarm, Ducked, Hold, Linger, Loudness, MicSession, Music, MusicRule, Situation, balance, mix, mute_changes};
use crate::scene::{Scene, Seen};
use crate::teamspeak::{self, Link};
use crate::voice::{self, Detector, Gate, Grade, Learned, Lesson, Message};
use crate::{cs2_music, games, gsi, hearing};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub enum Event {
    Key { key: u32, mods: u8, repeat: bool },
    Captured { key: u32, mods: u8 },
    Game(games::Report),
    Run(Binding),
    SetVolume(String, f32),
    SetMute(String, bool),
    SetupCs2,
    Calibrate,
    CancelCalibration,
}

/// Wofuer gerade eine Taste gesucht wird, und das Ergebnis.
#[derive(Default, Clone, PartialEq)]
pub enum Capture {
    #[default]
    Off,
    Waiting(Instant),
    Done(u8, u32),
}

#[derive(Clone, PartialEq)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub playing: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub struct AppVolume {
    pub app: String,
    pub volume: f32,
    pub muted: bool,
}

#[derive(Default)]
pub struct Live {
    pub update: crate::update::Status,
    pub apps: Vec<AppVolume>,
    pub track: Option<Track>,
    /// letzter Titel- oder Pausenwechsel
    pub track_event: Option<(Track, Instant)>,
    pub score: f32,
    pub speaking: bool,
    pub loud: bool,
    /// Staerke der Warnung und ihr Beginn
    pub alarm: f32,
    pub alarm_since: Option<Instant>,
    pub teamspeak: Link,
    /// Benutzt Discord das Mikrofon, und ist es dabei stumm?
    pub discord: Option<bool>,
    /// Programme, die gerade ein Mikrofon offen haben
    pub mic_apps: Vec<String>,
    /// Ein Voice-Chat hoert gerade wirklich zu, nicht nur geoeffnet
    pub chatting: bool,
    /// Redet man, hoert einen gerade auch jemand
    pub heard: bool,
    /// Im Gespraech, aber ausser einem selbst ist niemand da
    pub alone: bool,
    /// dasselbe nur fuer Voice-Chats, ohne das Spiel
    pub chat_hears: bool,
    /// Darunter ist einer, den "Durch Reden oeffnen" auch wirklich schliesst
    pub gated: bool,
    /// Sprechen oeffnet das Mikrofon: offen oder zu; None = aus oder aus anderem Grund stumm
    pub gate: Option<bool>,
    pub mute_event: Option<(hearing::Change, Instant)>,
    pub muted_apps: Vec<String>,
    pub mute_reason: String,
    /// Tasten, die gerade als Sprachtaste im Spiel gelten
    pub voice_keys: Vec<u32>,
    /// Das eigene Mikrofon ist fuer Zu-laut-Warnung oder Regeln offen
    pub listening: bool,
    /// Warum die Musik gerade leiser ist
    pub music_reason: Option<When>,
    /// Der eingestellte Player spielt; wird nur fuer den Drunk Mode gefragt
    pub music_playing: bool,
    /// Drunk Mode ist an, und es laeuft Musik
    pub drunk: bool,
    pub volume_event: Option<(AppVolume, Instant)>,
    /// was der Mix von allein auf welche Lautstaerke stellt, und warum
    pub mix_event: Option<((Vec<AppVolume>, &'static str), Instant)>,
    pub toast: Option<(String, Instant)>,
    /// Zustand des Spiels, wie ihn das Spiel meldet
    pub alive: Option<bool>,
    pub situation: Situation,
    pub kits_error: Option<String>,
    /// Musikkits sollen stumm sein, aber CS2 laedt unsere Datei beim Start nicht
    pub kits_unloaded: bool,
    pub filter: filter::Status,
    pub cs2_ready: bool,
    /// CS2 ist auf diesem PC installiert
    pub cs2_found: bool,
    pub port_busy: bool,
    pub mic_error: Option<String>,
    /// letzte Stufe der Warnung
    pub grade: Option<Grade>,
    pub calibration: Option<Instant>,
    /// Fortschritt beim Einmessen, 0 bis 1
    pub learned: f32,
    /// Beim Aufnehmen zaehlen auch Umschalt, Strg und Alt allein (Sprachtaste im Spiel)
    pub capture_modifiers: bool,
    pub capture: Capture,
    pub perf: platform::Usage,
    pub recording: Option<Instant>,
    pub toggle_panel: bool,
    pub stopped: bool,
    pub quit: bool,
}

pub struct Shared {
    pub config: Config,
    pub live: Live,
}

pub type State = Arc<Mutex<Shared>>;

/// Ein Fehler in einem Thread soll die anderen nicht mitreissen.
pub fn lock(state: &State) -> MutexGuard<'_, Shared> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared {
    pub fn toast(&mut self, text: impl Into<String>) {
        self.live.toast = Some((text.into(), Instant::now()));
    }
}

/// Was nach einem Absturz rueckgaengig gemacht werden muss.
#[derive(Serialize, Deserialize, Default, Clone, PartialEq)]
#[serde(default)]
struct Undo {
    muted: BTreeSet<String>,
    volumes: BTreeMap<String, Ducked>,
    /// Ein Programm kann auf mehreren Geraeten spielen, je Geraet verschieden laut. Je Programm und
    /// Sitzung das Verhaeltnis zur Lautstaerke in `volumes`, wenn es nicht 1 ist.
    apart: BTreeMap<String, BTreeMap<String, f32>>,
}

/// Windows faehrt herunter: Die Engine soll sofort alles zurueckstellen. `ENDED` = erledigt.
pub static ENDING: AtomicBool = AtomicBool::new(false);
pub static ENDED: AtomicBool = AtomicBool::new(false);

/// Stellt zurueck, was nach einem Absturz oder harten Ende verstellt blieb. Nur, wenn die App nicht laeuft.
pub fn repair() -> bool {
    let mut undo = Undo::load();
    let before = undo.clone();
    let sessions = platform::sessions(true);
    let plain: Vec<MicSession> = sessions.iter().map(|s| MicSession { id: s.id.clone(), app: config::voice_app(&s.app), muted: s.muted }).collect();
    for (i, _) in mute_changes(&plain, &undo.muted, &[]).into_iter().filter(|(_, mute)| !mute) {
        if sessions[i].set_mute(false) {
            undo.muted.remove(&sessions[i].id);
        }
    }
    undo.volumes_back();
    undo.save();
    undo != before
}

impl Undo {
    /// So laut soll die Sitzung sein, wenn das Programm insgesamt auf `volume` steht
    fn of(&self, app: &str, session: &str, volume: f32) -> f32 {
        (volume * self.apart.get(app).and_then(|a| a.get(session)).copied().unwrap_or(1.0)).clamp(0.0, 1.0)
    }

    /// Merkt sich ein Programm. Es zaehlt die Sitzung, die gerade spielt, nicht irgendeine alte.
    fn remember(&mut self, app: &str, sessions: &[(&str, bool, f32)]) {
        if self.volumes.contains_key(app) {
            return;
        }
        let Some((_, _, normal)) = sessions.iter().find(|s| s.1).or(sessions.first()).copied() else { return };
        let apart: BTreeMap<String, f32> = sessions.iter().filter(|s| normal > 0.01 && (s.2 - normal).abs() > 0.01).map(|s| (s.0.to_string(), s.2 / normal)).collect();
        self.volumes.insert(app.into(), Ducked { normal, factor: 1.0 });
        if apart.is_empty() { drop(self.apart.remove(app)) } else { drop(self.apart.insert(app.into(), apart)) }
    }

    fn volumes_back(&mut self) {
        let sessions = platform::sessions(false);
        for (app, ducked) in std::mem::take(&mut self.volumes) {
            let mut found = false;
            for s in sessions.iter().filter(|s| same(&s.app, &app)) {
                found |= s.set_volume(self.of(&app, &s.id, ducked.normal));
            }
            if found {
                self.apart.remove(&app);
            } else {
                self.volumes.insert(app, ducked); // Programm ist zu, spaeter nachholen
            }
        }
    }

    fn load() -> Self {
        std::fs::read_to_string(file("undo.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    fn save(&self) {
        if *self == Undo::default() {
            let _ = std::fs::remove_file(file("undo.json"));
        } else if let Ok(text) = serde_json::to_string(self) {
            let _ = std::fs::write(file("undo.json"), text);
        }
    }
}

struct Engine {
    state: State,
    undo: Undo,
    media: platform::Media,
    music: MusicRule,
    /// Programmname des eingestellten Musik-Players
    player: String,
    detector: Detector,
    music_on: Linger,
    hearing: hearing::Watch,
    company: hearing::Company,
    gate: Gate,
    alarm: Alarm,
    alarm_at: Instant,
    beeped: Option<Instant>,
    /// letzter Schritt und letzter Versuch beim Mischen
    mixed: Instant,
    voices: Vec<platform::Session>,
    voices_at: Instant,
    someone: Hold,
    /// Pegel fuer den Ausgleich
    voice_level: Loudness,
    game_level: Loudness,
    /// worauf jede veraenderte Lautstaerke gerade zugeht
    goals: BTreeMap<String, f32>,
    /// zuletzt gesetzte Lautstaerke je Programm und Sitzung; steht dort etwas anderes, war es der Nutzer
    written: BTreeMap<String, BTreeMap<String, f32>>,
    /// Tempo des laufenden Uebergangs
    speeds: BTreeMap<String, f32>,
    talked: Option<Instant>,
    announce: rules::Announce,
    game_session: Vec<platform::Session>,
    stream: Option<cpal::Stream>,
    /// Mikrofon, fuer das `stream` geoeffnet wurde
    heard: String,
    /// Mikrofon, das zuletzt geoeffnet werden sollte
    tried: Option<String>,
    retry: (Instant, Duration),
    messages: (Sender<Message>, Receiver<Message>),
    last_block: Instant,
    lesson: Lesson,
    recorder: Option<platform::Recorder>,
    saving: Option<std::thread::JoinHandle<()>>,
    /// laufender Filter mit dem Mikrofon, fuer das er gestartet wurde
    filter: Option<(Filter, String)>,
    filter_at: Option<Instant>,
}

/// Welche Regeln gelten: die des Drunk Mode, sonst die des Spiels, solange es laeuft
/// Soll die Musik gerade voll aufdrehen, weil man nur zuschaut?
fn full_music(config: &Config, now: &Situation, drunk: bool) -> bool {
    if !config.music_watching || !(config.auto_mix || drunk) {
        return false;
    }
    let rules = mix(config.rules_for(rule_set(now, drunk)), now);
    let music = [MUSIC, &config.music_player].iter().filter_map(|name| rules.get(*name).copied()).min();
    rules::full_music(music, now)
}

fn rule_set(now: &Situation, drunk: bool) -> Option<&str> {
    if drunk { Some(config::DRUNK) } else { now.game.as_deref().filter(|_| now.in_game || now.playing) }
}

/// Voice-Chats, die auch ohne offenes Mikrofon als solche gelten
const KNOWN: [&str; 6] = ["discord", "teamspeak", "mumble", "ventrilo", "guilded", "zoom"];

impl Engine {
    fn target(&self, app: &str) -> String {
        match app {
            "" => platform::front_app(),
            MUSIC => self.player.clone(),
            _ => app.to_string(),
        }
    }

    /// Wendet `change` auf alle Audiositzungen eines Programms an und meldet das Ergebnis.
    fn volume(&mut self, app: &str, change: impl Fn(f32, bool) -> (f32, bool)) {
        let app = self.target(app);
        let mut result = None;
        let mut louder_or_quieter = false;
        for s in platform::sessions(false).into_iter().filter(|s| same(&s.app, &app)) {
            let (volume, muted) = *result.get_or_insert_with(|| {
                let (volume, muted) = change(s.volume, s.muted);
                louder_or_quieter = (volume.clamp(0.0, 1.0) - s.volume).abs() > 0.0005;
                (volume, muted)
            });
            if louder_or_quieter {
                s.set_volume(volume.clamp(0.0, 1.0));
            }
            s.set_mute(muted);
        }
        // nur stumm geschaltet: Der Stand mitten in einem Uebergang ist keine Einstellung
        if let Some((volume, _)) = result.filter(|_| louder_or_quieter) {
            self.user_set(&app, volume.clamp(0.0, 1.0));
        }
        let mut shared = lock(&self.state);
        match result {
            Some((volume, muted)) => {
                let value = AppVolume { app, volume: volume.clamp(0.0, 1.0), muted };
                if let Some(known) = shared.live.apps.iter_mut().find(|a| a.app == value.app) {
                    *known = value.clone();
                }
                shared.live.volume_event = Some((value, Instant::now()));
            }
            None => shared.toast(format!("{}: {}", app_label(&app), tr("no sound right now", "gerade kein Ton"))),
        }
    }

    fn run(&mut self, b: &Binding) {
        let step = b.step as f32 / 100.0;
        match b.action {
            // Lauter hebt eine Stummschaltung auf, wie bei Windows
            Action::VolumeUp => self.volume(&b.app, |v, _| (v + step, false)),
            Action::VolumeDown => self.volume(&b.app, |v, m| (v - step, m)),
            Action::Mute => self.volume(&b.app, |v, m| (v, !m)),
            Action::PlayPause => {
                self.media.toggle(&self.player);
                self.music.paused_by_us = false; // ab jetzt gilt die Entscheidung des Nutzers
                if self.media.track(&self.player, false).is_none() {
                    lock(&self.state).toast(format!("{}: {}", app_label(&self.player), tr("not running", "läuft nicht")));
                }
            }
            Action::Next => self.media.next(&self.player),
            Action::Previous => self.media.previous(&self.player),
            Action::AutoMix => {
                let mut s = lock(&self.state);
                s.config.auto_mix ^= true;
                let on = s.config.auto_mix;
                s.toast(on_off(tr("Mix rules", "Mix-Regeln"), on));
                platform::beep(if on { 1000 } else { 400 }, 120);
            }
            Action::Drunk => {
                let mut s = lock(&self.state);
                s.config.drunk ^= true;
                let on = s.config.drunk;
                s.toast(on_off("Drunk Mode", on));
            }
            Action::LoudWarning => {
                let mut s = lock(&self.state);
                if s.config.voice_profile.is_none() {
                    s.toast(tr("Calibrate your voice first", "Bitte zuerst die Stimme einmessen"));
                } else {
                    s.config.warn_loud ^= true;
                    let on = s.config.warn_loud;
                    s.toast(on_off(tr("Loudness warning", "Lautstärke-Warnung"), on));
                }
            }
            Action::NoiseFilter => {
                let mut s = lock(&self.state);
                s.config.noise_filter ^= true;
                let on = s.config.noise_filter;
                s.toast(on_off(tr("Noise filter", "Rauschfilter"), on));
            }
            Action::Overlay => {
                let mut s = lock(&self.state);
                s.config.overlay ^= true;
            }
            Action::Panel => lock(&self.state).live.toggle_panel = true,
            Action::Screenshot => {
                let text = match platform::screenshot() {
                    Ok(path) => format!("{}: {}", tr("Screenshot saved", "Screenshot gespeichert"), path.display()),
                    Err(e) => format!("Screenshot: {e}"),
                };
                lock(&self.state).toast(text);
            }
            Action::Record => self.record(),
        }
    }

    fn record(&mut self) {
        let (since, text) = if let Some(recorder) = self.recorder.take() {
            // Das Abschliessen der Datei kann dauern, Tasten und Stummschaltung laufen weiter
            let state = self.state.clone();
            self.saving = Some(std::thread::spawn(move || {
                let text = match recorder.stop() {
                    Ok(path) => format!("{}: {}", tr("Recording saved", "Aufnahme gespeichert"), path.display()),
                    Err(e) => format!("{}: {e}", tr("Recording failed", "Aufnahme fehlgeschlagen")),
                };
                lock(&state).toast(text);
            }));
            (None, tr("Saving recording …", "Aufnahme wird gespeichert …").to_string())
        } else {
            match platform::Recorder::start() {
                Ok(recorder) => {
                    self.recorder = Some(recorder);
                    (Some(Instant::now()), tr("Recording started", "Aufnahme läuft").into())
                }
                Err(e) => (None, format!("{}: {e}", tr("Recording failed", "Aufnahme fehlgeschlagen"))),
            }
        };
        let mut s = lock(&self.state);
        s.live.recording = since;
        s.toast(text);
    }

    /// Bringt die Mikrofone der Voice-Chats in den gewuenschten Zustand.
    fn mute(&mut self, config: &Config, now: bool) {
        let now = now && config.mutes_any();
        if !now && self.undo.muted.is_empty() {
            return;
        }
        let sessions = platform::sessions(true);
        let plain: Vec<MicSession> = sessions.iter().map(|s| MicSession { id: s.id.clone(), app: config::voice_app(&s.app), muted: s.muted }).collect();
        let wanted: Vec<String> = plain.iter().filter(|s| now && config.mutes(&s.app)).map(|s| s.app.clone()).collect();
        let mut discord = None;
        for (i, mute) in mute_changes(&plain, &self.undo.muted, &wanted) {
            if mute {
                // zuerst merken, damit auch ein Absturz direkt danach reparabel ist
                self.undo.muted.insert(sessions[i].id.clone());
                self.undo.save();
                sessions[i].set_mute(true);
                discord = discord.or((plain[i].app == "discord").then_some(true));
            } else if sessions[i].set_mute(false) {
                self.undo.muted.remove(&sessions[i].id);
                self.undo.save();
                discord = discord.or((plain[i].app == "discord").then_some(false));
            }
        }
        let mut apps: Vec<String> = plain.iter().filter(|s| wanted.contains(&s.app) && self.undo.muted.contains(&s.id)).map(|s| app_label(&s.app)).collect();
        apps.sort();
        apps.dedup();
        let mut s = lock(&self.state);
        s.live.muted_apps = apps;
        s.live.discord = s.live.discord.map(|old| discord.unwrap_or(old));
    }

    /// Merkt sich, dass der Nutzer selbst geregelt hat, waehrend eine Regel wirkt.
    fn user_set(&mut self, app: &str, volume: f32) {
        let app = config::voice_app(app);
        self.undo.apart.remove(&app); // ab jetzt gilt ueberall dieselbe
        self.written.remove(&app);
        let Some(ducked) = self.undo.volumes.get_mut(&app) else { return };
        let mut shared = lock(&self.state);
        let Shared { config, live } = &mut *shared;
        let now = &live.situation;
        let game = rule_set(now, live.drunk);
        let names: &[&str] = if app == config.music_player { &[&app, MUSIC] } else { &[&app] };
        let full = full_music(config, now, live.drunk);
        let mixed = if config.auto_mix || live.drunk { mix(config.rules_for(game), now) } else { BTreeMap::new() };
        let rule = mixed.iter().filter(|(a, percent)| **percent > 0 && names.contains(&a.as_str())).map(|(_, percent)| *percent as f32 / 100.0).reduce(f32::min);
        let goal = self.goals.get(&app).copied().unwrap_or(ducked.factor);
        let balanced = config.balance && !live.drunk && now.in_game && (now.someone_talks || now.i_talk);
        if full && app == config.music_player && ducked.normal > 0.01 {
            // gilt fuer das Zuschauen, in der Runde bleibt es wie zuvor
            config.music_watching_volume = rules::aim(ducked.volume(), (ducked.normal * goal).min(1.0), volume);
            ducked.factor = volume / ducked.normal;
            self.goals.insert(app, config.music_watching_volume / ducked.normal);
        } else if let Some(percent) = ducked.user_set(volume, goal, rule) {
            rules::retune(config.rules_for_mut(game), now, names, percent);
            self.goals.insert(app, percent as f32 / 100.0 * goal / rule.unwrap_or(goal).max(0.001));
        } else if balanced && goal > 0.0 {
            // der Ausgleich kommt gleich wieder dazu, er gehoert nicht zur normalen Lautstaerke
            ducked.unbalance(volume, goal);
        } else {
            self.goals.insert(app, 1.0);
        }
        drop(shared);
        self.undo.save();
    }

    /// Spricht im Voice-Chat jemand? Gemessen am Ausschlag des Programms, deshalb mit jedem Client.
    fn someone_talks(&mut self, config: &Config) -> bool {
        if !config.needs(When::SomeoneTalks) {
            self.voices.clear();
            return false;
        }
        let now = Instant::now();
        if self.voices.is_empty() || now.duration_since(self.voices_at) > Duration::from_secs(1) {
            if now.duration_since(self.voices_at) < Duration::from_millis(500) {
                return self.someone.update(now, false, config.pause());
            }
            self.voices_at = now;
            let is_voice = |app: &str| KNOWN.contains(&app) || config.mute_apps.iter().any(|a| a == app);
            let (game, all) = (lock(&self.state).live.situation.game.clone(), platform::sessions(false));
            self.game_session = all.iter().filter(|s| game.as_deref().is_some_and(|g| same(&s.app, g))).cloned().collect();
            self.voices = all.into_iter().filter(|s| is_voice(&config::voice_app(&s.app))).collect();
        }
        let link = lock(&self.state).live.teamspeak.clone();
        // wer den Voice-Chat stumm hat, hoert niemanden; dann muss die Musik auch nicht leiser werden
        let audible = |s: &&platform::Session| {
            let app = config::voice_app(&s.app);
            // von einer Regel leiser gestellt ist nicht stumm
            hearing::audible(&app, if self.undo.volumes.contains_key(&app) { 1.0 } else { s.volume }, s.muted, &link)
        };
        let speaks = matches!(&link, Link::Online(s) if !s.talking.is_empty());
        let teamspeak = speaks && self.voices.iter().filter(|s| config::voice_app(&s.app) == "teamspeak").all(|s| audible(&s)) && hearing::audible("teamspeak", 1.0, false, &link);
        // unter Linux gibt es keinen Ausschlag, dann bleibt es dabei, dass jemand da ist
        if cfg!(windows) {
            for s in &self.voices {
                self.company.notice(now, config::voice_app(&s.app), !audible(&s) || s.peak() > 0.01);
            }
        }
        let peak = self.voices.iter().filter(audible).map(|s| s.peak()).fold(0.0, f32::max);
        let talking = self.someone.update(now, teamspeak || peak > 0.01, config.pause());
        if talking {
            self.voice_level.update(peak, 0.03);
        }
        talking
    }

    /// Wendet die Mix-Regeln an: pausieren ueber die Mediensteuerung, alles andere ueber die Lautstaerke.
    fn mix(&mut self, config: &Config, now: &Situation, drunk: bool) {
        if self.player != config.music_player {
            if std::mem::take(&mut self.music).paused_by_us {
                self.media.set_playing(&self.player, true);
            }
            self.player = config.music_player.clone();
        }
        let mut wanted = if config.auto_mix || drunk { mix(config.rules_for(rule_set(now, drunk)), now) } else { BTreeMap::new() };
        let music = wanted.remove(MUSIC);
        let pause = music == Some(0);
        if let Some(percent) = music.filter(|_| !pause) {
            let other = wanted.entry(self.player.clone()).or_insert(100);
            *other = percent.min(*other);
        }
        if self.music.is_paused() != pause {
            let playing = self.media.track(&self.player, true).is_some_and(|t| t.playing);
            match self.music.update(true, pause, playing) {
                Some(Music::Pause) => self.media.set_playing(&self.player, false),
                Some(Music::Resume) => self.media.set_playing(&self.player, true),
                None => {}
            }
        }

        let mut wanted: BTreeMap<String, f32> = wanted.into_iter().map(|(app, percent)| (app, percent as f32 / 100.0)).collect();
        if let (true, true, Some(game)) = (config.balance && !drunk, now.in_game, &now.game) {
            let peak = self.game_session.iter().map(|s| s.peak()).fold(0.0, f32::max);
            if !now.someone_talks && !now.i_talk {
                self.game_level.update(peak, 0.03); // nur in Ruhe messen, sonst misst man den Ausgleich mit
            } else {
                let volume = self.undo.volumes.get(game).map(|d| d.normal).or(self.game_session.first().map(|s| s.volume)).unwrap_or(1.0);
                let (louder, others) = balance(self.game_level.db(), self.voice_level.db(), now.someone_talks, volume);
                *wanted.entry(game.clone()).or_insert(1.0) *= louder;
                if others < 0.99 {
                    let voices: std::collections::BTreeSet<String> = self.voices.iter().map(|s| config::voice_app(&s.app)).chain([self.player.clone()]).collect();
                    for app in voices {
                        *wanted.entry(app).or_insert(1.0) *= others;
                    }
                }
            }
        }

        let full = full_music(config, now, drunk).then(|| config.music_watching_volume.clamp(0.0, 1.0));
        if full.is_some() {
            wanted.entry(self.player.clone()).or_insert(1.0);
        }
        // wer die Musik selbst ganz zugedreht hat, will auch beim Zuschauen keine hoeren
        let target = |app: &String, d: &Ducked| match full {
            Some(volume) if *app == self.player && d.normal > 0.01 => volume / d.normal,
            _ => wanted.get(app).copied().unwrap_or(1.0),
        };
        // wer spricht, soll sofort zu verstehen sein, und wenn es eng wird, zaehlt jedes Geraeusch
        let calm = !now.someone_talks && !now.i_talk && !now.tight;
        let elapsed = self.mixed.elapsed();
        let moving = self.undo.volumes.iter().any(|(app, d)| d.factor != target(app, d));
        let goals: BTreeMap<String, f32> = self.undo.volumes.iter().map(|(app, d)| (app.clone(), target(app, d))).collect();
        let changed = |app: &String, d: &Ducked| (goals[app] - self.goals.get(app).copied().unwrap_or(1.0)).abs() * d.normal > 0.03;
        let mut news: Vec<AppVolume> = self
            .undo
            .volumes
            .iter()
            .filter(|(app, d)| changed(app, d))
            .map(|(app, d)| AppVolume { app: app.clone(), volume: (d.normal * goals[app]).min(1.0), muted: false })
            .collect();
        if now.someone_talks || now.i_talk {
            self.talked = Some(Instant::now());
        }
        // nach dem Reden ist ein Teil der Zeit schon mit Warten vergangen
        let waited = if self.talked.is_some_and(|t| t.elapsed() < Duration::from_millis(500)) { config.pause().as_secs_f32() } else { 0.0 };
        for (app, d) in &self.undo.volumes {
            if self.goals.get(app) != Some(&goals[app]) || !self.speeds.contains_key(app) {
                self.speeds.insert(app.clone(), rules::fade_speed(d.volume(), d.normal * goals[app], config.restore_seconds - waited));
            }
        }
        self.goals = goals;
        if !news.is_empty() && self.announce.allows(Instant::now(), now.someone_talks || now.i_talk) {
            news.sort_by_key(|v| v.app != self.player);
            lock(&self.state).live.mix_event = Some(((news, rules::why(now)), Instant::now()));
        }
        let new = wanted.keys().any(|app| !self.undo.volumes.contains_key(app));
        if elapsed < Duration::from_millis(40)
            || !(moving || (new || !self.undo.volumes.is_empty()) && elapsed > Duration::from_secs(1) || new && elapsed > Duration::from_millis(200))
        {
            return;
        }
        self.mixed = Instant::now();
        let sessions = platform::sessions(false);
        self.written.retain(|app, ids| {
            ids.retain(|id, _| sessions.iter().any(|s| s.id == *id)); // a restarted program starts afresh
            self.undo.volumes.contains_key(app)
        });
        // im Lautstaerkemixer von Windows oder im Player selbst geregelt: gilt wie in dieser App
        let outside = self.written.iter().find_map(|(app, ids)| {
            let moved = |s: &&platform::Session| same(&s.app, app) && ids.get(&s.id).is_some_and(|w| (s.volume - w).abs() > 0.015);
            sessions.iter().find(moved).map(|s| (app.clone(), s.volume))
        });
        if let Some((app, volume)) = outside {
            self.user_set(&app, volume);
            return;
        }
        for app in wanted.keys() {
            let all: Vec<_> = sessions.iter().filter(|s| same(&s.app, app)).map(|s| (s.id.as_str(), s.active, s.volume)).collect();
            self.undo.remember(app, &all);
        }
        let before = self.undo.clone();
        self.undo.save(); // zuerst merken, dann aendern
        let mut volumes = std::mem::take(&mut self.undo.volumes);
        volumes.retain(|app, ducked| {
            let target = target(app, ducked);
            let seconds = elapsed.as_secs_f32().min(0.1);
            if calm {
                ducked.glide(target, seconds * self.speeds.get(app).copied().unwrap_or(1.0))
            } else {
                ducked.step(target, seconds)
            }
            let mut found = false;
            for s in sessions.iter().filter(|s| same(&s.app, app)) {
                // auch neue Sitzungen desselben Programms angleichen
                let volume = self.undo.of(app, &s.id, ducked.volume());
                let set = (s.volume - volume).abs() < 0.004 || s.set_volume(volume);
                if set {
                    self.written.entry(app.clone()).or_default().insert(s.id.clone(), volume);
                }
                found |= set;
            }
            // beim Zuschauen bleibt der Eintrag, sonst gaelte jede Aenderung als normale Lautstaerke
            let watching = full.is_some() && *app == self.player;
            !(found && target == 1.0 && ducked.factor == 1.0 && !watching)
        });
        self.undo.apart.retain(|app, _| volumes.contains_key(app));
        self.undo.volumes = volumes;
        if self.undo != before && self.undo.volumes.values().all(|d| d.factor == 1.0) {
            self.undo.save();
        }
    }

    fn voice(&mut self, config: &Config) {
        let now = Instant::now();
        let (calibration, chatting) = {
            let live = &lock(&self.state).live;
            (live.calibration, live.chatting)
        };
        // fuer die Sprech-Regeln nur mithoeren, solange ohnehin ein Voice-Chat das Mikrofon benutzt
        let needed = config.warn_loud || (config.needs(When::ITalk) || config.voice_gate) && chatting || calibration.is_some();
        let wanted = needed.then(|| config.microphone.clone());
        if self.tried != wanted {
            // anderes oder keines gewuenscht: Der alte Fehler und seine Wartezeit gelten nicht mehr
            self.tried = wanted;
            self.retry = (now, Duration::from_secs(1));
            lock(&self.state).live.mic_error = None;
        }
        if !needed || self.stream.is_some() && self.heard != config.microphone {
            self.stream = None;
        } else if self.stream.is_none() && now >= self.retry.0 {
            match voice::listen(&config.microphone, self.messages.0.clone()) {
                Ok(stream) => {
                    self.stream = Some(stream);
                    self.heard = config.microphone.clone();
                    self.last_block = now;
                    self.retry.1 = Duration::from_secs(1);
                    lock(&self.state).live.mic_error = None;
                }
                Err(error) => {
                    self.retry = (now + self.retry.1, (self.retry.1 * 2).min(Duration::from_secs(30)));
                    lock(&self.state).live.mic_error = Some(error);
                }
            }
        }

        while let Ok(message) = self.messages.1.try_recv() {
            let Some(block) = message else {
                self.stream = None; // abgezogen oder Standardgeraet gewechselt: neu oeffnen
                self.retry.0 = now + Duration::from_millis(500);
                continue;
            };
            self.last_block = now;
            self.gate.push(now, &block);
            if calibration.is_some() {
                self.lesson.push(&block);
            } else {
                self.detector.update(now, &block, config.voice_profile.as_ref(), config.loud_limit);
            }
        }
        // ohne neue Daten darf keine alte Warnung stehen bleiben
        let silent = now.duration_since(self.last_block) > Duration::from_secs(1);
        if silent {
            self.detector = Detector::default();
        }
        if silent && self.stream.is_some() && now.duration_since(self.last_block) > Duration::from_secs(4) {
            self.stream = None;
            self.retry.0 = now;
        }

        let excess = self.detector.loud.filter(|_| config.warn_loud && calibration.is_none());
        let loud = excess.is_some();
        let mut s = lock(&self.state);
        s.live.listening = self.stream.is_some() && !silent;
        s.live.score = self.detector.score;
        s.live.speaking = !silent && self.detector.speaking();
        s.live.alarm = self.alarm.update(now.duration_since(self.alarm_at).as_secs_f32(), excess, config.loud_growth);
        self.alarm_at = now;
        if s.live.alarm == 0.0 {
            s.live.alarm_since = None;
        } else {
            s.live.alarm_since.get_or_insert(now);
        }
        if loud && config.warn_beep && self.beeped.is_none_or(|t| now.duration_since(t) > Duration::from_secs(4)) {
            self.beeped = Some(now);
            platform::beep(700, 120);
        }
        s.live.loud = loud;
        if let Some(excess) = excess {
            s.live.grade = Some(Grade::new(excess));
        }
        let Some(since) = calibration else { return };
        let learned = self.lesson.state(now.duration_since(since));
        if let Learned::Listening(part) = learned {
            s.live.learned = part;
            return;
        }
        s.live.calibration = None;
        match learned {
            Learned::Done(sound) => {
                s.config.voice_profile = Some(sound);
                s.config.warn_loud = true;
                s.toast(tr("Voice learned", "Stimme eingemessen"));
            }
            _ => s.toast(tr("Hardly heard your voice", "Deine Stimme kam kaum an")),
        }
    }

    /// Startet und beendet den Rauschfilter; nach einem Geraetewechsel von selbst neu.
    fn filter(&mut self, config: &Config) {
        if self.filter.as_ref().is_some_and(|(f, input)| !config.noise_filter || f.lost() || *input != config.microphone) {
            self.filter = None;
        }
        let status = if !config.noise_filter {
            self.filter_at = None;
            filter::Status::Off
        } else if self.filter.is_some() {
            filter::Status::Running
        } else if self.filter_at.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
            return;
        } else {
            self.filter_at = Some(Instant::now());
            match Filter::start(&config.microphone) {
                Ok(f) => {
                    self.filter = Some((f, config.microphone.clone()));
                    filter::Status::Running
                }
                Err(status) => status,
            }
        };
        lock(&self.state).live.filter = status;
    }

    /// Alles zurueckstellen, was wir veraendert haben.
    fn restore(&mut self) {
        self.mute(&Config::default(), false);
        self.undo.volumes_back();
        self.undo.save();
        if self.music.paused_by_us {
            self.media.set_playing(&self.player, true);
            self.music.paused_by_us = false;
        }
        if let Some(saving) = self.saving.take() {
            let _ = saving.join();
        }
        if let Some(recorder) = self.recorder.take() {
            let _ = recorder.stop();
        }
    }
}

fn file_time() -> Option<std::time::SystemTime> {
    std::fs::metadata(file("config.json")).and_then(|m| m.modified()).ok()
}

/// Meinen beide Namen dasselbe Programm?
fn same(process: &str, app: &str) -> bool {
    process == app || config::voice_app(process) == app
}

fn on_off(name: &str, on: bool) -> String {
    format!("{name}: {}", if on { tr("on", "an") } else { tr("off", "aus") })
}

fn wants_repeat(b: &Binding) -> bool {
    b.action.has_step()
}

/// Fragt nur belegte Tasten ab; bei der Aufnahme eines Kuerzels alle.
fn watch_keys(state: State, sender: Sender<Event>) {
    let mut held = [false; 256];
    let mut next_repeat = [None::<Instant>; 256];
    loop {
        let (capturing, alone, keys) = {
            let mut s = lock(&state);
            if matches!(s.live.capture, Capture::Waiting(since) if since.elapsed() > Duration::from_secs(10)) {
                s.live.capture = Capture::Off;
            }
            let capturing = matches!(s.live.capture, Capture::Waiting(_));
            (capturing, capturing && s.live.capture_modifiers, s.config.bindings.iter().filter(|b| b.enabled).map(|b| b.key).collect::<BTreeSet<_>>())
        };
        let now = Instant::now();
        for key in 3..255u32 {
            let modifier = matches!(key, 0x10..=0x12 | 0x5B | 0x5C) || matches!(key, 0xA0..=0xA5) && !alone;
            // das Rad kommt ueber den Hook
            if modifier || matches!(key, VOLUME_DOWN | VOLUME_UP) || !(capturing || keys.contains(&key)) {
                continue;
            }
            let i = key as usize;
            let down = platform::key_down(key);
            let mods = platform::modifiers();
            if down && !held[i] {
                next_repeat[i] = Some(now + Duration::from_millis(400));
                let _ = sender.send(if capturing { Event::Captured { key, mods } } else { Event::Key { key, mods, repeat: false } });
            } else if down && !capturing && next_repeat[i].is_some_and(|t| now >= t) {
                next_repeat[i] = Some(now + Duration::from_millis(90));
                let _ = sender.send(Event::Key { key, mods, repeat: true });
            }
            held[i] = down;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Die Einstellungen, nach denen Mikrofone geschlossen werden. Wer nur "Durch Reden oeffnen"
/// einschaltet und nichts auswaehlt, meint alle Voice-Chats.
fn closes(config: &Config) -> Config {
    if config.voice_gate && !config.mutes_any() { Config { mute_all: true, mute_except: Vec::new(), ..config.clone() } } else { config.clone() }
}

/// Fragt TeamSpeak ab, sobald ein Schluessel da ist: Auch die Regeln muessen wissen, wer stumm ist.
fn watch_teamspeak(state: State) {
    let mut client: Option<(String, teamspeak::Client)> = None;
    loop {
        let key = lock(&state).config.teamspeak_key.clone();
        if client.as_ref().is_some_and(|(used, _)| *used != key) {
            client = None;
        }
        let link = if key.is_empty() {
            Link::NoKey
        } else {
            let connected = match client.take() {
                Some((_, c)) => Ok(c),
                None => teamspeak::Client::connect(teamspeak::address(), &key),
            };
            match connected {
                Ok(mut c) => match c.read() {
                    Ok(link) => {
                        client = Some((key, c));
                        link
                    }
                    Err(_) => Link::NotRunning,
                },
                Err(link) => link,
            }
        };
        let pause = if matches!(link, Link::Online(_)) { 300 } else { 3000 };
        lock(&state).live.teamspeak = link;
        std::thread::sleep(Duration::from_millis(pause));
    }
}

pub fn run(state: State, sender: Sender<Event>, events: Receiver<Event>) {
    platform::init_thread();
    let token = lock(&state).config.gsi_token.clone();
    let gsi_sender = sender.clone();
    let port_busy = gsi::serve(token.clone(), move |report| {
        let _ = gsi_sender.send(Event::Game(report));
    })
    .is_err();
    {
        let mut s = lock(&state);
        s.live.port_busy = port_busy;
        s.live.cs2_ready = gsi::installed(&token);
        s.live.cs2_found = gsi::folder().is_some();
        if gsi::refresh(&token) {
            s.toast(tr("CS2 connection updated. Restart CS2 once", "CS2-Verbindung erneuert. Bitte CS2 einmal neu starten"));
        }
    }
    let native = sender.clone();
    platform::start_native(move |Native { key, mods }| {
        let _ = native.send(Event::Key { key, mods, repeat: false });
    });
    let query = state.clone();
    std::thread::spawn(move || watch_teamspeak(query));
    let update = state.clone();
    std::thread::spawn(move || crate::update::watch(update));
    let keys = (state.clone(), sender);
    std::thread::spawn(move || watch_keys(keys.0, keys.1));

    let now = Instant::now();
    let mut engine = Engine {
        state: state.clone(),
        undo: Undo::load(),
        media: platform::Media::default(),
        music: MusicRule::default(),
        player: Config::default().music_player,
        detector: Detector::default(),
        music_on: Linger::default(),
        hearing: hearing::Watch::default(),
        company: hearing::Company::default(),
        gate: Gate::default(),
        alarm: Alarm::default(),
        alarm_at: now,
        beeped: None,
        mixed: now,
        voices: Vec::new(),
        voices_at: now,
        someone: Hold::default(),
        voice_level: Loudness::default(),
        game_level: Loudness::default(),
        goals: BTreeMap::new(),
        written: BTreeMap::new(),
        speeds: BTreeMap::new(),
        talked: None,
        announce: rules::Announce::default(),
        game_session: Vec::new(),
        stream: None,
        heard: String::new(),
        tried: None,
        retry: (now, Duration::from_secs(1)),
        messages: channel(),
        last_block: now,
        lesson: Lesson::default(),
        recorder: None,
        saving: None,
        filter: None,
        filter_at: None,
    };
    // auch nach einem Fehler muessen Mikrofone und Lautstaerke zurueckgestellt werden
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        engine.restore();
        engine.work(&events);
    }));
    engine.restore();
    let mut s = lock(&state);
    // sonst blieben die Musikkits in CS2 auch ohne diese App stumm
    let _ = cs2_music::give_back(&mut s.config.cs2_kits_saved);
    let _ = s.config.save();
    s.live.stopped = result.is_err();
    ENDED.store(true, Ordering::Release);
}

impl Engine {
    fn work(&mut self, events: &Receiver<Event>) {
        let state = self.state.clone();
        let mut perf = platform::Perf::new();
        let mut saved = lock(&state).config.clone();
        let mut on_disk = saved.clone();
        let mut file_stamp = file_time();
        let mut changed_at: Option<Instant> = None;
        let mut scene = Scene::default();
        // vorderstes Programm, letzte Pruefung, seit wann die Grafikkarte arbeitet
        let mut seen: (String, Instant, Option<Instant>) = (String::new(), Instant::now(), None);
        let (mut fast, mut slow) = (Instant::now(), Instant::now() - Duration::from_secs(1));
        let mut kits_at = Instant::now();
        let mut keys_at: Option<(Instant, u32, bool)> = None;
        let mut claude = false;
        let mut was_muting = false;

        loop {
            let first = events.recv_timeout(Duration::from_millis(15)).ok();
            for event in first.into_iter().chain(events.try_iter()) {
                match event {
                    Event::Key { key, mods, repeat } => {
                        let found = {
                            let mut s = lock(&state);
                            if matches!(s.live.capture, Capture::Waiting(_)) {
                                s.live.capture = Capture::Done(mods, key);
                                None
                            } else {
                                let in_game = s.live.situation.in_game;
                                config::find(&s.config.bindings, key, mods, in_game).filter(|b| !repeat || wants_repeat(b)).cloned()
                            }
                        };
                        if let Some(binding) = found {
                            self.run(&binding);
                        }
                    }
                    Event::Captured { key, mods } => {
                        let mut s = lock(&state);
                        if matches!(s.live.capture, Capture::Waiting(_)) {
                            s.live.capture = if key == 0x1B { Capture::Off } else { Capture::Done(mods, key) };
                        }
                    }
                    Event::Game(new) => {
                        let casual = lock(&state).config.casual_rounds;
                        scene.report(new.settle(casual), Instant::now());
                    }
                    Event::Run(binding) => self.run(&binding),
                    Event::SetVolume(app, volume) => {
                        for s in platform::sessions(false).iter().filter(|s| s.app == app) {
                            s.set_volume(volume);
                        }
                        self.user_set(&app, volume);
                    }
                    Event::SetMute(app, muted) => {
                        for s in platform::sessions(false).iter().filter(|s| s.app == app) {
                            s.set_mute(muted);
                        }
                    }
                    Event::SetupCs2 => {
                        let mut s = lock(&state);
                        let result = gsi::install(&s.config.gsi_token);
                        s.live.cs2_ready = result.is_ok();
                        s.toast(match result {
                            Ok(_) => tr("Connected. Restart CS2 once.", "Verbunden. Starte CS2 einmal neu.").to_string(),
                            Err(e) => e,
                        });
                    }
                    Event::Calibrate => {
                        self.lesson = Lesson::default();
                        lock(&state).live.calibration = Some(Instant::now());
                    }
                    Event::CancelCalibration => lock(&state).live.calibration = None,
                }
            }

            let (config, capturing, quit) = {
                let s = lock(&state);
                (s.config.clone(), matches!(s.live.capture, Capture::Waiting(_)), s.live.quit || ENDING.load(Ordering::Relaxed))
            };
            if quit {
                return;
            }
            i18n::set(&config.language);
            platform::set_wheel(config::wheel_mask(&config.bindings, lock(&state).live.situation.in_game), capturing);

            let front = config::voice_app(&platform::front_app());
            if front != seen.0 {
                seen = (front.clone(), Instant::now(), None);
            }
            // nach einer Sekunde im Vordergrund pruefen, danach gelegentlich auf Vollbild mit Last
            let unknown = !config.games.contains(&front) && !config.not_games.contains(&front);
            if config.detect_games && unknown && seen.1.elapsed() > Duration::from_secs(1) {
                seen.1 = Instant::now();
                let load = lock(&state).live.perf.gpu.unwrap_or(0.0);
                seen.2 = if load > 35.0 { seen.2.or(Some(Instant::now())) } else { None };
                let busy = seen.2.is_some_and(|t| t.elapsed() > Duration::from_secs(8));
                if games::detect(&platform::front(), busy) {
                    let mut s = lock(&state);
                    s.config.set_game(&front, true);
                    s.toast(format!("{}: {}", tr("Game recognised", "Spiel erkannt"), app_label(&front)));
                }
            }
            let in_game = config.games.contains(&front);
            if keys_at.is_none_or(|(t, key, from_game)| t.elapsed() > Duration::from_secs(5) || (key, from_game) != (config.voice, config.voice_from_game)) {
                keys_at = Some((Instant::now(), config.voice, config.voice_from_game));
                let known =
                    games::ALL.iter().find(|g| config.voice_from_game && in_game.then_some(front.as_str()).or(scene.game()).is_none_or(|now| now == g.process) && (g.installed)());
                let keys = known.map(|g| (g.voice_keys)()).filter(|k| !k.is_empty()).unwrap_or_else(|| Some(config.voice).filter(|k| *k != 0).into_iter().collect());
                lock(&state).live.voice_keys = keys;
            }
            let voice_keys = lock(&state).live.voice_keys.clone();
            let in_teamspeak = matches!(&lock(&state).live.teamspeak, Link::Online(s) if s.i_talk && !s.alone);
            let seen_now = Seen {
                front: in_game.then_some(front.as_str()),
                key: voice_keys.iter().any(|k| platform::key_down(*k)),
                my_voice: in_teamspeak || self.detector.speaking() && lock(&state).live.heard,
                others: self.someone_talks(&config),
                pause: config.pause(),
            };
            let (situation, key_held) = scene.look(seen_now, Instant::now());
            let drunk;
            {
                let mut s = lock(&state);
                s.live.alive = scene.alive();
                // ohne Musik gibt es nichts, wofuer das Spiel zuruecktreten sollte
                drunk = self.music_on.update(Instant::now(), self.music.paused_by_us || s.live.music_playing) && config.drunk;
                s.live.drunk = drunk;
                s.live.music_reason = if config.auto_mix || drunk { rules::reason(config.rules_for(rule_set(&situation, drunk)), &situation, MUSIC) } else { None };
                s.live.situation = situation.clone();
                if let Some(change) = self.hearing.update(&s.live) {
                    s.live.mute_event = Some((change, Instant::now()));
                }
            }
            self.mix(&config, &situation, drunk);

            // Voice-Chats
            let talking = key_held;
            // Hoert die App selbst nichts, bleibt das Mikrofon offen: lieber zu viel als unbemerkt stumm
            let listening = self.stream.is_some() && self.last_block.elapsed() < Duration::from_secs(1);
            let gate = (config.voice_gate && listening && !talking && !claude && lock(&state).live.gated).then(|| self.gate.open(Instant::now()));
            lock(&state).live.gate = gate;
            let muting = talking || claude || gate == Some(false);
            if muting != was_muting || fast.elapsed() >= Duration::from_millis(250) {
                fast = Instant::now();
                if muting {
                    lock(&state).live.mute_reason = if talking {
                        format!("{} ({})", tr("You are talking in game", "Du sprichst im Spiel"), voice_keys.iter().map(|k| key_name(*k)).collect::<Vec<_>>().join(" / "))
                    } else if gate.is_some() {
                        tr("Opens when you talk", "Öffnet, sobald du sprichst").into()
                    } else {
                        tr("Claude is using your microphone", "Claude benutzt dein Mikrofon").into()
                    };
                }
                // auch waehrend der Sprechtaste oder Claude: sonst ginge das geschlossene Mikrofon gerade dann auf
                self.mute(&closes(&config), muting);
                claude = config.mute_on_claude && platform::sessions(true).iter().any(|s| s.app == "claude" && s.active);
                was_muting = muting;
            }

            self.voice(&config);

            let tick = slow.elapsed() >= Duration::from_millis(500);
            if tick {
                slow = Instant::now();
                self.filter(&config);
                let mut apps: Vec<AppVolume> = Vec::new();
                for s in platform::sessions(false) {
                    if !matches!(s.app.as_str(), "" | "opengamebar" | "parec") && !apps.iter().any(|a| a.app == s.app) {
                        apps.push(AppVolume { app: s.app.clone(), volume: s.volume, muted: s.muted });
                    }
                }
                apps.sort_by(|a, b| (a.app != config.music_player, &a.app).cmp(&(b.app != config.music_player, &b.app)));
                let open = platform::sessions(true);
                let mics: Vec<(String, bool, bool)> = open.iter().map(|s| (config::voice_app(&s.app), s.active, s.muted)).collect();
                let discord = mics.iter().filter(|(app, active, _)| app == "discord" && *active).map(|m| m.2).reduce(|a, b| a && b);
                let chatting = mics.iter().any(|(app, active, _)| *active && config::can_mute(app) && app != "parec");
                let (heard, chat_hears, gated, alone) = {
                    // was die App selbst stumm schaltet, geht beim Reden wieder auf; nur eigene Stummschaltungen zaehlen
                    let own: Vec<(String, bool, bool)> = open.iter().map(|s| (config::voice_app(&s.app), s.active, s.muted && !self.undo.muted.contains(&s.id))).collect();
                    let link = lock(&state).live.teamspeak.clone();
                    let calls = own.iter().filter(|(app, active, _)| *active && config::can_mute(app)).map(|m| m.0.clone()).collect();
                    let quiet = self.company.alone(Instant::now(), &calls);
                    let hears = |link, alone| hearing::heard(&own, link, &config, !voice_keys.is_empty(), alone);
                    // the microphone opens and closes the same way whether or not someone is there
                    let mut anyone = link.clone();
                    if let Link::Online(s) = &mut anyone {
                        s.alone = false;
                    }
                    let nobody = BTreeSet::new();
                    let heard = hears(&link, &quiet);
                    // only what really gets closed may be shown as closed
                    let closes = closes(&config);
                    let mine: Vec<_> = own.iter().filter(|(app, ..)| closes.mutes(app)).cloned().collect();
                    let voice_chat = |mics: &[_]| hearing::heard(mics, &anyone, &config, true, &nobody);
                    (heard, voice_chat(&own), voice_chat(&mine), !heard && hears(&anyone, &nobody))
                };
                let mut mic_apps: Vec<String> = mics.into_iter().map(|m| m.0).filter(|a| config::can_mute(a) && a != "parec").collect();
                mic_apps.sort();
                mic_apps.dedup();
                let track = self.media.track(&config.music_player, false);
                // ein Video im Browser ist nicht die Musik, die vorn sein soll
                let music_playing = (config.drunk || self.music.paused_by_us) && self.media.track(&config.music_player, true).is_some_and(|t| t.playing);
                self.music.notice(music_playing);
                let kits_off = config.cs2_kits_off || config.drunk;
                if (kits_off || !config.cs2_kits_saved.is_empty()) && kits_at.elapsed() > Duration::from_secs(5) {
                    kits_at = Instant::now();
                    let mut kits = config.cs2_kits_saved.clone();
                    let result = cs2_music::update(&mut kits, kits_off && apps.iter().any(|a| a.app == config.music_player), apps.iter().any(|a| a.app == "cs2"));
                    let unloaded = kits_off && result.is_ok() && cs2_music::loaded_at_start() == Some(false);
                    let mut s = lock(&state);
                    s.live.kits_error = result.err();
                    s.live.kits_unloaded = unloaded;
                    if kits != config.cs2_kits_saved {
                        s.config.cs2_kits_saved = kits;
                    }
                }
                let usage = perf.read();
                let mut s = lock(&state);
                s.live.apps = apps;
                if track != s.live.track {
                    s.live.track_event = track.clone().map(|t| (t, Instant::now()));
                }
                s.live.track = track;
                s.live.music_playing = music_playing;
                s.live.discord = discord;
                s.live.mic_apps = mic_apps;
                s.live.chatting = chatting;
                s.live.heard = heard;
                s.live.alone = alone;
                s.live.chat_hears = chat_hears;
                s.live.gated = gated;
                s.live.perf = usage;
            }

            // Aenderungen von ogb uebernehmen
            if tick {
                let stamp = file_time();
                if stamp != file_stamp {
                    file_stamp = stamp;
                    if let Some(theirs) = std::fs::read_to_string(file("config.json")).ok().and_then(|t| Config::from_json(&t))
                        && theirs != on_disk
                    {
                        let mut s = lock(&state);
                        s.config = config::merge(&on_disk, &s.config, &theirs);
                        s.config.clamp();
                        on_disk = theirs;
                        continue;
                    }
                }
            }

            // erst speichern, wenn eine Sekunde lang nichts mehr geaendert wurde
            if config != saved {
                changed_at = Some(Instant::now());
                saved = config;
            }
            if file_stamp == file_time() && changed_at.is_some_and(|t| t.elapsed() > Duration::from_secs(1)) {
                changed_at = None;
                match saved.save() {
                    Ok(()) => {
                        on_disk = saved.clone();
                        file_stamp = file_time();
                    }
                    Err(e) => lock(&state).toast(format!("{}: {e}", tr("Could not save settings", "Einstellungen nicht gespeichert"))),
                }
            }
        }
    }
}

#[cfg(test)]
mod undo_tests {
    use super::*;

    #[test]
    fn a_player_on_two_devices_keeps_both_volumes() {
        let mut undo = Undo::default();
        // eine alte Sitzung auf den Boxen, gehoert wird das Headset
        undo.remember("spotify", &[("speakers", false, 1.0), ("headset", true, 0.3)]);
        assert_eq!(undo.volumes["spotify"].normal, 0.3, "what plays counts");
        assert!((undo.of("spotify", "headset", 0.3 * 0.4) - 0.12).abs() < 1e-4, "never louder than before");
        assert!((undo.of("spotify", "headset", 0.3) - 0.3).abs() < 1e-4 && (undo.of("spotify", "speakers", 0.3) - 1.0).abs() < 1e-4, "both back");
        assert_eq!(undo.of("spotify", "new session", 0.12), 0.12);
    }

    #[test]
    fn the_file_of_an_older_version_still_counts() {
        let undo: Undo = serde_json::from_str(r#"{"muted":["a"],"volumes":{"spotify":{"normal":0.8,"factor":0.2}}}"#).unwrap();
        assert_eq!((undo.muted.len(), undo.volumes["spotify"].normal), (1, 0.8));
    }
}
