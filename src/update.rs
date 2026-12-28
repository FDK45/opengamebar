//! Keeps the app up to date: looks on GitHub for a newer version, checks the package and swaps
//! the files. The new version runs from the next start. Nothing happens during a game.
//!
//! Downloads with `curl`, unpacks with `tar`; both ship with Windows and Linux. While the
//! project is not public, the login of GitHub's `gh` tool helps, if present.
use crate::engine::{State, lock};
use crate::i18n::tr;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const REPO: &str = "FDK45/opengamebar";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
#[cfg(windows)]
const PACKAGE: &str = "windows-x64.zip";
#[cfg(not(windows))]
const PACKAGE: &str = "linux-x64.tar.gz";
/// Only these files are ever touched; settings live elsewhere
pub const FILES: [&str; 8] = ["opengamebar.exe", "ogb.exe", "opengamebar", "ogb", "README.md", "AGENTS.md", "LICENSE", crate::cable::FILE];

#[derive(Default, Clone, PartialEq, Debug)]
pub enum Status {
    #[default]
    Idle,
    Checking,
    Newest,
    /// swapped, takes effect from the next start
    Ready(String),
    Failed(String),
}

/// Set by the window: check now / restart after quitting
pub static CHECK_NOW: AtomicBool = AtomicBool::new(false);
pub static RESTART: AtomicBool = AtomicBool::new(false);

#[derive(Debug, PartialEq)]
struct Package {
    tag: String,
    name: String,
    url: String,
    sha256: String,
}

fn version(tag: &str) -> Option<[u32; 3]> {
    let mut parts = tag.strip_prefix('v').unwrap_or(tag).split('.').map(|p| p.parse().ok());
    let version = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(version)
}

/// This is how the release pipeline names the package for this system; `tests/update_package.rs` keeps both in sync.
pub fn package_name(tag: &str) -> String {
    format!("OpenGameBar-{tag}-{PACKAGE}")
}

/// Latest package for this system that is newer than `current` and has a checksum.
fn newest(releases: &Value, current: &str) -> Option<Package> {
    let now = version(current)?;
    let found = releases.as_array()?.iter().filter(|r| r["draft"] != true).filter_map(|r| {
        let tag = r["tag_name"].as_str()?;
        let number = version(tag).filter(|v| *v > now)?;
        let asset = r["assets"].as_array()?.iter().find(|a| a["name"] == package_name(tag))?;
        let text = |key: &str| Some(asset[key].as_str()?.to_string());
        let sha256 = text("digest")?.strip_prefix("sha256:")?.to_lowercase();
        let url = text("browser_download_url").filter(|u| u.starts_with(&format!("https://github.com/{REPO}/")))?;
        (sha256.len() == 64).then(|| (number, Package { tag: tag.into(), name: package_name(tag), url, sha256 }))
    });
    found.max_by_key(|(number, _)| *number).map(|(_, package)| package)
}

/// Windows' own programs, not whatever happens to come first in PATH
fn tool(name: &str) -> Command {
    let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default()).join("System32").join(format!("{name}.exe"));
    if cfg!(windows) && system.exists() { tool_at(&system) } else { tool_at(Path::new(name)) }
}

fn tool_at(program: &Path) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000); // no console window
    command.stdin(Stdio::null()).stderr(Stdio::null());
    command
}

fn output(command: &mut Command) -> Option<String> {
    let out = command.output().ok().filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn releases() -> Result<Value, String> {
    let path = format!("repos/{REPO}/releases?per_page=10");
    let text = output(tool("curl").args(["-fsSL", "--max-time", "20", &format!("https://api.github.com/{path}")]))
        .or_else(|| output(tool("gh").args(["api", &path])))
        .ok_or(tr("GitHub cannot be reached", "GitHub ist nicht erreichbar"))?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

fn download(package: &Package, folder: &Path) -> Result<PathBuf, String> {
    let file = folder.join(&package.name);
    let loaded = output(tool("curl").args(["-fsSL", "--max-time", "600", "-o"]).arg(&file).arg(&package.url)).is_some()
        || output(tool("gh").args(["release", "download", &package.tag, "-R", REPO, "-p", &package.name, "--clobber", "-D"]).arg(folder)).is_some();
    if !loaded {
        return Err(tr("download failed", "Laden fehlgeschlagen").into());
    }
    Ok(file)
}

pub fn fetch(url: &str, file: &Path) -> Result<(), String> {
    output(tool("curl").args(["-fsSL", "--proto", "=https", "--max-time", "120", "-o"]).arg(file).arg(url)).map(|_| ()).ok_or(tr("download failed", "Laden fehlgeschlagen").into())
}

/// Sends a form that is already encoded. The content stays off the command line, where other programs could read it.
pub fn post(url: &str, form: &str) -> Option<String> {
    use std::io::Write;
    let mut curl = tool("curl");
    curl.args(["-sS", "--proto", "=https", "--max-time", "20", "-A", "OpenGameBar", "--data-binary", "@-", url]).stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut child = curl.spawn().ok()?;
    let sent = child.stdin.take()?.write_all(form.as_bytes());
    let answer = child.wait_with_output().ok()?;
    (sent.is_ok() && answer.status.success()).then(|| String::from_utf8_lossy(&answer.stdout).into_owned())
}

/// Sends a form, `@"name"` being a file in `folder`, and returns the answer.
pub fn send(url: &str, form: &[String], folder: Option<&Path>) -> Option<String> {
    let mut curl = tool("curl");
    curl.args(["-fsS", "--connect-timeout", "20", "--max-time", "3600"]);
    for field in form {
        curl.arg("-F").arg(field);
    }
    if let Some(folder) = folder {
        curl.current_dir(folder);
    }
    output(curl.arg(url))
}

pub fn unpack(file: &Path, folder: &Path) -> Result<(), String> {
    output(tool("tar").arg("-xf").arg(file).arg("-C").arg(folder)).map(|_| ()).ok_or(tr("could not unpack", "Entpacken fehlgeschlagen").into())
}

pub fn sha256(file: &Path) -> Option<String> {
    #[cfg(windows)]
    let text = output(tool("certutil").arg("-hashfile").arg(file).arg("SHA256"))?;
    #[cfg(not(windows))]
    let text = output(tool("sha256sum").arg(file))?;
    text.split_whitespace().find(|w| w.len() == 64 && w.bytes().all(|b| b.is_ascii_hexdigit())).map(str::to_lowercase)
}

/// A spot for the old copy of a file. If that one is still running it is locked and the next name is used.
fn spare(app: &Path, name: &str) -> PathBuf {
    let mut names = OLD.iter().map(|end| app.join(format!("{name}{end}")));
    names.find(|old| !old.exists() || std::fs::remove_file(old).is_ok()).unwrap_or_else(|| app.join(format!("{name}{}", OLD[0])))
}

const OLD: [&str; 4] = [".old", ".old1", ".old2", ".old3"];

/// Swaps the files. If something goes wrong, everything is as before.
/// Running programs can be renamed, but not overwritten.
fn swap(new: &Path, app: &Path) -> std::io::Result<()> {
    let mut done: Vec<(PathBuf, PathBuf, bool)> = Vec::new();
    for name in FILES.iter().filter(|n| new.join(n).is_file()) {
        let (target, old) = (app.join(name), spare(app, name));
        let had = target.exists();
        let step = || {
            if had {
                std::fs::rename(&target, &old)?;
            }
            std::fs::rename(new.join(name), &target).inspect_err(|_| {
                if had {
                    let _ = std::fs::rename(&old, &target);
                }
            })
        };
        if let Err(error) = step() {
            for (target, old, had) in done.iter().rev() {
                let _ = std::fs::remove_file(target);
                if *had {
                    let _ = std::fs::rename(old, target);
                }
            }
            return Err(error);
        }
        done.push((target, old, had));
    }
    Ok(())
}

fn app_folder() -> Result<PathBuf, String> {
    std::env::current_exe().ok().and_then(|p| Some(p.parent()?.to_path_buf())).ok_or("no app folder".into())
}

/// Cleans up what the last swap left behind.
fn clean(app: &Path) {
    for name in FILES {
        for end in OLD {
            let _ = std::fs::remove_file(app.join(format!("{name}{end}")));
        }
    }
    // work folders of an aborted update; a fresh one may still be in use
    for entry in std::fs::read_dir(app).into_iter().flatten().flatten() {
        let old = entry.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > Duration::from_secs(3600));
        if old && is_work(&entry.file_name().to_string_lossy()) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// `update-<process>-<number>.tmp`, this is how `Work` names its folders
fn is_work(name: &str) -> bool {
    let number = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    name.strip_prefix("update-").and_then(|n| n.strip_suffix(".tmp")).and_then(|n| n.split_once('-')).is_some_and(|(a, b)| number(a) && number(b))
}

/// Newer version, if there is one
pub fn check() -> Result<Option<String>, String> {
    Ok(newest(&releases()?, CURRENT).map(|p| p.tag))
}

/// Checks a downloaded package and swaps the files in `app`.
pub fn install_file(file: &Path, tag: &str, sum: &str, app: &Path) -> Result<(), String> {
    if sha256(file).as_deref() != Some(sum) {
        return Err(tr("the download is damaged", "das geladene Paket ist beschädigt").into());
    }
    let work = Work::new(app)?;
    unpack(file, &work.0)?;
    let name = package_name(tag);
    let new = work.0.join(name.trim_end_matches(".zip").trim_end_matches(".tar.gz"));
    // the new version has to run here and be the right one, otherwise the old one stays
    let answer = output(tool_at(&new.join(format!("ogb{}", std::env::consts::EXE_SUFFIX))).arg("version")).unwrap_or_default();
    let fits = serde_json::from_str::<Value>(&answer).is_ok_and(|v| v["version"].as_str().map(|v| format!("v{v}")).as_deref() == Some(tag));
    if !fits || !new.join(format!("opengamebar{}", std::env::consts::EXE_SUFFIX)).is_file() {
        return Err(tr("the new version does not run here", "die neue Version läuft hier nicht").into());
    }
    swap(&new, app).map_err(|e| e.to_string())
}

/// Work folder next to the app, so that renaming is enough; removes itself.
struct Work(PathBuf);

impl Work {
    fn new(app: &Path) -> Result<Self, String> {
        static NUMBER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let work = app.join(format!("update-{}-{}.tmp", std::process::id(), NUMBER.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir(&work).map_err(|e| format!("{}: {e}", tr("the app folder is read-only", "der Programmordner ist schreibgeschützt")))?;
        Ok(Work(work))
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Is this or a newer version already there, just waiting for the restart?
fn waiting(answer: &str, tag: &str) -> bool {
    let there = serde_json::from_str::<Value>(answer).ok().and_then(|v| version(v["version"].as_str()?));
    there.is_some_and(|there| Some(there) >= version(tag))
}

/// Looks, downloads, checks and swaps. Returns the new version.
pub fn install() -> Result<Option<String>, String> {
    let Some(package) = newest(&releases()?, CURRENT) else { return Ok(None) };
    let app = app_folder()?;
    if waiting(&output(tool_at(&app.join(format!("ogb{}", std::env::consts::EXE_SUFFIX))).arg("version")).unwrap_or_default(), &package.tag) {
        return Ok(Some(package.tag));
    }
    let work = Work::new(&app)?;
    let file = download(&package, &work.0)?;
    install_file(&file, &package.tag, &package.sha256, &app)?;
    Ok(Some(package.tag))
}

/// Runs in the background. Self-built test versions never update on their own.
pub fn watch(state: State) {
    if let Ok(app) = app_folder() {
        clean(&app);
    }
    let mut next = Instant::now() + Duration::from_secs(30);
    loop {
        std::thread::sleep(Duration::from_millis(500));
        let asked = CHECK_NOW.swap(false, Ordering::Relaxed);
        {
            let mut s = lock(&state);
            let busy = s.live.situation.in_game || s.live.situation.playing || s.live.recording.is_some();
            let due = !cfg!(debug_assertions) && s.config.auto_update && !busy && Instant::now() >= next;
            if matches!(s.live.update, Status::Ready(_)) || !(asked || due) {
                continue;
            }
            s.live.update = Status::Checking;
        }
        next = Instant::now() + Duration::from_secs(6 * 3600);
        let result = install();
        let mut s = lock(&state);
        s.live.update = match result {
            Ok(Some(tag)) => {
                s.toast(format!("{} {tag}", tr("Update ready for the next start:", "Update bereit für den nächsten Start:")));
                Status::Ready(tag)
            }
            Ok(None) => Status::Newest,
            Err(error) => Status::Failed(error),
        };
    }
}

/// Starts the new version after the window has closed.
pub fn restart_if_wanted() {
    if RESTART.load(Ordering::Relaxed)
        && let Ok(app) = app_folder()
    {
        crate::platform::release_instance();
        let _ = Command::new(app.join(format!("opengamebar{}", std::env::consts::EXE_SUFFIX))).stdin(Stdio::null()).spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn release(tag: &str, draft: bool, digest: &str) -> Value {
        let asset = |package: &str| json!({ "name": format!("OpenGameBar-{tag}-{package}"), "digest": digest, "browser_download_url": format!("https://github.com/{REPO}/releases/download/{tag}/x") });
        json!({ "tag_name": tag, "draft": draft, "prerelease": true, "assets": [asset("windows-x64.zip"), asset("linux-x64.tar.gz")] })
    }

    #[test]
    fn picks_the_highest_newer_version_for_this_system() {
        let good = format!("sha256:{}", "A".repeat(64));
        let list = json!([
            release("v0.9.0", false, &good),
            release("v0.10.0", false, &good),
            release("v0.11.0", true, &good),
            release("v0.12.0", false, ""),
            release("../v9.0.0", false, &good)
        ]);
        let package = newest(&list, "0.2.0").unwrap();
        assert_eq!((package.tag.as_str(), package.sha256), ("v0.10.0", "a".repeat(64)));
        assert!(package.name.ends_with(PACKAGE));
        assert_eq!(newest(&list, "0.10.0"), None);
        assert_eq!(newest(&json!({"message": "Not Found"}), "0.1.0"), None);
        let mut foreign = json!([release("v1.0.0", false, &good)]);
        for asset in foreign[0]["assets"].as_array_mut().unwrap() {
            asset["browser_download_url"] = "https://example.com/x".into();
        }
        assert_eq!(newest(&foreign, "0.1.0"), None);
    }

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("ogb-update-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("new")).unwrap();
        folder
    }

    #[test]
    fn swaps_only_its_own_files_and_cleans_up() {
        let app = folder("swap");
        for (file, text) in [("ogb", "old"), ("config.json", "mine"), ("new/ogb", "new"), ("new/README.md", "new"), ("new/config.json", "foreign")] {
            std::fs::write(app.join(file), text).unwrap();
        }
        swap(&app.join("new"), &app).unwrap();
        let read = |name: &str| std::fs::read_to_string(app.join(name)).unwrap_or_default();
        assert_eq!([read("ogb"), read("README.md"), read("config.json"), read("ogb.old")], ["new", "new", "mine", "old"]);
        clean(&app);
        assert!(!app.join("ogb.old").exists() && app.join("ogb").exists());
        std::fs::remove_dir_all(app).unwrap();
    }

    #[test]
    fn after_an_error_everything_is_as_before() {
        let app = folder("fail");
        std::fs::write(app.join("ogb"), "old").unwrap();
        std::fs::write(app.join("new/ogb"), "new").unwrap();
        std::fs::write(app.join("new/README.md"), "new").unwrap();
        // cannot be removed, so the swap fails halfway through
        std::fs::create_dir_all(app.join("README.md")).unwrap();
        for end in OLD {
            std::fs::create_dir_all(app.join(format!("README.md{end}/full"))).unwrap();
        }
        assert!(swap(&app.join("new"), &app).is_err());
        assert_eq!(std::fs::read_to_string(app.join("ogb")).unwrap(), "old");
        std::fs::remove_dir_all(app).unwrap();
    }

    #[test]
    fn checking_again_before_the_restart_is_not_an_error() {
        assert!(waiting(r#"{"version":"0.2.0"}"#, "v0.2.0") && waiting(r#"{"version":"0.10.0"}"#, "v0.9.0"));
        assert!(!waiting(r#"{"version":"0.1.0"}"#, "v0.2.0") && !waiting("", "v0.2.0"));
        // the old version is still running and cannot be removed
        let app = folder("again");
        std::fs::write(app.join("ogb"), "0.2").unwrap();
        std::fs::create_dir_all(app.join("ogb.old/locked")).unwrap();
        std::fs::write(app.join("new/ogb"), "0.3").unwrap();
        swap(&app.join("new"), &app).unwrap();
        assert_eq!(std::fs::read_to_string(app.join("ogb")).unwrap(), "0.3");
        clean(&app);
        assert!(!app.join("ogb.old1").exists());
        std::fs::remove_dir_all(app).unwrap();
    }

    #[test]
    fn only_our_own_work_folders_are_cleaned_up() {
        assert!(is_work("update-123-0.tmp"));
        assert!(!is_work("update-.tmp") && !is_work("update-notes-1.tmp") && !is_work("update-1-2") && !is_work("config.12.tmp"));
    }

    #[test]
    fn checksum() {
        let app = folder("hash");
        std::fs::write(app.join("a b"), "abc").unwrap();
        assert_eq!(sha256(&app.join("a b")).as_deref(), Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
        std::fs::remove_dir_all(app).unwrap();
    }
}
