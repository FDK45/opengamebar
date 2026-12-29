//! The background controller: receives events and carries them out.
use crate::config::{self, Action, Binding, Config, MUSIC, VOLUME_DOWN, VOLUME_UP, When, app_label, file};
use crate::filter::{self, Filter};
use crate::i18n::{self, tr};
use crate::keys::key_label;
use crate::links::{Link, Links};
use crate::platform::{self, Native};
use crate::reminders;
use crate::rules::{self, Alarm, Ducked, Hold, Linger, Loudness, MicSession, Music, MusicRule, Situation, balance, mix, mute_changes};
use crate::scene::{Scene, Seen};
use crate::voice::{self, Detector, Gate, Grade, Learned, Lesson, Message};
use crate::{cs2_music, games, gsi, hearing};
use crate::{discord, teamspeak};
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

/// What a key is currently being captured for, and the result.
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
    /// last change of title or pause state
    pub track_event: Option<(Track, Instant)>,
    pub score: f32,
    pub speaking: bool,
    pub loud: bool,
    /// strength of the warning and when it started
    pub alarm: f32,
    pub alarm_since: Option<Instant>,
    /// Voice chats that tell who is talking
    pub links: Links,
    /// Voice chats that use the microphone right now, and whether they are muted while doing so
    pub chats: BTreeMap<String, bool>,
    /// Voice chats from which someone can be heard right now
    pub heard_from: Vec<String>,
    /// Programs that currently have a microphone open
    pub mic_apps: Vec<String>,
    /// Every program at the microphone, except games
    pub mic_users: Vec<String>,
    /// A voice chat is really listening right now, not merely open
    pub chatting: bool,
    /// If the user talks, someone actually hears them right now
    pub heard: bool,
    /// In a call, but nobody else is there
    pub alone: bool,
    /// The mixer page is open, so somebody looks at the levels
    pub mixer_seen: Option<Instant>,
    /// Level of each program that arrives at the ear, 0 to 1. Empty: cannot be measured here
    pub levels: BTreeMap<String, f32>,
    /// Programs that the mix changed right now, with their normal volume
    pub mixed: BTreeMap<String, f32>,
    /// The game in front is muted or turned all the way down
    pub game_silent: Option<String>,
    /// Limit of the too-loud warning that applies at this hour
    pub loud_limit: f32,
    /// It is day and the warning is only wanted at night
    pub loud_rests: bool,
    /// The stricter limit of the night applies
    pub night: bool,
    /// the same for voice chats only, without the game
    pub chat_hears: bool,
    /// One of them is a chat that "open by talking" really does close
    pub gated: bool,
    /// Talking opens the microphone: open or closed; None = off or muted for another reason
    pub gate: Option<bool>,
    pub mute_event: Option<(hearing::Change, Instant)>,
    pub muted_apps: Vec<String>,
    pub mute_reason: String,
    /// Keys that currently count as push-to-talk in the game
    pub voice_keys: Vec<u32>,
    /// They hold only in this game
    pub voice_game: Option<String>,
    /// A game has reported its rounds since the start
    pub rounds: bool,
    /// The own microphone is open for the too-loud warning or for rules
    pub listening: bool,
    /// Why the music is quieter right now
    pub music_reason: Option<When>,
    /// The rules have paused the music
    pub music_held: bool,
    /// The configured player is playing; only queried for Party Mode
    pub music_playing: bool,
    /// Music can be heard, going by the player or else by its sound
    pub music_heard: bool,
    /// Party Mode is on and music is playing
    pub party: bool,
    pub volume_event: Option<(AppVolume, Instant)>,
    /// what the mix sets to which volume on its own, and why
    pub mix_event: Option<((Vec<AppVolume>, &'static str), Instant)>,
    pub toast: Option<(String, Instant)>,
    /// Messages for the overlay, the newest last
    pub messages: Vec<(crate::messages::Message, Instant)>,
    /// The system does not let this app read notifications
    pub messages_blocked: bool,
    /// State of the game as the game reports it
    pub alive: Option<bool>,
    pub situation: Situation,
    pub kits_error: Option<String>,
    /// Whether CS2 has muted the music kits
    pub kits: cs2_music::Proof,
    pub filter: filter::Status,
    /// The strong level is wanted, but the normal one runs
    pub filter_too_slow: bool,
    pub cs2_ready: bool,
    /// Rocket League is running and reports its matches
    pub rocket_league: bool,
    /// CS2 is installed on this PC
    pub cs2_found: bool,
    pub port_busy: bool,
    pub mic_error: Option<String>,
    /// last grade of the warning
    pub grade: Option<Grade>,
    pub calibration: Option<Instant>,
    /// Calibration progress, 0 to 1
    pub learned: f32,
    /// While capturing, Shift, Ctrl and Alt alone count too (push-to-talk key in game)
    pub capture_modifiers: bool,
    pub capture: Capture,
    pub perf: platform::Usage,
    pub recording: Option<Instant>,
    /// Of the last seconds, how many are there to be saved, and bytes in memory
    pub replay: Option<(f64, u64)>,
    /// The screen is recorded or streamed, by this app or by a program known for it
    pub watched: bool,
    /// Local time, hour and minute
    pub clock: (u8, u8),
    pub played: Duration,
    pub batteries: Vec<reminders::Battery>,
    /// the file it goes to
    pub recording_file: Option<std::path::PathBuf>,
    /// Counts screenshots and recordings, so that the gallery looks again
    pub captures: u32,
    pub toggle_panel: bool,
    /// The overlay is being arranged with the mouse: over this game, or everywhere (None)
    pub arranging: Option<Option<String>>,
    /// The quick menu is open
    pub menu: bool,
    /// Device that plays the sound of all programs
    pub output: Option<String>,
    /// Full name of the filtered microphone that the user has to choose elsewhere
    pub virtual_microphone: Option<String>,
    /// Setup of the virtual cable for the noise filter
    pub cable: Cable,
    pub stopped: bool,
    pub quit: bool,
}

impl Live {
    /// May the overlay show what only belongs over a game?
    pub fn over_game(&self, config: &Config) -> bool {
        self.situation.in_game || self.situation.playing || !config.overlay_only_in_game
    }
}

#[derive(Default, Clone, PartialEq, Debug)]
pub enum Cable {
    #[default]
    Idle,
    /// The driver is being installed or removed
    Working,
    /// Windows only finishes it with a restart
    Restart,
    Failed(String),
}

pub struct Shared {
    pub config: Config,
    pub live: Live,
}

pub type State = Arc<Mutex<Shared>>;

/// A failure in one thread must not take the others down.
pub fn lock(state: &State) -> MutexGuard<'_, Shared> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared {
    pub fn toast(&mut self, text: impl Into<String>) {
        self.live.toast = Some((text.into(), Instant::now()));
    }
}

/// What has to be undone after a crash.
#[derive(Serialize, Deserialize, Default, Clone, PartialEq)]
#[serde(default)]
struct Undo {
    muted: BTreeSet<String>,
    volumes: BTreeMap<String, Ducked>,
    /// A program can play on several devices at different volumes. Per program and session,
    /// the ratio to the volume in `volumes`, if it is not 1.
    apart: BTreeMap<String, BTreeMap<String, f32>>,
}

/// Windows is shutting down: the engine should put everything back at once. `ENDED` = done.
pub static ENDING: AtomicBool = AtomicBool::new(false);
pub static ENDED: AtomicBool = AtomicBool::new(false);

/// Puts back what stayed changed after a crash or a hard kill. Only while the app is not running.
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
    /// How loud the session should be when the program as a whole is at `volume`
    fn of(&self, app: &str, session: &str, volume: f32) -> f32 {
        (volume * self.apart.get(app).and_then(|a| a.get(session)).copied().unwrap_or(1.0)).clamp(0.0, 1.0)
    }

    /// Remembers a program. The session that is playing counts, not just any old one.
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
                self.volumes.insert(app, ducked); // program is closed, catch up later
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
    /// process name of the configured music player
    player: String,
    detector: Detector,
    music_on: Linger,
    music_heard: Linger,
    hearing: hearing::Watch,
    company: hearing::Company,
    gate: Gate,
    alarm: Alarm,
    alarm_at: Instant,
    beeped: Option<Instant>,
    /// last step and last attempt while mixing
    mixed: Instant,
    voices: Vec<platform::Session>,
    /// Programs that use the microphone right now
    open_mics: BTreeSet<String>,
    voices_at: Instant,
    someone: Hold,
    heard_from: hearing::Voices,
    /// levels for the balance
    voice_level: Loudness,
    game_level: Loudness,
    /// where each changed volume is currently heading
    goals: BTreeMap<String, f32>,
    /// volume last set per program and session; if something else is there, the user did it
    written: BTreeMap<String, BTreeMap<String, f32>>,
    /// speed of the running fade
    speeds: BTreeMap<String, f32>,
    talked: Option<Instant>,
    /// The round is about to begin, as of the last look
    starting: bool,
    announce: rules::Announce,
    game_session: Vec<platform::Session>,
    /// Programs whose level the mixer page shows
    meters: Vec<platform::Session>,
    metered: Instant,
    silent: rules::Silence,
    output: Option<String>,
    /// Microphone wanted in the settings, and the one that is really used
    input: (String, Option<String>),
    /// Local time and when it was read
    clock: ((u8, u8), Instant),
    play_time: reminders::PlayTime,
    batteries: reminders::Batteries,
    batteries_at: Option<Instant>,
    /// a streaming program is running, and when that was checked
    streaming: (bool, Option<Instant>),
    /// a browser or a video player makes sound
    video: (Hold, bool),
    /// the slider between game and voice chat, and when it last moved
    chat_mix: (i32, Instant),
    stream: Option<cpal::Stream>,
    /// microphone that `stream` was opened for
    heard: String,
    /// microphone that was last supposed to be opened
    tried: Option<String>,
    retry: (Instant, Duration),
    messages: (Sender<Message>, Receiver<Message>),
    last_block: Instant,
    lesson: Lesson,
    recorder: Option<platform::Recorder>,
    /// last look at the running recording, and whether the user was told that it is silent
    recorder_at: Instant,
    told_silent: bool,
    /// Program and name of the last game in front, for the folder of its screenshots
    title: Option<(String, String)>,
    saving: Vec<std::thread::JoinHandle<()>>,
    replay: Replay,
    /// running filter with the microphone it was started for
    filter: Option<(Filter, String, bool)>,
    filter_at: Option<Instant>,
}

/// Should the music go to full volume because the user is only watching?
fn full_music(config: &Config, now: &Situation, party: bool) -> bool {
    if !config.music_watching || !(config.auto_mix || party) {
        return false;
    }
    let rules = mix(&config.rules_now(rule_set(now, party), now), now);
    let music = [MUSIC, &config.music_player].iter().filter_map(|name| rules.get(*name).copied()).min();
    rules::full_music(music, now)
}

/// How the last seconds are kept: seconds and voice
type How = (u32, Option<filter::Voice>);

/// The last seconds of the game
#[derive(Default)]
struct Replay {
    running: Option<(platform::Replay, How)>,
    starting: Option<(std::thread::JoinHandle<Result<platform::Replay, String>>, How)>,
    /// what was there when the game was left
    before: Option<(crate::replay::Buffer, Instant)>,
    retry: Option<Instant>,
    /// the user knows that it does not work
    told: bool,
    saved: Option<Instant>,
    /// since when the quick menu is open, and when it was last seen
    menu: Option<(Instant, Instant)>,
}

/// After closing the quick menu, its buttons still take this long to act
const MENU_GONE: Duration = Duration::from_secs(1);
/// So long after leaving the game its last seconds can still be saved
const KEEP_BEFORE: Duration = Duration::from_secs(300);

/// A recording needs this much space to begin, and ends when only that much is left. The rest is for
/// finishing the file, and for the system.
const START_WITH: u64 = 2_000_000_000;
const STOP_AT: u64 = 700_000_000;

/// What to say about a recording in which nothing was heard yet: (sound, voice),
/// after this time. A microphone with its own noise gate is silent until one talks, so it gets longer.
fn silent_recording(heard: (bool, bool), voice_wanted: bool, since: Duration) -> Option<&'static str> {
    match heard {
        (false, _) if since > Duration::from_secs(10) => Some(tr("The recording has no sound so far", "Die Aufnahme hat bisher keinen Ton")),
        (true, false) if voice_wanted && since > Duration::from_secs(60) => Some(tr("The recording does not hear your microphone", "Die Aufnahme hört dein Mikrofon nicht")),
        _ => None,
    }
}

/// Which rules apply: those of Party Mode, otherwise those of the game while it is running
fn rule_set(now: &Situation, party: bool) -> Option<&str> {
    if party { Some(config::PARTY) } else { now.game.as_deref().filter(|_| now.in_game || now.playing) }
}

impl Engine {
    fn target(&self, app: &str) -> String {
        match app {
            "" => platform::front_app(),
            MUSIC => self.player.clone(),
            _ => app.to_string(),
        }
    }

    /// Applies `change` to all audio sessions of a program and reports the result.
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
        // only muted: the level in the middle of a fade is not a setting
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
            // louder lifts a mute, as in Windows
            Action::VolumeUp => self.volume(&b.app, |v, _| (v + step, false)),
            Action::VolumeDown => self.volume(&b.app, |v, m| (v - step, m)),
            Action::Mute => self.volume(&b.app, |v, m| (v, !m)),
            Action::PlayPause => {
                self.media.toggle(&self.player);
                self.music.paused_by_us = false; // from now on the user's decision applies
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
            Action::Party => {
                let mut s = lock(&self.state);
                s.config.party ^= true;
                let on = s.config.party;
                s.toast(on_off(tr("Party Mode", "Party-Modus"), on));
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
            Action::Arrange => {
                let live = &mut lock(&self.state).live;
                live.menu = false;
                live.arranging = match live.arranging {
                    Some(_) => None,
                    None => Some(live.situation.game.clone().filter(|_| live.situation.in_game)),
                };
            }
            Action::Menu => {
                let live = &mut lock(&self.state).live;
                live.menu ^= true;
                live.arranging = None;
            }
            Action::Panel => lock(&self.state).live.toggle_panel = true,
            Action::Screenshot => {
                self.hide_messages();
                let text = match platform::screenshot(self.game_title().as_deref()) {
                    Ok(path) => {
                        lock(&self.state).live.captures += 1;
                        format!("{}: {}", tr("Screenshot saved", "Screenshot gespeichert"), path.display())
                    }
                    Err(e) => format!("Screenshot: {e}"),
                };
                lock(&self.state).toast(text);
            }
            Action::Record => self.record(),
            Action::SaveReplay => self.save_replay(),
            Action::MoreGame | Action::MoreChat => {
                let mut s = lock(&self.state);
                let step = i32::from(b.step) * if b.action == Action::MoreChat { 1 } else { -1 };
                s.config.chat_mix = (s.config.chat_mix + step).clamp(-100, 100);
                let (game, chat) = rules::fader(s.config.chat_mix);
                s.toast(format!("{} {:.0} % · {} {:.0} %", tr("Game", "Spiel"), game * 100.0, tr("Voice chat", "Voice-Chat"), chat * 100.0));
            }
        }
    }

    /// A message on the screen would be in the picture
    fn hide_messages(&self) {
        let shown = {
            let mut s = lock(&self.state);
            let shown = s.config.message_private && s.live.messages.iter().any(|(_, at)| at.elapsed() < crate::messages::STAYS);
            s.live.watched |= shown;
            shown
        };
        if shown {
            std::thread::sleep(Duration::from_millis(150)); // until the overlay is drawn again
        }
    }

    /// The game that is being played, as its folder is called
    fn game_title(&self) -> Option<String> {
        let now = &lock(&self.state).live.situation;
        let (app, title) = self.title.as_ref()?;
        (now.in_game && now.game.as_ref() == Some(app)).then(|| title.clone())
    }

    fn record(&mut self) {
        let (since, text) = if let Some(recorder) = self.recorder.take() {
            // Finalising the file can take a while; keys and muting keep working
            let state = self.state.clone();
            self.saving.retain(|t| !t.is_finished());
            self.saving.push(std::thread::spawn(move || {
                let text = match recorder.stop() {
                    Ok(path) => format!("{}: {}", tr("Recording saved", "Aufnahme gespeichert"), path.display()),
                    Err(e) => format!("{}: {e}", tr("Recording failed", "Aufnahme fehlgeschlagen")),
                };
                let mut s = lock(&state);
                s.live.captures += 1;
                s.toast(text);
            }));
            (None, tr("Saving recording …", "Aufnahme wird gespeichert …").to_string())
        } else {
            let title = self.game_title();
            let voice = self.my_voice();
            let space = platform::target_folder(true, title.as_deref()).map(|folder| platform::free_space(&folder));
            let wanted = voice.is_some();
            let started = match space {
                Ok(Some(free)) if free < START_WITH => Err(tr("less than 2 GB free on the disk", "weniger als 2 GB frei auf der Festplatte").into()),
                Ok(_) => platform::Recorder::start(title.as_deref(), voice),
                Err(e) => Err(e),
            };
            match started {
                Ok(recorder) => {
                    (self.recorder_at, self.told_silent) = (Instant::now(), false);
                    lock(&self.state).live.recording_file = Some(recorder.path().to_path_buf());
                    let text = if wanted && !recorder.has_voice() {
                        tr("Recording without your microphone, it cannot be opened", "Aufnahme ohne dein Mikrofon, es lässt sich nicht öffnen")
                    } else {
                        tr("Recording started", "Aufnahme läuft")
                    };
                    self.recorder = Some(recorder);
                    (Some(Instant::now()), text.into())
                }
                Err(e) => (None, format!("{}: {e}", tr("Recording failed", "Aufnahme fehlgeschlagen"))),
            }
        };
        let mut s = lock(&self.state);
        s.live.recording = since;
        s.toast(text);
    }

    /// The user's microphone, if it belongs into videos
    fn my_voice(&self) -> Option<filter::Voice> {
        let s = lock(&self.state);
        let cleaned = s.live.filter == filter::Status::Running;
        s.config.record_voice.then(|| filter::Voice { microphone: s.config.microphone.clone(), cleaned })
    }

    /// Keeps the last seconds while a game is in front. On the desktop nothing is recorded, but what
    /// was there before can still be saved for a while.
    fn watch_replay(&mut self, config: &Config) {
        let wanted = (config.replay && lock(&self.state).live.situation.in_game).then(|| (config.replay_seconds, self.my_voice()));
        let replay = &mut self.replay;
        let mut failed = None;
        if let Some((starting, how)) = replay.starting.take_if(|(t, _)| t.is_finished()) {
            match starting.join().unwrap_or_else(|_| Err("replay".into())) {
                Ok(running) => replay.running = Some((running, how)),
                Err(e) => failed = Some(e),
            }
        }
        let ended = replay.running.as_mut().and_then(|(running, _)| running.ended());
        if ended.is_some() || replay.running.as_ref().is_some_and(|(_, how)| wanted.as_ref() != Some(how)) {
            let before = replay.running.take().map(|(running, _)| running.buffer().clone());
            replay.before = before.map(|buffer| (buffer, Instant::now()));
        }
        if let Some(Err(e)) = ended {
            failed = Some(e);
        }
        if let Some(e) = failed {
            replay.retry = Some(Instant::now());
            if !std::mem::replace(&mut replay.told, true) {
                lock(&self.state).toast(format!("{}: {e}", tr("The last seconds cannot be kept", "Die letzten Sekunden lassen sich nicht festhalten")));
            }
        }
        if replay.before.as_ref().is_some_and(|(_, since)| !config.replay || since.elapsed() > KEEP_BEFORE) {
            replay.before = None;
        }
        if replay.running.is_none()
            && replay.starting.is_none()
            && replay.retry.is_none_or(|at| at.elapsed() > Duration::from_secs(30))
            && let Some(how) = wanted
        {
            replay.retry = None;
            let (seconds, voice) = how.clone();
            replay.starting = Some((std::thread::spawn(move || platform::Replay::start(seconds, voice)), how));
        }
        let running = replay.running.as_ref().map(|(running, _)| running.buffer());
        replay.told &= running.is_none_or(|buffer| buffer.seconds() < 1.0);
        let there = running.or(replay.before.as_ref().map(|(buffer, _)| buffer));
        lock(&self.state).live.replay = there.map(|buffer| (buffer.seconds(), buffer.size()));
    }

    fn save_replay(&mut self) {
        let now = Instant::now();
        let replay = &mut self.replay;
        // from the quick menu: the moment before it was opened
        let pressed = replay.menu.filter(|(_, last)| last.elapsed() < MENU_GONE).map_or(now, |(since, _)| since);
        let running = replay.running.as_ref().map(|(running, _)| running.buffer()).filter(|buffer| buffer.seconds() >= 5.0 || replay.before.is_none());
        let Some(buffer) = running.or(replay.before.as_ref().map(|(buffer, _)| buffer)).cloned() else {
            let mut s = lock(&self.state);
            let text = if s.config.replay {
                tr("Nothing to save yet, it begins with the game", "Noch nichts zum Sichern da, es beginnt mit dem Spiel")
            } else {
                tr("Keeping the last seconds is off. You can switch it on under Recording", "Das Festhalten der letzten Sekunden ist aus. Einschalten kannst du es unter Aufnahme")
            };
            s.toast(text);
            return;
        };
        // a key that bounces, or an impatient user
        if replay.saved.replace(now).is_some_and(|before| now - before < Duration::from_secs(2)) {
            return;
        }
        let title = self.title.as_ref().map(|(_, title)| title.clone());
        let state = self.state.clone();
        self.saving.retain(|t| !t.is_finished());
        self.saving.push(std::thread::spawn(move || {
            let save = || {
                let folder = platform::target_folder(true, title.as_deref())?;
                if platform::free_space(&folder).is_some_and(|free| free < STOP_AT + buffer.size()) {
                    return Err(tr("the disk is almost full", "die Festplatte ist fast voll").to_string());
                }
                let path = folder.join(platform::file_name("mp4"));
                let length = buffer.save(&path, pressed).map_err(|e| {
                    let _ = std::fs::remove_file(&path);
                    e.to_string()
                })?;
                Ok((path, length))
            };
            let text = match save() {
                Ok((path, length)) => format!("{} ({length:.0} s): {}", tr("Clip saved", "Clip gespeichert"), path.display()),
                Err(e) => format!("{}: {e}", tr("Clip not saved", "Clip nicht gespeichert")),
            };
            let mut s = lock(&state);
            s.live.captures += 1;
            s.toast(text);
        }));
    }

    /// Things that would otherwise only be noticed when the moment is gone: a full disk ends the
    /// recording while the file can still be finished, and a silent one is reported early.
    fn watch_recording(&mut self) {
        let Some(recorder) = &self.recorder else { return };
        if self.recorder_at.elapsed() < Duration::from_secs(5) {
            return;
        }
        self.recorder_at = Instant::now();
        let free = recorder.path().parent().and_then(platform::free_space);
        if free.is_some_and(|free| free < STOP_AT) {
            self.record();
            lock(&self.state).toast(tr("Recording stopped, the disk is almost full", "Aufnahme beendet, die Festplatte ist fast voll"));
            return;
        }
        let mut s = lock(&self.state);
        if !self.told_silent
            && let Some(since) = s.live.recording
            && let Some(text) = silent_recording(recorder.heard(), s.config.record_voice && recorder.has_voice(), since.elapsed())
        {
            self.told_silent = true;
            s.toast(text);
        }
    }

    /// Time, how long the user has been playing, batteries, and whether others can see the screen
    fn remind(&mut self, config: &Config) {
        let now = Instant::now();
        if self.clock.1.elapsed() > Duration::from_secs(10) {
            self.clock = (platform::clock(), now);
        }
        let (in_game, in_round) = {
            let live = &lock(&self.state).live;
            (live.situation.in_game, live.alive == Some(true))
        };
        self.play_time.update(now, in_game);
        let mut news = Vec::new();
        if self.play_time.remind(now, config.break_after, in_round) {
            news.push(format!("{} {}", tr("You have been playing for", "Du spielst seit"), reminders::duration(self.play_time.played)));
        }
        let batteries = self.batteries_at.is_none_or(|at| at.elapsed() > Duration::from_secs(60)).then(platform::batteries);
        if let Some(all) = &batteries {
            self.batteries_at = Some(now);
            news.extend(self.batteries.update(all, config.battery_warning));
        }
        let matters = config.message_private && !config.message_apps.is_empty();
        let rule = config.needs(When::Recording);
        if !matters && !rule {
            self.streaming.0 = false;
        } else if self.streaming.1.is_none_or(|at| at.elapsed() > Duration::from_secs(5)) {
            self.streaming = (platform::running(&reminders::STREAMING), Some(now));
        }
        let mut s = lock(&self.state);
        s.live.clock = self.clock.0;
        s.live.played = self.play_time.played;
        s.live.watched = s.live.recording.is_some() || self.replay.running.is_some() || matters && self.streaming.0;
        if let Some(all) = batteries {
            s.live.batteries = all;
        }
        for text in news {
            s.toast(text);
        }
    }

    /// Does a video play somewhere? Not the music in a browser, and not a call there.
    fn watch_videos(&mut self, config: &Config, sessions: &[platform::Session]) {
        let shows = |app: &str| config::BROWSERS.contains(&app) || config::VIDEO_PLAYERS.contains(&app);
        let video = |s: &&platform::Session| s.active && !s.muted && s.app != config.music_player && shows(&s.app) && !self.open_mics.contains(&s.app);
        // Linux has no peak level
        let sounds = config.needs(When::Video) && sessions.iter().filter(video).any(|s| cfg!(not(windows)) || s.peak() > 0.005);
        // neither a notification sound nor a quiet scene counts
        self.video.1 = self.video.0.update_after(Instant::now(), sounds, Duration::from_secs(3), Duration::from_secs(1));
    }

    /// Windows changes devices on its own when one is plugged in or its battery is empty. In the
    /// middle of a game nobody notices that the team hears another microphone.
    fn watch_devices(&mut self, config: &Config) {
        let output = filter::output();
        if let (Some(_), Some(new)) = (&self.output, &output)
            && output != self.output
        {
            lock(&self.state).toast(format!("{}: {new}", tr("Sound now comes from", "Ton kommt jetzt aus")));
        }
        self.output = output.or(self.output.take());
        let input = filter::input(&config.microphone);
        if self.input.0 != config.microphone {
            self.input = (config.microphone.clone(), None); // the user's own choice is no news
        }
        if let (Some(_), Some(new)) = (&self.input.1, &input)
            && input != self.input.1
        {
            lock(&self.state).toast(format!("{}: {new}", tr("Microphone is now", "Mikrofon ist jetzt")));
        }
        self.input.1 = input.or(self.input.1.take());
        lock(&self.state).live.output = self.output.clone();
    }

    /// Brings the voice chat microphones into the desired state.
    fn mute(&mut self, config: &Config, now: bool) {
        let now = now && config.mutes_any();
        if !now && self.undo.muted.is_empty() {
            return;
        }
        let sessions = platform::sessions(true);
        let plain: Vec<MicSession> = sessions.iter().map(|s| MicSession { id: s.id.clone(), app: config::voice_app(&s.app), muted: s.muted }).collect();
        let wanted: Vec<String> = plain.iter().filter(|s| now && config.mutes(&s.app)).map(|s| s.app.clone()).collect();
        let mut switched = BTreeMap::new();
        for (i, mute) in mute_changes(&plain, &self.undo.muted, &wanted) {
            if mute {
                // remember first, so that even a crash right afterwards can be repaired
                self.undo.muted.insert(sessions[i].id.clone());
                self.undo.save();
                sessions[i].set_mute(true);
                switched.insert(plain[i].app.clone(), true);
            } else if sessions[i].set_mute(false) {
                self.undo.muted.remove(&sessions[i].id);
                self.undo.save();
                switched.entry(plain[i].app.clone()).or_insert(false);
            }
        }
        let mut apps: Vec<String> = plain.iter().filter(|s| wanted.contains(&s.app) && self.undo.muted.contains(&s.id)).map(|s| app_label(&s.app)).collect();
        apps.sort();
        apps.dedup();
        let mut s = lock(&self.state);
        s.live.muted_apps = apps;
        for (app, muted) in &mut s.live.chats {
            *muted = switched.get(app).copied().unwrap_or(*muted);
        }
    }

    /// Remembers that the user changed the volume while a rule applies.
    fn user_set(&mut self, app: &str, volume: f32) {
        let app = config::voice_app(app);
        self.undo.apart.remove(&app); // from now on the same one applies everywhere
        self.written.remove(&app);
        let Some(ducked) = self.undo.volumes.get_mut(&app) else { return };
        let mut shared = lock(&self.state);
        let Shared { config, live } = &mut *shared;
        let now = &live.situation;
        let game = rule_set(now, live.party);
        let names: &[&str] = if app == config.music_player { &[&app, MUSIC] } else { &[&app] };
        let full = full_music(config, now, live.party);
        let mixed = if config.auto_mix || live.party { mix(&config.rules_now(game, now), now) } else { BTreeMap::new() };
        let rule = mixed.iter().filter(|(a, percent)| **percent > 0 && names.contains(&a.as_str())).map(|(_, percent)| *percent as f32 / 100.0).reduce(f32::min);
        let goal = self.goals.get(&app).copied().unwrap_or(ducked.factor);
        let balanced = config.balance && !live.party && now.in_game && (now.someone_talks || now.i_talk);
        let (less_game, less_chat) = rules::fader(config.chat_mix);
        let faded = if now.game.as_ref() == Some(&app) {
            less_game
        } else if config.is_voice_chat(&app, true) {
            less_chat
        } else {
            1.0
        };
        if full && app == config.music_player && ducked.normal > 0.01 {
            // applies to watching; in the round it stays as before
            config.music_watching_volume = rules::aim(ducked.volume(), (ducked.normal * goal).min(1.0), volume);
            ducked.factor = volume / ducked.normal;
            self.goals.insert(app, config.music_watching_volume / ducked.normal);
        } else if let Some(percent) = ducked.user_set(volume, goal, rule) {
            config.retune(game, now, names, percent);
            self.goals.insert(app, percent as f32 / 100.0 * goal / rule.unwrap_or(goal).max(0.001));
        } else if faded < 1.0 && !balanced && volume > faded {
            // louder than the slider allows even at full volume: the slider gives way
            config.chat_mix = config.chat_mix.signum() * ((1.0 - volume) * 100.0).round() as i32;
            *ducked = Ducked { normal: 1.0, factor: volume };
            self.goals.insert(app, volume);
        } else if (balanced || faded < 1.0) && goal > 0.0 {
            // the balance is added again in a moment, it is not part of the normal volume
            ducked.unbalance(volume, goal);
        } else {
            self.goals.insert(app, 1.0);
        }
        drop(shared);
        self.undo.save();
    }

    /// Is someone talking in voice chat? Measured by the program's peak level, so it works with any client.
    fn someone_talks(&mut self, config: &Config) -> bool {
        let shown = config.overlay && config.overlay_items.iter().any(|i| i.part == config::Part::VoiceChat && i.show != config::Show::Off);
        // what only the overlay wants to know must not change the mix
        let needed = config.needs(When::SomeoneTalks);
        if !needed && !shown && config.chat_mix == 0 {
            self.voices.clear();
            lock(&self.state).live.heard_from.clear();
            return false;
        }
        let now = Instant::now();
        if self.voices.is_empty() || now.duration_since(self.voices_at) > Duration::from_secs(1) {
            if now.duration_since(self.voices_at) < Duration::from_millis(500) {
                return self.someone.update(now, false, config.pause()) && needed;
            }
            self.voices_at = now;
            let (game, all) = (lock(&self.state).live.situation.game.clone(), platform::sessions(false));
            self.game_session = all.iter().filter(|s| game.as_deref().is_some_and(|g| same(&s.app, g))).cloned().collect();
            self.voices = all
                .into_iter()
                .filter(|s| {
                    let app = config::voice_app(&s.app);
                    config.is_voice_chat(&app, self.open_mics.contains(&app))
                })
                .collect();
        }
        let links = lock(&self.state).live.links.clone();
        // whoever has voice chat muted hears nobody; then the music need not get quieter either
        let audible = |s: &&platform::Session| {
            let app = config::voice_app(&s.app);
            // turned down by a rule is not muted
            hearing::audible(&app, if self.undo.volumes.contains_key(&app) { 1.0 } else { s.volume }, s.muted, &links)
        };
        let told = links
            .online()
            .any(|(chat, status)| !status.talking.is_empty() && !status.sound_muted && self.voices.iter().filter(|s| config::voice_app(&s.app) == chat).all(|s| audible(&s)));
        // there is no peak level on Linux, so it stays at someone being there
        if cfg!(windows) {
            for s in &self.voices {
                self.company.notice(now, config::voice_app(&s.app), !audible(&s) || s.peak() > 0.01);
            }
        }
        let sounding = self.voices.iter().filter(audible).filter(|s| s.peak() > 0.01).map(|s| config::voice_app(&s.app)).collect();
        {
            let live = &mut lock(&self.state).live;
            live.heard_from = self.heard_from.update(now, &live.chats, &sounding);
        }
        let peak = self.voices.iter().filter(audible).map(|s| s.peak()).fold(0.0, f32::max);
        let talking = self.someone.update(now, told || peak > 0.01, config.pause());
        if talking {
            self.voice_level.update(peak, 0.03);
        }
        talking && needed
    }

    /// Applies the mix rules: pause via the media controls, everything else via the volume.
    fn mix(&mut self, config: &Config, now: &Situation, party: bool) {
        if self.player != config.music_player {
            if std::mem::take(&mut self.music).paused_by_us {
                self.media.set_playing(&self.player, true);
            }
            self.player = config.music_player.clone();
        }
        let mut wanted = if config.auto_mix || party { mix(&config.rules_now(rule_set(now, party), now), now) } else { BTreeMap::new() };
        let music = wanted.remove(MUSIC).map(|percent| if now.starting { percent.max(rules::EASE_TO) } else { percent });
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
        if let (true, true, Some(game)) = (config.balance && !party, now.in_game, &now.game) {
            let peak = self.game_session.iter().map(|s| s.peak()).fold(0.0, f32::max);
            if !now.someone_talks && !now.i_talk {
                self.game_level.update(peak, 0.03); // measure only while quiet, otherwise the balance is measured too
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

        if self.chat_mix.0 != config.chat_mix {
            self.chat_mix = (config.chat_mix, Instant::now());
        }
        if let (true, Some(game)) = (config.chat_mix != 0 && !self.game_session.is_empty(), &now.game) {
            let (less_game, less_chat) = rules::fader(config.chat_mix);
            let chats: BTreeSet<String> = self.voices.iter().map(|s| config::voice_app(&s.app)).filter(|app| app != game && *app != self.player).collect();
            for (app, factor) in std::iter::once((game.clone(), less_game)).chain(chats.into_iter().map(|app| (app, less_chat))).filter(|(_, factor)| *factor < 1.0) {
                *wanted.entry(app).or_insert(1.0) *= factor;
            }
        }

        let full = full_music(config, now, party).then(|| config.music_watching_volume.clamp(0.0, 1.0));
        if full.is_some() {
            wanted.entry(self.player.clone()).or_insert(1.0);
        }
        // whoever turned the music all the way down does not want to hear it while watching either
        let target = |app: &String, d: &Ducked| match full {
            Some(volume) if *app == self.player && d.normal > 0.01 => volume / d.normal,
            _ => wanted.get(app).copied().unwrap_or(1.0),
        };
        // whoever talks should be understood at once, and when it gets tight every sound counts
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
        // after talking, part of the time has already passed waiting
        let waited = if self.talked.is_some_and(|t| t.elapsed() < Duration::from_millis(500)) { config.pause().as_secs_f32() } else { 0.0 };
        for (app, d) in &self.undo.volumes {
            if self.goals.get(app) != Some(&goals[app]) || self.starting != now.starting || !self.speeds.contains_key(app) {
                self.speeds.insert(
                    app.clone(),
                    rules::fade_speed(
                        d.volume(),
                        d.normal * goals[app],
                        rules::fade_time(now, config.restore_seconds, *app == self.player && goals[app] * d.normal < d.volume()) - waited,
                    ),
                );
            }
        }
        self.starting = now.starting;
        self.goals = goals;
        // whoever moves the slider already sees what it does
        let by_hand = self.chat_mix.1.elapsed() < Duration::from_secs(2);
        if !news.is_empty() && !by_hand && self.announce.allows(Instant::now(), now.someone_talks || now.i_talk) {
            news.sort_by_key(|v| v.app != self.player);
            let live = &mut lock(&self.state).live;
            live.mix_event = Some(((news, rules::why(now, live.music_reason)), Instant::now()));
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
        // changed in the Windows volume mixer or in the player itself: counts as if done in this app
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
        self.undo.save(); // remember first, then change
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
                // also align new sessions of the same program
                let volume = self.undo.of(app, &s.id, ducked.volume());
                let set = (s.volume - volume).abs() < 0.004 || s.set_volume(volume);
                if set {
                    self.written.entry(app.clone()).or_default().insert(s.id.clone(), volume);
                }
                found |= set;
            }
            // the entry stays while watching, otherwise every change would count as the normal volume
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
        // for the talk rules, listen only while a voice chat is using the microphone anyway
        let needed = config.warn_loud || (config.needs(When::ITalk) || config.voice_gate) && chatting || calibration.is_some();
        let wanted = needed.then(|| config.microphone.clone());
        if self.tried != wanted {
            // a different one or none wanted: the old error and its backoff no longer apply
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

        let hour = self.clock.0.0;
        let limit = voice::limit_at(hour, config.loud_limit, config.loud_night, config.loud_night_from, config.loud_night_to);
        while let Ok(message) = self.messages.1.try_recv() {
            let Some(block) = message else {
                self.stream = None; // unplugged or default device changed: reopen
                self.retry.0 = now + Duration::from_millis(500);
                continue;
            };
            self.last_block = now;
            self.gate.push(now, &block);
            if calibration.is_some() {
                self.lesson.push(&block);
            } else {
                self.detector.update(now, &block, config.voice_profile.as_ref(), limit, config.loud_walls);
            }
        }
        // without new data no old warning may stay
        let silent = now.duration_since(self.last_block) > Duration::from_secs(1);
        if silent {
            self.detector = Detector::default();
        }
        if silent && self.stream.is_some() && now.duration_since(self.last_block) > Duration::from_secs(4) {
            self.stream = None;
            self.retry.0 = now;
        }

        let time = voice::is_time(hour, config.loud_only_at_night, config.loud_night_from, config.loud_night_to);
        let excess = self.detector.loud.filter(|_| config.warn_loud && time && calibration.is_none());
        let loud = excess.is_some();
        let mut s = lock(&self.state);
        s.live.listening = self.stream.is_some() && !silent;
        s.live.score = self.detector.score;
        s.live.loud_limit = limit;
        s.live.loud_rests = config.warn_loud && !time;
        s.live.night = voice::is_night(hour, config.loud_night_from, config.loud_night_to);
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

    /// Levels for the mixer page, only while somebody looks at it
    fn meter(&mut self, tick: bool) {
        let seen = lock(&self.state).live.mixer_seen.is_some_and(|t| t.elapsed() < Duration::from_secs(1));
        if !seen {
            self.meters.clear();
            return;
        }
        if cfg!(not(windows)) {
            return; // Linux tells no level
        }
        if tick {
            self.meters = platform::sessions(false);
        }
        if self.metered.elapsed() < Duration::from_millis(60) {
            return;
        }
        self.metered = Instant::now();
        let mut levels: BTreeMap<String, f32> = BTreeMap::new();
        for s in &self.meters {
            let heard = if s.muted { 0.0 } else { s.peak() * s.volume };
            let level = levels.entry(s.app.clone()).or_default();
            *level = level.max(heard);
        }
        lock(&self.state).live.levels = levels;
    }

    /// Things nobody notices until they wonder why it is so quiet: the game itself is muted, or
    /// the sound goes to another device. The app only says so and never changes it.
    fn silence(&mut self, sessions: &[platform::Session]) {
        let mut s = lock(&self.state);
        let game = s.live.situation.game.clone().filter(|_| s.live.situation.in_game);
        let silent = game.as_ref().is_some_and(|g| {
            // a rule may turn it down very far, that is wanted
            let turned_down = self.undo.volumes.keys().any(|app| same(app, g));
            let mut own = sessions.iter().filter(|s| same(&s.app, g)).peekable();
            own.peek().is_some() && own.all(|s| s.muted || s.volume < 0.01 && !turned_down)
        });
        let (say, still) = self.silent.update(Instant::now(), game.as_deref(), silent);
        if let (true, Some(game)) = (say, &game) {
            s.toast(format!("{} {}", app_label(game), tr("is muted in the volume mixer", "ist im Lautstärkemixer stumm")));
        }
        s.live.game_silent = game.filter(|_| still);
    }

    /// Starts and stops the noise filter; restarts it on its own after a device change.
    fn filter(&mut self, config: &Config) {
        if self.filter.as_ref().is_some_and(|(f, input, strong)| !config.noise_filter || f.lost() || *input != config.microphone || *strong != config.noise_filter_strong) {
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
            match Filter::start(&config.microphone, config.noise_filter_strong) {
                Ok(f) => {
                    lock(&self.state).live.filter_too_slow = f.too_slow;
                    self.filter = Some((f, config.microphone.clone(), config.noise_filter_strong));
                    if config.cable_by_us {
                        crate::cable::name_devices(); // not possible yet if Windows needed a restart
                    }
                    let name = filter::virtual_microphone();
                    lock(&self.state).live.virtual_microphone = name;
                    filter::Status::Running
                }
                Err(status) => status,
            }
        };
        lock(&self.state).live.filter = status;
    }

    /// Put back everything we changed.
    fn restore(&mut self) {
        self.mute(&Config::default(), false);
        self.undo.volumes_back();
        self.undo.save();
        if self.music.paused_by_us {
            self.media.set_playing(&self.player, true);
            self.music.paused_by_us = false;
        }
        for saving in self.saving.drain(..) {
            let _ = saving.join();
        }
        self.replay = Replay::default();
        if let Some(recorder) = self.recorder.take() {
            let _ = recorder.stop();
        }
    }
}

fn file_time() -> config::Stamp {
    config::stamp(&config::folder())
}

/// Do both names mean the same program?
fn same(process: &str, app: &str) -> bool {
    process == app || config::voice_app(process) == app
}

fn on_off(name: &str, on: bool) -> String {
    format!("{name}: {}", if on { tr("on", "an") } else { tr("off", "aus") })
}

fn wants_repeat(b: &Binding) -> bool {
    b.action.has_step()
}

/// Polls only assigned keys; all of them while capturing a shortcut.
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
            // the wheel comes through the hook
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

/// The settings that decide which microphones get closed. Turning on only "open by talking"
/// without selecting anything means all voice chats.
fn closes(config: &Config) -> Config {
    if config.voice_gate && !config.mutes_any() { Config { mute_all: true, mute_except: Vec::new(), ..config.clone() } } else { config.clone() }
}

/// Queries TeamSpeak as soon as there is a key: the rules also need to know who is muted.
fn watch_teamspeak(state: State) {
    let mut client: Option<(String, teamspeak::Client)> = None;
    loop {
        let key = lock(&state).config.teamspeak_key.clone();
        if client.as_ref().is_some_and(|(used, _)| *used != key) {
            client = None;
        }
        let link = if key.is_empty() {
            Link::Off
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
        lock(&state).live.links.teamspeak = link;
        std::thread::sleep(Duration::from_millis(pause));
    }
}

/// Follows Discord while the user wants it. A refusal turns the switch off, so nobody is asked twice.
fn watch_discord(state: State) {
    let mut client: Option<discord::Client> = None;
    let mut wanted_before = true;
    // Discord only shows its question right after the user switched this on
    let mut may_ask = false;
    let mut failed = 0;
    discord::take_old();
    loop {
        let wanted = lock(&state).config.discord;
        if !wanted {
            client = None;
            if std::mem::take(&mut wanted_before) {
                discord::forget();
            }
            let link = &mut lock(&state).live.links.discord;
            if *link != Link::Refused {
                *link = Link::Off;
            }
        } else {
            if !wanted_before {
                lock(&state).live.links.discord = Link::Off;
                (may_ask, failed) = (true, 0);
            }
            wanted_before = true;
            let connected = match client.take() {
                Some(c) => Ok(c),
                None => discord::connect(may_ask, &mut || lock(&state).config.discord),
            };
            let link = match connected {
                Ok(mut c) => c.read().map_or(Link::NotRunning, |link| {
                    client = Some(c);
                    (may_ask, failed) = (false, 0);
                    link
                }),
                Err(discord::Trouble::Refused) => Link::Refused,
                // no network, or the user withdrew the permission in Discord: which one, it does not say
                Err(discord::Trouble::Unasked) => {
                    failed += 1;
                    if failed < 10 { Link::NotRunning } else { Link::Refused }
                }
                Err(_) => Link::NotRunning,
            };
            let mut s = lock(&state);
            if link == Link::Refused {
                s.config.discord = false;
            }
            s.live.links.discord = link;
        }
        std::thread::sleep(Duration::from_millis(match client {
            Some(_) => 100,
            None if wanted && failed > 0 => 30_000,
            None if wanted => 3000,
            None => 500,
        }));
    }
}

pub fn run(state: State, sender: Sender<Event>, events: Receiver<Event>) {
    platform::init_thread();
    crate::cable::forget_if_gone(&state);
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
    let (query, matches) = (state.clone(), sender.clone());
    std::thread::spawn(move || {
        crate::rocket_league::watch(query, |report| {
            let _ = matches.send(Event::Game(report));
        })
    });
    let native = sender.clone();
    platform::start_native(move |Native { key, mods }| {
        let _ = native.send(Event::Key { key, mods, repeat: false });
    });
    let query = state.clone();
    std::thread::spawn(move || watch_teamspeak(query));
    let query = state.clone();
    std::thread::spawn(move || watch_discord(query));
    let messages = state.clone();
    std::thread::spawn(move || crate::messages::watch(messages));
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
        music_heard: Linger::default(),
        hearing: hearing::Watch::default(),
        company: hearing::Company::default(),
        gate: Gate::default(),
        alarm: Alarm::default(),
        alarm_at: now,
        beeped: None,
        mixed: now,
        voices: Vec::new(),
        open_mics: BTreeSet::new(),
        voices_at: now,
        someone: Hold::default(),
        heard_from: hearing::Voices::default(),
        voice_level: Loudness::default(),
        game_level: Loudness::default(),
        goals: BTreeMap::new(),
        written: BTreeMap::new(),
        speeds: BTreeMap::new(),
        talked: None,
        starting: false,
        announce: rules::Announce::default(),
        game_session: Vec::new(),
        meters: Vec::new(),
        metered: now,
        silent: rules::Silence::default(),
        output: filter::output(),
        input: Default::default(),
        clock: (platform::clock(), now),
        play_time: Default::default(),
        batteries: Default::default(),
        batteries_at: None,
        streaming: (false, None),
        video: Default::default(),
        chat_mix: (0, now),
        stream: None,
        heard: String::new(),
        tried: None,
        retry: (now, Duration::from_secs(1)),
        messages: channel(),
        last_block: now,
        lesson: Lesson::default(),
        recorder: None,
        recorder_at: now,
        told_silent: false,
        title: None,
        saving: Vec::new(),
        replay: Replay::default(),
        filter: None,
        filter_at: None,
    };
    // microphones and volume must be put back after an error too
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        engine.restore();
        engine.work(&events);
    }));
    engine.restore();
    let mut s = lock(&state);
    // otherwise the music kits in CS2 would stay muted even without this app
    let _ = cs2_music::give_back(&mut s.config.cs2_kits_saved);
    let _ = s.config.save();
    s.live.stopped = result.is_err();
    ENDED.store(true, Ordering::Release);
}

impl Engine {
    /// Something came in: a key, a report of a game, or an order of the window
    fn take(&mut self, event: Event, scene: &mut Scene) {
        match event {
            Event::Key { key, mods, repeat } => {
                let found = {
                    let mut s = lock(&self.state);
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
                let mut s = lock(&self.state);
                if matches!(s.live.capture, Capture::Waiting(_)) {
                    s.live.capture = if key == 0x1B { Capture::Off } else { Capture::Done(mods, key) };
                }
            }
            Event::Game(new) => {
                let (casual, between) = {
                    let config = &lock(&self.state).config;
                    (config.casual_rounds, config.music_between_rounds)
                };
                scene.report(new.settle(casual, between), Instant::now());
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
                let mut s = lock(&self.state);
                let result = gsi::install(&s.config.gsi_token);
                s.live.cs2_ready = result.is_ok();
                s.toast(match result {
                    Ok(_) => tr("Connected. Restart CS2 once.", "Verbunden. Starte CS2 einmal neu.").to_string(),
                    Err(e) => e,
                });
            }
            Event::Calibrate => {
                self.lesson = Lesson::default();
                lock(&self.state).live.calibration = Some(Instant::now());
            }
            Event::CancelCalibration => lock(&self.state).live.calibration = None,
        }
    }

    fn work(&mut self, events: &Receiver<Event>) {
        let state = self.state.clone();
        let mut perf = platform::Perf::new();
        let mut saved = lock(&state).config.clone();
        let mut on_disk = saved.clone();
        let mut file_stamp = file_time();
        let mut changed_at: Option<Instant> = None;
        let mut scene = Scene::default();
        // front program, last check, since when the graphics card has been busy
        let mut seen: (String, Instant, Option<Instant>) = (String::new(), Instant::now(), None);
        let mut ours = Instant::now() - Duration::from_secs(1); // when our menu was last open
        let (mut fast, mut slow) = (Instant::now(), Instant::now() - Duration::from_secs(1));
        let mut output_at = Instant::now();
        // since when another player runs instead of the configured one
        let mut other_player: Option<Instant> = None;
        let mut kits_at = Instant::now();
        let mut kits_watch = cs2_music::Watch::default();
        let mut hooked = None; // whether CS2 loads our file; also cleans up once after switching off
        let mut keys_at: Option<(Instant, _)> = None;
        // the program that is listening to dictation
        let mut dictating: Option<String> = None;
        let own = std::env::current_exe().ok().and_then(|p| Some(p.file_stem()?.to_str()?.to_lowercase())).unwrap_or_default();
        let mut was_muting = false;

        loop {
            let first = events.recv_timeout(Duration::from_millis(15)).ok();
            for event in first.into_iter().chain(events.try_iter()) {
                self.take(event, &mut scene);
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

            let mut front = config::voice_app(&platform::front_app());
            let over = |live: &Live| live.menu || live.arranging.is_some();
            if over(&lock(&state).live) {
                ours = Instant::now();
                self.replay.menu = Some((self.replay.menu.filter(|(_, last)| last.elapsed() < MENU_GONE).map_or(ours, |(since, _)| since), ours));
            }
            // our menu over the game does not end the game's mix, nor does the moment until the game is back in front
            let closing = front.is_empty() || front == own;
            if closing && ours.elapsed() < Duration::from_millis(400) {
                front = seen.0.clone();
            }
            if front != seen.0 {
                seen = (front.clone(), Instant::now(), None);
            }
            // check after one second in the foreground, later occasionally for full screen with load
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
            if in_game && self.title.as_ref().is_none_or(|(app, _)| *app != front) {
                let now = platform::front();
                if config::voice_app(&now.app) == front {
                    let names = crate::steam::Names::read(&crate::steam::libraries());
                    self.title = Some((front.clone(), crate::gallery::title(&front, &now.path, &names)));
                }
            }
            let keys_for = (in_game.then_some(front.as_str()).or(scene.game()).map(String::from), config.voice, config.voice_from_game, config.game_voice.clone());
            if keys_at.as_ref().is_none_or(|(t, before)| t.elapsed() > Duration::from_secs(5) || *before != keys_for) {
                let (keys, only_in) = games::voice_keys(&config, keys_for.0.as_deref());
                keys_at = Some((Instant::now(), keys_for));
                let mut s = lock(&state);
                (s.live.voice_keys, s.live.voice_game) = (keys, only_in);
            }
            let voice_keys = lock(&state).live.voice_keys.clone();
            let in_chat = lock(&state).live.links.online().any(|(_, s)| s.i_talk && !s.alone);
            let seen_now = Seen {
                front: in_game.then_some(front.as_str()),
                key: voice_keys.iter().any(|k| platform::key_down(*k)),
                my_voice: in_chat || self.detector.speaking() && lock(&state).live.heard,
                others: self.someone_talks(&config),
                pause: config.pause(),
                connected: lock(&state).live.cs2_ready,
            };
            let (mut situation, key_held) = scene.look(seen_now, Instant::now());
            situation.video = self.video.1;
            situation.night = voice::is_night(self.clock.0.0, config.loud_night_from, config.loud_night_to);
            situation.recording = lock(&state).live.recording.is_some() || self.streaming.0;
            let party;
            {
                let mut s = lock(&state);
                s.live.alive = scene.alive();
                s.live.rounds |= s.live.alive.is_some();
                // without music there is nothing the game should step back for
                party = self.music_on.update(Instant::now(), self.music.paused_by_us || s.live.music_playing) && config.party;
                s.live.party = party;
                s.live.music_held = self.music.paused_by_us;
                s.live.music_reason = if config.auto_mix || party { rules::reason(&config.rules_now(rule_set(&situation, party), &situation), &situation, MUSIC) } else { None };
                s.live.situation = situation.clone();
                if let Some(change) = self.hearing.update(&s.live) {
                    s.live.mute_event = Some((change, Instant::now()));
                }
            }
            self.mix(&config, &situation, party);

            // voice chats
            let talking = key_held;
            // If the app itself hears nothing, the microphone stays open: rather too much than muted unnoticed
            let listening = self.stream.is_some() && self.last_block.elapsed() < Duration::from_secs(1);
            let gate = (config.voice_gate && listening && !talking && dictating.is_none() && lock(&state).live.gated).then(|| self.gate.open(Instant::now()));
            lock(&state).live.gate = gate;
            let muting = talking || dictating.is_some() || gate == Some(false);
            if muting != was_muting || fast.elapsed() >= Duration::from_millis(250) {
                fast = Instant::now();
                if muting {
                    lock(&state).live.mute_reason = if talking {
                        format!("{} ({})", tr("You are talking in game", "Du sprichst im Spiel"), voice_keys.iter().map(|k| key_label(*k)).collect::<Vec<_>>().join(" / "))
                    } else if gate.is_some() {
                        tr("Opens when you talk", "Öffnet, sobald du sprichst").into()
                    } else {
                        let app = dictating.as_deref().map(app_label).unwrap_or_default();
                        format!("{app} {}", tr("is using your microphone", "benutzt dein Mikrofon"))
                    };
                }
                // also during push-to-talk or dictation: otherwise the closed microphone would open right then
                self.mute(&closes(&config), muting);
                dictating = None;
                if !config.dictation_apps.is_empty() {
                    let listening = platform::sessions(true).into_iter().filter(|s| s.active).map(|s| config::voice_app(&s.app));
                    dictating = listening.into_iter().find(|app| config.dictation_apps.contains(app));
                }
                was_muting = muting;
            }

            self.voice(&config);

            let tick = slow.elapsed() >= Duration::from_millis(500);
            self.meter(tick);
            if tick {
                slow = Instant::now();
                self.filter(&config);
                self.watch_recording();
                self.watch_replay(&config);
                self.remind(&config);
                if output_at.elapsed() > Duration::from_secs(3) {
                    output_at = Instant::now();
                    // on Linux every look starts two programs
                    if cfg!(windows) || situation.in_game {
                        self.watch_devices(&config);
                    }
                }
                let mut apps: Vec<AppVolume> = Vec::new();
                let sessions = platform::sessions(false);
                self.silence(&sessions);
                self.watch_videos(&config, &sessions);
                let sounds = sessions.iter().any(|s| s.app == config.music_player && s.active);
                for s in sessions {
                    if !matches!(s.app.as_str(), "" | "opengamebar" | "parec") && !apps.iter().any(|a| a.app == s.app) {
                        apps.push(AppVolume { app: s.app.clone(), volume: s.volume, muted: s.muted });
                    }
                }
                apps.sort_by(|a, b| (a.app != config.music_player, &a.app).cmp(&(b.app != config.music_player, &b.app)));
                let running: Vec<String> = apps.iter().map(|a| a.app.clone()).collect();
                // a player that only pauses, on its own or because of a rule, may leave the mixer too
                let other = config.other_player(&running).filter(|_| !self.music.paused_by_us && self.media.track(&config.music_player, true).is_none());
                other_player = other.and(other_player.or_else(|| Some(Instant::now())));
                if let Some(player) = other.filter(|_| other_player.is_some_and(|since| since.elapsed() > Duration::from_secs(5))) {
                    let mut s = lock(&state);
                    s.config.music_player = player.into();
                    s.toast(format!("{}: {}", tr("Music player", "Musik-Player"), app_label(player)));
                }
                let open = platform::sessions(true);
                let mics: Vec<(String, bool, bool)> = open.iter().map(|s| (config::voice_app(&s.app), s.active, s.muted)).collect();
                self.open_mics = mics.iter().filter(|m| m.1).map(|m| m.0.clone()).collect();
                let mut chats: BTreeMap<String, bool> = BTreeMap::new();
                for (app, _, muted) in mics.iter().filter(|(app, active, _)| *active && config.is_voice_chat(app, true)) {
                    chats.entry(app.clone()).and_modify(|all| *all &= muted).or_insert(*muted);
                }
                let chatting = mics.iter().any(|(app, active, _)| *active && config.may_chat(app));
                let (heard, chat_hears, gated, alone) = {
                    // what the app mutes itself opens again when talking; only the user's own mutes count
                    let own: Vec<(String, bool, bool)> = open.iter().map(|s| (config::voice_app(&s.app), s.active, s.muted && !self.undo.muted.contains(&s.id))).collect();
                    let links = lock(&state).live.links.clone();
                    let calls = own.iter().filter(|(app, active, _)| *active && config.may_chat(app)).map(|m| m.0.clone()).collect();
                    let quiet = self.company.alone(Instant::now(), &calls);
                    let hears = |links, alone| hearing::heard(&own, links, &config, !voice_keys.is_empty(), alone);
                    // the microphone opens and closes the same way whether or not someone is there
                    let mut anyone = links.clone();
                    for link in [&mut anyone.teamspeak, &mut anyone.discord] {
                        if let Link::Online(s) = link {
                            s.alone = false;
                        }
                    }
                    let nobody = BTreeSet::new();
                    let heard = hears(&links, &quiet);
                    // only what really gets closed may be shown as closed
                    let closes = closes(&config);
                    let mine: Vec<_> = own.iter().filter(|(app, ..)| closes.mutes(app)).cloned().collect();
                    let voice_chat = |mics: &[_]| hearing::heard(mics, &anyone, &config, true, &nobody);
                    (heard, voice_chat(&own), voice_chat(&mine), !heard && hears(&anyone, &nobody))
                };
                let mut mic_users: Vec<String> =
                    mics.iter().map(|m| m.0.clone()).filter(|a| !matches!(a.as_str(), "" | "opengamebar" | "parec") && !config.games.contains(a)).collect();
                mic_users.sort();
                mic_users.dedup();
                let mut mic_apps: Vec<String> = mics.into_iter().map(|m| m.0).filter(|a| config.mutable(a) && a != "parec").collect();
                mic_apps.sort();
                mic_apps.dedup();
                // a video in the browser is not the music that should be in front
                let music = self.media.track(&config.music_player, true);
                let plays = music.as_ref().map(|t| t.playing);
                let track = music.or_else(|| self.media.track(&config.music_player, false));
                let music_playing = (config.party || self.music.paused_by_us) && plays == Some(true);
                // not every player tells; a short gap between two songs does not count
                let music_heard = self.music_heard.update(Instant::now(), plays.unwrap_or(sounds));
                self.music.notice(music_playing);
                let kits_off = config.cs2_kits_off || config.party;
                if !kits_off && hooked != Some(false) && cs2_music::hook(false).is_ok() {
                    hooked = Some(false);
                }
                if (kits_off || !config.cs2_kits_saved.is_empty()) && kits_at.elapsed() > Duration::from_secs(5) {
                    kits_at = Instant::now();
                    let mut kits = config.cs2_kits_saved.clone();
                    let running = apps.iter().any(|a| a.app == "cs2");
                    let proof = kits_watch.check(running, &kits);
                    let result = cs2_music::update(&mut kits, kits_off && apps.iter().any(|a| a.app == config.music_player), running);
                    let result = result.and(cs2_music::hook(kits_off));
                    if kits_off {
                        hooked = Some(true);
                    }
                    let unloaded = kits_off && result.is_ok() && cs2_music::loaded_at_start() == Some(false);
                    let mut s = lock(&state);
                    s.live.kits_error = result.err();
                    s.live.kits = if unloaded { cs2_music::Proof::Failed } else { proof };
                    if kits != config.cs2_kits_saved {
                        s.config.cs2_kits_saved = kits;
                    }
                }
                let usage = perf.read();
                let mut s = lock(&state);
                s.live.apps = apps;
                s.live.mixed = self.undo.volumes.iter().filter(|(_, d)| (d.factor - 1.0).abs() > 0.02).map(|(app, d)| (app.clone(), d.normal)).collect();
                if track != s.live.track {
                    s.live.track_event = track.clone().map(|t| (t, Instant::now()));
                }
                s.live.track = track;
                s.live.music_playing = music_playing;
                s.live.music_heard = music_heard;
                s.live.chats = chats;
                s.live.mic_apps = mic_apps;
                s.live.mic_users = mic_users;
                s.live.chatting = chatting;
                s.live.heard = heard;
                s.live.alone = alone;
                s.live.chat_hears = chat_hears;
                s.live.gated = gated;
                s.live.perf = usage;
            }

            // apply changes from ogb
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

            // save only after nothing has changed for a second
            if config != saved {
                changed_at = Some(Instant::now());
                saved = config;
            }
            if changed_at.is_some_and(|t| t.elapsed() > Duration::from_secs(1)) {
                match saved.save_unless_changed(&config::folder(), file_stamp) {
                    Ok(Some(stamp)) => {
                        on_disk = saved.clone();
                        file_stamp = stamp;
                        changed_at = None;
                    }
                    // ogb was faster: its change is read first
                    Ok(None) => {}
                    Err(e) => {
                        changed_at = None;
                        lock(&state).toast(format!("{}: {e}", tr("Could not save settings", "Einstellungen nicht gespeichert")));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod undo_tests {
    use super::*;

    #[test]
    fn a_silent_recording_is_reported_once_it_matters() {
        crate::i18n::set("en");
        let after = |heard, wanted, seconds| silent_recording(heard, wanted, Duration::from_secs(seconds));
        assert_eq!(after((true, true), true, 99), None);
        assert_eq!(after((true, false), false, 99), None, "nobody wanted the microphone");
        assert_eq!(after((true, false), true, 30), None, "not talking yet");
        assert!(after((true, false), true, 99).unwrap().contains("microphone"));
        assert!(after((false, false), true, 11).unwrap().contains("no sound"));
    }

    #[test]
    fn a_player_on_two_devices_keeps_both_volumes() {
        let mut undo = Undo::default();
        // an old session on the speakers, what is heard is the headset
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
