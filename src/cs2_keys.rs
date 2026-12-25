//! Sprechtaste aus den Einstellungsdateien von CS2. Das Spiel selbst wird dafuer nicht angefasst.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Inhalt einer Einstellungsdatei des Spielers, leer wenn es sie nicht gibt
pub fn settings(name: &str) -> String {
    let steam = PathBuf::from(crate::platform::steam_path().unwrap_or_default());
    newest(&steam.join("userdata"), name).unwrap_or_default()
}

/// Bei mehreren Steam-Konten zaehlt das zuletzt gespielte.
fn newest(accounts: &Path, name: &str) -> Option<String> {
    let files = std::fs::read_dir(accounts).ok()?.flatten().map(|account| account.path().join("730/local/cfg").join(name));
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
    talks.filter_map(|(key, _)| key_code(&key)).collect()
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
        name => name,
    };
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
        assert_eq!(newest(&root, "a.vcfg").as_deref(), Some("new"));
        assert_eq!(newest(&root, "b.vcfg"), None);
        let _ = std::fs::remove_dir_all(root);
    }
}
