//! macOS and others: UI, voice detection and CS2 reports work, the rest is still missing.
use super::{Native, Usage};
use crate::engine::Track;
use std::path::PathBuf;

pub const SUPPORTED: bool = false;
pub const TRAY: bool = false;

#[derive(Clone)]
pub struct Session {
    pub id: String,
    pub app: String,
    pub active: bool,
    pub muted: bool,
    pub volume: f32,
}
impl Session {
    pub fn peak(&self) -> f32 {
        0.0
    }
    pub fn set_volume(&self, _: f32) -> bool {
        false
    }
    pub fn set_mute(&self, _: bool) -> bool {
        false
    }
}
pub fn sessions(_mic: bool) -> Vec<Session> {
    Vec::new()
}

#[derive(Default)]
pub struct Media {}
impl Media {
    pub fn track(&mut self, _: &str, _: bool) -> Option<Track> {
        None
    }
    pub fn set_playing(&mut self, _: &str, _: bool) {}
    pub fn toggle(&mut self, _: &str) {}
    pub fn next(&mut self, _: &str) {}
    pub fn previous(&mut self, _: &str) {}
}

#[derive(Default)]
pub struct Inbox;
impl Inbox {
    pub fn allowed(&mut self) -> bool {
        false
    }
    pub fn pause(&mut self) {}
    pub fn read(&mut self, _: &dyn Fn(&str) -> bool) -> Vec<crate::messages::Incoming> {
        Vec::new()
    }
}
pub fn open_notification_settings() {}
pub fn open_sound_settings() {}

pub struct Perf;
#[allow(clippy::new_without_default)]
impl Perf {
    pub fn new() -> Self {
        Perf
    }
    pub fn read(&mut self) -> Usage {
        Usage::default()
    }
}

pub struct Replay(crate::replay::Buffer);
impl Replay {
    pub fn start(_: u32, _: Option<crate::filter::Voice>) -> Result<Self, String> {
        Err("not supported on this system yet".into())
    }
    pub fn buffer(&self) -> &crate::replay::Buffer {
        &self.0
    }
    pub fn ended(&mut self) -> Option<Result<(), String>> {
        None
    }
}

pub struct Recorder;
impl Recorder {
    pub fn path(&self) -> &std::path::Path {
        std::path::Path::new("")
    }
    pub fn start(_: Option<&str>, _: Option<crate::filter::Voice>) -> Result<Self, String> {
        Err("not supported on this system yet".into())
    }
    pub fn heard(&self) -> (bool, bool) {
        (true, true)
    }
    pub fn has_voice(&self) -> bool {
        true
    }
    pub fn stop(self) -> Result<PathBuf, String> {
        Err("not supported".into())
    }
}

pub fn file_name(extension: &str) -> String {
    format!("clip.{extension}")
}
pub fn free_space(_: &std::path::Path) -> Option<u64> {
    None
}
pub fn screenshot(_: Option<&str>) -> Result<PathBuf, String> {
    Err("not supported on this system yet".into())
}
pub fn clock() -> (u8, u8) {
    (12, 0)
}
pub fn batteries() -> Vec<crate::reminders::Battery> {
    Vec::new()
}
pub fn running(_: &[&str]) -> bool {
    false
}
pub fn run_as_admin(_program: &std::path::Path, _arguments: &str) -> bool {
    false // only for the driver on Windows
}

pub fn user_switches<const N: usize>(_: &[(&str, &str); N]) -> [Option<u32>; N] {
    [None; N]
}

pub fn set_user_switches<const N: usize>(_: &[(&str, &str); N], _: [Option<u32>; N]) -> Result<(), String> {
    Err("only on Windows".into())
}

pub fn sound_devices() -> crate::cable::Devices {
    Default::default()
}

pub fn set_default_device(_place: usize, _id: &str) -> bool {
    false
}

pub fn name_cable(_microphone: &str, _speaker: &str) -> Result<(), String> {
    Ok(())
}

/// Two letters, for example "de"
pub fn system_language() -> &'static str {
    let name = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|v| std::env::var(v).ok().filter(|s| !s.is_empty())).unwrap_or_default();
    match name.get(..2).unwrap_or_default() {
        "zh" if !["zh_CN", "zh_SG"].iter().any(|simplified| name.starts_with(simplified)) => "en",
        two => crate::i18n::LANGUAGES.iter().map(|(code, _)| *code).find(|code| *code == two).unwrap_or("en"),
    }
}
pub fn init_thread() {}
pub fn release_instance() {}
pub fn steam_path() -> Option<String> {
    std::env::var("HOME").ok().map(|h| h + "/.local/share/Steam")
}
pub fn front() -> crate::games::Front {
    Default::default()
}

pub fn front_app() -> String {
    String::new()
}
pub fn game_screen() -> Option<[f32; 4]> {
    None
}
pub fn screens() -> Vec<[f32; 4]> {
    Vec::new()
}
pub fn key_down(_: u32) -> bool {
    false
}
/// The character on this key; unknown here
pub fn key_char(_: u32) -> Option<char> {
    None
}

pub fn modifiers() -> u8 {
    0
}
pub fn set_wheel(_: u32, _: bool) {}
pub fn start_native(_: impl Fn(Native) + Send + Sync + 'static) {}
pub fn take_tray() -> (bool, bool) {
    (false, false)
}
pub fn first_instance() -> bool {
    true
}
pub fn autostart() -> bool {
    false
}
pub fn set_autostart(_: bool) {}
pub fn set_menu_entry(_: bool) {}
pub fn refresh_installed_version(_: &str) {}
pub fn beep(_: u32, _: u32) {}
pub fn open_folder(_: bool) {}
pub fn open_file(_: &std::path::Path) {}
pub fn show_in_folder(_: &std::path::Path) {}
pub fn places() -> crate::gallery::Places {
    Default::default()
}
pub fn target_folder(_: bool, _: Option<&str>) -> Result<PathBuf, String> {
    Err("not supported on this system yet".into())
}
pub fn local_time(_: std::time::SystemTime) -> [u16; 6] {
    [0; 6]
}
pub fn only_online(_: &std::path::Path) -> bool {
    false
}
pub fn thumbnail(_: &std::path::Path, _: u32, _: u32) -> Option<(usize, usize, Vec<u8>)> {
    None
}
pub fn video_length(_: &std::path::Path) -> Result<std::time::Duration, String> {
    Err("not supported on this system yet".into())
}
pub fn video_look(_: &std::path::Path) -> Result<crate::share::Look, String> {
    Err("not supported on this system yet".into())
}
pub fn video_frames(_: &std::path::Path, _: &[std::time::Duration], _: u32, _: &mut dyn FnMut(usize, Vec<u8>) -> bool) -> Result<(), String> {
    Err("not supported on this system yet".into())
}
pub fn can_hevc() -> bool {
    false
}
pub struct Player;
impl Player {
    pub fn open(_: &std::path::Path, _: impl Fn() + Send + Sync + 'static) -> Result<Player, String> {
        Err("not supported on this system yet".into())
    }
    pub fn failed(&self) -> bool {
        true
    }
    pub fn picture(&mut self) -> Option<eframe::egui::ColorImage> {
        None
    }
    pub fn waiting(&self) -> bool {
        false
    }
    pub fn length(&self) -> std::time::Duration {
        std::time::Duration::ZERO
    }
    pub fn position(&self) -> std::time::Duration {
        std::time::Duration::ZERO
    }
    pub fn seek(&mut self, _: std::time::Duration) {}
    pub fn playing(&self) -> bool {
        false
    }
    pub fn play(&mut self) {}
    pub fn pause(&mut self) {}
    pub fn volume(&mut self, _: f32) {}
}
pub fn cut_video(_: &std::path::Path, _: std::time::Duration, _: std::time::Duration, _: &std::path::Path, _: Option<&crate::share::Shape>, _: bool) -> Result<(), String> {
    Err("not supported on this system yet".into())
}
pub fn remove_tray() {}
pub fn is_running() -> bool {
    false
}
pub fn no_frame(_: &str) {}
pub fn cloak(_: &str, _: bool) {}
pub fn tray_hint(_: &str, _: &str) {}
pub fn fatal(text: &str) {
    eprintln!("{text}");
}
pub fn glass(_: &str) -> bool {
    false
}
