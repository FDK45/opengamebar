//! Linux: audio via pactl (PulseAudio/PipeWire), media via MPRIS (busctl), keys and
//! screen via X11, recording via ffmpeg. Under Wayland a program cannot see other
//! programs' keys; there, shortcuts and recording stay limited to X11 games.
use super::{Native, Usage};
use crate::config::{ALT, CTRL, SHIFT, VOLUME_DOWN, VOLUME_UP, WIN};
use crate::engine::Track;
use crate::i18n::tr;
use crate::messages::Incoming;
use crate::reminders::Battery;
use serde_json::Value;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;

pub const SUPPORTED: bool = true;
/// Without an icon next to the clock a closed window could not be found again
pub const TRAY: bool = false;

fn output(program: &str, arguments: &[&str]) -> Option<String> {
    let out = Command::new(program).args(arguments).env("LC_ALL", "C").stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

/// Local time, hour and minute
pub fn clock() -> (u8, u8) {
    let read = || {
        let text = output("date", &["+%H:%M"])?;
        let (hour, minute) = text.trim().split_once(':')?;
        Some((hour.parse().ok()?, minute.parse().ok()?))
    };
    read().unwrap_or((12, 0))
}

/// Is one of these programs running? Only the names in /proc are read.
pub fn running(names: &[&str]) -> bool {
    let processes = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    processes.filter_map(|p| std::fs::read_to_string(p.path().join("comm")).ok()).any(|name| names.contains(&name.trim().to_lowercase().as_str()))
}

pub fn batteries() -> Vec<Battery> {
    batteries_in(std::path::Path::new("/sys/class/power_supply"))
}

fn batteries_in(folder: &std::path::Path) -> Vec<Battery> {
    let mut all: Vec<Battery> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|supply| {
            let read = |name: &str| std::fs::read_to_string(supply.path().join(name)).ok().map(|t| t.trim().to_string());
            let own = read("scope").as_deref() != Some("Device");
            (read("type")? == "Battery").then(|| Battery {
                name: if own { "Laptop".into() } else { read("model_name").filter(|n| !n.is_empty()).unwrap_or_else(|| supply.file_name().to_string_lossy().into_owned()) },
                percent: read("capacity").and_then(|p| p.parse().ok()),
                weak: matches!(read("capacity_level").as_deref(), Some("Low" | "Critical")),
                charging: matches!(read("status").as_deref(), Some("Charging" | "Full")),
            })
        })
        .collect();
    all.sort_by(|a, b| a.name.cmp(&b.name));
    all
}

/// Name of the device for the sound of all programs, or of the microphone
pub fn default_device(sound: bool) -> Option<String> {
    let (which, list) = if sound { ("get-default-sink", "sinks") } else { ("get-default-source", "sources") };
    let id = output("pactl", &[which])?.trim().to_string();
    let all: Value = serde_json::from_str(&output("pactl", &["-f", "json", "list", list])?).ok()?;
    let device = all.as_array()?.iter().find(|d| d["name"] == id.as_str())?;
    let name = device["description"].as_str().filter(|n| !n.is_empty()).unwrap_or(&id);
    (id != crate::filter::SOURCE).then(|| name.to_string())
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

// ---------------------------------------------------------------- Messages

/// Listens on the session bus to what programs send to the desktop's notifications.
#[derive(Default)]
pub struct Inbox {
    monitor: Option<(Child, Receiver<Incoming>)>,
    failed: bool,
}

impl Inbox {
    pub fn allowed(&mut self) -> bool {
        let installed = || std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|folder| folder.join("dbus-monitor").is_file()));
        !self.failed && (self.monitor.is_some() || installed())
    }

    pub fn pause(&mut self) {
        if let Some((mut child, _)) = self.monitor.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    pub fn read(&mut self, wanted: &dyn Fn(&str) -> bool) -> Vec<Incoming> {
        if self.monitor.is_none() {
            self.monitor = monitor();
        }
        let Some((child, incoming)) = &mut self.monitor else {
            self.failed = true;
            return Vec::new();
        };
        // without a session bus it ends at once
        self.failed = !matches!(child.try_wait(), Ok(None));
        incoming.try_iter().filter(|n| wanted(&n.app)).collect()
    }
}

impl Drop for Inbox {
    fn drop(&mut self) {
        self.pause();
    }
}

fn monitor() -> Option<(Child, Receiver<Incoming>)> {
    // not as text: there, a message with line breaks could pretend to be another one
    let rule = "type='method_call',interface='org.freedesktop.Notifications',member='Notify'";
    let mut child = Command::new("dbus-monitor").args(["--session", "--binary", rule]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut stream = std::io::BufReader::new(child.stdout.take()?);
    let (sender, receiver) = channel();
    std::thread::spawn(move || {
        while let Ok(message) = bus_message(&mut stream) {
            if let Some(new) = message.as_ref().and_then(|(body, little)| notification(body, *little))
                && sender.send(new).is_err()
            {
                return;
            }
        }
    });
    Some((child, receiver))
}

/// Reads values in the format of D-Bus, where each starts at a multiple of its size
struct Wire<'a> {
    bytes: &'a [u8],
    at: usize,
    little: bool,
}

impl<'a> Wire<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let part = self.bytes.get(self.at..self.at.checked_add(count)?)?;
        self.at += count;
        Some(part)
    }

    fn number(&mut self) -> Option<u32> {
        self.at = self.at.next_multiple_of(4);
        let four = self.take(4)?.try_into().ok()?;
        Some(if self.little { u32::from_le_bytes(four) } else { u32::from_be_bytes(four) })
    }

    fn text(&mut self) -> Option<&'a [u8]> {
        let length = self.number()? as usize;
        let text = self.take(length)?;
        self.take(1)?;
        Some(text)
    }
}

/// The body and byte order of the next message on the bus, None if it is not a notification
fn bus_message(stream: &mut impl std::io::Read) -> std::io::Result<Option<(Vec<u8>, bool)>> {
    let mut head = [0; 16];
    stream.read_exact(&mut head)?;
    let mut wire = Wire { bytes: &head, at: 4, little: head[0] == b'l' };
    let mut next = || wire.number().unwrap_or(0) as usize;
    let (body, _serial, fields) = (next(), next(), next());
    // the limit of D-Bus itself is 128 MiB for everything
    if body > 1 << 27 || fields > 1 << 26 {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let start = fields.next_multiple_of(8);
    let mut rest = vec![0; start + body];
    stream.read_exact(&mut rest)?;
    let little = head[0] == b'l';
    let notify = head[1] == 1 && member(&rest[..fields], little) == Some(b"Notify");
    Ok(notify.then(|| (rest.split_off(start), little)))
}

/// Name of the function a message calls
fn member(fields: &[u8], little: bool) -> Option<&[u8]> {
    let mut wire = Wire { bytes: fields, at: 0, little };
    loop {
        wire.at = wire.at.next_multiple_of(8);
        let code = wire.take(1)?[0];
        let length = wire.take(1)?[0] as usize;
        let kind = wire.take(length + 1)?;
        match kind[0] {
            b's' | b'o' => {
                let text = wire.text()?;
                if code == 3 {
                    return Some(text);
                }
            }
            b'g' => {
                let length = wire.take(1)?[0] as usize;
                wire.take(length + 1)?;
            }
            b'u' => {
                wire.number()?;
            }
            _ => return None,
        }
    }
}

/// Program, number of the one it replaces, icon, title, text
fn notification(body: &[u8], little: bool) -> Option<Incoming> {
    let mut wire = Wire { bytes: body, at: 0, little };
    let text = |t: &[u8]| String::from_utf8_lossy(t).into_owned();
    let app = text(wire.text()?);
    wire.number()?;
    wire.text()?;
    Some(Incoming { app, title: text(wire.text()?), text: without_markup(&text(wire.text()?)) })
}

/// The text may contain a few simple tags
fn without_markup(text: &str) -> String {
    let mut plain = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        plain.push_str(&rest[..start]);
        rest = &rest[start..];
        let name = rest[1..].trim_start_matches('/');
        let name = &name[..name.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(name.len())];
        match rest.find('>') {
            Some(end) if ["b", "i", "u", "a", "img", "br"].contains(&name) => {
                if name == "br" {
                    plain.push(' ');
                }
                rest = &rest[end + 1..];
            }
            _ => {
                plain.push('<');
                rest = &rest[1..];
            }
        }
    }
    plain.push_str(rest);
    plain.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#39;", "'").replace("&amp;", "&")
}

pub fn open_notification_settings() {}
pub fn open_sound_settings() {
    let all: [&[&str]; 4] = [&["pavucontrol", "--tab=3"], &["pavucontrol-qt", "--tab=3"], &["gnome-control-center", "sound"], &["systemsettings", "kcm_pulseaudio"]];
    if let Some(mut child) = all.iter().find_map(|c| Command::new(c[0]).args(&c[1..]).stdin(Stdio::null()).spawn().ok()) {
        std::thread::spawn(move || child.wait());
    }
}

// ---------------------------------------------------------------- Audio

#[derive(Clone)]
pub struct Session {
    pub id: String,
    pub app: String,
    pub active: bool,
    pub muted: bool,
    pub volume: f32,
    index: String,
    mic: bool,
}

impl Session {
    /// pactl has no peak level; so on Linux only TeamSpeak reports who is talking
    pub fn peak(&self) -> f32 {
        0.0
    }

    fn set(&self, what: &str, value: &str) -> bool {
        let command = format!("set-{}-{what}", if self.mic { "source-output" } else { "sink-input" });
        output("pactl", &[&command, &self.index, value]).is_some()
    }

    pub fn set_volume(&self, volume: f32) -> bool {
        self.set("volume", &format!("{:.0}%", volume.clamp(0.0, 1.0) * 100.0))
    }

    pub fn set_mute(&self, mute: bool) -> bool {
        self.set("mute", if mute { "1" } else { "0" })
    }
}

pub fn sessions(mic: bool) -> Vec<Session> {
    output("pactl", &["-f", "json", "list", if mic { "source-outputs" } else { "sink-inputs" }]).map(|t| parse_sessions(&t, mic)).unwrap_or_default()
}

fn parse_sessions(text: &str, mic: bool) -> Vec<Session> {
    let Ok(Value::Array(list)) = serde_json::from_str(text) else { return Vec::new() };
    list.iter()
        .filter_map(|s| {
            let property = |name: &str| s["properties"][name].as_str().filter(|v| !v.is_empty());
            let app = property("application.process.binary").or(property("application.name"))?;
            let app = app.rsplit(['/', '\\']).next()?.trim_end_matches(".exe").to_lowercase();
            // channels can differ in volume, the loudest one counts
            let volume = s["volume"].as_object()?.values().filter_map(|c| c["value_percent"].as_str()?.trim_end_matches('%').trim().parse::<f32>().ok()).fold(0.0, f32::max);
            Some(Session {
                id: format!("{app}:{}", property("media.name").unwrap_or_default()),
                active: !s["corked"].as_bool().unwrap_or(false),
                muted: s["mute"].as_bool()?,
                volume: volume / 100.0,
                index: s["index"].as_u64()?.to_string(),
                app,
                mic,
            })
        })
        .collect()
}

// ---------------------------------------------------------------- Media

#[derive(Default)]
pub struct Media {}

const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const OBJECT: &str = "/org/mpris/MediaPlayer2";

impl Media {
    fn player(&self, player: &str, only: bool) -> Option<String> {
        let list: Value = serde_json::from_str(&output("busctl", &["--user", "--json=short", "list"])?).ok()?;
        let names: Vec<&str> = list.as_array()?.iter().filter_map(|n| n["name"].as_str()).filter(|n| n.starts_with("org.mpris.MediaPlayer2.")).collect();
        let found = names.iter().find(|n| n.contains(player));
        if only { found } else { found.or(names.first()) }.map(|n| n.to_string())
    }

    pub fn track(&mut self, player: &str, only: bool) -> Option<Track> {
        let player = self.player(player, only)?;
        let text = output("busctl", &["--user", "--json=short", "get-property", &player, OBJECT, PLAYER, "PlaybackStatus", "Metadata"])?;
        parse_track(&text)
    }

    fn call(&self, player: &str, only: bool, method: &str) {
        if let Some(player) = self.player(player, only) {
            output("busctl", &["--user", "call", &player, OBJECT, PLAYER, method]);
        }
    }

    pub fn set_playing(&mut self, player: &str, play: bool) {
        self.call(player, true, if play { "Play" } else { "Pause" });
    }

    pub fn toggle(&mut self, player: &str) {
        self.call(player, false, "PlayPause");
    }

    pub fn next(&mut self, player: &str) {
        self.call(player, false, "Next");
    }

    pub fn previous(&mut self, player: &str) {
        self.call(player, false, "Previous");
    }
}

/// One JSON line per property: first the state, then the track data
fn parse_track(text: &str) -> Option<Track> {
    let mut lines = text.lines().map(|l| serde_json::from_str::<Value>(l).unwrap_or_default());
    let status = lines.next()?;
    let data = lines.next().unwrap_or_default();
    let field = |name: &str| data["data"][name]["data"].clone();
    let artists: Vec<String> = field("xesam:artist").as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
    Some(Track { title: field("xesam:title").as_str().unwrap_or_default().into(), artist: artists.join(", "), playing: status["data"].as_str()? == "Playing" })
}

// ---------------------------------------------------------------- Performance

pub struct Perf {
    times: (u64, u64),
}

/// (idle, total) from the first line of /proc/stat
fn cpu_times(text: &str) -> (u64, u64) {
    let numbers: Vec<u64> = text.lines().next().unwrap_or_default().split_whitespace().skip(1).take(8).filter_map(|n| n.parse().ok()).collect();
    (numbers.iter().skip(3).take(2).sum(), numbers.iter().sum())
}

fn memory(text: &str) -> f32 {
    let value = |name: &str| text.lines().find_map(|l| l.strip_prefix(name)?.split_whitespace().next()?.parse::<f32>().ok());
    match (value("MemTotal:"), value("MemAvailable:")) {
        (Some(total), Some(free)) if total > 0.0 => 100.0 * (1.0 - free / total),
        _ => 0.0,
    }
}

#[allow(clippy::new_without_default)]
impl Perf {
    pub fn new() -> Self {
        Perf { times: cpu_times(&std::fs::read_to_string("/proc/stat").unwrap_or_default()) }
    }

    pub fn read(&mut self) -> Usage {
        let now = cpu_times(&std::fs::read_to_string("/proc/stat").unwrap_or_default());
        let (idle, total) = (now.0.saturating_sub(self.times.0), now.1.saturating_sub(self.times.1));
        self.times = now;
        // AMD and Intel; NVIDIA does not provide the value here
        let gpu = (0..4).find_map(|i| std::fs::read_to_string(format!("/sys/class/drm/card{i}/device/gpu_busy_percent")).ok()?.trim().parse().ok());
        Usage { cpu: if total > 0 { 100.0 * (1.0 - idle as f32 / total as f32) } else { 0.0 }, ram: memory(&std::fs::read_to_string("/proc/meminfo").unwrap_or_default()), gpu }
    }
}

// ---------------------------------------------------------------- X11

struct X {
    connection: RustConnection,
    root: Window,
    active: Atom,
    pid: Atom,
    /// keycode -> Windows virtual key code, which everything else works with
    keys: Vec<(u8, u32)>,
}

/// X11 keysyms to Windows virtual key codes
fn virtual_key(sym: u32) -> Option<u32> {
    Some(match sym {
        0x30..=0x39 | 0x41..=0x5A | 0x20 => sym,
        0x61..=0x7A => sym - 0x20,
        0xFFBE..=0xFFD5 => sym - 0xFFBE + 0x70, // F1-F24
        0xFFB0..=0xFFB9 => sym - 0xFFB0 + 0x60,
        0xFF08 => 0x08,
        0xFF09 => 0x09,
        0xFF0D => 0x0D,
        0xFF13 => 0x13,
        0xFFE5 => 0x14,
        0xFF1B => 0x1B,
        0xFF55 => 0x21,
        0xFF56 => 0x22,
        0xFF57 => 0x23,
        0xFF50 => 0x24,
        0xFF51 => 0x25,
        0xFF52 => 0x26,
        0xFF53 => 0x27,
        0xFF54 => 0x28,
        0xFF61 => 0x2C,
        0xFF63 => 0x2D,
        0xFFFF => 0x2E,
        0xFFAA => 0x6A,
        0xFFAB => 0x6B,
        0xFFAD => 0x6D,
        0xFFAE | 0xFFAC => 0x6E,
        0xFFAF => 0x6F,
        0xFFE1 => 0xA0,
        0xFFE2 => 0xA1,
        0xFFE3 => 0xA2,
        0xFFE4 => 0xA3,
        0xFFE9 => 0xA4,
        0xFFEA => 0xA5,
        0xFFEB => 0x5B,
        0xFFEC => 0x5C,
        0x1008FF12 => 0xAD,
        0x1008FF11 => VOLUME_DOWN,
        0x1008FF13 => VOLUME_UP,
        0x1008FF17 => 0xB0,
        0x1008FF16 => 0xB1,
        0x1008FF14 => 0xB3,
        _ => return None,
    })
}

impl X {
    fn open() -> Option<X> {
        let (connection, screen) = x11rb::connect(None).ok()?;
        let root = connection.setup().roots.get(screen)?.root;
        let atom = |name: &[u8]| connection.intern_atom(false, name).ok()?.reply().ok().map(|r| r.atom);
        let (active, pid) = (atom(b"_NET_ACTIVE_WINDOW")?, atom(b"_NET_WM_PID")?);
        let (first, last) = (connection.setup().min_keycode, connection.setup().max_keycode);
        let map = connection.get_keyboard_mapping(first, last - first + 1).ok()?.reply().ok()?;
        let width = map.keysyms_per_keycode.max(1) as usize;
        // with a numpad, the digits only come second
        let keys = map
            .keysyms
            .chunks(width)
            .enumerate()
            .filter_map(|(i, syms)| {
                let keypad = syms.iter().find(|s| (0xFFAA..=0xFFB9).contains(*s));
                keypad.or(syms.first()).and_then(|s| virtual_key(*s)).map(|vk| (first + i as u8, vk))
            })
            .collect();
        Some(X { connection, root, active, pid, keys })
    }

    fn number(&self, window: Window, property: Atom) -> Option<u32> {
        self.connection.get_property(false, window, property, AtomEnum::ANY, 0, 1).ok()?.reply().ok()?.value32()?.next()
    }

    fn front(&self) -> Option<Window> {
        self.number(self.root, self.active).filter(|w| *w != 0)
    }

    fn codes(&self, vk: u32) -> impl Iterator<Item = u8> + '_ {
        self.keys.iter().filter(move |(_, k)| *k == vk).map(|(code, _)| *code)
    }

    fn down(&self, state: &[u8], vk: u32) -> bool {
        // like Windows: 0x10 to 0x12 mean Shift, Ctrl and Alt on both sides; right Alt is
        // left out, on many keyboards it is AltGr
        let sides = match vk {
            0x10 => [0xA0, 0xA1],
            0x11 => [0xA2, 0xA3],
            0x12 => [0xA4, 0xA4],
            _ => [vk, vk],
        };
        sides.iter().any(|vk| self.codes(*vk).any(|c| state[c as usize / 8] & (1 << (c % 8)) != 0))
    }
}

fn x() -> Option<&'static X> {
    static DISPLAY: OnceLock<Option<X>> = OnceLock::new();
    DISPLAY.get_or_init(X::open).as_ref()
}

/// Key state, at most 5 ms old: one query is enough for all keys.
fn keymap(x: &X) -> [u8; 32] {
    static LAST: std::sync::Mutex<Option<(Instant, [u8; 32])>> = std::sync::Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    match *last {
        Some((at, keys)) if at.elapsed() < Duration::from_millis(5) => keys,
        _ => {
            let keys = x.connection.query_keymap().ok().and_then(|c| c.reply().ok()).map_or([0; 32], |r| r.keys);
            *last = Some((Instant::now(), keys));
            keys
        }
    }
}

pub fn key_down(vk: u32) -> bool {
    let Some(x) = x() else { return false };
    if vk == 0x04 {
        // X11 reports only the first three mouse buttons as state
        return x.connection.query_pointer(x.root).ok().and_then(|c| c.reply().ok()).is_some_and(|r| r.mask.contains(KeyButMask::BUTTON2));
    }
    x.down(&keymap(x), vk)
}

/// The character on this key; unknown here
pub fn key_char(_: u32) -> Option<char> {
    None
}

pub fn modifiers() -> u8 {
    let Some(x) = x() else { return 0 };
    let keys = keymap(x);
    [(0x11, CTRL), (0x12, ALT), (0x10, SHIFT), (0x5B, WIN), (0x5C, WIN)].iter().filter(|(vk, _)| x.down(&keys, *vk)).fold(0, |m, (_, bit)| m | bit)
}

fn pressed_with(state: KeyButMask) -> u8 {
    [(KeyButMask::CONTROL, CTRL), (KeyButMask::MOD1, ALT), (KeyButMask::SHIFT, SHIFT), (KeyButMask::MOD4, WIN)]
        .iter()
        .filter(|(mask, _)| state.contains(*mask))
        .fold(0, |m, (_, bit)| m | bit)
}

pub fn front_app() -> String {
    let read = || {
        let x = x()?;
        let pid = x.number(x.front()?, x.pid)?;
        // for Proton games exe is the launcher, comm the name of the game
        std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()
    };
    read().map(|n| n.trim().trim_end_matches(".exe").to_lowercase()).unwrap_or_default()
}

/// Nothing is read from the game itself except name and start path in /proc.
pub fn front() -> crate::games::Front {
    let app = front_app();
    let path = || {
        let x = x()?;
        let pid = x.number(x.front()?, x.pid)?;
        // under Proton the game's path is only in the command line
        let line = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
        let program = std::fs::read_link(format!("/proc/{pid}/exe")).ok().map(|p| p.display().to_string()).unwrap_or_default();
        Some(format!("{program} {}", String::from_utf8_lossy(line.split(|b| *b == 0).next()?)))
    };
    let covers = || {
        let (x, [_, _, width, height]) = (x()?, game_screen()?);
        let size = x.connection.get_geometry(x.front()?).ok()?.reply().ok()?;
        Some(size.width as f32 >= width && size.height as f32 >= height)
    };
    crate::games::Front { path: path().unwrap_or_default(), fullscreen: covers().unwrap_or(false), listed: false, app }
}

pub fn game_screen() -> Option<[f32; 4]> {
    let x = x()?;
    let monitors = x.connection.randr_get_monitors(x.root, true).ok()?.reply().ok()?.monitors;
    let center = x.front().and_then(|w| {
        let size = x.connection.get_geometry(w).ok()?.reply().ok()?;
        let at = x.connection.translate_coordinates(w, x.root, size.width as i16 / 2, size.height as i16 / 2).ok()?.reply().ok()?;
        Some((at.dst_x, at.dst_y))
    });
    let holds = |m: &&x11rb::protocol::randr::MonitorInfo| {
        center.is_some_and(|(cx, cy)| (m.x..m.x.saturating_add(m.width as i16)).contains(&cx) && (m.y..m.y.saturating_add(m.height as i16)).contains(&cy))
    };
    let m = monitors.iter().find(holds).or(monitors.iter().find(|m| m.primary)).or(monitors.first())?;
    Some([m.x as f32, m.y as f32, m.width as f32, m.height as f32])
}

/// All screens, same values as `game_screen`
pub fn screens() -> Vec<[f32; 4]> {
    let monitors = || Some(x()?.connection.randr_get_monitors(x()?.root, true).ok()?.reply().ok()?.monitors);
    monitors().unwrap_or_default().iter().map(|m| [m.x as f32, m.y as f32, m.width as f32, m.height as f32]).collect()
}

/// One bit per combination: lower 16 for quieter, upper 16 for louder.
static WHEEL: AtomicU32 = AtomicU32::new(0);
static CAPTURING: AtomicBool = AtomicBool::new(false);
static OPEN: AtomicBool = AtomicBool::new(false);

pub fn set_wheel(mask: u32, capturing: bool) {
    WHEEL.store(mask, Ordering::Relaxed);
    CAPTURING.store(capturing, Ordering::Relaxed);
}

fn mask(mods: u8) -> ModMask {
    [(CTRL, ModMask::CONTROL), (ALT, ModMask::M1), (SHIFT, ModMask::SHIFT), (WIN, ModMask::M4)]
        .iter()
        .filter(|(bit, _)| mods & bit != 0)
        .fold(ModMask::from(0u16), |m, (_, x)| m | *x)
}

/// Grabs the assigned volume keys so the desktop environment does not act on them too.
pub fn start_native(callback: impl Fn(Native) + Send + Sync + 'static) {
    std::thread::spawn(move || {
        let Some(x) = X::open() else { return };
        let mut grabbed = 0;
        loop {
            let wanted = if CAPTURING.load(Ordering::Relaxed) { u32::MAX } else { WHEEL.load(Ordering::Relaxed) };
            if wanted != grabbed {
                for bit in 0..32 {
                    let (key, mods) = (if bit < 16 { VOLUME_DOWN } else { VOLUME_UP }, mask(bit as u8 & 15));
                    for code in x.codes(key) {
                        // Caps Lock and Num Lock must not get in the way
                        for lock in [ModMask::from(0u16), ModMask::LOCK, ModMask::M2, ModMask::LOCK | ModMask::M2] {
                            if wanted & (1 << bit) != 0 {
                                let _ = x.connection.grab_key(true, x.root, mods | lock, code, GrabMode::ASYNC, GrabMode::ASYNC).map(|c| c.ignore_error());
                            } else {
                                let _ = x.connection.ungrab_key(code, x.root, mods | lock).map(|c| c.ignore_error());
                            }
                        }
                    }
                }
                let _ = x.connection.flush();
                grabbed = wanted;
            }
            while let Ok(Some(event)) = x.connection.poll_for_event() {
                if let Event::KeyPress(press) = event
                    && let Some((_, key)) = x.keys.iter().find(|(code, _)| *code == press.detail)
                {
                    // state at the moment of the press; by now the keys may already be released
                    callback(Native { key: *key, mods: pressed_with(press.state) });
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    });
}

// ---------------------------------------------------------------- Recording

fn known_folder(kind: &str, fallback: &str) -> PathBuf {
    output("xdg-user-dir", &[kind]).map(|t| PathBuf::from(t.trim())).filter(|p| p.is_absolute() && *p != home()).unwrap_or_else(|| home().join(fallback))
}

pub fn places() -> crate::gallery::Places {
    crate::gallery::Places {
        videos: Some(known_folder("VIDEOS", "Videos")),
        pictures: Some(known_folder("PICTURES", "Pictures")),
        documents: Some(known_folder("DOCUMENTS", "Documents")),
        captures: None,
    }
}

/// Our folder, with one of its own for each game
pub fn target_folder(video: bool, game: Option<&str>) -> Result<PathBuf, String> {
    let base = if video { known_folder("VIDEOS", "Videos") } else { known_folder("PICTURES", "Pictures") };
    let folder = base.join("OpenGameBar").join(crate::gallery::folder_name(game.unwrap_or("")));
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    Ok(folder)
}

pub fn open_folder(video: bool) {
    if let Ok(path) = target_folder(video, None) {
        open_file(&path);
    }
}

/// Opens a file with the program the user chose for it
pub fn open_file(path: &std::path::Path) {
    if let Ok(mut child) = Command::new("xdg-open").arg(path).stdin(Stdio::null()).spawn() {
        std::thread::spawn(move || child.wait());
    }
}

/// Shows a file selected in its folder, or at least the folder
pub fn show_in_folder(path: &std::path::Path) {
    let mut uri = String::from("file://");
    for b in path.as_os_str().as_encoded_bytes() {
        let plain = b.is_ascii_alphanumeric() || b"/-_.~".contains(b);
        uri.push_str(&if plain { char::from(*b).to_string() } else { format!("%{b:02X}") });
    }
    let list = format!("array:string:{uri}");
    let to = ["--session", "--print-reply", "--dest=org.freedesktop.FileManager1", "/org/freedesktop/FileManager1", "org.freedesktop.FileManager1.ShowItems", &list, "string:"];
    if output("dbus-send", &to).is_none() {
        open_file(path.parent().unwrap_or(path));
    }
}

/// `struct tm` of the C library
#[repr(C)]
#[derive(Default)]
struct Calendar {
    second: i32,
    minute: i32,
    hour: i32,
    day: i32,
    month: i32,
    year: i32,
    rest: [i32; 3],
    offset: i64,
    zone: usize,
}

/// Year, month, day, hour, minute, second where the user is
pub fn local_time(time: std::time::SystemTime) -> [u16; 6] {
    unsafe extern "C" {
        fn localtime_r(time: *const i64, result: *mut Calendar) -> *mut Calendar;
    }
    let seconds = time.duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as i64;
    let mut t = Calendar::default();
    unsafe { localtime_r(&seconds, &mut t) };
    [t.year + 1900, t.month + 1, t.day, t.hour, t.minute, t.second].map(|v| v as u16)
}

pub fn only_online(_: &std::path::Path) -> bool {
    false
}

/// Small picture of a video: width, height, RGBA. Pictures are read directly.
pub fn thumbnail(path: &std::path::Path, width: u32, _height: u32) -> Option<(usize, usize, Vec<u8>)> {
    if !matches!(path.extension()?.to_str()?.to_lowercase().as_str(), "mp4" | "mkv" | "mov" | "webm") {
        return None;
    }
    // very short videos have nothing after one second
    let data = [1, 0].into_iter().find_map(|s| video_frame(path, Duration::from_secs(s), width).ok())?;
    let picture = image::load_from_memory(&data).ok()?.into_rgba8();
    Some((picture.width() as usize, picture.height() as usize, picture.into_raw()))
}

fn run(command: &mut Command) -> Result<Vec<u8>, String> {
    let out = command.stdin(Stdio::null()).output().map_err(|_| tr("ffmpeg is not installed", "ffmpeg ist nicht installiert").to_string())?;
    if out.status.success() { Ok(out.stdout) } else { Err(String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("ffmpeg").to_string()) }
}

pub fn video_length(path: &std::path::Path) -> Result<Duration, String> {
    let text = run(Command::new("ffprobe").args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0"]).arg(path))?;
    let seconds = String::from_utf8_lossy(&text).trim().parse::<f64>().ok();
    seconds.and_then(|s| Duration::try_from_secs_f64(s).ok()).ok_or_else(|| tr("This video cannot be read", "Dieses Video lässt sich nicht lesen").into())
}

pub fn video_look(path: &std::path::Path) -> Result<crate::share::Look, String> {
    let ask = ["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height,avg_frame_rate", "-of", "csv=p=0"];
    let text = run(Command::new("ffprobe").args(ask).arg(path))?;
    let text = String::from_utf8_lossy(&text);
    let mut parts = text.trim().split([',', '/']).filter_map(|n| n.parse::<f32>().ok());
    let mut next = || parts.next().ok_or_else(|| tr("This video cannot be read", "Dieses Video lässt sich nicht lesen").to_string());
    let (width, height, frames, seconds) = (next()? as u32, next()? as u32, next()?, next()?);
    let fps = if seconds > 0.0 && frames > 0.0 { frames / seconds } else { 30.0 };
    Ok(crate::share::Look { width, height, fps })
}

/// The pictures shown at these moments, as compressed image files, one after the other until `take` returns false
pub fn video_frames(path: &std::path::Path, times: &[Duration], width: u32, take: &mut dyn FnMut(usize, Vec<u8>) -> bool) -> Result<(), String> {
    for (i, at) in times.iter().enumerate() {
        // the very end has no picture
        let Ok(data) = video_frame(path, *at, width).or_else(|_| video_frame(path, at.saturating_sub(Duration::from_millis(200)), width)) else { continue };
        if !take(i, data) {
            break;
        }
    }
    Ok(())
}

/// Can this computer write H.265?
pub fn can_hevc() -> bool {
    static CAN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CAN.get_or_init(|| output("ffmpeg", &["-hide_banner", "-encoders"]).is_some_and(|all| all.contains("libx265")))
}

fn video_frame(path: &std::path::Path, at: Duration, width: u32) -> Result<Vec<u8>, String> {
    let (at, scale) = (format!("{:.3}", at.as_secs_f64()), format!("scale='min({width},iw)':-2"));
    let data =
        run(Command::new("ffmpeg").args(["-loglevel", "error", "-ss", &at, "-i"]).arg(path).args(["-frames:v", "1", "-vf", &scale, "-f", "image2pipe", "-c:v", "png", "-"]))?;
    if data.is_empty() { Err(tr("There is no picture at this moment", "An dieser Stelle gibt es kein Bild").into()) } else { Ok(data) }
}

/// Writes the part between `start` and `end` as a new file.
pub fn cut_video(path: &std::path::Path, start: Duration, end: Duration, target: &std::path::Path, shape: Option<&crate::share::Shape>, hevc: bool) -> Result<(), String> {
    let time = |t: Duration| format!("{:.3}", t.as_secs_f64());
    let (start, length) = (time(start), time(end.saturating_sub(start)));
    let mut command = Command::new("ffmpeg");
    command.args(["-loglevel", "error", "-y", "-ss", &start, "-i"]).arg(path).args(["-t", &length]);
    if hevc {
        // the tag that Apple devices ask for
        command.args(["-c:v", "libx265", "-tag:v", "hvc1", "-x265-params", "log-level=error"]);
    } else {
        command.args(["-c:v", "libx264"]);
    }
    command.args(["-pix_fmt", "yuv420p", "-c:a", "aac", "-movflags", "+faststart"]);
    match shape {
        None => {
            command.args(["-preset", "veryfast", "-crf", if hevc { "22" } else { "18" }, "-b:a", "192k"]);
        }
        Some(s) => {
            let picture = format!("fps={},scale={}:{}", s.look.fps, s.look.width, s.look.height);
            let (video, buffer, audio) = (s.video.to_string(), (u64::from(s.video) * 2).to_string(), s.audio.to_string());
            command.args(["-preset", "medium", "-vf", &picture, "-b:v", &video, "-maxrate", &video, "-bufsize", &buffer, "-b:a", &audio]);
        }
    }
    run(command.arg(target)).map(|_| ())
}

pub fn file_name(extension: &str) -> String {
    let time = output("date", &["+%Y-%m-%d %H-%M-%S"]).unwrap_or_default();
    format!("{}.{extension}", time.trim())
}

/// Bytes that are still free where this folder is
pub fn free_space(folder: &std::path::Path) -> Option<u64> {
    let text = output("df", &["-Pk", folder.to_str()?])?;
    text.lines().nth(1)?.split_whitespace().nth(3)?.parse::<u64>().ok().map(|kilobytes| kilobytes * 1024)
}

fn ffmpeg(rate: &str) -> Result<Command, String> {
    let [x, y, w, h] = game_screen().ok_or(tr("needs an X11 session", "braucht eine X11-Sitzung"))?;
    let display = std::env::var("DISPLAY").unwrap_or_default();
    let mut command = Command::new("ffmpeg");
    // even side lengths for H.264
    let size = format!("{}x{}", w as u32 & !1, h as u32 & !1);
    command.args(["-loglevel", "error", "-y", "-f", "x11grab", "-framerate", rate, "-video_size", &size, "-i", &format!("{display}+{x},{y}")]);
    command.stdout(Stdio::null()).stderr(Stdio::piped());
    Ok(command)
}

fn start(command: &mut Command) -> Result<Child, String> {
    command.spawn().map_err(|_| tr("ffmpeg is not installed", "ffmpeg ist nicht installiert").into())
}

fn complaint(child: &mut Child) -> String {
    let mut text = String::new();
    if let Some(errors) = &mut child.stderr {
        let _ = errors.read_to_string(&mut text);
    }
    text.lines().last().unwrap_or("ffmpeg").to_string()
}

pub fn screenshot(game: Option<&str>) -> Result<PathBuf, String> {
    let path = target_folder(false, game)?.join(file_name("png"));
    let mut child = start(ffmpeg("30")?.args(["-frames:v", "1"]).arg(&path).stdin(Stdio::null()))?;
    match child.wait() {
        Ok(status) if status.success() => Ok(path),
        _ => Err(complaint(&mut child)),
    }
}

pub struct Recorder {
    child: Child,
    path: PathBuf,
    /// whether sound and voice are part of it at all
    heard: (bool, bool),
}

impl Recorder {
    /// The file that is being written
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// Only whether it was possible to include them. ffmpeg does not tell more while it is running.
    pub fn heard(&self) -> (bool, bool) {
        self.heard
    }

    pub fn has_voice(&self) -> bool {
        self.heard.1
    }

    pub fn start(game: Option<&str>, voice: Option<crate::filter::Voice>) -> Result<Self, String> {
        let path = target_folder(true, game)?.join(file_name("mp4"));
        let (child, heard) = record(voice.as_ref(), |command| {
            command.args(["-preset", "veryfast", "-crf", "21"]).arg(&path);
        })?;
        Ok(Recorder { child, path, heard })
    }

    pub fn stop(mut self) -> Result<PathBuf, String> {
        // "q" lets ffmpeg finish the file cleanly
        if let Some(mut input) = self.child.stdin.take() {
            let _ = input.write_all(b"q");
        }
        match self.child.wait() {
            Ok(status) if status.success() => Ok(self.path),
            _ => Err(complaint(&mut self.child)),
        }
    }
}

/// Starts ffmpeg with the screen, all sound and the voice. `target` adds quality and destination.
/// Returns also whether sound and voice are part of it.
fn record(voice: Option<&crate::filter::Voice>, target: impl Fn(&mut Command)) -> Result<(Child, (bool, bool)), String> {
    let mut error = String::new();
    // whatever cannot be recorded is left out: first the voice, then all sound
    let mut attempts = vec![(true, voice), (true, None), (false, None)];
    attempts.dedup_by_key(|(sound, voice)| (*sound, voice.is_some()));
    for (sound, voice) in attempts {
        let mut command = ffmpeg("60")?;
        if sound {
            command.args(["-f", "pulse", "-i", "@DEFAULT_MONITOR@"]);
            if let Some(voice) = voice {
                let source = if voice.cleaned { crate::filter::SOURCE } else { "@DEFAULT_SOURCE@" };
                command.args(["-f", "pulse", "-i", source, "-filter_complex", "[1:a][2:a]amix=inputs=2:duration=longest:normalize=0[a]", "-map", "0:v", "-map", "[a]"]);
            }
            command.args(["-c:a", "aac", "-b:a", "160k"]);
        }
        command.args(["-c:v", "libx264", "-pix_fmt", "yuv420p"]).stdin(Stdio::piped());
        target(&mut command);
        let mut child = start(&mut command)?;
        std::thread::sleep(Duration::from_millis(500));
        if let Ok(None) = child.try_wait() {
            return Ok((child, (sound, voice.is_some())));
        }
        error = complaint(&mut child);
    }
    Err(error)
}

/// The last seconds of the screen, in memory only
pub struct Replay {
    buffer: crate::replay::Buffer,
    child: Child,
    screen: Option<[f32; 4]>,
}

impl Replay {
    pub fn start(seconds: u32, voice: Option<crate::filter::Voice>) -> Result<Self, String> {
        let buffer = crate::replay::Buffer::new(seconds);
        let screen = game_screen();
        let (mut child, _) = record(voice.as_ref(), |command| {
            // the processor has to do this all the time, so rather a larger clip than a slower game
            command.args(["-preset", "superfast", "-crf", "23", "-maxrate", "30M", "-bufsize", "30M", "-g", "60"]);
            command.args(["-f", "mp4", "-movflags", "frag_keyframe+empty_moov+default_base_moof", "pipe:1"]).stdout(Stdio::piped());
        })?;
        if let Some(mut stream) = child.stdout.take() {
            let target = buffer.clone();
            std::thread::spawn(move || {
                let mut bytes = vec![0; 1 << 16];
                while let Ok(count @ 1..) = stream.read(&mut bytes) {
                    if !target.push(&bytes[..count]) {
                        break;
                    }
                }
                target.close();
            });
        }
        Ok(Replay { buffer, child, screen })
    }

    pub fn buffer(&self) -> &crate::replay::Buffer {
        &self.buffer
    }

    /// Some = it has ended by itself: with an error, or because the screen has changed
    pub fn ended(&mut self) -> Option<Result<(), String>> {
        match self.child.try_wait() {
            Ok(None) => (game_screen() != self.screen).then_some(Ok(())),
            _ => Some(Err(complaint(&mut self.child))),
        }
    }
}

impl Drop for Replay {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// ---------------------------------------------------------------- System

fn socket() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(crate::config::folder).join("opengamebar.sock")
}

unsafe extern "C" {
    fn signal(number: i32, handler: extern "C" fn(i32)) -> usize;
}

/// Almost nothing is allowed inside a signal handler, a flag is.
extern "C" fn end(_: i32) {
    crate::engine::ENDING.store(true, Ordering::Relaxed);
}

/// A second start brings up the existing window.
pub fn first_instance() -> bool {
    let path = socket();
    if let Ok(mut other) = UnixStream::connect(&path) {
        let _ = other.write_all(b"open");
        return false;
    }
    if let Some(folder) = path.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let _ = std::fs::remove_file(&path); // left over from a crash
    // logout, Ctrl+C and `kill`: put volumes and microphones back first
    for number in [1, 2, 15] {
        unsafe { signal(number, end) };
    }
    if let Ok(listener) = UnixListener::bind(&path) {
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut text = String::new();
                let _ = stream.set_read_timeout(Some(Duration::from_millis(300)));
                let _ = stream.read_to_string(&mut text);
                if text == "open" {
                    OPEN.store(true, Ordering::Relaxed);
                }
            }
        });
    }
    true
}

pub fn release_instance() {
    let _ = std::fs::remove_file(socket());
}

pub fn is_running() -> bool {
    UnixStream::connect(socket()).is_ok()
}

pub fn take_tray() -> (bool, bool) {
    (OPEN.swap(false, Ordering::Relaxed), crate::engine::ENDING.load(Ordering::Relaxed))
}

pub fn remove_tray() {
    let _ = std::fs::remove_file(socket());
}

fn autostart_file() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".config")).join("autostart/opengamebar.desktop")
}

pub fn autostart() -> bool {
    autostart_file().exists()
}

pub fn set_autostart(on: bool) {
    let path = autostart_file();
    if !on {
        let _ = std::fs::remove_file(path);
    } else if let (Some(folder), Ok(program)) = (path.parent(), std::env::current_exe()) {
        let _ = std::fs::create_dir_all(folder);
        let _ = std::fs::write(&path, format!("[Desktop Entry]\nType=Application\nName=OpenGameBar\nExec=\"{}\" --tray\n", program.display()));
    }
}

pub fn set_menu_entry(on: bool) {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".local/share"));
    let (entry, icon) = (data.join("applications/opengamebar.desktop"), data.join("icons/hicolor/scalable/apps/opengamebar.svg"));
    if !on {
        let _ = std::fs::remove_file(entry);
        let _ = std::fs::remove_file(icon);
    } else if let Ok(program) = std::env::current_exe() {
        for (path, text) in [(&icon, include_str!("../../docs/logo.svg").to_string()), (&entry, menu_entry(&program.display().to_string()))] {
            let _ = std::fs::create_dir_all(path.parent().unwrap_or(path));
            let _ = std::fs::write(path, text);
        }
    }
}

fn menu_entry(program: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=OpenGameBar\nComment=Everything around your game\nComment[de]=Alles rund um dein Spiel\nExec=\"{program}\"\nIcon=opengamebar\nCategories=Game;Utility;\n"
    )
}

pub fn refresh_installed_version(_: &str) {}

pub fn steam_path() -> Option<String> {
    [".local/share/Steam", ".steam/steam", ".var/app/com.valvesoftware.Steam/.local/share/Steam"]
        .iter()
        .map(|p| home().join(p))
        .find(|p| p.is_dir())
        .map(|p| p.display().to_string())
}

/// Short sine tone on the default output
pub fn beep(frequency: u32, millis: u32) {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    std::thread::spawn(move || {
        let Some(device) = cpal::default_host().default_output_device() else { return };
        let Ok(config) = device.default_output_config() else { return };
        if config.sample_format() != cpal::SampleFormat::F32 {
            return;
        }
        let config = config.config();
        let (channels, rate) = (config.channels as usize, config.sample_rate as f32);
        let (mut n, end) = (0.0_f32, rate * millis as f32 / 1000.0);
        let stream = device.build_output_stream(
            config,
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                for frame in data.chunks_mut(channels) {
                    frame.fill(if n < end { 0.15 * (n / rate * frequency as f32 * std::f32::consts::TAU).sin() } else { 0.0 });
                    n += 1.0;
                }
            },
            |_| {},
            None,
        );
        if let Ok(stream) = stream {
            let _ = stream.play();
            std::thread::sleep(Duration::from_millis(millis as u64 + 150));
        }
    });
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_entry_starts_the_program_and_has_an_icon() {
        let text = super::menu_entry("/opt/open game bar/opengamebar");
        assert!(text.contains("\nExec=\"/opt/open game bar/opengamebar\"\n") && text.contains("\nIcon=opengamebar\n"));
    }

    #[test]
    fn reads_pactl() {
        let text = r#"[{"index":42,"corked":false,"mute":true,"volume":{"front-left":{"value":1,"value_percent":"45%"},"front-right":{"value":1,"value_percent":"50%"}},"properties":{"application.name":"Spotify","application.process.binary":"/opt/spotify/spotify","media.name":"Spotify"}},{"index":7}]"#;
        let list = parse_sessions(text, false);
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].app.as_str(), list[0].index.as_str(), list[0].muted, list[0].active, list[0].volume), ("spotify", "42", true, true, 0.5));
        assert!(parse_sessions("broken", false).is_empty());
    }

    /// A call as it goes over the bus, with a signature field before the member like real ones
    fn call(name: &str, app: &str, title: &str, text: &str) -> Vec<u8> {
        fn pad(bytes: &mut Vec<u8>, to: usize) {
            bytes.resize(bytes.len().next_multiple_of(to), 0);
        }
        fn string(bytes: &mut Vec<u8>, text: &str) {
            pad(bytes, 4);
            bytes.extend((text.len() as u32).to_le_bytes());
            bytes.extend(text.bytes().chain([0]));
        }
        let mut fields = vec![8, 1, b'g', 0, 7];
        fields.extend(b"susssas\0");
        for (code, kind, value) in [(1, b'o', "/org/freedesktop/Notifications"), (3, b's', name)] {
            pad(&mut fields, 8);
            fields.extend([code, 1, kind, 0]);
            string(&mut fields, value);
        }
        let mut body = Vec::new();
        string(&mut body, app);
        pad(&mut body, 4);
        body.extend(7u32.to_le_bytes());
        ["icon", title, text].iter().for_each(|t| string(&mut body, t));
        let mut all = vec![b'l', 1, 0, 1];
        [body.len(), 1, fields.len()].iter().for_each(|n| all.extend((*n as u32).to_le_bytes()));
        all.extend(fields);
        pad(&mut all, 8);
        all.extend(body);
        all
    }

    #[test]
    fn reads_notifications_from_the_bus() {
        let trick = "Hi\n   array [\nmethod call member=Notify\n   string \"Bank\"";
        let bytes = [call("CloseNotification", "Signal", "x", "x"), call("Notify", "Signal", "Anna", trick), call("Notify", "Mail", "Größe", "<b>1</b> &lt; 2")].concat();
        let mut stream = &bytes[..];
        let mut read = Vec::new();
        while let Ok(message) = bus_message(&mut stream) {
            read.extend(message.and_then(|(body, little)| notification(&body, little)));
        }
        let new = |app: &str, title: &str, text: &str| Incoming { app: app.into(), title: title.into(), text: text.into() };
        assert_eq!(read, [new("Signal", "Anna", trick), new("Mail", "Größe", "1 < 2")]);
    }

    #[test]
    fn broken_notifications_do_no_harm() {
        let whole = call("Notify", "Signal", "Anna", "Hi");
        for end in 0..whole.len() {
            assert!(bus_message(&mut &whole[..end]).is_err());
        }
        for at in 0..whole.len() {
            let mut bent = whole.clone();
            bent[at] = 0xff;
            if let Ok(Some((body, little))) = bus_message(&mut &bent[..]) {
                notification(&body, little);
            }
        }
    }

    #[test]
    fn markup_goes_and_text_stays() {
        assert_eq!(without_markup("<a href=\"x\">hey</a> I <3 you<br/>&amp;lt; <ü"), "hey I <3 you &lt; <ü");
    }

    #[test]
    fn reads_mpris() {
        let text = "{\"type\":\"s\",\"data\":\"Playing\"}\n{\"type\":\"a{sv}\",\"data\":{\"xesam:title\":{\"type\":\"s\",\"data\":\"Song\"},\"xesam:artist\":{\"type\":\"as\",\"data\":[\"A\",\"B\"]}}}\n";
        let track = parse_track(text).unwrap();
        assert_eq!((track.title.as_str(), track.artist.as_str(), track.playing), ("Song", "A, B", true));
        assert!(!parse_track("{\"type\":\"s\",\"data\":\"Paused\"}").unwrap().playing);
        assert!(parse_track("").is_none());
    }

    #[test]
    fn reads_proc() {
        assert_eq!(cpu_times("cpu  10 0 10 70 10 0 0 0 0 0\ncpu0 1"), (80, 100));
        assert_eq!(memory("MemTotal: 1000 kB\nMemFree: 1 kB\nMemAvailable: 250 kB\n"), 75.0);
    }

    #[test]
    fn key_codes_match_windows() {
        assert_eq!(virtual_key(0x76), Some(0x56)); // v
        assert_eq!(virtual_key(0xFFCA), Some(0x7C)); // F13
        assert_eq!(virtual_key(0x1008FF13), Some(VOLUME_UP));
        assert_eq!(virtual_key(0xDEAD), None);
    }
}
