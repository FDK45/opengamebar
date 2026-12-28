//! Length, single pictures and parts of videos, with what Windows itself brings along.
use std::path::Path;
use std::time::Duration;
use windows::Foundation::TimeSpan;
use windows::Media::Editing::{MediaClip, MediaComposition, MediaTrimmingPreference, VideoFramePrecision};
use windows::Media::MediaProperties::{MediaEncodingProfile, VideoEncodingQuality};
use windows::Media::Transcoding::TranscodeFailureReason;
use windows::Storage::Streams::DataReader;
use windows::Storage::{CreationCollisionOption, StorageFile, StorageFolder};
use windows::core::{HSTRING, Result};

fn windows_path(path: &Path) -> HSTRING {
    HSTRING::from(path.to_string_lossy().replace('/', "\\"))
}

fn span(time: Duration) -> TimeSpan {
    TimeSpan { duration: (time.as_nanos() / 100) as i64 }
}

fn length(clip: &MediaClip) -> Result<Duration> {
    Ok(Duration::from_nanos(clip.OriginalDuration()?.duration.max(0) as u64 * 100))
}

fn open(path: &Path) -> Result<(StorageFile, MediaClip)> {
    super::windows::init_thread();
    let file = StorageFile::GetFileFromPathAsync(&windows_path(path))?.join()?;
    let clip = MediaClip::CreateFromFileAsync(&file)?.join()?;
    Ok((file, clip))
}

fn plain(_: windows::core::Error) -> String {
    crate::i18n::tr("Windows cannot read this video. It can still be opened in a player.", "Windows kann dieses Video nicht lesen. Im Player lässt es sich trotzdem öffnen.").into()
}

pub fn video_length(path: &Path) -> std::result::Result<Duration, String> {
    open(path).and_then(|(_, clip)| length(&clip)).map_err(plain)
}

fn look(video: &windows::Media::MediaProperties::VideoEncodingProperties) -> Result<crate::share::Look> {
    let rate = video.FrameRate()?;
    let fps = rate.Numerator()? as f32 / rate.Denominator()?.max(1) as f32;
    let fps = if (5.0..=240.0).contains(&fps) { fps } else { 30.0 };
    Ok(crate::share::Look { width: video.Width()? & !1, height: video.Height()? & !1, fps })
}

pub fn video_look(path: &Path) -> std::result::Result<crate::share::Look, String> {
    open(path).and_then(|(_, clip)| look(&clip.GetVideoEncodingProperties()?)).map_err(plain)
}

/// The picture shown at this moment, as a compressed image file
pub fn video_frame(path: &Path, at: Duration, width: u32) -> std::result::Result<Vec<u8>, String> {
    let frame = || {
        let (_, clip) = open(path)?;
        let all = MediaComposition::new()?;
        all.Clips()?.Append(&clip)?;
        let size = clip.GetVideoEncodingProperties()?;
        let (w, h) = (size.Width()?.max(1), size.Height()?.max(1));
        let width = width.min(w);
        let stream = all.GetThumbnailAsync(span(at), width as i32, (width * h / w).max(1) as i32, VideoFramePrecision::NearestFrame)?.join()?;
        let length = stream.Size()? as u32;
        let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
        let mut data = vec![0; reader.LoadAsync(length)?.join()? as usize];
        reader.ReadBytes(&mut data)?;
        Ok(data)
    };
    frame().map_err(plain)
}

/// Writes the part between `start` and `end` as a new file.
pub fn cut_video(path: &Path, start: Duration, end: Duration, target: &Path, shape: Option<&crate::share::Shape>) -> std::result::Result<(), String> {
    let cut = || {
        let (file, clip) = open(path)?;
        let rest = length(&clip)?.saturating_sub(end);
        clip.SetTrimTimeFromStart(span(start))?;
        clip.SetTrimTimeFromEnd(span(rest))?;
        let all = MediaComposition::new()?;
        all.Clips()?.Append(&clip)?;
        // like the original, but always in the format every program can play
        let source = MediaEncodingProfile::CreateFromFileAsync(&file)?.join()?;
        let profile = MediaEncodingProfile::CreateMp4(VideoEncodingQuality::HD1080p)?;
        if let (Ok(from), Ok(to)) = (source.Video(), profile.Video()) {
            let same = look(&from)?;
            let new = shape.map_or(same, |s| s.look);
            to.SetWidth(new.width)?;
            to.SetHeight(new.height)?;
            let rate = if new.fps == same.fps { (from.FrameRate()?.Numerator()?, from.FrameRate()?.Denominator()?) } else { ((new.fps * 1000.0) as u32, 1000) };
            if rate.0 > 0 && rate.1 > 0 {
                to.FrameRate()?.SetNumerator(rate.0)?;
                to.FrameRate()?.SetDenominator(rate.1)?;
            }
            to.SetBitrate(shape.map_or(crate::share::enough(same).max(4_000_000), |s| s.video))?;
        }
        if let (Some(shape), Ok(audio)) = (shape, profile.Audio()) {
            audio.SetBitrate(shape.audio)?;
        }
        let folder = StorageFolder::GetFolderFromPathAsync(&windows_path(target.parent().unwrap_or(target)))?.join()?;
        let name = HSTRING::from(target.file_name().unwrap_or_default());
        let new = folder.CreateFileAsync(&name, CreationCollisionOption::ReplaceExisting)?.join()?;
        all.RenderToFileWithProfileAsync(&new, MediaTrimmingPreference::Precise, &profile)?.join()
    };
    match cut() {
        Ok(TranscodeFailureReason::None) => Ok(()),
        Ok(_) => Err(crate::i18n::tr("Windows has no decoder for this video", "Windows hat keinen Decoder für dieses Video").into()),
        Err(e) => Err(plain(e)),
    }
}
