//! OpenGameBar darf dem Spiel nie Eingaben schicken und seinen Prozess nie anfassen: kein Snap Tap,
//! keine Makros, keine Null-Binds. Dafuer wird man auf CS2-Servern gekickt oder gebannt.
use std::path::Path;

/// Windows- und Linux-Funktionen, die Eingaben erzeugen, umbelegen oder fremde Prozesse oeffnen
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
fn keine_eingaben_und_kein_zugriff_auf_fremde_prozesse() {
    let mut files = Vec::new();
    sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    assert!(files.len() > 10);
    for (path, text) in &files {
        for name in FORBIDDEN {
            assert!(!text.contains(name), "{name} in {path}");
        }
    }
}

/// Der Tastatur-Hook darf nur die Lautstaerketasten schlucken, nie eine Taste zum Spielen.
#[test]
fn hook_betrifft_nur_lautstaerketasten() {
    let text = include_str!("../src/platform/windows.rs");
    let start = text.find("fn keyboard_hook").unwrap();
    let hook = &text[start..start + text[start..].find("\n}").unwrap()];
    assert!(hook.contains("matches!(key, VOLUME_DOWN | VOLUME_UP)"));
    assert_eq!((hook.matches("LRESULT(1)").count(), text.matches("SetWindowsHookExW(").count()), (1, 1));
}

/// Ausgabegeraet, dessen Lautstaerke und die Technik des Headsets gehoeren dem Nutzer. Die App regelt
/// nur die Lautstaerke einzelner Programme.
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
            assert!(!text.contains(name), "{name} in {path}");
        }
    }
}
