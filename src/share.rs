//! Clips for friends: small enough for a chat, or behind a link.
use crate::i18n::tr;
use std::path::Path;
use std::time::Duration;

/// Picture of a video
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    pub width: u32,
    pub height: u32,
    pub fps: f32,
}

/// How a video is to be written so that it gets small enough. Rates in bits per second.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shape {
    pub look: Look,
    pub video: u32,
    pub audio: u32,
}

/// H.265 needs about this much of what H.264 does for the same picture.
fn need(hevc: bool) -> f32 {
    if hevc { 0.65 } else { 1.0 }
}

/// The rate at which more would not be visible
pub fn enough(look: Look, hevc: bool) -> u32 {
    let rate = look.width as f32 * look.height as f32 * look.fps.clamp(30.0, 120.0) * 0.16 * need(hevc);
    (rate as u32).clamp(1_000_000, 60_000_000)
}

/// Bytes in the sizes that chats name
pub fn bytes(megabytes: u32) -> u64 {
    u64::from(megabytes) * 1_000_000
}

/// The best picture that fits: fewer pixels look better than many blurred ones.
pub fn shape(from: Look, length: Duration, megabytes: u32, hevc: bool) -> Result<Shape, String> {
    const BLURRED: f32 = 0.055; // bits per pixel
    // the container needs a little, and encoders do not hit the rate exactly
    let all = (bytes(megabytes) as f64 * 8.0 * 0.94 / length.as_secs_f64().max(0.5)) as u64;
    let audio = if all > 1_500_000 { 128_000 } else { 96_000 };
    let video = all.saturating_sub(u64::from(audio)).min(60_000_000) as u32;
    if video < 200_000 {
        return Err(tr("Too long for this size. Choose a larger one or a shorter part", "Zu lang für diese Größe. Wähle eine größere oder einen kürzeren Teil").into());
    }
    let short = from.width.min(from.height).max(2);
    let at = |side: u32, fps: f32| {
        let scale = |n: u32| ((u64::from(n) * u64::from(side) / u64::from(short)) as u32 & !1).max(2);
        Look { width: scale(from.width), height: scale(from.height), fps }
    };
    let (fast, slow) = (if from.fps > 61.0 { 60.0 } else { from.fps }, if from.fps > 31.0 { 30.0 } else { from.fps });
    let mut steps = vec![at(short, fast)];
    for (side, fps) in [(1440, fast), (1080, fast), (900, fast), (720, fast), (720, slow), (540, slow), (480, slow), (360, slow)] {
        if side < short || fps < fast {
            steps.push(at(side.min(short), fps));
        }
    }
    let fits = |look: &Look| video as f32 >= look.width as f32 * look.height as f32 * look.fps * BLURRED * need(hevc);
    let look = steps.iter().copied().find(fits).unwrap_or(*steps.last().unwrap());
    Ok(Shape { look, video: video.min(enough(look, hevc)), audio })
}

/// Where a clip can go: key, name, and the page where the user uploads it with their own account.
/// YouTube makes everything private that an app without an audit by Google uploads, and Streamable
/// has no official way for other programs, so there the browser takes over.
pub const SERVICES: [(&str, &str, Option<&str>); 3] =
    [("youtube", "YouTube", Some("https://www.youtube.com/upload")), ("streamable", "Streamable", Some("https://streamable.com/")), ("litterbox", "Litterbox", None)];

/// Deletes files by itself, needs no account and offers this address to other programs:
/// https://litterbox.catbox.moe/tools.php
pub const HOST: &str = "litterbox.catbox.moe";
pub const DAYS: u32 = 3;
const LARGEST: u64 = 1_000_000_000;

/// Sends the file to `HOST` and returns the link. Everyone who has it can see the file.
pub fn upload(file: &Path) -> Result<String, String> {
    if std::fs::metadata(file).map_err(|e| e.to_string())?.len() > LARGEST {
        return Err(tr("Files for a link can have at most 1 GB", "Dateien für einen Link dürfen höchstens 1 GB haben").into());
    }
    // the tests bring a server of their own on this computer
    let test = std::env::var("OPENGAMEBAR_UPLOAD").ok().filter(|u| u.starts_with("http://127.0.0.1:"));
    let to = test.unwrap_or_else(|| format!("https://{HOST}/resources/internals/api.php"));
    let answer = crate::update::send(&to, &form(file), file.parent());
    answer.as_deref().and_then(link).ok_or_else(|| tr("The upload failed", "Das Hochladen hat nicht geklappt").into())
}

/// The name of the file stays here, only its content is sent.
fn form(file: &Path) -> [String; 3] {
    let extension = file.extension().map(|e| e.to_string_lossy().to_lowercase()).filter(|e| e.chars().all(|c| c.is_ascii_alphanumeric())).unwrap_or_else(|| "mp4".into());
    let name = file.file_name().unwrap_or_default().to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
    ["reqtype=fileupload".into(), format!("time={}h", DAYS * 24), format!("fileToUpload=@\"{name}\";filename=clip.{extension}")]
}

fn link(answer: &str) -> Option<String> {
    let answer = answer.trim();
    let name = answer.strip_prefix("https://litter.catbox.moe/")?;
    (!name.is_empty() && name.len() < 64 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '.')).then(|| answer.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clip_gets_the_best_picture_that_fits() {
        let game = Look { width: 2560, height: 1440, fps: 144.0 };
        let of = |seconds, mb| shape(game, Duration::from_secs(seconds), mb, false).unwrap();
        assert!(shape(game, Duration::from_secs(120), 20, true).unwrap().look.height > of(120, 20).look.height, "H.265 has room for more");
        assert_eq!((of(5, 20).look.height, of(5, 20).look.fps), (1440, 60.0));
        let half_a_minute = of(30, 20).look;
        assert_eq!((half_a_minute.width, half_a_minute.height, half_a_minute.fps), (1600, 900, 60.0));
        assert_eq!((of(120, 20).look.height, of(120, 20).look.fps), (540, 30.0));
        for (seconds, mb) in [(1, 5), (5, 20), (30, 10), (60, 20), (600, 50), (3600, 500)] {
            let s = of(seconds, mb);
            assert!(u64::from(s.video + s.audio) * seconds / 8 <= bytes(mb), "{seconds} s in {mb} MB");
            assert!(s.look.width % 2 == 0 && s.look.height % 2 == 0);
        }
        assert!(shape(game, Duration::from_secs(3600), 20, false).is_err());
    }

    #[test]
    fn a_small_video_is_never_blown_up() {
        let small = Look { width: 640, height: 360, fps: 30.0 };
        let s = shape(small, Duration::from_secs(4), 500, false).unwrap();
        assert_eq!((s.look, s.video), (small, enough(small, false)));
        let tall = shape(Look { width: 1080, height: 1920, fps: 60.0 }, Duration::from_secs(60), 20, false).unwrap().look;
        assert!(tall.height > tall.width);
    }

    #[test]
    fn only_a_link_of_the_service_counts() {
        assert_eq!(link("https://litter.catbox.moe/ab12cd.mp4\n").as_deref(), Some("https://litter.catbox.moe/ab12cd.mp4"));
        for wrong in ["", "No file", "https://litter.catbox.moe/", "https://evil.example/a.mp4", "https://litter.catbox.moe/a b", "https://litter.catbox.moe/../x"] {
            assert_eq!(link(wrong), None);
        }
        let form = form(Path::new("/x/My \"best\" game; now.MP4"));
        assert_eq!(form[2], "fileToUpload=@\"My \\\"best\\\" game; now.MP4\";filename=clip.mp4");
    }
}
