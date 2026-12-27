//! Language: English is the default. German stands next to the English text in the code; all other
//! languages come from `lang/<code>.json`, which maps the English text to its translation.
use std::collections::HashMap;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Code and own name of every language. English and German first, the others in the order of `TABLES`.
pub const LANGUAGES: [(&str, &str); 9] = [
    ("en", "English"),
    ("de", "Deutsch"),
    ("es", "Español"),
    ("pt", "Português (Brasil)"),
    ("fr", "Français"),
    ("ru", "Русский"),
    ("pl", "Polski"),
    ("tr", "Türkçe"),
    ("zh", "简体中文"),
];

static CHOSEN: AtomicUsize = AtomicUsize::new(0);

type Table = HashMap<String, String>;
static TABLES: [LazyLock<Table>; 7] = [
    LazyLock::new(|| read(include_str!("../lang/es.json"))),
    LazyLock::new(|| read(include_str!("../lang/pt.json"))),
    LazyLock::new(|| read(include_str!("../lang/fr.json"))),
    LazyLock::new(|| read(include_str!("../lang/ru.json"))),
    LazyLock::new(|| read(include_str!("../lang/pl.json"))),
    LazyLock::new(|| read(include_str!("../lang/tr.json"))),
    LazyLock::new(|| read(include_str!("../lang/zh.json"))),
];

fn read(text: &str) -> Table {
    serde_json::from_str(text).unwrap_or_default() // a test checks every file
}

/// `choice` is "auto" or a code from `LANGUAGES`.
pub fn set(choice: &str) {
    let code = if choice == "auto" { crate::platform::system_language() } else { choice };
    // without a Chinese font there would only be empty boxes
    let code = if code == "zh" && !crate::widgets::has_chinese() { "en" } else { code };
    CHOSEN.store(LANGUAGES.iter().position(|(c, _)| *c == code).unwrap_or(0), Ordering::Relaxed);
}

pub fn code() -> &'static str {
    LANGUAGES[CHOSEN.load(Ordering::Relaxed)].0
}

/// Written by someone who speaks it? The languages from `lang` are translated by AI so far.
pub fn checked() -> bool {
    CHOSEN.load(Ordering::Relaxed) < 2
}

pub fn tr(en: &'static str, de: &'static str) -> &'static str {
    match CHOSEN.load(Ordering::Relaxed) {
        0 => en,
        1 => de,
        // a text without translation stays English
        other => TABLES[other - 2].get(en).map_or(en, String::as_str),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// The English texts of all `tr("...", ...)` in the code, and of the shipped presets
    fn texts() -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        let mut folders = vec![std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                if path.ends_with("i18n.rs") {
                    continue;
                }
                let code = std::fs::read_to_string(&path).unwrap();
                for (at, _) in code.match_indices("tr(") {
                    let part_of_a_name = code[..at].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_');
                    let rest = code[at + 3..].trim_start();
                    if part_of_a_name || !rest.starts_with('"') {
                        continue;
                    }
                    let mut end = 1;
                    while !rest[end..].starts_with('"') {
                        end += if rest[end..].starts_with('\\') { 2 } else { rest[end..].chars().next().unwrap().len_utf8() };
                    }
                    found.insert(serde_json::from_str(&rest[..=end]).unwrap_or_else(|e| panic!("{}: {e}", &rest[..=end])));
                }
            }
        }
        let presets: serde_json::Value = serde_json::from_str(include_str!("../presets/rules.json")).unwrap();
        for preset in presets.as_array().unwrap() {
            found.extend(["name", "about"].map(|key| preset[key].as_str().unwrap().to_string()));
        }
        assert!(found.len() > 300);
        found
    }

    #[test]
    fn every_text_is_translated() {
        let texts = texts();
        if let Ok(target) = std::env::var("OPENGAMEBAR_WRITE_TEXTS") {
            std::fs::write(target, serde_json::to_string_pretty(&texts).unwrap()).unwrap(); // the list for translators
        }
        for ((code, _), table) in LANGUAGES[2..].iter().zip(&TABLES) {
            let missing: Vec<_> = texts.iter().filter(|t| table.get(*t).is_none_or(|t| t.trim().is_empty())).collect();
            let unused: Vec<_> = table.keys().filter(|t| !texts.contains(*t)).collect();
            assert!(missing.is_empty() && unused.is_empty(), "lang/{code}.json: missing {missing:#?}, no longer used {unused:#?}");
        }
    }

    #[test]
    fn numbers_and_names_survive_the_translation() {
        for ((code, _), table) in LANGUAGES[2..].iter().zip(&TABLES) {
            for (en, other) in table.iter() {
                let numbers = |t: &str| t.chars().filter(char::is_ascii_digit).collect::<String>();
                assert_eq!(numbers(en), numbers(other), "{code}: {en} / {other}");
                for name in ["OpenGameBar", "TeamSpeak", "Discord", "CS2", "VB-CABLE", "VB-Audio", "Steam", "Windows", "GitHub", "Spotify"] {
                    assert_eq!(en.contains(name), other.contains(name), "{code}: {en} / {other}");
                }
            }
        }
    }
}
