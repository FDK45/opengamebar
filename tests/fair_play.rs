//! OpenGameBar must never send input to the game or touch its process: no snap tap,
//! no macros, no null binds. CS2 servers kick or ban for these.
use std::path::Path;

/// Windows and Linux functions that create or remap input or open other processes
const FORBIDDEN: [&str; 16] = [
    "SendInput",
    "keybd_event",
    "mouse_event",
    "SetKeyboardState",
    "BlockInput",
    "SetCursorPos",
    "InjectTouchInput",
    "uinput",
    "xtest",
    "fake_input",
    "ReadProcessMemory",
    "WriteProcessMemory",
    "CreateRemoteThread",
    "VirtualAllocEx",
    "PROCESS_ALL_ACCESS",
    "PROCESS_VM_",
];

fn sources(folder: &Path, found: &mut Vec<(String, String)>) {
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") {
            found.push((path.display().to_string(), std::fs::read_to_string(&path).unwrap()));
        }
    }
}

#[test]
fn no_input_and_no_access_to_other_processes() {
    let mut files = Vec::new();
    sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    assert!(files.len() > 10);
    for (path, text) in &files {
        for name in FORBIDDEN {
            assert!(!text.contains(name), "{name} in {path}");
        }
    }
}

/// The keyboard hook may only swallow the volume keys, never a key used for playing.
#[test]
fn hook_only_affects_volume_keys() {
    let text = include_str!("../src/platform/windows.rs");
    let start = text.find("fn keyboard_hook").unwrap();
    let hook = &text[start..start + text[start..].find("\n}").unwrap()];
    assert!(hook.contains("matches!(key, VOLUME_DOWN | VOLUME_UP)"));
    assert_eq!((hook.matches("LRESULT(1)").count(), text.matches("SetWindowsHookExW(").count()), (1, 1));
}

/// The output device, its volume and the headset's features belong to the user. The app only
/// changes the volume of individual programs. The one exception is tested below.
#[test]
fn output_device_and_headset_are_never_changed() {
    const DEVICES: [&str; 14] = [
        "SetDefaultEndpoint",
        "PolicyConfig",
        "IAudioEndpointVolume",
        "AUDCLNT_SHAREMODE_EXCLUSIVE",
        "waveOutSetVolume",
        "HidD_",
        "hidapi",
        "hidraw",
        "DeviceIoControl",
        "set-default-sink",
        "set_default_sink",
        "set-sink-volume",
        "set_sink_volume",
        "set-sink-mute",
    ];
    let mut files = Vec::new();
    sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    for (path, text) in &files {
        for name in DEVICES {
            let allowed = usize::from(name == "SetDefaultEndpoint" && path.ends_with("windows.rs"));
            assert_eq!(text.matches(name).count(), allowed, "{name} in {path}");
        }
    }
}

/// Windows makes the devices of a new driver the default. Only then, right after setting up the
/// noise filter, may the app put back what the user had before. Nothing else may switch devices.
#[test]
fn devices_are_only_put_back_after_the_driver_setup() {
    let mut files = Vec::new();
    sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    // the identifier of the interface that can switch, in any spelling
    let switch = |text: &str| text.to_lowercase().replace('_', "").matches("f8679f50").count();
    for (path, text) in &files {
        let code = text.split("mod tests {").next().unwrap();
        let name = Path::new(path).file_name().unwrap().to_str().unwrap();
        let calls = code.matches("set_default_device(").count() - code.matches("fn set_default_device(").count();
        assert_eq!(calls, usize::from(name == "cable.rs"), "set_default_device in {path}");
        assert_eq!(code.matches(".put_back(").count(), usize::from(name == "cable.rs"), "put_back in {path}");
        assert_eq!(switch(text), usize::from(name == "windows.rs"), "the interface in {path}");
    }
    // hiding is only for the third end of our own cable
    let windows = include_str!("../src/platform/windows.rs").replace('\r', "");
    let code = windows.replace(windows.split("#[cfg(test)]\npub fn show_spare_end(").nth(1).unwrap().split("\n}").next().unwrap(), "");
    assert_eq!((code.matches(" set_visible(&").count(), code.matches("fn set_visible(").count()), (1, 1));
    let naming = code.split("pub fn name_cable(").nth(1).unwrap().split("\n}").next().unwrap();
    assert!(naming.contains("if spare {\n                    set_visible(") && naming.contains("contains(\"(VB-Audio Virtual Cable)\")"));
    let cable = include_str!("../src/cable.rs").replace('\r', "");
    let body = |start: &str, end: &str| cable.split(start).nth(1).unwrap().split(end).next().unwrap().to_string();
    assert!(body("fn put_back(", "\n    }").contains("in self.pushed_aside("), "only devices the user had");
    let install = body("pub fn install(", "\n}");
    let order = ["sound_devices()", "setup(\"-i -h\")", ".put_back("].map(|step| install.find(step).expect(step));
    assert!(order.is_sorted(), "{order:?}");
}
