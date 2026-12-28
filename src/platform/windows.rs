//! Windows: audio, media, keys, tray, screenshot, performance.
use super::{ICON_SIZE, Native, Usage, icon};
use crate::config::{ALT, CTRL, SHIFT, VOLUME_DOWN, VOLUME_UP, WIN};
use crate::engine::Track;
use crate::i18n::tr;
use crate::messages::Incoming;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::time::{Duration, Instant};
use windows::Media::Control::*;
use windows::UI::Notifications::Management::{UserNotificationListener, UserNotificationListenerAccessStatus};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds, UserNotification};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Diagnostics::Debug::Beep;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Performance::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, MAPVK_VK_TO_CHAR, MapVirtualKeyW};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Interface, PCWSTR, PWSTR, h, w};

pub const SUPPORTED: bool = true;
pub const TRAY: bool = true;

/// Local time, hour and minute
pub fn clock() -> (u8, u8) {
    let time = unsafe { GetLocalTime() };
    (time.wHour as u8, time.wMinute as u8)
}

/// Is one of these programs running? Goes by the list of names only, no program is opened.
pub fn running(names: &[&str]) -> bool {
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    let Ok(list) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else { return false };
    let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    let mut found = false;
    let mut more = unsafe { Process32FirstW(list, &mut entry) }.is_ok();
    while more && !found {
        let end = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
        let name = String::from_utf16_lossy(&entry.szExeFile[..end]).to_lowercase();
        found = names.contains(&name.trim_end_matches(".exe"));
        more = unsafe { Process32NextW(list, &mut entry) }.is_ok();
    }
    let _ = unsafe { CloseHandle(list) };
    found
}

/// The laptop, and Xbox controllers, which only tell a rough level
pub fn batteries() -> Vec<crate::reminders::Battery> {
    use crate::reminders::Battery;
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut all = Vec::new();
    let mut power = SYSTEM_POWER_STATUS::default();
    // 128: no battery, 255: unknown
    if unsafe { GetSystemPowerStatus(&mut power) }.is_ok() && power.BatteryFlag & 128 == 0 && power.BatteryLifePercent <= 100 {
        all.push(Battery { name: "Laptop".into(), percent: Some(power.BatteryLifePercent), weak: false, charging: power.ACLineStatus == 1 });
    }
    // loaded here, because the program must start on a Windows without it too
    type Read = unsafe extern "system" fn(u32, u8, *mut [u8; 2]) -> u32;
    static READ: OnceLock<Option<Read>> = OnceLock::new();
    let read = READ.get_or_init(|| unsafe {
        let library = LoadLibraryW(w!("xinput1_4.dll")).ok()?;
        GetProcAddress(library, windows::core::s!("XInputGetBatteryInformation")).map(|f| std::mem::transmute::<unsafe extern "system" fn() -> isize, Read>(f))
    });
    if let Some(read) = read {
        for player in 0..4 {
            let mut state = [0; 2];
            let known = unsafe { read(player, 0, &mut state) } == 0;
            // kind: 2 and 3 are batteries, 0 not connected, 1 a cable. level: 0 empty, 1 low
            if known && matches!(state[0], 2 | 3) {
                all.push(Battery { name: format!("Controller {}", player + 1), percent: None, weak: state[1] <= 1, charging: false });
            }
        }
    }
    all
}

/// Runs a program that needs administrator rights, without a window, and waits for it. Windows
/// asks the user. true: it ran and reports success.
pub fn run_as_admin(program: &std::path::Path, arguments: &str) -> bool {
    use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
    let (file, folder, arguments) = (HSTRING::from(program), HSTRING::from(program.parent().unwrap_or(program)), HSTRING::from(arguments));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(arguments.as_ptr()),
        lpDirectory: PCWSTR(folder.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe {
        if ShellExecuteExW(&mut info).is_err() || info.hProcess.is_invalid() {
            return false;
        }
        let mut code = 1;
        let done = WaitForSingleObject(info.hProcess, 180_000) == WAIT_OBJECT_0 && GetExitCodeProcess(info.hProcess, &mut code).is_ok();
        let _ = CloseHandle(info.hProcess);
        done && code == 0
    }
}

const SPARE_NAME: &str = "OpenGameBar 16ch";
const FULL_NAME: PROPERTYKEY = PROPERTYKEY { fmtid: windows::core::GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };

fn endpoint_name(device: &IMMDevice) -> windows::core::Result<String> {
    Ok(unsafe { device.OpenPropertyStore(STGM_READ)?.GetValue(&FULL_NAME) }?.to_string())
}

/// Gives the two ends of our virtual cable a name one recognises. Windows adds the driver's name
/// in brackets, and that stays. The driver brings a third end with 16 channels that nobody needs;
/// it is hidden once, and whoever shows it again keeps it. No other device is touched.
pub fn name_cable(microphone: &str, speaker: &str) -> Result<(), String> {
    use windows::Win32::System::Com::STGM_READWRITE;
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::System::Variant::VT_LPWSTR;
    let first = PROPERTYKEY { pid: 2, ..FULL_NAME };
    let rename = || unsafe {
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        for (flow, name) in [(eCapture, microphone), (eRender, speaker)] {
            let devices = enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
            for i in 0..devices.GetCount()? {
                let device = devices.Item(i)?;
                let known = endpoint_name(&device)?;
                let spare = !crate::filter::is_cable(&known);
                let name = if spare { SPARE_NAME } else { name };
                if spare && sound_devices().defaults.contains(&Some(device.GetId()?.to_hstring().to_string_lossy())) {
                    continue; // somebody uses it
                }
                if !known.contains("(VB-Audio Virtual Cable)") || known.starts_with(name) {
                    continue;
                }
                let text = HSTRING::from(name);
                let mut value = PROPVARIANT::default();
                let inner = &mut *value.Anonymous.Anonymous;
                inner.vt = VT_LPWSTR;
                inner.Anonymous.pwszVal = PWSTR(text.as_ptr() as *mut _);
                let store = device.OpenPropertyStore(STGM_READWRITE)?;
                let result = store.SetValue(&first, &value).and_then(|_| store.Commit());
                std::mem::forget(value); // the text belongs to us
                result?;
                if spare {
                    set_visible(&device.GetId()?.to_hstring(), false);
                }
            }
        }
        windows::core::Result::Ok(())
    };
    rename().map_err(|e| e.message().to_string())
}

/// What Windows uses for playing and recording: one default per role, and every device there is
pub fn sound_devices() -> crate::cable::Devices {
    let read = || unsafe {
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let id = |device: IMMDevice| {
            let text = device.GetId().ok()?;
            let id = text.to_string().ok();
            CoTaskMemFree(Some(text.as_ptr() as *const _));
            id
        };
        let mut found = crate::cable::Devices::default();
        for flow in [eRender, eCapture] {
            for role in [eConsole, eMultimedia, eCommunications] {
                found.defaults.push(enumerator.GetDefaultAudioEndpoint(flow, role).ok().and_then(id));
            }
            let devices = enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
            for i in 0..devices.GetCount()? {
                found.all.extend(id(devices.Item(i)?));
            }
        }
        windows::core::Result::Ok(found)
    };
    read().unwrap_or_default()
}

/// Windows has no documented way to switch or hide a device; every tool that does it uses this
/// interface.
#[repr(C)]
struct Policy {
    /// The three of IUnknown and ten others
    before: [usize; 13],
    set_default: unsafe extern "system" fn(*mut std::ffi::c_void, PCWSTR, i32) -> windows::core::HRESULT, // SetDefaultEndpoint
    set_visible: unsafe extern "system" fn(*mut std::ffi::c_void, PCWSTR, i32) -> windows::core::HRESULT,
}

fn with_policy(action: impl FnOnce(&Policy, *mut std::ffi::c_void) -> windows::core::HRESULT) -> bool {
    const CLIENT: windows::core::GUID = windows::core::GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
    const CONFIG: windows::core::GUID = windows::core::GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
    unsafe {
        let Ok(client) = CoCreateInstance::<_, windows::core::IUnknown>(&CLIENT, None, CLSCTX_ALL) else { return false };
        let mut config = std::ptr::null_mut();
        if client.query(&CONFIG, &mut config).is_err() || config.is_null() {
            return false;
        }
        let _release = windows::core::IUnknown::from_raw(config);
        action(&**(config as *const *const Policy), config).is_ok()
    }
}

/// Makes a device the default again. `place` is its position in `Devices::defaults`.
pub fn set_default_device(place: usize, id: &str) -> bool {
    let id = HSTRING::from(id);
    with_policy(|policy, config| unsafe { (policy.set_default)(config, PCWSTR(id.as_ptr()), (place % 3) as i32) })
}

/// Hides a device from the lists of Windows and all programs, or shows it again.
fn set_visible(id: &HSTRING, visible: bool) -> bool {
    with_policy(|policy, config| unsafe { (policy.set_visible)(config, PCWSTR(id.as_ptr()), visible.into()) })
}

/// The end of our cable that nobody needs, after it was hidden. Shows it for the test.
#[cfg(test)]
pub fn show_spare_end(visible: bool) -> Option<String> {
    let enumerator: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.ok()?;
    let devices = unsafe { enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_DISABLED.0)) }.ok()?;
    for i in 0..unsafe { devices.GetCount() }.ok()? {
        let device = unsafe { devices.Item(i) }.ok()?;
        if endpoint_name(&device).ok()?.starts_with(SPARE_NAME) {
            let id = unsafe { device.GetId().ok()?.to_hstring() };
            return set_visible(&id, visible).then(|| id.to_string_lossy());
        }
    }
    None
}

/// Two letters, for example "de"
pub fn system_language() -> &'static str {
    let id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
    // the lower 10 bits are the primary language
    match id & 0x3ff {
        0x07 => "de",
        0x0a => "es",
        0x16 => "pt",
        0x0c => "fr",
        0x19 => "ru",
        0x15 => "pl",
        0x1f => "tr",
        0x04 if matches!(id, 0x0804 | 0x1004) => "zh", // simplified only
        _ => "en",
    }
}

pub fn init_thread() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

/// Path of the program in lower case, empty if not readable
fn process_path(pid: u32) -> String {
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut buffer = [0u16; 1024];
        let mut size = buffer.len() as u32;
        let result = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut size);
        let _ = CloseHandle(handle);
        if result.is_err() { String::new() } else { String::from_utf16_lossy(&buffer[..size as usize]).to_lowercase() }
    }
}

fn process_name(pid: u32) -> String {
    process_path(pid).rsplit('\\').next().unwrap_or_default().trim_end_matches(".exe").to_string()
}

pub fn front_app() -> String {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid)) };
    process_name(pid)
}

/// Only name, path and window size; the process is neither read nor changed.
pub fn front() -> crate::games::Front {
    let window = unsafe { GetForegroundWindow() };
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    let path = process_path(pid);
    let mut rect = RECT::default();
    let covers = unsafe { GetWindowRect(window, &mut rect) }.is_ok()
        && monitor_rect(game_monitor()).is_some_and(|m| rect.left <= m.left && rect.top <= m.top && rect.right >= m.right && rect.bottom >= m.bottom);
    crate::games::Front { app: process_name(pid), listed: known_game(&path), path, fullscreen: covers }
}

/// Windows itself remembers which programs are games, no matter from which launcher.
fn known_game(path: &str) -> bool {
    let mut root = HKEY::default();
    if path.is_empty() || unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, w!("System\\GameConfigStore\\Children"), None, KEY_READ, &mut root) }.is_err() {
        return false;
    }
    let mut found = false;
    for i in 0.. {
        let mut name = [0u16; 256];
        let mut length = name.len() as u32;
        if unsafe { RegEnumKeyExW(root, i, Some(PWSTR(name.as_mut_ptr())), &mut length, None, None, None, None) }.is_err() {
            break;
        }
        let mut value = [0u16; 1024];
        let mut size = size_of_val(&value) as u32;
        let read = unsafe { RegGetValueW(root, PCWSTR(name.as_ptr()), w!("MatchedExeFullPath"), RRF_RT_REG_SZ, None, Some(value.as_mut_ptr() as *mut _), Some(&mut size)) };
        if read.is_ok() && String::from_utf16_lossy(&value).trim_end_matches('\0').eq_ignore_ascii_case(path) {
            found = true;
            break;
        }
    }
    let _ = unsafe { RegCloseKey(root) };
    found
}

fn game_monitor() -> HMONITOR {
    unsafe { MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY) }
}

fn monitor_rect(monitor: HMONITOR) -> Option<RECT> {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool().then_some(info.rcMonitor)
}

/// Screen of the front window in pixels: x, y, width, height
pub fn game_screen() -> Option<[f32; 4]> {
    monitor_rect(game_monitor()).map(|r| [r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32])
}

/// All screens, same values as `game_screen`
pub fn screens() -> Vec<[f32; 4]> {
    unsafe extern "system" fn collect(_: HMONITOR, _: HDC, rect: *mut RECT, found: LPARAM) -> windows::core::BOOL {
        let (found, r) = unsafe { (&mut *(found.0 as *mut Vec<[f32; 4]>), *rect) };
        found.push([r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32]);
        true.into()
    }
    let mut found = Vec::new();
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(collect), LPARAM(&raw mut found as isize)) };
    found
}

// ---------------------------------------------------------------- Audio

#[derive(Clone)]
pub struct Session {
    /// stays the same across restarts of the program
    pub id: String,
    pub app: String,
    pub active: bool,
    pub muted: bool,
    pub volume: f32,
    control: ISimpleAudioVolume,
    meter: Option<IAudioMeterInformation>,
}

impl Session {
    /// peak level just now, 0 to 1
    pub fn peak(&self) -> f32 {
        self.meter.as_ref().and_then(|m| unsafe { m.GetPeakValue() }.ok()).unwrap_or(0.0)
    }

    pub fn set_volume(&self, volume: f32) -> bool {
        unsafe { self.control.SetMasterVolume(volume.clamp(0.0, 1.0), std::ptr::null()) }.is_ok()
    }

    pub fn set_mute(&self, mute: bool) -> bool {
        unsafe { self.control.SetMute(mute, std::ptr::null()) }.is_ok()
    }
}

/// Audio sessions of all devices. A faulty device does not hide the others.
pub fn sessions(mic: bool) -> Vec<Session> {
    let mut found = Vec::new();
    unsafe {
        let Ok(enumerator) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else { return found };
        let Ok(devices) = enumerator.EnumAudioEndpoints(if mic { eCapture } else { eRender }, DEVICE_STATE_ACTIVE) else { return found };
        for d in 0..devices.GetCount().unwrap_or(0) {
            let _ = devices.Item(d).and_then(|device| device_sessions(&device, &mut found));
        }
    }
    found
}

unsafe fn device_sessions(device: &IMMDevice, found: &mut Vec<Session>) -> windows::core::Result<()> {
    unsafe {
        let list = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)?.GetSessionEnumerator()?;
        for i in 0..list.GetCount()? {
            let read = || -> windows::core::Result<Session> {
                let session = list.GetSession(i)?;
                let details: IAudioSessionControl2 = session.cast()?;
                let control: ISimpleAudioVolume = session.cast()?;
                let id = details.GetSessionIdentifier()?;
                let text = id.to_string().unwrap_or_default();
                CoTaskMemFree(Some(id.0 as *const _));
                Ok(Session {
                    id: text,
                    app: process_name(details.GetProcessId()?),
                    active: session.GetState()? == AudioSessionStateActive,
                    muted: control.GetMute()?.as_bool(),
                    volume: control.GetMasterVolume()?,
                    meter: session.cast().ok(),
                    control,
                })
            };
            found.extend(read());
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- Messages

/// The notifications Windows keeps, through the interface made for reading them. Windows asks or
/// decides by its privacy settings whether this app may.
#[derive(Default)]
pub struct Inbox {
    listener: Option<UserNotificationListener>,
    /// Those of the last look; None = the next look only finds out what is already there
    seen: Option<HashSet<u32>>,
    /// Permission is there and Windows still said no, for example to a program run as administrator
    refused: Option<Instant>,
}

/// After a refusal
const TRY_AGAIN: Duration = Duration::from_secs(60);

impl Inbox {
    pub fn allowed(&mut self) -> bool {
        if self.listener.is_none() {
            self.listener = UserNotificationListener::Current().ok();
            // once only: a refusal is not asked again until the user switches this off and on
            let _ = self.listener.as_ref().map(|l| l.RequestAccessAsync().and_then(|o| o.join()));
        }
        let refused = self.refused.is_some_and(|at| at.elapsed() < TRY_AGAIN);
        !refused && self.listener.as_ref().is_some_and(|l| l.GetAccessStatus().is_ok_and(|s| s == UserNotificationListenerAccessStatus::Allowed))
    }

    pub fn pause(&mut self) {
        self.seen = None;
    }

    /// What is new since the last look. The content is only read if the sender is wanted.
    pub fn read(&mut self, wanted: &dyn Fn(&str) -> bool) -> Vec<Incoming> {
        let Some(listener) = &self.listener else { return Vec::new() };
        let Ok(all) = listener.GetNotificationsAsync(NotificationKinds::Toast).and_then(|o| o.join()) else {
            self.refused = Some(Instant::now());
            return Vec::new();
        };
        let all: Vec<(u32, UserNotification)> = all.into_iter().filter_map(|n| Some((n.Id().ok()?, n))).collect();
        let before = self.seen.replace(all.iter().map(|(id, _)| *id).collect());
        let Some(before) = before else { return Vec::new() };
        let mut new: Vec<_> = all.into_iter().filter(|(id, _)| !before.contains(id)).collect();
        new.sort_by_key(|(_, n)| n.CreationTime().map_or(0, |t| t.universal_time));
        new.iter().filter_map(|(_, n)| content(n, wanted).ok().flatten()).collect()
    }
}

fn content(notification: &UserNotification, wanted: &dyn Fn(&str) -> bool) -> windows::core::Result<Option<Incoming>> {
    let app = notification.AppInfo()?.DisplayInfo()?.DisplayName()?.to_string_lossy();
    if !wanted(&app) {
        return Ok(None);
    }
    let binding = notification.Notification()?.Visual()?.GetBinding(&KnownNotificationBindings::ToastGeneric()?)?;
    let mut lines = binding.GetTextElements()?.into_iter().filter_map(|t| t.Text().ok()).map(|t| t.to_string_lossy());
    let title = lines.next().unwrap_or_default();
    Ok(Some(Incoming { app, title, text: lines.collect::<Vec<_>>().join(" ") }))
}

/// Has Windows open something, on a thread of its own: it waits for answers to window messages, which
/// the thread of our window cannot give in the middle of drawing. If that fails, `instead` is tried.
fn open_with_shell(what: &HSTRING, arguments: &HSTRING, instead: Option<(PCWSTR, PCWSTR)>) {
    let (what, arguments, instead) = (what.clone(), arguments.clone(), instead.map(|(p, a)| unsafe { (p.to_hstring(), a.to_hstring()) }));
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        // everything above 32 means it worked
        let open = |what: &HSTRING, arguments: &HSTRING| ShellExecuteW(None, w!("open"), what, arguments, None, SW_SHOWNORMAL).0 as usize > 32;
        if !open(&what, &arguments)
            && let Some((program, arguments)) = instead
        {
            open(&program, &arguments);
        }
        CoUninitialize();
    });
}

pub fn open_notification_settings() {
    open_with_shell(h!("ms-settings:privacy-notifications"), h!(""), None);
}

/// The list of all output devices, where one can be made the default. The page of the Settings app
/// only names the current one until it is unfolded.
pub fn open_sound_settings() {
    open_with_shell(h!("control.exe"), h!("mmsys.cpl,,0"), Some((w!("ms-settings:sound"), w!(""))));
}

// ---------------------------------------------------------------- Media

#[derive(Default)]
pub struct Media {
    manager: Option<GlobalSystemMediaTransportControlsSessionManager>,
}

impl Media {
    /// The configured player, otherwise (if allowed) whatever Windows treats as the current playback.
    fn session(&mut self, player: &str, only: bool) -> Option<GlobalSystemMediaTransportControlsSession> {
        if self.manager.is_none() {
            self.manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync().ok()?.join().ok();
        }
        let manager = self.manager.as_ref()?;
        let found = manager
            .GetSessions()
            .ok()?
            .into_iter()
            .find(|s| s.SourceAppUserModelId().is_ok_and(|id| id.to_string_lossy().to_lowercase().replace([' ', '-', '_'], "").contains(&player.replace([' ', '-', '_'], ""))));
        if only { found } else { found.or_else(|| manager.GetCurrentSession().ok()) }
    }

    pub fn track(&mut self, player: &str, only: bool) -> Option<Track> {
        let session = self.session(player, only)?;
        let playing = session.GetPlaybackInfo().ok()?.PlaybackStatus().ok()? == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
        let info = session.TryGetMediaPropertiesAsync().ok().and_then(|o| o.join().ok());
        let text = |f: fn(&GlobalSystemMediaTransportControlsSessionMediaProperties) -> windows::core::Result<HSTRING>| {
            info.as_ref().and_then(|i| f(i).ok()).map(|t| t.to_string_lossy()).unwrap_or_default()
        };
        Some(Track { title: text(|i| i.Title()), artist: text(|i| i.Artist()), playing })
    }

    pub fn set_playing(&mut self, player: &str, play: bool) {
        if let Some(s) = self.session(player, true) {
            let _ = if play { s.TryPlayAsync() } else { s.TryPauseAsync() }.and_then(|o| o.join());
        }
    }

    pub fn toggle(&mut self, player: &str) {
        let _ = self.session(player, false).map(|s| s.TryTogglePlayPauseAsync().and_then(|o| o.join()));
    }

    pub fn next(&mut self, player: &str) {
        let _ = self.session(player, false).map(|s| s.TrySkipNextAsync().and_then(|o| o.join()));
    }

    pub fn previous(&mut self, player: &str) {
        let _ = self.session(player, false).map(|s| s.TrySkipPreviousAsync().and_then(|o| o.join()));
    }
}

// ---------------------------------------------------------------- Performance

pub struct Perf {
    times: (u64, u64),
    gpu: Option<(PDH_HQUERY, PDH_HCOUNTER)>,
}

#[allow(clippy::new_without_default)]
impl Perf {
    pub fn new() -> Self {
        let mut query = PDH_HQUERY::default();
        let mut counter = PDH_HCOUNTER::default();
        let ok = unsafe {
            PdhOpenQueryW(PCWSTR::null(), 0, &mut query) == 0
                && PdhAddEnglishCounterW(query, w!("\\GPU Engine(*engtype_3D)\\Utilization Percentage"), 0, &mut counter) == 0
                && PdhCollectQueryData(query) == 0
        };
        Perf { times: cpu_times(), gpu: ok.then_some((query, counter)) }
    }

    pub fn read(&mut self) -> Usage {
        let now = cpu_times();
        let (idle, total) = (now.0 - self.times.0, now.1 - self.times.1);
        self.times = now;
        let mut memory = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        let _ = unsafe { GlobalMemoryStatusEx(&mut memory) };
        Usage {
            cpu: if total > 0 { 100.0 * (1.0 - idle as f32 / total as f32) } else { 0.0 },
            ram: memory.dwMemoryLoad as f32,
            gpu: self.gpu.and_then(|(query, counter)| unsafe { gpu_usage(query, counter) }),
        }
    }
}

/// (idle, total); kernel time already includes idle time
fn cpu_times() -> (u64, u64) {
    let (mut idle, mut kernel, mut user) = Default::default();
    let _ = unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) };
    let number = |t: FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
    (number(idle), number(kernel) + number(user))
}

unsafe fn gpu_usage(query: PDH_HQUERY, counter: PDH_HCOUNTER) -> Option<f32> {
    unsafe {
        if PdhCollectQueryData(query) != 0 {
            return None;
        }
        let (mut bytes, mut count) = (0, 0);
        PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, None);
        // u64 so the items are properly aligned; the names follow them
        let mut buffer = vec![0u64; bytes as usize / 8 + 1];
        let items = buffer.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
        if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, Some(items)) != 0 {
            return None;
        }
        let list = std::slice::from_raw_parts(items, count as usize);
        Some((list.iter().map(|i| i.FmtValue.Anonymous.doubleValue).sum::<f64>() as f32).min(100.0))
    }
}

// ---------------------------------------------------------------- Files

fn known_folder(id: &windows::core::GUID) -> Result<PathBuf, String> {
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).map_err(|e| e.to_string())?;
        let text = path.to_string().unwrap_or_default();
        CoTaskMemFree(Some(path.0 as *const _));
        Ok(PathBuf::from(text))
    }
}

pub fn places() -> crate::gallery::Places {
    let place = |id| known_folder(id).ok();
    let (videos, pictures) = (place(&FOLDERID_Videos), place(&FOLDERID_Pictures));
    let captures = place(&FOLDERID_AppCaptures).or_else(|| videos.as_ref().map(|v| v.join("Captures")));
    crate::gallery::Places { videos, pictures, documents: place(&FOLDERID_Documents), captures }
}

/// Our folder, with one of its own for each game
pub fn target_folder(video: bool, game: Option<&str>) -> Result<PathBuf, String> {
    let base = known_folder(if video { &FOLDERID_Videos } else { &FOLDERID_Pictures })?;
    let folder = base.join("OpenGameBar").join(crate::gallery::folder_name(game.unwrap_or("")));
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    Ok(folder)
}

pub fn file_name(extension: &str) -> String {
    let t = unsafe { GetLocalTime() };
    format!("{:04}-{:02}-{:02} {:02}-{:02}-{:02}.{extension}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

pub fn open_folder(video: bool) {
    if let Ok(path) = target_folder(video, None) {
        open_file(&path);
    }
}

/// Bytes that are still free where this folder is
pub fn free_space(folder: &Path) -> Option<u64> {
    let mut free = 0;
    unsafe { windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(&HSTRING::from(folder), Some(&mut free), None, None) }.ok()?;
    Some(free)
}

/// Opens a file with the program the user chose for it
pub fn open_file(path: &Path) {
    open_with_shell(&HSTRING::from(path), h!(""), None);
}

/// Shows a file selected in its folder
pub fn show_in_folder(path: &Path) {
    let arguments = HSTRING::from(format!("/select,\"{}\"", path.display().to_string().replace('/', "\\")));
    open_with_shell(h!("explorer.exe"), &arguments, None);
}

/// Year, month, day, hour, minute, second where the user is
pub fn local_time(time: std::time::SystemTime) -> [u16; 6] {
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    // Windows counts from 1601 in steps of 100 ns
    let ticks = time.duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos() as u64 / 100 + 116_444_736_000_000_000;
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut t) = Default::default();
    let _ = unsafe { FileTimeToSystemTime(&file, &mut utc).and_then(|()| SystemTimeToTzSpecificLocalTime(None, &utc, &mut t)) };
    [t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond]
}

/// The file lies in a cloud and would have to be downloaded to read it
pub fn only_online(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    const RECALL: u32 = 0x40_0000 | 0x1000;
    std::fs::metadata(path).is_ok_and(|m| m.file_attributes() & RECALL != 0)
}

/// Small picture of a file as the Explorer shows it: width, height, RGBA
pub fn thumbnail(path: &Path, width: u32, height: u32) -> Option<(usize, usize, Vec<u8>)> {
    init_thread();
    let path = HSTRING::from(path.to_string_lossy().replace('/', "\\"));
    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&path, None).ok()?;
        let bitmap = factory.GetImage(SIZE { cx: width as i32, cy: height as i32 }, SIIGBF_THUMBNAILONLY).ok()?;
        let mut about = BITMAP::default();
        GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some(&mut about as *mut _ as *mut _));
        let (w, h) = (about.bmWidth.clamp(1, 4096), about.bmHeight.abs().clamp(1, 4096));
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        let screen = GetDC(None);
        let lines = GetDIBits(screen, bitmap, 0, h as u32, Some(pixels.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS);
        ReleaseDC(None, screen);
        let _ = DeleteObject(bitmap.into());
        for p in pixels.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
            p[3] = 255;
        }
        (lines == h).then_some((w as usize, h as usize, pixels))
    }
}

/// Saves the screen with the game as PNG.
pub fn screenshot(game: Option<&str>) -> Result<PathBuf, String> {
    let r = monitor_rect(game_monitor()).ok_or("monitor")?;
    let (width, height) = (r.right - r.left, r.bottom - r.top);
    let path = target_folder(false, game)?.join(file_name("png"));
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    unsafe {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let old = SelectObject(memory, bitmap.into());
        let copied = BitBlt(memory, 0, 0, width, height, Some(screen), r.left, r.top, SRCCOPY);
        SelectObject(memory, old);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // top-down
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let lines = GetDIBits(memory, bitmap, 0, height as u32, Some(pixels.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        copied.map_err(|e| e.to_string())?;
        if lines != height {
            return Err("GetDIBits".into());
        }
        save_png(&path, &pixels, width as u32, height as u32).map_err(|e| e.to_string())?;
    }
    Ok(path)
}

unsafe fn save_png(path: &std::path::Path, bgra: &[u8], width: u32, height: u32) -> windows::core::Result<()> {
    unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_ALL)?;
        let stream = factory.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(path), GENERIC_WRITE.0)?;
        let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or_else(windows::core::Error::empty)?;
        frame.Initialize(None)?;
        frame.SetSize(width, height)?;
        let source = factory.CreateBitmapFromMemory(width, height, &GUID_WICPixelFormat32bppBGR, width * 4, bgra)?;
        frame.WriteSource(&source, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()
    }
}

// ---------------------------------------------------------------- Keys, hook, tray

pub fn key_down(vk: u32) -> bool {
    unsafe { GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0 }
}

/// The character on this key in the current keyboard layout
pub fn key_char(vk: u32) -> Option<char> {
    // the topmost bit marks a dead key such as an accent
    let c = char::from_u32(unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_CHAR) } & 0xFFFF)?;
    (!c.is_control() && !c.is_whitespace()).then_some(c)
}

pub fn modifiers() -> u8 {
    [(0x11, CTRL), (0x12, ALT), (0x10, SHIFT), (0x5B, WIN), (0x5C, WIN)].iter().filter(|(vk, _)| key_down(*vk)).fold(0, |m, (_, bit)| m | bit)
}

/// One bit per combination: lower 16 for quieter, upper 16 for louder.
static WHEEL: AtomicU32 = AtomicU32::new(0);
static WINDOW: AtomicIsize = AtomicIsize::new(0);
static OPEN: AtomicBool = AtomicBool::new(false);
static QUIT: AtomicBool = AtomicBool::new(false);
type Callback = Box<dyn Fn(Native) + Send + Sync>;
static CALLBACK: OnceLock<Callback> = OnceLock::new();

const TRAY_MESSAGE: u32 = WM_APP + 1;
const SHOW: u32 = WM_APP + 2;
const HOOK: u32 = WM_APP + 3;
const CLASS: PCWSTR = w!("OpenGameBarTray");

/// The keyboard hook only runs while a shortcut really needs the wheel.
pub fn set_wheel(mask: u32, capturing: bool) {
    let bits = if capturing { u32::MAX } else { mask };
    let before = WHEEL.swap(bits, Ordering::Relaxed);
    let window = WINDOW.load(Ordering::Relaxed);
    if (before == 0) != (bits == 0) && window != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(window as *mut _)), HOOK, WPARAM(0), LPARAM(0));
        }
    }
}

fn wheel_bit(key: u32, mods: u8) -> u32 {
    1 << ((mods & 15) as u32 + if key == VOLUME_UP { 16 } else { 0 })
}

unsafe extern "system" fn keyboard_hook(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code >= 0 && matches!(message.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
        let key = unsafe { (*(data.0 as *const KBDLLHOOKSTRUCT)).vkCode };
        if matches!(key, VOLUME_DOWN | VOLUME_UP) {
            let mods = modifiers();
            if WHEEL.load(Ordering::Relaxed) & wheel_bit(key, mods) != 0 {
                if let Some(callback) = CALLBACK.get() {
                    callback(Native { key, mods });
                }
                return LRESULT(1); // Windows then does not change the volume too
            }
        }
    }
    unsafe { CallNextHookEx(None, code, message, data) }
}

unsafe extern "system" fn tray_window(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    static ACTIVE: AtomicIsize = AtomicIsize::new(0);
    unsafe {
        match message {
            HOOK => {
                let current = ACTIVE.swap(0, Ordering::Relaxed);
                if current != 0 {
                    let _ = UnhookWindowsHookEx(HHOOK(current as *mut _));
                }
                if WHEEL.load(Ordering::Relaxed) != 0
                    && let Ok(hook) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), None, 0)
                {
                    ACTIVE.store(hook.0 as isize, Ordering::Relaxed);
                }
            }
            SHOW => OPEN.store(true, Ordering::Relaxed),
            // this is also how Windows or another program asks for a clean exit
            WM_CLOSE => QUIT.store(true, Ordering::Relaxed),
            WM_QUERYENDSESSION => return LRESULT(1),
            // logout or shutdown: the process is gone afterwards, so wait here
            WM_ENDSESSION if w.0 != 0 => {
                QUIT.store(true, Ordering::Relaxed);
                crate::engine::ENDING.store(true, Ordering::Relaxed);
                let start = std::time::Instant::now();
                while !crate::engine::ENDED.load(Ordering::Acquire) && start.elapsed().as_secs() < 4 {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            }
            // the taskbar was restarted and has forgotten all icons
            m if m == TASKBAR.load(Ordering::Relaxed) => add_tray_icon(window),
            TRAY_MESSAGE => match l.0 as u32 {
                WM_LBUTTONUP => OPEN.store(true, Ordering::Relaxed),
                WM_RBUTTONUP => {
                    if let Ok(menu) = CreatePopupMenu() {
                        let _ = AppendMenuW(menu, MF_STRING, 1, &HSTRING::from(tr("Open OpenGameBar", "OpenGameBar öffnen")));
                        let _ = AppendMenuW(menu, MF_STRING, 2, &HSTRING::from(tr("Quit", "Beenden")));
                        let mut point = POINT::default();
                        let _ = GetCursorPos(&mut point);
                        let _ = SetForegroundWindow(window); // otherwise the menu does not close
                        let choice = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY, point.x, point.y, None, window, None);
                        match choice.0 {
                            1 => OPEN.store(true, Ordering::Relaxed),
                            2 => QUIT.store(true, Ordering::Relaxed),
                            _ => {}
                        }
                        let _ = DestroyMenu(menu);
                    }
                }
                _ => {}
            },
            _ => return DefWindowProcW(window, message, w, l),
        }
    }
    LRESULT(0)
}

/// (show window, quit) since the last call
pub fn take_tray() -> (bool, bool) {
    (OPEN.swap(false, Ordering::Relaxed), QUIT.swap(false, Ordering::Relaxed))
}

fn tray_icon(window: HWND) -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: window, uID: 1, ..Default::default() };
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.uCallbackMessage = TRAY_MESSAGE;
    for (to, from) in data.szTip.iter_mut().zip("OpenGameBar\0".encode_utf16()) {
        *to = from;
    }
    data
}

pub fn start_native(callback: impl Fn(Native) + Send + Sync + 'static) {
    let _ = CALLBACK.set(Box::new(callback));
    std::thread::spawn(|| unsafe {
        let Ok(module) = GetModuleHandleW(None) else { return };
        let class = WNDCLASSW { lpfnWndProc: Some(tray_window), hInstance: module.into(), lpszClassName: CLASS, ..Default::default() };
        RegisterClassW(&class);
        let Ok(window) = CreateWindowExW(Default::default(), CLASS, w!("OpenGameBar Tray"), Default::default(), 0, 0, 0, 0, None, None, Some(module.into()), None) else {
            return;
        };
        TASKBAR.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::Relaxed);
        WINDOW.store(window.0 as isize, Ordering::Relaxed);
        add_tray_icon(window);
        let _ = PostMessageW(Some(window), HOOK, WPARAM(0), LPARAM(0));
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            DispatchMessageW(&message);
        }
    });
}

static TASKBAR: AtomicU32 = AtomicU32::new(u32::MAX);

fn add_tray_icon(window: HWND) {
    unsafe {
        let mut data = tray_icon(window);
        let bgra: Vec<u8> = icon().chunks(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
        let mask = [0u8; ICON_SIZE * ICON_SIZE / 8];
        data.hIcon = CreateIcon(None, ICON_SIZE as i32, ICON_SIZE as i32, 1, 32, mask.as_ptr(), bgra.as_ptr()).unwrap_or_default();
        let _ = Shell_NotifyIconW(NIM_ADD, &data);
        let _ = DestroyIcon(data.hIcon); // the taskbar has its own copy
    }
}

/// Message for when there is no own window. In development and tests the console is enough.
pub fn fatal(text: &str) {
    eprintln!("{text}");
    if !cfg!(debug_assertions) {
        unsafe { MessageBoxW(None, &HSTRING::from(text), w!("OpenGameBar"), MB_OK | MB_ICONERROR) };
    }
}

/// Short hint on the icon next to the clock
pub fn tray_hint(title: &str, text: &str) {
    let window = WINDOW.load(Ordering::Relaxed);
    if window == 0 {
        return;
    }
    let mut data = tray_icon(HWND(window as *mut _));
    data.uFlags = NIF_INFO;
    data.dwInfoFlags = NIIF_NOSOUND | NIIF_RESPECT_QUIET_TIME;
    data.szInfoTitle.iter_mut().zip(title.encode_utf16().take(63)).for_each(|(to, from)| *to = from);
    data.szInfo.iter_mut().zip(text.encode_utf16().take(255)).for_each(|(to, from)| *to = from);
    let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
}

pub fn remove_tray() {
    let window = WINDOW.load(Ordering::Relaxed);
    if window != 0 {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &tray_icon(HWND(window as *mut _)));
        }
    }
}

/// A second start brings up the existing window.
static INSTANCE: AtomicIsize = AtomicIsize::new(0);

/// After this the next app may start, even before this process has fully exited.
pub fn release_instance() {
    let mutex = INSTANCE.swap(0, Ordering::Relaxed);
    if mutex != 0 {
        let _ = unsafe { CloseHandle(HANDLE(mutex as *mut _)) };
    }
}

pub fn first_instance() -> bool {
    unsafe {
        let mutex = CreateMutexW(None, false, w!("OpenGameBarApp"));
        let first = mutex.is_ok() && GetLastError() != ERROR_ALREADY_EXISTS;
        if let Ok(mutex) = mutex {
            INSTANCE.store(mutex.0 as isize, Ordering::Relaxed);
        }
        if !first && let Ok(window) = FindWindowW(CLASS, None) {
            let _ = PostMessageW(Some(window), SHOW, WPARAM(0), LPARAM(0));
        }
        first
    }
}

/// Is the app already running?
pub fn is_running() -> bool {
    unsafe { FindWindowW(CLASS, None) }.is_ok()
}

/// The subtle Mica background of Windows 11. false = not available here.
pub fn glass(title: &str) -> bool {
    use windows::Win32::Graphics::Dwm::*;
    unsafe {
        let Ok(window) = FindWindowW(None, &HSTRING::from(title)) else { return false };
        let kind = DWMSBT_MAINWINDOW;
        DwmSetWindowAttribute(window, DWMWA_SYSTEMBACKDROP_TYPE, &kind as *const _ as *const _, size_of_val(&kind) as u32).is_ok()
    }
}

/// Invisible, even though the window counts as open
pub fn cloak(title: &str, on: bool) {
    use windows::Win32::Graphics::Dwm::*;
    unsafe {
        if let Ok(window) = FindWindowW(None, &HSTRING::from(title)) {
            let _ = DwmSetWindowAttribute(window, DWMWA_CLOAK, &(on as u32) as *const u32 as *const _, 4);
            if !on {
                // another window may have moved in front by now, for example the game
                let _ = SetWindowPos(window, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
            }
        }
    }
}

/// egui always asks winit for a shadow on borderless windows, and winit then leaves the top row
/// of pixels to Windows, which paints it white. The content has to fill the whole window.
unsafe extern "system" fn whole_window(window: HWND, message: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    if message == WM_NCCALCSIZE && w.0 != 0 {
        return LRESULT(0); // the rectangle stays as it is: no frame at all
    }
    unsafe { DefSubclassProc(window, message, w, l) }
}

/// Marks a window that has `whole_window`
const WHOLE: PCWSTR = w!("OpenGameBarWhole");

/// Windows 11 draws a border, shadow and round corners on every window, even a transparent one.
/// On the overlay this would show an empty box.
pub fn no_frame(title: &str) {
    use windows::Win32::Graphics::Dwm::*;
    unsafe {
        let Ok(window) = FindWindowW(None, &HSTRING::from(title)) else { return };
        for (what, value) in [
            (DWMWA_NCRENDERING_POLICY, DWMNCRP_DISABLED.0 as u32),
            (DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND.0 as u32),
            (DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE),
            (DWMWA_TRANSITIONS_FORCEDISABLED, 1),
        ] {
            let _ = DwmSetWindowAttribute(window, what, &value as *const u32 as *const _, 4);
        }
        // winit leaves a frame style even on borderless windows; a thin line would remain at the top
        let frame = (WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_BORDER).0 as i32;
        let style = GetWindowLongW(window, GWL_STYLE);
        // not GetWindowSubclass: the comctl32 of programs without a manifest does not have it, and nothing would start
        let whole = !GetPropW(window, WHOLE).is_invalid();
        if style & frame != 0 || !whole {
            let _ = SetWindowSubclass(window, Some(whole_window), 1, 0);
            let _ = SetPropW(window, WHOLE, Some(HANDLE(1 as _)));
            SetWindowLongW(window, GWL_STYLE, style & !frame | WS_POPUP.0 as i32);
            let _ = SetWindowPos(window, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
        }
    }
}

// ---------------------------------------------------------------- System

/// Numbers in the user's part of the registry. None: not set
pub fn user_switches<const N: usize>(names: &[(&str, &str); N]) -> [Option<u32>; N] {
    names.map(|(folder, name)| {
        let (folder, name) = (HSTRING::from(folder), HSTRING::from(name));
        let (mut value, mut size) = (0u32, 4u32);
        let found = unsafe { RegGetValueW(HKEY_CURRENT_USER, &folder, &name, RRF_RT_REG_DWORD, None, Some(&mut value as *mut u32 as *mut _), Some(&mut size)) };
        found.is_ok().then_some(value)
    })
}

pub fn set_user_switches<const N: usize>(names: &[(&str, &str); N], values: [Option<u32>; N]) -> Result<(), String> {
    for ((folder, name), value) in names.iter().zip(values) {
        let (folder, name) = (HSTRING::from(*folder), HSTRING::from(*name));
        let result = match value {
            Some(value) => unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &folder, &name, REG_DWORD.0, Some(&value as *const u32 as *const _), 4) },
            None => match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &folder, &name) } {
                ERROR_FILE_NOT_FOUND => ERROR_SUCCESS, // already gone
                result => result,
            },
        };
        result.ok().map_err(|e| e.message().to_string())?;
    }
    Ok(())
}

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

pub fn autostart() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, w!("OpenGameBar"), RRF_RT_REG_SZ, None, None, None) }.is_ok()
}

pub fn set_autostart(on: bool) {
    unsafe {
        if on {
            let Ok(path) = std::env::current_exe() else { return };
            let value: Vec<u16> = format!("\"{}\" --tray\0", path.display()).encode_utf16().collect();
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, RUN, w!("OpenGameBar"), REG_SZ.0, Some(value.as_ptr() as *const _), value.len() as u32 * 2);
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("OpenGameBar"));
        }
    }
}

fn write_shortcut(shortcut: &Path, program: &Path) -> windows::core::Result<()> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(program))?;
        link.SetWorkingDirectory(&HSTRING::from(program.parent().unwrap_or(program)))?;
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(shortcut), true)
    }
}

pub fn set_menu_entry(on: bool) {
    // own thread, because COM is set up per thread and the window needs it differently
    std::thread::spawn(move || {
        init_thread();
        let Ok(folder) = (unsafe { SHGetKnownFolderPath(&FOLDERID_Programs, KF_FLAG_DEFAULT, None) }) else { return };
        let path = unsafe { folder.to_string() };
        unsafe { CoTaskMemFree(Some(folder.0 as *const _)) };
        let Ok(shortcut) = path.map(|p| PathBuf::from(p).join("OpenGameBar.lnk")) else { return };
        if !on {
            let _ = std::fs::remove_file(shortcut);
        } else if let Ok(program) = std::env::current_exe() {
            let _ = write_shortcut(&shortcut, &program);
        }
    });
}

/// After an update the list of installed programs shows the new version.
/// Only if the installer registered this folder there (AppId from packaging/windows.iss).
pub fn refresh_installed_version(version: &str) {
    const ENTRY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{6B0F6D3B-5C0E-4E52-9A2D-0C1F4E7B8A35}_is1");
    let mut buffer = [0u16; 1024];
    let mut size = size_of_val(&buffer) as u32;
    let found = unsafe { RegGetValueW(HKEY_CURRENT_USER, ENTRY, w!("InstallLocation"), RRF_RT_REG_SZ, None, Some(buffer.as_mut_ptr() as *mut _), Some(&mut size)) };
    let folder = String::from_utf16_lossy(&buffer).trim_end_matches('\0').trim_end_matches('\\').to_lowercase();
    let here = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.display().to_string().to_lowercase()));
    if found.is_ok() && here == Some(folder) {
        let value: Vec<u16> = format!("{version}\0").encode_utf16().collect();
        let _ = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, ENTRY, w!("DisplayVersion"), REG_SZ.0, Some(value.as_ptr() as *const _), value.len() as u32 * 2) };
    }
}

pub fn steam_path() -> Option<String> {
    let mut buffer = [0u16; 512];
    let mut size = size_of_val(&buffer) as u32;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, w!("Software\\Valve\\Steam"), w!("SteamPath"), RRF_RT_REG_SZ, None, Some(buffer.as_mut_ptr() as *mut _), Some(&mut size)) }
        .ok()
        .ok()?;
    Some(String::from_utf16_lossy(&buffer).trim_end_matches('\0').to_string())
}

pub fn beep(frequency: u32, millis: u32) {
    std::thread::spawn(move || unsafe {
        let _ = Beep(frequency, millis);
    });
}

pub(super) fn capture_monitor() -> (HMONITOR, Option<RECT>) {
    let monitor = game_monitor();
    (monitor, monitor_rect(monitor))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Opens a window, so only on the test machine: `cargo test --lib the_list_of_devices -- --ignored`
    #[test]
    #[ignore = "opens a window"]
    fn the_list_of_devices_opens() {
        let there = || unsafe { FindWindowW(w!("#32770"), w!("Sound")) }.is_ok();
        assert!(!there());
        open_sound_settings();
        let opened = (0..200).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            there()
        });
        assert!(opened, "no window called Sound");
    }

    #[test]
    fn a_running_program_is_found_by_its_name() {
        let own = std::env::current_exe().unwrap().file_stem().unwrap().to_str().unwrap().to_lowercase();
        assert!(running(&["not there", &own]));
        assert!(!running(&["not there"]));
        batteries(); // whatever is connected, it must not fail
    }

    #[test]
    fn the_free_space_is_known() {
        assert!(free_space(&std::env::temp_dir()).is_some_and(|free| free > 0));
        assert_eq!(free_space(Path::new("Q:\\not there")), None);
    }

    #[test]
    fn start_menu_entry_opens_the_program() {
        init_thread();
        let shortcut = std::env::temp_dir().join(format!("opengamebar-test-{}.lnk", std::process::id()));
        let program = std::env::current_exe().unwrap();
        write_shortcut(&shortcut, &program).unwrap();
        let mut found = [0u16; 512];
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            link.cast::<IPersistFile>().unwrap().Load(&HSTRING::from(shortcut.as_path()), STGM_READ).unwrap();
            link.GetPath(&mut found, std::ptr::null_mut(), 0).unwrap();
        }
        let _ = std::fs::remove_file(shortcut);
        assert_eq!(String::from_utf16_lossy(&found).trim_end_matches('\0').to_lowercase(), program.display().to_string().to_lowercase());
    }
}
