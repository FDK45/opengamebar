//! Steam keeps a clip as a folder of small pieces with picture and sound apart (MPEG-DASH). This
//! writes them into one ordinary MP4, without encoding anything again. The clip itself is only read.
use crate::mp4::{Sample, Track, Writer, boxes, broken, child};
use std::path::{Path, PathBuf};

/// Seconds in "PT1H2M3.5S"
fn seconds(text: &str) -> Option<f64> {
    let (mut all, mut number) = (0.0, String::new());
    for c in text.strip_prefix("PT")?.chars() {
        match c {
            '0'..='9' | '.' => number.push(c),
            _ => {
                let unit = match c {
                    'H' => 3600.0,
                    'M' => 60.0,
                    'S' => 1.0,
                    _ => return None,
                };
                all += number.parse::<f64>().ok()? * unit;
                number.clear();
            }
        }
    }
    number.is_empty().then_some(all)
}

fn attribute<'a>(text: &'a str, element: &str, name: &str) -> Option<&'a str> {
    let start = text.match_indices(&format!("<{element}")).find(|(at, tag)| text[at + tag.len()..].starts_with(char::is_whitespace))?.0;
    let element = &text[start..];
    let element = &element[..element.find('>')?];
    let (at, _) = element.match_indices(&format!("{name}=\"")).find(|(at, _)| element[..*at].ends_with(char::is_whitespace))?;
    element[at + name.len() + 2..].split('"').next()
}

/// Folder with the pieces of a clip
fn pieces(clip: &Path) -> Result<PathBuf, String> {
    let mut all: Vec<PathBuf> = std::fs::read_dir(clip.join("video")).map_err(|e| e.to_string())?.flatten().map(|f| f.path()).filter(|p| p.join("session.mpd").is_file()).collect();
    match (all.pop(), all.len()) {
        (Some(one), 0) => Ok(one),
        (None, _) => Err(crate::i18n::tr("The recording is missing", "Die Aufnahme fehlt").into()),
        _ => Err(crate::i18n::tr("This clip has several parts. Please export it in Steam", "Dieser Clip hat mehrere Teile. Bitte in Steam exportieren").into()),
    }
}

/// Writes the clip to `target` as one MP4.
pub fn join(clip: &Path, target: &Path) -> Result<(), String> {
    let folder = pieces(clip)?;
    write(&folder, target).map_err(|e| e.to_string())
}

fn write(folder: &Path, target: &Path) -> std::io::Result<()> {
    let plan = std::fs::read_to_string(folder.join("session.mpd"))?;
    let (mut tracks, mut mvhd) = (Vec::new(), Vec::new());
    for i in 0..2 {
        match std::fs::read(folder.join(format!("init-stream{i}.m4s"))) {
            Ok(init) => {
                tracks.push(Track::all(&init).and_then(|mut all| all.pop()).ok_or_else(broken)?);
                if i == 0 {
                    mvhd = child(&init, &[b"moov", b"mvhd"]).ok_or_else(broken)?.to_vec();
                }
            }
            Err(_) if i > 0 => {} // without sound
            Err(e) => return Err(e),
        }
    }
    let mut out = Writer::new(target)?;
    // a clip out of a longer recording can start with a later number
    let numbers = |stream: usize| {
        let prefix = format!("chunk-stream{stream}-");
        let mut all: Vec<(u64, PathBuf)> = std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|f| Some((f.file_name().to_str()?.strip_prefix(&prefix)?.strip_suffix(".m4s")?.parse().ok()?, f.path())))
            .collect();
        all.sort();
        all
    };
    let files: Vec<_> = (0..tracks.len()).map(numbers).collect();
    if files.iter().any(|f| f.is_empty() || f.windows(2).any(|w| w[1].0 != w[0].0 + 1)) {
        return Err(broken());
    }
    for i in 0..files.iter().map(Vec::len).max().unwrap_or(0) {
        for (track, files) in tracks.iter_mut().zip(&files) {
            let Some((_, file)) = files.get(i) else { continue };
            let data = std::fs::read(file)?;
            let mut samples: Vec<Sample> = Vec::new();
            let mut found = 0;
            for (name, content) in boxes(&data) {
                if name == b"moof" {
                    let fragment = track.fragment(content).flatten().ok_or_else(broken)?;
                    track.base = track.base.or(fragment.time);
                    samples = fragment.runs.into_iter().flat_map(|run| run.samples).collect();
                } else if name == b"mdat" {
                    if samples.iter().map(|s| s.size as usize).sum::<usize>() != content.len() {
                        return Err(broken());
                    }
                    out.add(track, &std::mem::take(&mut samples), content)?;
                    found += 1;
                }
            }
            if found == 0 {
                return Err(broken());
            }
        }
    }
    // Steam cuts only between pieces and notes the real beginning and length next to them
    let first = tracks.iter().map(Track::begin).fold(0.0, f64::max);
    let last = tracks.iter().map(Track::end).fold(f64::MAX, f64::min);
    let start = attribute(&plan, "Period", "start").and_then(seconds).filter(|s| *s >= first && *s < last).unwrap_or(first);
    let length = attribute(&plan, "MPD", "mediaPresentationDuration").and_then(seconds).filter(|l| *l > 0.0).unwrap_or(f64::MAX).min(last - start).max(0.0);

    out.finish(&mut tracks, &mvhd, start, length)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mp4::{number, pack};

    #[test]
    fn times_and_attributes() {
        assert_eq!(seconds("PT29.037S"), Some(29.037));
        assert_eq!(seconds("PT1H2M3.5S"), Some(3723.5));
        assert_eq!((seconds("29"), seconds("PT5")), (None, None));
        let plan = r#"<MPD a="1"
	mediaPresentationDuration="PT4.2S"><Period id="0" start="PT27S"></Period></MPD>"#;
        assert_eq!(attribute(plan, "Period", "start"), Some("PT27S"));
        assert_eq!(attribute(plan, "MPD", "mediaPresentationDuration"), Some("PT4.2S"));
        assert_eq!(attribute(plan, "Period", "duration"), None);
    }

    fn full(name: &[u8; 4], flags: u32, rest: &[&[u8]]) -> Vec<u8> {
        pack(name, &[&flags.to_be_bytes()[..], &rest.concat()].concat())
    }

    /// A made-up stream with `size` bytes per sample
    fn stream(folder: &Path, stream: u32, scale: u32, base: u64, size: u32, zero: u32) {
        let be = |n: u32| n.to_be_bytes();
        let stbl = pack(b"stbl", &full(b"stsd", 0, &[&be(0)]));
        let mdia = [full(b"mdhd", 0, &[&be(0), &be(0), &be(scale), &be(0), &be(0)]), pack(b"minf", &stbl)].concat();
        let tkhd = full(b"tkhd", 0, &[&be(0), &be(0), &be(1), &be(0), &be(0), &[0; 60]]);
        let mvhd = full(b"mvhd", 0, &[&be(0), &be(0), &be(1000), &be(0), &[0; 76], &be(2)]);
        let elst = full(b"elst", 0, &[&be(2), &be(5), &be(u32::MAX), &be(0x1_0000), &be(0), &be(zero), &be(0x1_0000)]);
        let trex = full(b"trex", 0, &[&be(1), &be(1), &be(scale), &be(size), &be(0)]);
        let moov = [mvhd, pack(b"trak", &[tkhd, pack(b"edts", &elst), pack(b"mdia", &mdia)].concat()), pack(b"mvex", &trex)].concat();
        std::fs::write(folder.join(format!("init-stream{stream}.m4s")), [pack(b"ftyp", b"iso5"), pack(b"moov", &moov)].concat()).unwrap();
        for chunk in 0..2u64 {
            let mut data = Vec::new();
            for sample in 0..3u64 {
                let time = base + (chunk * 3 + sample) * u64::from(scale);
                let trun = full(b"trun", 0x05, &[&be(1), &be(0), &be(if sample == 0 { 0 } else { 0x1_0000 })]);
                let traf = [full(b"tfhd", 0x2_0000, &[&be(1)]), full(b"tfdt", 1 << 24, &[&time.to_be_bytes()]), trun].concat();
                data.extend(pack(b"moof", &pack(b"traf", &traf)));
                data.extend(pack(b"mdat", &vec![(chunk * 3 + sample) as u8 + 1; size as usize]));
            }
            std::fs::write(folder.join(format!("chunk-stream{stream}-0000{}.m4s", chunk + 1)), data).unwrap();
        }
    }

    #[test]
    fn one_file_out_of_many_pieces() {
        let clip = std::env::temp_dir().join(format!("ogb-clip-{}", std::process::id()));
        let folder = clip.join("video/bg_1");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("session.mpd"), r#"<MPD mediaPresentationDuration="PT2S"><Period start="PT102S"/></MPD>"#).unwrap();
        stream(&folder, 0, 600, 100 * 600, 5, 40);
        stream(&folder, 1, 48000, 101 * 48000, 2, 0);
        let target = clip.join("one.mp4");
        join(&clip, &target).unwrap();

        let file = std::fs::read(&target).unwrap();
        assert_eq!(boxes(&file).iter().map(|(n, _)| *n).collect::<Vec<_>>(), [&b"ftyp"[..], b"mdat", b"moov"]);
        let moov = child(&file, &[b"moov"]).unwrap();
        assert_eq!(number(child(moov, &[b"mvhd"]).unwrap(), 16, 4), Some(2000));
        let traks: Vec<_> = boxes(moov).into_iter().filter(|(n, _)| n == b"trak").map(|(_, c)| c).collect();
        for (i, (size, hidden, _, count)) in [(5, 2 * 600 + 40, 600, 5), (2, 48000, 48000, 3)].into_iter().enumerate() {
            let part = |path: &[&[u8; 4]]| child(traks[i], path).unwrap();
            assert_eq!(number(part(&[b"tkhd"]), 12, 4), Some(i as u64 + 1));
            assert_eq!(number(part(&[b"edts", b"elst"]), 16, 8), Some(hidden), "what lies before the clip is not shown");
            let stbl = part(&[b"mdia", b"minf", b"stbl"]);
            assert_eq!(number(child(stbl, &[b"stsz"]).unwrap(), 8, 4), Some(count), "nothing after the end of the clip");
            assert_eq!(number(child(stbl, &[b"stss"]).unwrap(), 4, 4), Some(count.div_ceil(3)), "the first one of each piece");
            // every sample is where the table says
            let places = child(stbl, &[b"co64"]).unwrap();
            for n in 0..count as usize {
                let at = number(places, 8 + n * 8, 8).unwrap() as usize;
                assert_eq!(file[at..at + size], vec![n as u8 + 1; size]);
            }
        }

        std::fs::remove_file(folder.join("chunk-stream0-00001.m4s")).unwrap();
        std::fs::rename(folder.join("chunk-stream0-00002.m4s"), folder.join("chunk-stream0-00004.m4s")).unwrap();
        stream(&folder, 0, 600, 0, 5, 0);
        assert!(join(&clip, &target).is_err(), "a piece is missing in the middle");
        std::fs::write(folder.join("init-stream0.m4s"), [1; 40]).unwrap();
        assert!(join(&clip, &target).is_err());
        std::fs::remove_dir_all(&clip).unwrap();
    }
}
