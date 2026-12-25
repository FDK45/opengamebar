//! Musikkits in CS2 aus, solange der Musik-Player laeuft.
//!
//! Von aussen laesst sich das nur mit Eingaben ins Spiel sofort umschalten, und die schickt diese
//! App nie. Stattdessen haelt sie eine kleine Config-Datei aktuell, die CS2 beim Start laedt
//! (Startoption `+exec opengamebar_music`) oder die sich der Nutzer auf eine Taste legt.
use std::collections::BTreeMap;

pub const FILE: &str = "opengamebar_music.cfg";
pub const LAUNCH_OPTION: &str = "+exec opengamebar_music";
const EMPTY: &str = "// OpenGameBar: nothing to change\n";

/// Ohne Bombe und 10-Sekunden-Warnung: Die Musik dort ist ein Hinweis im Spiel.
const VOLUMES: [&str; 6] = ["snd_mvp_volume", "snd_roundstart_volume", "snd_roundaction_volume", "snd_roundend_volume", "snd_deathcamera_volume", "snd_menumusic_volume"];

pub type Volumes = BTreeMap<String, String>;

/// Liest die Lautstaerken aus der Datei, in der CS2 die Einstellungen des Spielers ablegt.
fn read(vcfg: &str) -> Volumes {
    vcfg.lines()
        .filter_map(|line| {
            let mut parts = line.split('"').filter(|p| !p.trim().is_empty());
            let (name, value) = (parts.next()?.split('$').next()?, parts.next()?);
            // auch die Varianten je Spielmodus wie snd_mvp_volume_casual
            let known = VOLUMES.iter().any(|v| name == *v || name.strip_prefix(v).is_some_and(|rest| rest.starts_with('_')));
            // der Wert landet in einer Config-Datei, deshalb nur echte Zahlen
            (known && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && value.parse::<f32>().is_ok_and(f32::is_finite)).then(|| (name.into(), value.into()))
        })
        .collect()
}

fn is_zero(value: &str) -> bool {
    value.parse::<f32>().unwrap_or(0.0) == 0.0
}

/// Bestimmt den Inhalt der Config-Datei und merkt sich in `saved`, was der Nutzer eingestellt hatte.
fn plan(current: &Volumes, saved: &mut Volumes, off: bool) -> String {
    if current.values().any(|v| !is_zero(v)) {
        // CS2 ist gerade hoerbar eingestellt: das ist der Wunsch des Nutzers
        *saved = current.clone();
    }
    let line = |(name, value): (&String, &str)| format!("{name} \"{value}\"\n");
    if off && !saved.is_empty() {
        saved.keys().map(|name| line((name, "0"))).collect()
    } else if !off && !saved.is_empty() && !current.is_empty() && current.values().all(|v| is_zero(v)) {
        saved.iter().map(|(name, value)| line((name, value))).collect()
    } else {
        EMPTY.into()
    }
}

/// Bringt die Datei auf den neuen Stand. `off` = Musikkits sollen beim naechsten Laden stumm sein.
pub fn update(saved: &mut Volumes, off: bool) -> Result<(), String> {
    let folder = crate::gsi::folder().ok_or(crate::i18n::tr("CS2 was not found", "CS2 wurde nicht gefunden"))?;
    let steam = std::path::PathBuf::from(crate::platform::steam_path().unwrap_or_default());
    // bei mehreren Konten zaehlt das zuletzt gespielte
    let newest = std::fs::read_dir(steam.join("userdata"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|account| account.path().join("730/local/cfg/cs2_user_convars_0_slot0.vcfg"))
        .filter_map(|path| Some((path.metadata().ok()?.modified().ok()?, path)))
        .max()
        .map(|(_, path)| path);
    let current = newest.and_then(|p| std::fs::read_to_string(p).ok()).map(|t| read(&t)).unwrap_or_default();
    let text = plan(&current, saved, off);
    let path = folder.join(FILE);
    if std::fs::read_to_string(&path).ok().as_deref() != Some(&text) {
        std::fs::write(path, text).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOUD: &str = "\t\t\"snd_mvp_volume$4\"\t\t\"0.16\"\n\t\t\"snd_mvp_volume_casual$4\"\t\t\"0.1\"\n\t\t\"snd_tensecondwarning_volume$4\"\t\t\"0.02\"\n\t\t\"snd_menumusic_volume$4\"\t\t\"0\"\n\t\t\"cl_x\"\t\t\"1\"\n";

    #[test]
    fn liest_nur_musikkit_lautstaerken() {
        let v = read(LOUD);
        assert_eq!(v.keys().map(String::as_str).collect::<Vec<_>>(), ["snd_menumusic_volume", "snd_mvp_volume", "snd_mvp_volume_casual"]);
        assert!(read("\"snd_mvp_volume$4\" \"1; quit\"\n\"snd_mvp_volume;quit\" \"1\"").is_empty());
    }

    #[test]
    fn aus_und_wieder_zurueck() {
        let mut saved = Volumes::new();
        let loud = read(LOUD);
        let off = plan(&loud, &mut saved, true);
        assert!(off.contains("snd_mvp_volume \"0\"\n") && !off.contains("tensecond"));
        // CS2 hat die Nullen uebernommen und gespeichert
        let silent = loud.keys().map(|k| (k.clone(), "0.000000".to_string())).collect();
        assert_eq!(plan(&silent, &mut saved, true), off);
        assert!(plan(&silent, &mut saved, false).contains("snd_mvp_volume \"0.16\"\n"));
        // alles wieder hoerbar: eigene Aenderungen im Spiel nicht mehr ueberschreiben
        assert_eq!(plan(&loud, &mut saved, false), EMPTY);
    }

    #[test]
    fn wer_ohnehin_alles_stumm_hat_behaelt_das() {
        let mut saved = Volumes::new();
        let silent = Volumes::from([("snd_mvp_volume".into(), "0".into())]);
        assert_eq!(plan(&silent, &mut saved, false), EMPTY);
        assert_eq!(plan(&silent, &mut saved, true), EMPTY);
    }
}
