//! What Steam keeps on this computer: libraries, names of games, accounts. Only read, never changed.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// `"key"   "value"` in a VDF file
fn vdf_value(line: &str) -> Option<(&str, String)> {
    let mut parts = line.trim().split('"').filter(|p| !p.trim().is_empty());
    Some((parts.next()?, parts.next()?.replace("\\\\", "\\")))
}

/// Folders with games, the one of Steam itself first
pub fn libraries_of(steam: &Path) -> Vec<PathBuf> {
    let list = std::fs::read_to_string(steam.join("steamapps/libraryfolders.vdf")).unwrap_or_default();
    let mut all = vec![steam.to_path_buf()];
    for (key, value) in list.lines().filter_map(vdf_value) {
        let path = PathBuf::from(value);
        // Steam lists its own folder too, on Windows with other slashes and capitals
        let same = |a: &Path| a.to_string_lossy().replace('\\', "/").eq_ignore_ascii_case(&path.to_string_lossy().replace('\\', "/"));
        if key == "path" && !all.iter().any(|a| same(a)) {
            all.push(path);
        }
    }
    all
}

pub fn libraries() -> Vec<PathBuf> {
    crate::platform::steam_path().map(|s| libraries_of(Path::new(&s))).unwrap_or_default()
}

#[derive(Default, Debug)]
pub struct Names {
    by_id: BTreeMap<u32, String>,
    /// Folder below steamapps/common in lower case, as Windows reports paths
    by_folder: BTreeMap<String, String>,
}

impl Names {
    pub fn read(libraries: &[PathBuf]) -> Names {
        let mut names = Names::default();
        for file in libraries.iter().filter_map(|l| std::fs::read_dir(l.join("steamapps")).ok()).flatten().flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            if name.starts_with("appmanifest_") && name.ends_with(".acf") {
                names.add(&std::fs::read_to_string(file.path()).unwrap_or_default());
            }
        }
        names
    }

    fn add(&mut self, manifest: &str) {
        let values: Vec<_> = manifest.lines().filter_map(vdf_value).collect();
        let get = |key: &str| values.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.trim().to_string());
        let (Some(id), Some(name)) = (get("appid").and_then(|i| i.parse().ok()), get("name").filter(|n| !n.is_empty())) else { return };
        if let Some(folder) = get("installdir") {
            // single player and multiplayer can share a folder: the shorter name is the game
            let known = self.by_folder.entry(folder.to_lowercase()).or_insert_with(|| name.clone());
            if name.len() < known.len() {
                known.clone_from(&name);
            }
        }
        self.by_id.insert(id, name);
    }

    pub fn of_id(&self, id: u32) -> Option<&str> {
        self.by_id.get(&id).map(String::as_str)
    }

    /// The game that a program below `steamapps/common` belongs to
    pub fn of_path(&self, path: &str) -> Option<&str> {
        let path = path.to_lowercase().replace('\\', "/");
        let folder = path.split("/steamapps/common/").nth(1)?.split('/').next()?;
        self.by_folder.get(folder).map(String::as_str)
    }

    /// For games that are no longer installed: the title of a clip names them
    pub fn learn(&mut self, id: u32, name: String) {
        self.by_id.entry(id).or_insert(name);
    }
}

/// `clip.pb` holds a title like "Name of the game - 2026-01-01 22:34:17".
pub fn title_in_clip(data: &[u8]) -> Option<String> {
    let is_date = |at: usize| {
        data.get(at..at + 22).is_some_and(|d| d.iter().zip(b" - 0000-00-00 00:00:00").all(|(c, pattern)| if *pattern == b'0' { c.is_ascii_digit() } else { c == pattern }))
    };
    let end = (0..data.len()).find(|&i| is_date(i))?;
    // in front of the text stands its length in one byte
    (end.saturating_sub(105).max(1)..end).filter(|&s| usize::from(data[s - 1]) == end + 22 - s).find_map(|s| {
        let name = std::str::from_utf8(&data[s..end]).ok()?.trim();
        (!name.is_empty() && !name.chars().any(char::is_control)).then(|| name.to_string())
    })
}

/// One folder for each account that was signed in here
pub fn accounts(steam: &Path) -> Vec<PathBuf> {
    let folders = std::fs::read_dir(steam.join("userdata")).into_iter().flatten().flatten();
    folders.map(|f| f.path()).filter(|p| p.is_dir()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libraries_and_names() {
        let root = std::env::temp_dir().join(format!("ogb-steam-{}", std::process::id()));
        let (steam, other) = (root.join("Steam"), root.join("More Games"));
        for f in [&steam, &other] {
            std::fs::create_dir_all(f.join("steamapps")).unwrap();
        }
        let path = |p: &Path| p.display().to_string().replace('\\', "\\\\");
        std::fs::write(
            steam.join("steamapps/libraryfolders.vdf"),
            format!("\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n\t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}", path(&steam), path(&other)),
        )
        .unwrap();
        let manifest = |id: u32, name: &str, folder: &str| {
            let text = format!("\"AppState\"\n{{\n\t\"appid\"\t\t\"{id}\"\n\t\"name\"\t\t\"{name}\"\n\t\"installdir\"\t\t\"{folder}\"\n}}");
            std::fs::write(other.join(format!("steamapps/appmanifest_{id}.acf")), text).unwrap();
        };
        manifest(730, "Counter-Strike 2", "Counter-Strike Global Offensive");
        manifest(1, "Some War - Multiplayer", "Some War");
        manifest(2, "Some War", "Some War");
        std::fs::write(other.join("steamapps/appmanifest_9.acf"), "\"AppState\"\n{\n\t\"appid\"\t\t\"9").unwrap();

        let libraries = libraries_of(&steam);
        assert_eq!(libraries, [steam.clone(), other.clone()]);
        let mut names = Names::read(&libraries);
        assert_eq!((names.of_id(730), names.of_id(9)), (Some("Counter-Strike 2"), None));
        assert_eq!(names.of_path("d:\\games\\steamapps\\common\\counter-strike global offensive\\game\\bin\\cs2.exe"), Some("Counter-Strike 2"));
        assert_eq!(names.of_path("/home/me/.local/share/Steam/steamapps/common/Some War/war"), Some("Some War"));
        assert_eq!(names.of_path("c:\\program files\\other\\game.exe"), None);
        names.learn(730, "Wrong".into());
        names.learn(5, "Gone Game".into());
        assert_eq!((names.of_id(730), names.of_id(5)), (Some("Counter-Strike 2"), Some("Gone Game")));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn title_of_a_clip() {
        let clip = |title: &str| {
            let text = format!("{title} - 2026-01-01 22:34:17");
            let mut data = vec![10, 3, b'a', b'b', b'c', 0x1a, text.len() as u8];
            data.extend(text.as_bytes());
            data.extend([0x20, 1, 0xff]);
            data
        };
        assert_eq!(title_in_clip(&clip("Night Raid")).as_deref(), Some("Night Raid"));
        assert_eq!(title_in_clip(&clip("Night - The Raid")).as_deref(), Some("Night - The Raid"));
        assert_eq!(title_in_clip(&clip("夜")).as_deref(), Some("夜"));
        assert_eq!(title_in_clip(&[]), None);
        assert_eq!(title_in_clip(&[7; 300]), None);
    }
}
