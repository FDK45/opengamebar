//! Sprechtaste aus den Einstellungsdateien von CS2. Das Spiel selbst wird dafuer nicht angefasst.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Inhalt einer Einstellungsdatei des Spielers, leer wenn es sie nicht gibt
pub fn settings(name: &str) -> String {
    let steam = PathBuf::from(crate::platform::steam_path().unwrap_or_default());
    newest(&steam.join("userdata"), &format!("730/local/cfg/{name}")).unwrap_or_default()
}

/// Bei mehreren Steam-Konten zaehlt das zuletzt gespielte.
pub fn newest(accounts: &Path, name: &str) -> Option<String> {
    let files = std::fs::read_dir(accounts).ok()?.flatten().map(|account| account.path().join(name));
    let (_, path) = files.filter_map(|path| Some((path.metadata().ok()?.modified().ok()?, path))).max()?;
    std::fs::read_to_string(path).ok()
}

/// Zeilen der Form `"x" "+voicerecord"`
fn bindings(text: &str) -> impl Iterator<Item = (String, &str)> {
    text.lines().filter_map(|line| {
        let mut parts = line.trim().strip_prefix('"')?.splitn(2, '"');
        let (key, rest) = (parts.next()?, parts.next()?.trim());
        Some((key.to_lowercase(), rest.strip_prefix('"')?.strip_suffix('"')?))
    })
}

/// Der Spieler speichert nur, was von der Vorgabe abweicht; "<unbound>" loescht eine Taste.
fn voice(default: &str, own: &str) -> Vec<u32> {
    let all: BTreeMap<String, &str> = bindings(default).chain(bindings(own)).collect();
    let talks = all.into_iter().filter(|(_, action)| action.split(';').any(|a| a.trim() == "+voicerecord"));
    // kennen wir eine davon nicht, gilt lieber die in OpenGameBar eingestellte Taste
    talks.map(|(key, _)| key_code(&key)).collect::<Option<_>>().unwrap_or_default()
}

fn key_code(name: &str) -> Option<u32> {
    let name = match name {
        "mouse3" => return Some(0x04),
        "mouse4" => return Some(0x05),
        "mouse5" => return Some(0x06),
        "capslock" => return Some(0x14),
        "space" => return Some(0x20),
        "shift" => return Some(0xA0),
        "rshift" => return Some(0xA1),
        "ctrl" => return Some(0xA2),
        "rctrl" => return Some(0xA3),
        "alt" => return Some(0xA4),
        "ralt" => return Some(0xA5),
        "uparrow" => return Some(0x26),
        "downarrow" => return Some(0x28),
        "leftarrow" => return Some(0x25),
        "rightarrow" => return Some(0x27),
        "backspace" => return Some(0x08),
        "tab" => return Some(0x09),
        "enter" => return Some(0x0D),
        "pause" => return Some(0x13),
        "pgup" => return Some(0x21),
        "pgdn" => return Some(0x22),
        "end" => return Some(0x23),
        "home" => return Some(0x24),
        "ins" => return Some(0x2D),
        "del" => return Some(0x2E),
        "kp_0" | "kp_ins" => return Some(0x60),
        "kp_1" | "kp_end" => return Some(0x61),
        "kp_2" | "kp_downarrow" => return Some(0x62),
        "kp_3" | "kp_pgdn" => return Some(0x63),
        "kp_4" | "kp_leftarrow" => return Some(0x64),
        "kp_5" => return Some(0x65),
        "kp_6" | "kp_rightarrow" => return Some(0x66),
        "kp_7" | "kp_home" => return Some(0x67),
        "kp_8" | "kp_uparrow" => return Some(0x68),
        "kp_9" | "kp_pgup" => return Some(0x69),
        "kp_multiply" => return Some(0x6A),
        "kp_plus" => return Some(0x6B),
        "kp_minus" => return Some(0x6D),
        "kp_del" => return Some(0x6E),
        "kp_slash" | "kp_divide" => return Some(0x6F),
        name => name,
    };
    // Buchstaben, Ziffern und F-Tasten heissen ueberall gleich; Satzzeichen haengen vom Layout ab
    crate::keys::parse_key(name).ok()
}

/// Die Tasten, mit denen man in CS2 gerade spricht. Leer, wenn sich nichts lesen laesst.
pub fn voice_keys() -> Vec<u32> {
    let default = crate::gsi::folder().and_then(|f| std::fs::read_to_string(f.join("user_keys_default.vcfg")).ok());
    default.map(|d| voice(&d, &settings("cs2_user_keys_0_slot0.vcfg"))).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFAULT: &str = "\"config\"\n{\n\t\"bindings\"\n\t{\n\t\t\"w\" \"+forward\"\r\n\t\t\"MOUSE4\" \t\t\"+voicerecord\"\r\n\t}\n}\n";

    #[test]
    fn own_keys_replace_the_default() {
        assert_eq!(voice(DEFAULT, ""), [0x05]);
        assert_eq!(voice(DEFAULT, "\t\t\"x\"\t\t\"+voicerecord\"\r\n\t\t\"MOUSE4\"\t\t\"<unbound>\"\r\n\t\t\"F5\"\t\t\"say +voicerecord\"\r\n"), [0x58]);
        assert_eq!(voice(DEFAULT, "\"v\" \"+voicerecord; slot1\""), [0x05, 0x56]);
        assert_eq!(voice(DEFAULT, "\"MOUSE4\" \"<unbound>\""), [0u32; 0]);
        assert_eq!(voice(DEFAULT, "\"semicolon\" \"+voicerecord\""), [0u32; 0], "unknown key: use the one set in the app");
    }

    #[test]
    fn key_names_of_the_game_do_not_depend_on_the_language() {
        for (name, key) in [("home", 0x24), ("end", 0x23), ("backspace", 0x08), ("kp_5", 0x65), ("kp_plus", 0x6B), ("x", 0x58), ("f8", 0x77)] {
            assert_eq!(key_code(name), Some(key), "{name}");
        }
    }

    #[test]
    fn reads_the_account_that_played_last() {
        let root = std::env::temp_dir().join(format!("opengamebar-cs2-{}", std::process::id()));
        for (account, text, age) in [("1", "old", 100), ("2", "new", 0)] {
            let folder = root.join(account).join("730/local/cfg");
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("a.vcfg"), text).unwrap();
            let time = std::time::SystemTime::now() - std::time::Duration::from_secs(age);
            std::fs::File::options().write(true).open(folder.join("a.vcfg")).unwrap().set_modified(time).unwrap();
        }
        std::fs::create_dir_all(root.join("3")).unwrap();
        assert_eq!(newest(&root, "730/local/cfg/a.vcfg").as_deref(), Some("new"));
        assert_eq!(newest(&root, "730/local/cfg/b.vcfg"), None);
        let _ = std::fs::remove_dir_all(root);
    }
}
