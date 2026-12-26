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
/// `ours`: Die Datei war bisher nicht leer, Nullen in CS2 stammen also vermutlich von ihr.
/// `running`: CS2 speichert erst beim Beenden, bis dahin sagt `current` nichts ueber unsere Nullen.
fn plan(current: &Volumes, saved: &mut Volumes, off: bool, ours: bool, running: bool) -> String {
    if current.values().any(|v| !is_zero(v)) {
        if !ours {
            saved.clear();
        }
        for (name, value) in current {
            // eine Null von uns ist nicht der Wunsch des Nutzers, der alte Wert gilt weiter
            if !is_zero(value) || !saved.contains_key(name) {
                saved.insert(name.clone(), value.clone());
            }
        }
    }
    let line = |(name, value): (&String, &str)| format!("{name} \"{value}\"\n");
    let still_silent = |(name, value): (&String, &String)| !is_zero(value) && current.get(name).is_some_and(|v| is_zero(v));
    if off && !saved.is_empty() {
        saved.keys().map(|name| line((name, "0"))).collect()
    } else if !off && ours && !saved.is_empty() && (running || saved.iter().any(still_silent)) {
        saved.iter().map(|(name, value)| line((name, value))).collect()
    } else {
        EMPTY.into()
    }
}

/// Laedt CS2 die Datei beim Start? None, wenn sich das nicht feststellen laesst.
/// Steam schreibt seine Datei mit Verzoegerung, spaetestens beim Beenden.
pub fn loaded_at_start() -> Option<bool> {
    let ours = |text: &str| text.lines().any(|l| !l.trim_start().starts_with("//") && l.contains("opengamebar_music"));
    if crate::gsi::folder().and_then(|f| std::fs::read_to_string(f.join("autoexec.cfg")).ok()).is_some_and(|t| ours(&t)) {
        return Some(true);
    }
    let accounts = std::path::PathBuf::from(crate::platform::steam_path()?).join("userdata");
    crate::cs2_keys::newest(&accounts, "config/localconfig.vdf").map(|t| ours(launch_options(&t)))
}

/// Die Startoptionen von CS2 (App 730) aus der Datei, in der Steam sie ablegt
fn launch_options(vdf: &str) -> &str {
    let (mut path, mut name): (Vec<&str>, &str) = (Vec::new(), "");
    for line in vdf.lines().map(str::trim) {
        match line {
            "{" => path.push(name),
            "}" => drop(path.pop()),
            _ => {
                let mut parts = line.strip_prefix('"').unwrap_or("").splitn(2, '"');
                name = parts.next().unwrap_or("");
                // unter "apps" stehen die Spiele; dieselbe Nummer gibt es auch in anderen Listen
                if name.eq_ignore_ascii_case("LaunchOptions") && matches!(path[..], [.., apps, "730"] if apps.eq_ignore_ascii_case("apps")) {
                    return parts.next().unwrap_or("").trim();
                }
            }
        }
    }
    ""
}

/// Bringt die Datei auf den neuen Stand. `off` = Musikkits sollen beim naechsten Laden stumm sein.
pub fn update(saved: &mut Volumes, off: bool, running: bool) -> Result<(), String> {
    let folder = crate::gsi::folder().ok_or(crate::i18n::tr("CS2 was not found", "CS2 wurde nicht gefunden"))?;
    let current = read(&crate::cs2_keys::settings("cs2_machine_convars.vcfg"));
    let path = folder.join(FILE);
    let old = std::fs::read_to_string(&path).ok();
    let text = plan(&current, saved, off, old.as_ref().is_some_and(|t| t != EMPTY), running);
    if old.as_deref() != Some(&text) {
        std::fs::write(path, text).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Beim Beenden der App: Die Musikkits sollen ohne sie wieder zu hoeren sein.
pub fn give_back(saved: &mut Volumes) -> Result<(), String> {
    if saved.is_empty() {
        return Ok(());
    }
    update(saved, false, crate::platform::sessions(false).iter().any(|s| s.app == "cs2"))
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
        let off = plan(&loud, &mut saved, true, false, false);
        assert!(off.contains("snd_mvp_volume \"0\"\n") && !off.contains("tensecond"));
        // CS2 hat die Nullen uebernommen und gespeichert
        let silent = loud.keys().map(|k| (k.clone(), "0.000000".to_string())).collect();
        assert_eq!(plan(&silent, &mut saved, true, true, false), off);
        assert!(plan(&silent, &mut saved, false, true, false).contains("snd_mvp_volume \"0.16\"\n"));
        // alles wieder hoerbar: eigene Aenderungen im Spiel nicht mehr ueberschreiben
        assert_eq!(plan(&loud, &mut saved, false, true, false), EMPTY);
    }

    #[test]
    fn switched_off_while_cs2_runs() {
        // CS2 hat die Nullen geladen, sie aber noch nicht gespeichert
        let (mut saved, loud) = (Volumes::new(), read(LOUD));
        plan(&loud, &mut saved, true, false, true);
        assert!(plan(&loud, &mut saved, false, true, true).contains("snd_mvp_volume \"0.16\"\n"), "must not forget the old volumes yet");
        let silent = loud.keys().map(|k| (k.clone(), "0".to_string())).collect();
        assert!(plan(&silent, &mut saved, false, true, false).contains("snd_mvp_volume \"0.16\"\n"));
        assert_eq!(plan(&loud, &mut saved, false, true, false), EMPTY);
    }

    #[test]
    fn wer_ohnehin_alles_stumm_hat_behaelt_das() {
        let mut saved = Volumes::new();
        let silent = Volumes::from([("snd_mvp_volume".into(), "0".into())]);
        assert_eq!(plan(&silent, &mut saved, false, false, false), EMPTY);
        assert_eq!(plan(&silent, &mut saved, true, false, false), EMPTY);
    }

    #[test]
    fn one_volume_changed_in_game_keeps_the_others() {
        let volumes = |mvp: &str, end: &str| Volumes::from([("snd_mvp_volume".to_string(), mvp.to_string()), ("snd_roundend_volume".to_string(), end.to_string())]);
        let mut saved = Volumes::new();
        plan(&volumes("0.16", "0.2"), &mut saved, true, false, false);
        // alles stumm, dann stellt der Nutzer im Spiel nur die MVP-Musik an
        plan(&volumes("0.5", "0"), &mut saved, true, true, false);
        assert_eq!(saved, volumes("0.5", "0.2"));
        let back = plan(&volumes("0.5", "0"), &mut saved, false, true, false);
        assert!(back.contains("snd_mvp_volume \"0.5\"\n") && back.contains("snd_roundend_volume \"0.2\"\n"), "{back}");
        // ohne uns stummgestellt ist sein Wunsch
        assert_eq!(plan(&volumes("0.5", "0"), &mut saved, false, false, false), EMPTY);
        assert_eq!(saved, volumes("0.5", "0"));
    }

    #[test]
    fn finds_the_launch_options_of_cs2_only() {
        let game = |id: &str, options: &str| format!("\t\"{id}\"\n\t{{\n\t\t\"LastPlayed\"\t\t\"1\"\n\t\t\"LaunchOptions\"\t\t\"{options}\"\n\t}}\n");
        let file = |list: &str, games: &str| format!("\"{list}\"\n{{\n{games}}}\n");
        assert_eq!(launch_options(&file("apps", &(game("570", "+exec opengamebar_music") + &game("730", "-novid +exec a")))), "\"-novid +exec a\"");
        assert_eq!(launch_options(&file("other", &game("730", "+exec opengamebar_music"))), "");
        assert_eq!(launch_options("\"apps\"\n{\n"), "");
    }
}
