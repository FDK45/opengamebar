//! macOS und andere: Oberflaeche, Stimm-Erkennung und CS2-Meldungen laufen, der Rest fehlt noch.
use super::{Native, Usage};
use crate::config::Binding;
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

pub struct Recorder;
impl Recorder {
    pub fn start() -> Result<Self, String> {
        Err("not supported on this system yet".into())
    }
    pub fn stop(self) -> Result<PathBuf, String> {
        Err("not supported".into())
    }
}

pub fn screenshot() -> Result<PathBuf, String> {
    Err("not supported on this system yet".into())
}
pub fn system_is_german() -> bool {
    ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|v| std::env::var(v).ok().filter(|s| !s.is_empty())).is_some_and(|s| s.starts_with("de"))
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
pub fn modifiers() -> u8 {
    0
}
pub fn set_wheel(_: &[Binding], _: bool) {}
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
