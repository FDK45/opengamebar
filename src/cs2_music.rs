//! CS2 music kits off while the music player is running.
//!
//! From outside, this can only be switched instantly by sending input to the game, and this app
//! never does that. Instead it keeps a small config file up to date and adds one line to the
//! game's `autoexec.cfg`, which CS2 loads on start. Where that does not work, the launch option
//! `+exec opengamebar_music` does the same.
use std::collections::BTreeMap;

pub const FILE: &str = "opengamebar_music.cfg";
pub const LAUNCH_OPTION: &str = "+exec opengamebar_music";
const EMPTY: &str = "// OpenGameBar: nothing to change\n";

/// Without bomb and 10-second warning: the music there is an in-game cue.
const VOLUMES: [&str; 6] = ["snd_mvp_volume", "snd_roundstart_volume", "snd_roundaction_volume", "snd_roundend_volume", "snd_deathcamera_volume", "snd_menumusic_volume"];

pub type Volumes = BTreeMap<String, String>;

/// Reads the volumes from the file in which CS2 stores the player's settings.
fn read(vcfg: &str) -> Volumes {
    vcfg.lines()
        .filter_map(|line| {
            let mut parts = line.split('"').filter(|p| !p.trim().is_empty());
            let (name, value) = (parts.next()?.split('$').next()?, parts.next()?);
            // also the per-game-mode variants such as snd_mvp_volume_casual
            let known = VOLUMES.iter().any(|v| name == *v || name.strip_prefix(v).is_some_and(|rest| rest.starts_with('_')));
            // the value ends up in a config file, so only real numbers
            (known && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && value.parse::<f32>().is_ok_and(f32::is_finite)).then(|| (name.into(), value.into()))
        })
        .collect()
}

fn is_zero(value: &str) -> bool {
    value.parse::<f32>().unwrap_or(0.0) == 0.0
}

/// Determines the contents of the config file and remembers in `saved` what the user had set.
/// `ours`: the file was not empty so far, so zeros in CS2 probably come from it.
/// `running`: CS2 only saves on exit, until then `current` says nothing about our zeros.
fn plan(current: &Volumes, saved: &mut Volumes, off: bool, ours: bool, running: bool) -> String {
    if current.values().any(|v| !is_zero(v)) {
        if !ours {
            saved.clear();
        }
        for (name, value) in current {
            // a zero from us is not what the user wants, the old value still applies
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

const AUTOEXEC: &str = "autoexec.cfg";
/// Only lines that end like this are ever removed again
const MARK: &str = "// added by OpenGameBar";

/// The user's own autoexec with or without our line; everything else stays as it is
fn hooked(text: &str, on: bool) -> String {
    let line = format!("exec {} {MARK}", FILE.trim_end_matches(".cfg"));
    if on && text.lines().any(|l| l.trim_end() == line) {
        return text.into();
    }
    let mut rest: String = text.split_inclusive('\n').filter(|l| !l.trim_end().ends_with(MARK)).collect();
    if on {
        let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
        if !rest.is_empty() && !rest.ends_with('\n') {
            rest += end;
        }
        rest += &(line + end);
    }
    rest
}

/// Makes CS2 load our file on start, or no longer.
pub fn hook(on: bool) -> Result<(), String> {
    let Some(folder) = crate::gsi::folder() else { return Ok(()) };
    let path = folder.join(AUTOEXEC);
    let old = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("{AUTOEXEC}: {e}")), // unreadable, so better not touched
    };
    let new = hooked(&old, on);
    if new == old {
        return Ok(());
    }
    // never half a file: it may hold the user's own lines. A link to it stays a link
    let link = path.is_symlink();
    let path = std::fs::canonicalize(&path).unwrap_or(path);
    let next = path.with_extension("cfg.new");
    let result = if new.is_empty() && !link { std::fs::remove_file(&path) } else { std::fs::write(&next, new).and_then(|_| std::fs::rename(&next, &path)) };
    result.map_err(|e| format!("{AUTOEXEC}: {e}"))
}

/// Does CS2 load the file on start? None if that cannot be determined.
/// Steam writes its file with a delay, at the latest on exit.
pub fn loaded_at_start() -> Option<bool> {
    let ours = |text: &str| text.lines().any(|l| !l.trim_start().starts_with("//") && l.contains("opengamebar_music"));
    if crate::gsi::folder().and_then(|f| std::fs::read_to_string(f.join(AUTOEXEC)).ok()).is_some_and(|t| ours(&t)) {
        return Some(true);
    }
    let accounts = std::path::PathBuf::from(crate::platform::steam_path()?).join("userdata");
    crate::cs2_keys::newest(&accounts, "config/localconfig.vdf").map(|t| ours(launch_options(&t)))
}

/// CS2's (app 730) launch options from the file in which Steam stores them
fn launch_options(vdf: &str) -> &str {
    let (mut path, mut name): (Vec<&str>, &str) = (Vec::new(), "");
    for line in vdf.lines().map(str::trim) {
        match line {
            "{" => path.push(name),
            "}" => drop(path.pop()),
            _ => {
                let mut parts = line.strip_prefix('"').unwrap_or("").splitn(2, '"');
                name = parts.next().unwrap_or("");
                // the games are under "apps"; the same number also occurs in other lists
                if name.eq_ignore_ascii_case("LaunchOptions") && matches!(path[..], [.., apps, "730"] if apps.eq_ignore_ascii_case("apps")) {
                    return parts.next().unwrap_or("").trim();
                }
            }
        }
    }
    ""
}

/// Has it worked? CS2 stores its volumes when it quits, so they tell what it has loaded.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Proof {
    /// CS2 has not run with it yet
    #[default]
    Open,
    Muted,
    Failed,
}

/// Follows CS2 from start to exit
#[derive(Default)]
pub struct Watch {
    running: bool,
    /// The file as CS2 found it on start would have muted the kits
    armed: bool,
    /// What CS2 had stored when it started
    before: String,
    failed: bool,
}

impl Watch {
    /// `muting`: the file on the disk mutes the kits right now. `stored`: the settings file of CS2.
    fn look(&mut self, running: bool, muting: bool, stored: &str, saved: &Volumes) -> Proof {
        let current = read(stored);
        let audible = |v: Option<&String>| v.is_some_and(|v| !is_zero(v));
        let muted = saved.iter().any(|(name, value)| !is_zero(value) && current.get(name).is_some_and(|v| is_zero(v)));
        if running && !self.running {
            (self.armed, self.before) = (muting, stored.into());
        }
        self.running = running;
        // a crash stores nothing and says nothing
        if self.armed && !running && stored != self.before {
            self.armed = false;
            self.failed = !muted && saved.keys().any(|name| audible(current.get(name)));
        }
        match () {
            _ if muted => Proof::Muted,
            _ if self.failed => Proof::Failed,
            _ => Proof::Open,
        }
    }

    pub fn check(&mut self, running: bool, saved: &Volumes) -> Proof {
        let file = crate::gsi::folder().and_then(|f| std::fs::read_to_string(f.join(FILE)).ok()).unwrap_or_default();
        let muting = file.lines().any(|l| l.ends_with(" \"0\""));
        self.look(running, muting, &crate::cs2_keys::settings("cs2_machine_convars.vcfg"), saved)
    }
}

/// Brings the file up to date. `off` = music kits should be muted on the next load.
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

/// When the app quits: the music kits should be audible again without it.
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
    fn reads_only_music_kit_volumes() {
        let v = read(LOUD);
        assert_eq!(v.keys().map(String::as_str).collect::<Vec<_>>(), ["snd_menumusic_volume", "snd_mvp_volume", "snd_mvp_volume_casual"]);
        assert!(read("\"snd_mvp_volume$4\" \"1; quit\"\n\"snd_mvp_volume;quit\" \"1\"").is_empty());
    }

    #[test]
    fn the_users_autoexec_stays_as_it_is() {
        let ours = "exec opengamebar_music // added by OpenGameBar";
        assert_eq!(hooked("", true), format!("{ours}\n"));
        for own in ["bind x y\n", "bind x y\r\n// note\r\n", "exec opengamebar_music\n"] {
            let with = hooked(own, true);
            assert!(with.starts_with(own) && with.trim_end().ends_with(ours), "{with}");
            assert_eq!(hooked(&with, true), with, "only once");
            assert_eq!(hooked(&with, false), own);
        }
        // no line break at the end: the user's last line must not run into ours
        assert_eq!(hooked("bind x y", true), format!("bind x y\n{ours}\n"));
        assert_eq!(hooked(&format!("{ours}\n"), false), "", "nothing left, the file can go");
    }

    #[test]
    fn off_and_back_again() {
        let mut saved = Volumes::new();
        let loud = read(LOUD);
        let off = plan(&loud, &mut saved, true, false, false);
        assert!(off.contains("snd_mvp_volume \"0\"\n") && !off.contains("tensecond"));
        // CS2 has taken over and saved the zeros
        let silent = loud.keys().map(|k| (k.clone(), "0.000000".to_string())).collect();
        assert_eq!(plan(&silent, &mut saved, true, true, false), off);
        assert!(plan(&silent, &mut saved, false, true, false).contains("snd_mvp_volume \"0.16\"\n"));
        // everything audible again: no longer overwrite changes made in game
        assert_eq!(plan(&loud, &mut saved, false, true, false), EMPTY);
    }

    #[test]
    fn switched_off_while_cs2_runs() {
        // CS2 has loaded the zeros but not saved them yet
        let (mut saved, loud) = (Volumes::new(), read(LOUD));
        plan(&loud, &mut saved, true, false, true);
        assert!(plan(&loud, &mut saved, false, true, true).contains("snd_mvp_volume \"0.16\"\n"), "must not forget the old volumes yet");
        let silent = loud.keys().map(|k| (k.clone(), "0".to_string())).collect();
        assert!(plan(&silent, &mut saved, false, true, false).contains("snd_mvp_volume \"0.16\"\n"));
        assert_eq!(plan(&loud, &mut saved, false, true, false), EMPTY);
    }

    #[test]
    fn tells_whether_it_has_worked() {
        let silent = LOUD.replace("0.16", "0").replace("0.1\"", "0\"");
        let saved = read(LOUD);
        let mut watch = Watch::default();
        assert_eq!(watch.look(false, true, LOUD, &saved), Proof::Open);
        assert_eq!(watch.look(true, true, LOUD, &saved), Proof::Open, "CS2 has not stored anything yet");
        assert_eq!(watch.look(false, true, &silent, &saved), Proof::Muted);

        // it has stored something, but the kits are as loud as before
        let other = format!("{LOUD}\t\t\"cl_y\"\t\t\"1\"\n");
        let run = |muting: bool, stored: &str| {
            let mut watch = Watch::default();
            watch.look(false, muting, LOUD, &saved);
            watch.look(true, muting, LOUD, &saved);
            watch.look(false, muting, stored, &saved)
        };
        assert_eq!(run(true, &other), Proof::Failed);
        assert_eq!(run(true, LOUD), Proof::Open, "a crash proves nothing");
        assert_eq!(run(false, &other), Proof::Open, "started without music, so nothing to mute");
    }

    #[test]
    fn all_muted_anyway_stays_muted() {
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
        // everything muted, then the user turns on only the MVP music in game
        plan(&volumes("0.5", "0"), &mut saved, true, true, false);
        assert_eq!(saved, volumes("0.5", "0.2"));
        let back = plan(&volumes("0.5", "0"), &mut saved, false, true, false);
        assert!(back.contains("snd_mvp_volume \"0.5\"\n") && back.contains("snd_roundend_volume \"0.2\"\n"), "{back}");
        // muted without us is what the user wants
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
