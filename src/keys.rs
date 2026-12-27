//! Names of keys and combinations, readable and parseable again.
use crate::config::{ALT, CTRL, SHIFT, VOLUME_DOWN, VOLUME_UP, WIN};
use crate::i18n::tr;

pub fn key_name(vk: u32) -> String {
    let name = match vk {
        0 => tr("not set", "nicht gesetzt"),
        0x04 => tr("Middle mouse", "Mittlere Maustaste"),
        0x05 => tr("Mouse 4", "Maustaste 4"),
        0x06 => tr("Mouse 5", "Maustaste 5"),
        0x08 => tr("Backspace", "Rücktaste"),
        0x09 => "Tab",
        0x0D => "Enter",
        0x13 => "Pause",
        0x14 => tr("Caps Lock", "Feststelltaste"),
        0x20 => tr("Space", "Leertaste"),
        0x21 => tr("Page Up", "Bild hoch"),
        0x22 => tr("Page Down", "Bild runter"),
        0x23 => tr("End", "Ende"),
        0x24 => tr("Home", "Pos1"),
        0x25 => tr("Left", "Pfeil links"),
        0x26 => tr("Up", "Pfeil hoch"),
        0x27 => tr("Right", "Pfeil rechts"),
        0x28 => tr("Down", "Pfeil runter"),
        0x2C => tr("Print Screen", "Druck"),
        0x2D => tr("Insert", "Einfg"),
        0x2E => tr("Delete", "Entf"),
        0x6A => "Num *",
        0x6B => "Num +",
        0x6D => "Num -",
        0x6E => tr("Num .", "Num ,"),
        0x6F => "Num /",
        0xA0 => tr("Left Shift", "Umschalt links"),
        0xA1 => tr("Right Shift", "Umschalt rechts"),
        0xA2 => tr("Left Ctrl", "Strg links"),
        0xA3 => tr("Right Ctrl", "Strg rechts"),
        0xA4 => tr("Left Alt", "Alt links"),
        0xA5 => tr("Right Alt", "Alt rechts"),
        0xAD => tr("Mute key", "Stumm-Taste"),
        VOLUME_DOWN => tr("Volume down key", "Leiser-Taste"),
        VOLUME_UP => tr("Volume up key", "Lauter-Taste"),
        0xB0 => tr("Next key", "Weiter-Taste"),
        0xB1 => tr("Previous key", "Zurück-Taste"),
        0xB3 => tr("Play key", "Play-Taste"),
        0x30..=0x39 | 0x41..=0x5A => return char::from(vk as u8).to_string(),
        0x60..=0x69 => return format!("Num {}", vk - 0x60),
        0x70..=0x87 => return format!("F{}", vk - 0x6F),
        _ => return format!("{} {vk}", tr("Key", "Taste")),
    };
    name.into()
}

/// What is printed on the key, for the window. `key_name` is the same everywhere and can be parsed.
pub fn key_label(vk: u32) -> String {
    let printed = if (0xBA..=0xE2).contains(&vk) { crate::platform::key_char(vk) } else { None };
    printed.map_or_else(|| key_name(vk), |c| c.to_uppercase().collect())
}

/// The individual key labels of a combination, as printed on the keys.
pub fn chord_parts(mods: u8, key: u32) -> Vec<String> {
    parts(mods, key, key_label)
}

fn parts(mods: u8, key: u32, name: fn(u32) -> String) -> Vec<String> {
    let mut parts: Vec<String> = [(CTRL, tr("Ctrl", "Strg")), (ALT, "Alt"), (SHIFT, tr("Shift", "Umschalt")), (WIN, "Win")]
        .iter()
        .filter(|(bit, _)| mods & bit != 0)
        .map(|(_, name)| name.to_string())
        .collect();
    if key != 0 {
        parts.push(name(key));
    }
    parts
}

/// Parses e.g. "Ctrl+Volume up key", also with short forms such as "PgUp" or "Mouse4".
pub fn parse_chord(text: &str) -> Result<(u8, u32), String> {
    let mut rest = text.trim();
    let mut mods = 0;
    'mods: loop {
        for (names, bit) in [(["ctrl", "strg"], CTRL), (["alt", "alt"], ALT), (["shift", "umschalt"], SHIFT), (["win", "super"], WIN)] {
            for name in names {
                let Some((head, tail)) = rest.split_once('+') else { break 'mods };
                if head.trim().eq_ignore_ascii_case(name) {
                    mods |= bit;
                    rest = tail.trim_start();
                    continue 'mods;
                }
            }
        }
        break;
    }
    parse_key(rest).map(|key| (mods, key))
}

pub fn parse_key(text: &str) -> Result<u32, String> {
    let plain = |s: &str| s.to_lowercase().replace([' ', '_', '-'], "");
    let wanted = plain(text);
    let alias = match wanted.as_str() {
        "pgup" => 0x21,
        "pgdn" | "pgdown" => 0x22,
        "ins" => 0x2D,
        "del" => 0x2E,
        "wheelup" | "volumeup" | "volumewheelup" | "lautstärkeradhoch" => VOLUME_UP,
        "wheeldown" | "volumedown" | "volumewheeldown" | "lautstärkeradrunter" => VOLUME_DOWN,
        "num," | "num." => 0x6E,
        _ => 0,
    };
    if alias != 0 {
        return Ok(alias);
    }
    // "Num -" and "Num +" lose their sign when simplified
    (3..255)
        .find(|vk| key_name(*vk).eq_ignore_ascii_case(text.trim()))
        .or_else(|| (3..255).find(|vk| !matches!(vk, 0x6D) && plain(&key_name(*vk)) == wanted))
        .ok_or_else(|| format!("unknown key \"{text}\". Examples: F8, V, 5, Page Up, Mouse 4, Num +, F13, Volume up key. Any other key: \"Key <virtual key code>\""))
}

pub fn chord_name(mods: u8, key: u32) -> String {
    parts(mods, key, key_name).join("+")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_can_be_parsed_again() {
        for key in (3..255).filter(|k| !matches!(k, 0x10..=0x12)) {
            for mods in [0, CTRL, CTRL | ALT | SHIFT | WIN] {
                assert_eq!(parse_chord(&chord_name(mods, key)), Ok((mods, key)), "{}", chord_name(mods, key));
            }
        }
    }

    #[test]
    fn short_forms_and_errors() {
        assert_eq!(parse_chord("ctrl + PgUp"), Ok((CTRL, 0x21)));
        assert_eq!(parse_chord("Strg+Umschalt+f13"), Ok((CTRL | SHIFT, 0x7C)));
        assert_eq!(parse_chord("mouse4"), Ok((0, 5)));
        assert_eq!(parse_chord("Num +"), Ok((0, 0x6B)));
        assert_eq!(parse_chord("Ctrl+Volume wheel up"), Ok((CTRL, VOLUME_UP)), "its name until 0.9.0");
        assert_eq!(parse_chord("Num ,"), Ok((0, 0x6E)));
        assert!(parse_chord("Fn+F1").is_err());
        assert!(parse_chord("").is_err());
        assert!(parse_chord("Ctrl+").is_err());
    }
}
