//! Steam keeps a clip as a folder of small pieces with picture and sound apart (MPEG-DASH). This
//! writes them into one ordinary MP4, without encoding anything again. The clip itself is only read.
use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

type Boxes<'a> = Vec<(&'a [u8], &'a [u8])>; // name and content

fn number(data: &[u8], at: usize, bytes: usize) -> Option<u64> {
    Some(data.get(at..at.checked_add(bytes)?)?.iter().fold(0, |n, b| n << 8 | u64::from(*b)))
}

/// The boxes that lie directly in `data`, with their whole range
fn ranges(data: &[u8]) -> Vec<(&[u8], std::ops::Range<usize>, usize)> {
    let (mut at, mut all) = (0, Vec::new());
    while let (Some(size), Some(name)) = (number(data, at, 4), data.get(at + 4..at + 8)) {
        let (head, size) = match size {
            0 => (8, data.len() - at),
            1 => (16, number(data, at + 8, 8).unwrap_or(0) as usize),
            n => (8, n as usize),
        };
        let Some(end) = at.checked_add(size).filter(|e| size >= head && *e <= data.len()) else { break };
        all.push((name, at..end, head));
        at = end;
    }
    all
}

fn boxes(data: &[u8]) -> Boxes<'_> {
    ranges(data).into_iter().map(|(name, range, head)| (name, &data[range.start + head..range.end])).collect()
}

fn child<'a>(data: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    path.iter().try_fold(data, |data, name| boxes(data).into_iter().find(|(n, _)| n == name).map(|(_, content)| content))
}

fn pack(name: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let mut all = ((content.len() + 8) as u32).to_be_bytes().to_vec();
    all.extend(name);
    all.extend(content);
    all
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct Sample {
    size: u32,
    duration: u32,
    /// shown this much later than decoded
    shift: i32,
    /// can be shown without the ones before it
    key: bool,
}

#[derive(Default)]
struct Track {
    init: Vec<u8>,
    scale: u64,
    /// time of the first sample in the recording
    base: Option<u64>,
    /// the recording counts from here, because pictures are stored in another order than shown
    zero: u64,
    samples: Vec<Sample>,
    /// where each piece lies in the new file, and how many samples it has
    chunks: Vec<(u64, u32)>,
    defaults: [u32; 3], // duration, size, flags
}

impl Track {
    fn read(init: Vec<u8>) -> Option<Track> {
        let moov = child(&init, &[b"moov"])?;
        let mdhd = child(moov, &[b"trak", b"mdia", b"mdhd"])?;
        let scale = number(mdhd, if mdhd.first()? == &1 { 20 } else { 12 }, 4).filter(|s| *s > 0)?;
        let trex = child(moov, &[b"mvex", b"trex"]).unwrap_or(&[]);
        let default = |at| number(trex, at, 4).unwrap_or(0) as u32;
        let defaults = [default(12), default(16), default(20)];
        let zero = child(moov, &[b"trak", b"edts", b"elst"]).and_then(|elst| {
            // the last entry that is no gap (-1)
            let wide = if elst.first()? == &1 { 8 } else { 4 };
            let gap = u64::MAX >> (64 - 8 * wide);
            let mut times = (0..number(elst, 4, 4)?.min(16) as usize).filter_map(|i| number(elst, 8 + i * (2 * wide + 4) + wide, wide));
            times.rfind(|t| *t != gap)
        });
        Some(Track { scale, defaults, zero: zero.unwrap_or(0), init, ..Default::default() })
    }

    /// Samples of one fragment
    fn fragment(&mut self, moof: &[u8]) -> Option<Vec<Sample>> {
        let traf = child(moof, &[b"traf"])?;
        let tfhd = child(traf, &[b"tfhd"])?;
        let flags = number(tfhd, 1, 3)?;
        let mut at = 8 + if flags & 1 != 0 { 8 } else { 0 } + if flags & 2 != 0 { 4 } else { 0 };
        let mut defaults = self.defaults;
        for (bit, value) in [8, 16, 32].into_iter().zip(&mut defaults) {
            if flags & bit != 0 {
                *value = number(tfhd, at, 4)? as u32;
                at += 4;
            }
        }
        if self.base.is_none() {
            let tfdt = child(traf, &[b"tfdt"])?;
            self.base = number(tfdt, 4, if tfdt.first()? == &1 { 8 } else { 4 });
        }
        let mut samples = Vec::new();
        for (_, trun) in boxes(traf).into_iter().filter(|(name, _)| name == b"trun") {
            let (flags, count) = (number(trun, 1, 3)?, number(trun, 4, 4)?);
            let mut at = 8 + if flags & 1 != 0 { 4 } else { 0 };
            let mut first = None;
            if flags & 4 != 0 {
                first = Some(number(trun, at, 4)? as u32);
                at += 4;
            }
            for i in 0..count {
                let mut next = |bit: u64, default: u32| {
                    if flags & bit == 0 {
                        return Some(default);
                    }
                    at += 4;
                    number(trun, at - 4, 4).map(|v| v as u32)
                };
                let (duration, size) = (next(0x100, defaults[0])?, next(0x200, defaults[1])?);
                let how = next(0x400, first.filter(|_| i == 0).unwrap_or(defaults[2]))?;
                let shift = next(0x800, 0)? as i32;
                samples.push(Sample { size, duration, shift, key: how & 0x1_0000 == 0 });
            }
        }
        Some(samples)
    }

    fn length(&self) -> u64 {
        self.samples.iter().map(|s| u64::from(s.duration)).sum()
    }

    /// Forgets the samples that begin after this much time. Returns where the rest ends in the file.
    fn shorten(&mut self, length: u64) -> u64 {
        let mut time = 0;
        let starts = self.samples.iter().map(|s| {
            time += u64::from(s.duration);
            time - u64::from(s.duration)
        });
        let keep = starts.take_while(|start| *start < length).count().max(1);
        self.samples.truncate(keep);
        let (mut before, mut end) = (0, 0);
        self.chunks.retain_mut(|(at, count)| {
            let here = (*count as usize).min(keep - before);
            end = if here > 0 { *at + self.samples[before..before + here].iter().map(|s| u64::from(s.size)).sum::<u64>() } else { end };
            (*count, before) = (here as u32, before + here);
            here > 0
        });
        end
    }

    /// Tables that say where each sample lies and when it is shown
    fn tables(&self) -> Vec<u8> {
        fn runs<T: PartialEq + Copy>(values: impl Iterator<Item = T>) -> Vec<(u32, T)> {
            let mut all: Vec<(u32, T)> = Vec::new();
            for v in values {
                match all.last_mut() {
                    Some((n, last)) if *last == v => *n += 1,
                    _ => all.push((1, v)),
                }
            }
            all
        }
        fn table(name: &[u8; 4], version: u32, rows: impl ExactSizeIterator<Item = Vec<u8>>) -> Vec<u8> {
            let mut content = (version << 24).to_be_bytes().to_vec();
            content.extend((rows.len() as u32).to_be_bytes());
            rows.for_each(|r| content.extend(r));
            pack(name, &content)
        }
        let two = |a: u32, b: u32| [a.to_be_bytes(), b.to_be_bytes()].concat();
        let mut all = table(b"stts", 0, runs(self.samples.iter().map(|s| s.duration)).into_iter().map(|(n, d)| two(n, d)));
        if self.samples.iter().any(|s| s.shift != 0) {
            all.extend(table(b"ctts", 1, runs(self.samples.iter().map(|s| s.shift)).into_iter().map(|(n, d)| two(n, d as u32))));
        }
        let mut chunks: Vec<(u32, u32)> = self.chunks.iter().enumerate().map(|(i, (_, n))| (i as u32 + 1, *n)).collect();
        chunks.dedup_by_key(|(_, n)| *n);
        all.extend(table(b"stsc", 0, chunks.into_iter().map(|(i, n)| [two(i, n), 1u32.to_be_bytes().to_vec()].concat())));
        let mut sizes = vec![0; 8];
        sizes.extend((self.samples.len() as u32).to_be_bytes());
        self.samples.iter().for_each(|s| sizes.extend(s.size.to_be_bytes()));
        all.extend(pack(b"stsz", &sizes));
        all.extend(table(b"co64", 0, self.chunks.iter().map(|(at, _)| at.to_be_bytes().to_vec())));
        if self.samples.iter().any(|s| !s.key) {
            let keys: Vec<Vec<u8>> = self.samples.iter().enumerate().filter(|(_, s)| s.key).map(|(i, _)| (i as u32 + 1).to_be_bytes().to_vec()).collect();
            all.extend(table(b"stss", 0, keys.into_iter()));
        }
        all
    }

    /// The description of the track, with tables instead of fragments. `start`: this much of the
    /// beginning is not shown, `movie`: time units and length of the whole file
    fn describe(&self, id: u32, start: u64, movie: (u64, u64)) -> Option<Vec<u8>> {
        let trak = child(&self.init, &[b"moov", b"trak"])?;
        let with_length = |content: &[u8], at: [usize; 2], length: u64| {
            let mut content = content.to_vec();
            let long = content.first() == Some(&1);
            let (at, bytes) = if long { (at[1], length.to_be_bytes().to_vec()) } else { (at[0], (length.min(u64::from(u32::MAX)) as u32).to_be_bytes().to_vec()) };
            content.get_mut(at..at + bytes.len())?.copy_from_slice(&bytes);
            Some(content)
        };
        let mut all = Vec::new();
        for (name, content) in boxes(trak) {
            match name {
                b"tkhd" => {
                    let mut head = with_length(content, [20, 28], movie.1)?;
                    let at = if head.first() == Some(&1) { 20 } else { 12 };
                    head.get_mut(at..at + 4)?.copy_from_slice(&id.to_be_bytes());
                    all.extend(pack(b"tkhd", &head));
                    let mut edit = vec![1, 0, 0, 0, 0, 0, 0, 1];
                    edit.extend(movie.1.to_be_bytes());
                    edit.extend(start.to_be_bytes());
                    edit.extend([0, 1, 0, 0]);
                    all.extend(pack(b"edts", &pack(b"elst", &edit)));
                }
                b"mdia" => {
                    let mut mdia = Vec::new();
                    for (name, content) in boxes(content) {
                        match name {
                            b"mdhd" => mdia.extend(pack(b"mdhd", &with_length(content, [16, 24], self.length())?)),
                            b"minf" => {
                                let mut minf = Vec::new();
                                for (name, content) in boxes(content) {
                                    if name == b"stbl" {
                                        let mut stbl = pack(b"stsd", child(content, &[b"stsd"])?);
                                        stbl.extend(self.tables());
                                        minf.extend(pack(b"stbl", &stbl));
                                    } else {
                                        minf.extend(pack(name.try_into().ok()?, content));
                                    }
                                }
                                mdia.extend(pack(b"minf", &minf));
                            }
                            _ => mdia.extend(pack(name.try_into().ok()?, content)),
                        }
                    }
                    all.extend(pack(b"mdia", &mdia));
                }
                _ => {}
            }
        }
        Some(pack(b"trak", &all))
    }
}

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
    let broken = || std::io::Error::new(std::io::ErrorKind::InvalidData, crate::i18n::tr("This clip cannot be read", "Dieser Clip lässt sich nicht lesen"));
    let plan = std::fs::read_to_string(folder.join("session.mpd"))?;
    let mut tracks = Vec::new();
    for i in 0..2 {
        match std::fs::read(folder.join(format!("init-stream{i}.m4s"))) {
            Ok(init) => tracks.push(Track::read(init).ok_or_else(broken)?),
            Err(_) if i > 0 => {} // without sound
            Err(e) => return Err(e),
        }
    }
    let mut out = BufWriter::new(File::create(target)?);
    let kind = pack(b"ftyp", b"isom\0\0\x02\0isomiso2mp41");
    out.write_all(&kind)?;
    let data_at = kind.len() as u64;
    out.write_all(&[0, 0, 0, 1, b'm', b'd', b'a', b't', 0, 0, 0, 0, 0, 0, 0, 0])?;
    let mut at = data_at + 16;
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
                    samples = track.fragment(content).ok_or_else(broken)?;
                } else if name == b"mdat" {
                    if samples.iter().map(|s| s.size as usize).sum::<usize>() != content.len() {
                        return Err(broken());
                    }
                    out.write_all(content)?;
                    track.chunks.push((at, samples.len() as u32));
                    track.samples.append(&mut samples);
                    at += content.len() as u64;
                    found += 1;
                }
            }
            if found == 0 {
                return Err(broken());
            }
        }
    }
    // Steam cuts only between pieces and notes the real beginning and length next to them
    let base = |t: &Track| t.base.unwrap_or(0) as f64 / t.scale as f64;
    let first = tracks.iter().map(base).fold(0.0, f64::max);
    let last = tracks.iter().map(|t| base(t) + t.length() as f64 / t.scale as f64).fold(f64::MAX, f64::min);
    let start = attribute(&plan, "Period", "start").and_then(seconds).filter(|s| *s >= first && *s < last).unwrap_or(first);
    let length = attribute(&plan, "MPD", "mediaPresentationDuration").and_then(seconds).filter(|l| *l > 0.0).unwrap_or(f64::MAX).min(last - start).max(0.0);

    // the last piece goes on after the clip
    let mut kept = data_at + 16;
    for track in &mut tracks {
        let end = ((start + length - base(track)) * track.scale as f64).ceil() as u64 + track.zero;
        kept = kept.max(track.shorten(end));
    }
    out.seek(SeekFrom::Start(kept))?;

    let mvhd = child(&tracks[0].init, &[b"moov", b"mvhd"]).ok_or_else(broken)?;
    let mut head = mvhd.to_vec();
    let long = head.first() == Some(&1);
    let scale = number(&head, if long { 20 } else { 12 }, 4).filter(|s| *s > 0).ok_or_else(broken)?;
    let movie = (scale, (length * scale as f64).round() as u64);
    let (place, value) = if long { (24, movie.1.to_be_bytes().to_vec()) } else { (16, (movie.1 as u32).to_be_bytes().to_vec()) };
    head.get_mut(place..place + value.len()).ok_or_else(broken)?.copy_from_slice(&value);
    let next = head.len() - 4;
    head[next..].copy_from_slice(&(tracks.len() as u32 + 1).to_be_bytes());
    let mut moov = pack(b"mvhd", &head);
    for (i, track) in tracks.iter().enumerate() {
        let hidden = ((start - base(track)) * track.scale as f64).round().max(0.0) as u64 + track.zero;
        moov.extend(track.describe(i as u32 + 1, hidden, movie).ok_or_else(broken)?);
    }
    out.write_all(&pack(b"moov", &moov))?;
    out.seek(SeekFrom::Start(data_at + 8))?;
    out.write_all(&(kept - data_at).to_be_bytes())?;
    out.flush()?;
    out.get_ref().set_len(kept + moov.len() as u64 + 8)
}

#[cfg(test)]
mod tests {
    use super::*;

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
