//! MP4: reads files made of pieces (fragments) and writes an ordinary file from their samples,
//! without encoding anything again.
use std::fs::File;
use std::io::{BufWriter, Error, ErrorKind, Result, Seek, SeekFrom, Write};
use std::path::Path;

pub type Boxes<'a> = Vec<(&'a [u8], &'a [u8])>; // name and content

pub fn number(data: &[u8], at: usize, bytes: usize) -> Option<u64> {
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

pub fn boxes(data: &[u8]) -> Boxes<'_> {
    ranges(data).into_iter().map(|(name, range, head)| (name, &data[range.start + head..range.end])).collect()
}

pub fn child<'a>(data: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    path.iter().try_fold(data, |data, name| boxes(data).into_iter().find(|(n, _)| n == name).map(|(_, content)| content))
}

pub fn pack(name: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let mut all = ((content.len() + 8) as u32).to_be_bytes().to_vec();
    all.extend(name);
    all.extend(content);
    all
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Sample {
    pub size: u32,
    pub duration: u32,
    /// shown this much later than decoded
    pub shift: i32,
    /// can be shown without the ones before it
    pub key: bool,
}

/// Samples that lie one after the other
#[derive(Default)]
pub struct Run {
    /// where they begin, counted from the fragment or from `Fragment::from`
    pub at: Option<i32>,
    pub samples: Vec<Sample>,
}

#[derive(Default)]
pub struct Fragment {
    /// place in the whole file from which the runs count
    pub from: Option<u64>,
    /// time of the first sample
    pub time: Option<u64>,
    pub runs: Vec<Run>,
}

#[derive(Default, Clone)]
pub struct Track {
    /// number within its file
    pub id: u32,
    trak: Vec<u8>,
    pub scale: u64,
    /// time of the first sample in the recording
    pub base: Option<u64>,
    /// the recording counts from here, because pictures are stored in another order than shown
    pub zero: u64,
    pub samples: Vec<Sample>,
    /// where each piece lies in the new file, and how many samples it has
    pub chunks: Vec<(u64, u32)>,
    defaults: [u32; 3], // duration, size, flags
}

impl Track {
    /// All tracks that the beginning of a file in pieces describes
    pub fn all(init: &[u8]) -> Option<Vec<Track>> {
        let moov = child(init, &[b"moov"])?;
        let extras: Boxes = child(moov, &[b"mvex"]).map(boxes).unwrap_or_default();
        boxes(moov).into_iter().filter(|(name, _)| name == b"trak").map(|(_, trak)| Track::read(trak, &extras)).collect()
    }

    fn read(trak: &[u8], extras: &Boxes) -> Option<Track> {
        let tkhd = child(trak, &[b"tkhd"])?;
        let id = number(tkhd, if tkhd.first()? == &1 { 20 } else { 12 }, 4)?;
        let mdhd = child(trak, &[b"mdia", b"mdhd"])?;
        let scale = number(mdhd, if mdhd.first()? == &1 { 20 } else { 12 }, 4).filter(|s| *s > 0)?;
        let trex = extras.iter().find(|(name, trex)| name == b"trex" && number(trex, 4, 4) == Some(id)).map_or(&[][..], |(_, trex)| trex);
        let default = |at| number(trex, at, 4).unwrap_or(0) as u32;
        let defaults = [default(12), default(16), default(20)];
        let zero = child(trak, &[b"edts", b"elst"]).and_then(|elst| {
            // the last entry that is no gap (-1)
            let wide = if elst.first()? == &1 { 8 } else { 4 };
            let gap = u64::MAX >> (64 - 8 * wide);
            let mut times = (0..number(elst, 4, 4)?.min(16) as usize).filter_map(|i| number(elst, 8 + i * (2 * wide + 4) + wide, wide));
            times.rfind(|t| *t != gap)
        });
        Some(Track { id: id as u32, scale, defaults, zero: zero.unwrap_or(0), trak: trak.to_vec(), ..Default::default() })
    }

    /// What a fragment says about this track
    pub fn fragment(&self, moof: &[u8]) -> Option<Option<Fragment>> {
        let mut found = None;
        for (_, traf) in boxes(moof).into_iter().filter(|(name, _)| name == b"traf") {
            let tfhd = child(traf, &[b"tfhd"])?;
            if number(tfhd, 4, 4)? != u64::from(self.id) {
                continue;
            }
            let flags = number(tfhd, 1, 3)?;
            let mut at = 8;
            let mut fragment = Fragment::default();
            if flags & 1 != 0 {
                fragment.from = Some(number(tfhd, at, 8)?);
                at += 8;
            }
            at += if flags & 2 != 0 { 4 } else { 0 };
            let mut defaults = self.defaults;
            for (bit, value) in [8, 16, 32].into_iter().zip(&mut defaults) {
                if flags & bit != 0 {
                    *value = number(tfhd, at, 4)? as u32;
                    at += 4;
                }
            }
            if let Some(tfdt) = child(traf, &[b"tfdt"]) {
                fragment.time = number(tfdt, 4, if tfdt.first()? == &1 { 8 } else { 4 });
            }
            for (_, trun) in boxes(traf).into_iter().filter(|(name, _)| name == b"trun") {
                let (flags, count) = (number(trun, 1, 3)?, number(trun, 4, 4)?);
                let mut at = 8;
                let mut run = Run::default();
                if flags & 1 != 0 {
                    run.at = Some(number(trun, at, 4)? as u32 as i32);
                    at += 4;
                }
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
                    run.samples.push(Sample { size, duration, shift, key: how & 0x1_0000 == 0 });
                }
                fragment.runs.push(run);
            }
            found = Some(fragment);
        }
        Some(found)
    }

    pub fn length(&self) -> u64 {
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
        let with_length = |content: &[u8], at: [usize; 2], length: u64| {
            let mut content = content.to_vec();
            let long = content.first() == Some(&1);
            let (at, bytes) = if long { (at[1], length.to_be_bytes().to_vec()) } else { (at[0], (length.min(u64::from(u32::MAX)) as u32).to_be_bytes().to_vec()) };
            content.get_mut(at..at + bytes.len())?.copy_from_slice(&bytes);
            Some(content)
        };
        let mut all = Vec::new();
        for (name, content) in boxes(&self.trak) {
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

impl Track {
    pub fn is_video(&self) -> bool {
        child(&self.trak, &[b"mdia", b"hdlr"]).and_then(|h| h.get(8..12)) == Some(b"vide")
    }

    /// Seconds at which the first sample begins
    pub fn begin(&self) -> f64 {
        self.base.unwrap_or(0) as f64 / self.scale as f64
    }

    pub fn end(&self) -> f64 {
        self.begin() + self.length() as f64 / self.scale as f64
    }
}

pub fn broken() -> Error {
    Error::new(ErrorKind::InvalidData, crate::i18n::tr("This clip cannot be read", "Dieser Clip lässt sich nicht lesen"))
}

/// A new file: first the data of all samples, then where to find them
pub struct Writer {
    out: BufWriter<File>,
    data_at: u64,
    at: u64,
}

impl Writer {
    pub fn new(target: &Path) -> Result<Writer> {
        let mut out = BufWriter::new(File::create(target)?);
        let kind = pack(b"ftyp", b"isom\0\0\x02\0isomiso2mp41");
        out.write_all(&kind)?;
        let data_at = kind.len() as u64;
        out.write_all(&[0, 0, 0, 1, b'm', b'd', b'a', b't', 0, 0, 0, 0, 0, 0, 0, 0])?;
        Ok(Writer { out, data_at, at: data_at + 16 })
    }

    pub fn add(&mut self, track: &mut Track, samples: &[Sample], data: &[u8]) -> Result<()> {
        self.out.write_all(data)?;
        track.chunks.push((self.at, samples.len() as u32));
        track.samples.extend_from_slice(samples);
        self.at += data.len() as u64;
        Ok(())
    }

    /// `start`: shown from this time on, `length` in seconds, `mvhd`: head of the file it came from
    pub fn finish(mut self, tracks: &mut [Track], mvhd: &[u8], start: f64, length: f64) -> Result<()> {
        let (data_at, out) = (self.data_at, &mut self.out);
        // the last piece goes on after the clip
        let mut kept = data_at + 16;
        for track in tracks.iter_mut() {
            let end = ((start + length - track.begin()) * track.scale as f64).ceil() as u64 + track.zero;
            kept = kept.max(track.shorten(end));
        }
        out.seek(SeekFrom::Start(kept))?;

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
            let hidden = ((start - track.begin()) * track.scale as f64).round().max(0.0) as u64 + track.zero;
            moov.extend(track.describe(i as u32 + 1, hidden, movie).ok_or_else(broken)?);
        }
        out.write_all(&pack(b"moov", &moov))?;
        out.seek(SeekFrom::Start(data_at + 8))?;
        out.write_all(&(kept - data_at).to_be_bytes())?;
        out.flush()?;
        out.get_ref().set_len(kept + moov.len() as u64 + 8)
    }
}
