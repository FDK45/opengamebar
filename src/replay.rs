//! The last seconds of the game, to be saved after something happened. A recorder delivers an
//! MP4 made of pieces; they stay in memory until they are too old. Nothing is written to the disk
//! before the user asks for it.
use crate::mp4::{Sample, Track, Writer, boxes, broken, child};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// The picture can only begin at a full frame, so a bit more than wanted has to be there
const RESERVE: f64 = 3.0;
/// The recorder delivers in pieces of about a second. The moment itself is in the next one
const PATIENCE: Duration = Duration::from_secs(4);

/// Samples of one track that belong together
struct Piece {
    track: usize,
    /// in units of the track
    begin: u64,
    samples: Vec<Sample>,
    data: Vec<u8>,
}

#[derive(Default)]
struct Ring {
    keep: f64,
    /// bytes that do not make up a whole box yet, and their place in the stream
    pending: Vec<u8>,
    at: u64,
    mvhd: Vec<u8>,
    tracks: Vec<Track>,
    video: usize,
    /// what the last fragment announced: track, time, samples, place in the stream
    announced: Vec<(usize, u64, Vec<Sample>, u64)>,
    /// time after the last sample of each track: Windows leaves out the time of a fragment
    next: Vec<u64>,
    pieces: VecDeque<Arc<Piece>>,
    arrived: Option<Instant>,
    closed: bool,
}

impl Ring {
    fn time(&self, track: usize, at: u64) -> f64 {
        at as f64 / self.tracks[track].scale as f64
    }

    fn span(&self, piece: &Piece) -> (f64, f64) {
        let length: u64 = piece.samples.iter().map(|s| u64::from(s.duration)).sum();
        (self.time(piece.track, piece.begin), self.time(piece.track, piece.begin + length))
    }

    /// Until when there is a picture
    fn end(&self) -> f64 {
        self.pieces.iter().rev().find(|p| p.track == self.video).map_or(0.0, |p| self.span(p).1)
    }

    fn begin(&self) -> f64 {
        self.pieces.iter().find(|p| p.track == self.video).map_or(0.0, |p| self.span(p).0)
    }

    fn push(&mut self, bytes: &[u8]) -> Option<()> {
        self.pending.extend_from_slice(bytes);
        while self.pending.len() >= 8 {
            let size = u32::from_be_bytes(self.pending[..4].try_into().ok()?) as usize;
            // neither endless nor longer than 4 GB: no recorder writes such pieces
            if size < 8 {
                return None;
            }
            if self.pending.len() < size {
                break;
            }
            let rest = self.pending.split_off(size);
            let whole = std::mem::replace(&mut self.pending, rest);
            self.take(&whole)?;
            self.at += size as u64;
        }
        Some(())
    }

    /// One box of the stream
    fn take(&mut self, whole: &[u8]) -> Option<()> {
        match &whole[4..8] {
            b"moov" => {
                self.tracks = Track::all(whole)?;
                self.next = vec![0; self.tracks.len()];
                self.mvhd = child(whole, &[b"moov", b"mvhd"])?.to_vec();
                self.video = self.tracks.iter().position(|t| t.is_video())?;
            }
            b"moof" => {
                self.announced.clear();
                for (i, track) in self.tracks.iter().enumerate() {
                    let Some(fragment) = track.fragment(boxes(whole).first()?.1)? else { continue };
                    let from = fragment.from.unwrap_or(self.at);
                    let (mut time, mut next) = (fragment.time.unwrap_or(self.next[i]), self.at + whole.len() as u64 + 8);
                    for run in fragment.runs {
                        let place = run.at.map_or(Some(next), |at| from.checked_add_signed(at.into()))?;
                        let begin = time;
                        time += run.samples.iter().map(|s| u64::from(s.duration)).sum::<u64>();
                        next = place + run.samples.iter().map(|s| u64::from(s.size)).sum::<u64>();
                        self.announced.push((i, begin, run.samples, place));
                    }
                    self.next[i] = time;
                }
            }
            b"mdat" => {
                for (track, begin, samples, place) in std::mem::take(&mut self.announced) {
                    let from = place.checked_sub(self.at)? as usize;
                    let size: usize = samples.iter().map(|s| s.size as usize).sum();
                    let data = whole.get(from..from.checked_add(size)?)?.to_vec();
                    self.pieces.push_back(Arc::new(Piece { track, begin, samples, data }));
                }
                self.arrived = Some(Instant::now());
                let old = self.end() - self.keep - RESERVE;
                while self.pieces.front().is_some_and(|p| self.span(p).1 < old) {
                    self.pieces.pop_front();
                }
            }
            _ => {}
        }
        Some(())
    }
}

/// Shared by the recorder, which fills it, and whoever saves
#[derive(Clone, Default)]
pub struct Buffer(Arc<(Mutex<Ring>, Condvar)>);

impl Buffer {
    pub fn new(seconds: u32) -> Self {
        let buffer = Buffer::default();
        buffer.ring().keep = seconds.into();
        buffer
    }

    fn ring(&self) -> std::sync::MutexGuard<'_, Ring> {
        self.0.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The next bytes of the stream. false = it cannot be read, going on makes no sense.
    pub fn push(&self, bytes: &[u8]) -> bool {
        let fine = self.ring().push(bytes).is_some();
        self.0.1.notify_all();
        fine
    }

    /// Nothing more will come. What is there can still be saved.
    pub fn close(&self) {
        self.ring().closed = true;
        self.0.1.notify_all();
    }

    /// Seconds that could be saved now
    pub fn seconds(&self) -> f64 {
        let ring = self.ring();
        (ring.end() - ring.begin()).clamp(0.0, ring.keep)
    }

    /// Where each track ends
    #[cfg(test)]
    pub fn ends(&self) -> Vec<f64> {
        let ring = self.ring();
        (0..ring.tracks.len()).map(|i| ring.time(i, ring.next[i])).collect()
    }

    /// Bytes in memory
    pub fn size(&self) -> u64 {
        self.ring().pieces.iter().map(|p| p.data.len() as u64).sum()
    }

    /// Writes the last seconds before `pressed`. Waits until the moment itself has arrived.
    /// Returns how long the clip has become.
    pub fn save(&self, target: &Path, pressed: Instant) -> std::io::Result<f64> {
        let mut ring = self.ring();
        let since = |at: Instant| pressed.saturating_duration_since(at).as_secs_f64() - at.saturating_duration_since(pressed).as_secs_f64();
        let wanted = ring.arrived.map_or(0.0, |at| ring.end() + since(at));
        while ring.end() < wanted && !ring.closed {
            let Some(rest) = PATIENCE.checked_sub(pressed.elapsed()) else { break };
            ring = self.0.1.wait_timeout(ring, rest).unwrap_or_else(|e| e.into_inner()).0;
        }
        let (mut tracks, mvhd, keep, video) = (ring.tracks.clone(), ring.mvhd.clone(), ring.keep, ring.video);
        let end = ring.end().min(wanted);
        let pieces: Vec<Arc<Piece>> = ring.pieces.iter().cloned().collect();
        drop(ring); // the recorder goes on while the file is written

        // a track without a single sample would make the file unreadable for some players
        let present: Vec<usize> = (0..tracks.len()).filter(|i| pieces.iter().any(|p| p.track == *i)).collect();
        let first = |track: usize| pieces.iter().find(|p| p.track == track).map_or(0.0, |p| p.begin as f64 / tracks[track].scale as f64);
        let mut start = present.iter().map(|i| first(*i)).fold(end - keep, f64::max);
        // the last full frame before it
        let (mut key, mut earliest) = (None, None);
        for piece in pieces.iter().filter(|p| p.track == video) {
            let mut time = piece.begin;
            for sample in &piece.samples {
                if sample.key {
                    earliest = earliest.or(Some(time));
                    if time as f64 / tracks[video].scale as f64 <= start {
                        key = Some(time);
                    }
                }
                time += u64::from(sample.duration);
            }
        }
        let key = key.or(earliest).ok_or_else(broken)?;
        start = start.max(key as f64 / tracks[video].scale as f64);
        if end <= start {
            return Err(broken());
        }
        let mut out = Writer::new(target)?;
        for piece in &pieces {
            let track = &mut tracks[piece.track];
            let scale = track.scale as f64;
            let (mut time, mut at, mut from, mut kept) = (piece.begin, 0, 0, Vec::new());
            for sample in &piece.samples {
                let next = time + u64::from(sample.duration);
                let old = if piece.track == video { time < key } else { next as f64 / scale <= start };
                at += sample.size as usize;
                if old {
                    from = at;
                } else {
                    track.base = track.base.or(Some(time));
                    kept.push(*sample);
                }
                time = next;
            }
            if !kept.is_empty() {
                let data = piece.data.get(from..at).ok_or_else(broken)?;
                out.add(track, &kept, data)?;
            }
        }
        tracks.retain(|t| !t.samples.is_empty());
        out.finish(&mut tracks, &mvhd, start, end - start)?;
        Ok(end - start)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mp4::{number, pack};

    fn full(name: &[u8; 4], flags: u32, rest: &[&[u8]]) -> Vec<u8> {
        pack(name, &[&flags.to_be_bytes()[..], &rest.concat()].concat())
    }

    fn be(n: u32) -> [u8; 4] {
        n.to_be_bytes()
    }

    /// Picture (10 per second, every tenth is a full frame) and sound (20 per second)
    fn init() -> Vec<u8> {
        let trak = |id: u32, kind: &[u8; 4], scale: u32| {
            let stbl = pack(b"stbl", &full(b"stsd", 0, &[&be(0)]));
            let mdhd = full(b"mdhd", 0, &[&be(0), &be(0), &be(scale), &be(0), &be(0)]);
            let mdia = [mdhd, full(b"hdlr", 0, &[&be(0), kind]), pack(b"minf", &stbl)].concat();
            pack(b"trak", &[full(b"tkhd", 0, &[&be(0), &be(0), &be(id), &be(0), &be(0), &[0; 60]]), pack(b"mdia", &mdia)].concat())
        };
        let mvhd = full(b"mvhd", 0, &[&be(0), &be(0), &be(1000), &be(0), &[0; 76], &be(3)]);
        let trex = |id: u32, duration: u32| full(b"trex", 0, &[&be(id), &be(1), &be(duration), &be(0), &be(0)]);
        let moov = [mvhd, trak(1, b"soun", 2000), trak(2, b"vide", 600), pack(b"mvex", &[trex(1, 100), trex(2, 60)].concat())].concat();
        [pack(b"ftyp", b"iso5"), pack(b"moov", &moov)].concat()
    }

    /// One second. Every sample consists of its own number.
    fn second(n: u32) -> Vec<u8> {
        let traf = |id: u32, scale: u32, count: u32, size: u32, at: u32| {
            let samples: Vec<u8> = (0..count).flat_map(|i| [be(size), be(if id == 2 && i > 0 { 0x1_0000 } else { 0 })].concat()).collect();
            let trun = full(b"trun", 0x601, &[&be(count), &be(at), &samples]);
            pack(b"traf", &[full(b"tfhd", 0x2_0000, &[&be(id)]), full(b"tfdt", 0, &[&be(n * scale)]), trun].concat())
        };
        let moof = |at: u32| pack(b"moof", &[traf(2, 600, 10, 3, at), traf(1, 2000, 20, 2, at + 30)].concat());
        let data: Vec<u8> = (0..10).flat_map(|i| vec![(n * 10 + i) as u8; 3]).chain((0..20).flat_map(|i| vec![(n * 20 + i) as u8; 2])).collect();
        [moof(moof(0).len() as u32 + 8), pack(b"mdat", &data)].concat()
    }

    fn target(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("ogb-replay-{name}-{}.mp4", std::process::id()))
    }

    #[test]
    fn the_last_seconds_and_nothing_else() {
        let buffer = Buffer::new(3);
        let stream: Vec<u8> = std::iter::once(init()).chain((0..12).map(second)).flatten().collect();
        // it arrives in arbitrary parts
        assert!(stream.chunks(7).all(|part| buffer.push(part)));
        assert_eq!(buffer.seconds(), 3.0);
        assert!(buffer.ring().pieces.len() <= 2 * 8, "old pieces are gone");
        buffer.close();
        let path = target("last");
        assert!((buffer.save(&path, Instant::now()).unwrap() - 3.0).abs() < 0.1);

        let file = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let moov = child(&file, &[b"moov"]).unwrap();
        assert_eq!(number(child(moov, &[b"mvhd"]).unwrap(), 16, 4).map(|l| l.div_ceil(100)), Some(30));
        let traks: Vec<_> = boxes(moov).into_iter().filter(|(n, _)| n == b"trak").map(|(_, c)| c).collect();
        for (trak, (size, count, first)) in traks.iter().zip([(2, 60, 180), (3, 30, 90)]) {
            let stbl = child(trak, &[b"mdia", b"minf", b"stbl"]).unwrap();
            assert_eq!(number(child(stbl, &[b"stsz"]).unwrap(), 8, 4), Some(count));
            let places = child(stbl, &[b"co64"]).unwrap();
            let at = number(places, 8, 8).unwrap() as usize;
            assert_eq!(file[at..at + size], vec![first; size], "begins with the right sample");
        }
    }

    #[test]
    fn a_clip_begins_where_it_should_between_two_full_frames() {
        let buffer = Buffer::new(2);
        buffer.push(&init());
        (0..5).for_each(|n| assert!(buffer.push(&second(n))));
        let pressed = Instant::now();
        let more = buffer.clone();
        let recorder = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            more.push(&second(5));
        });
        let path = target("middle");
        let length = buffer.save(&path, pressed + Duration::from_millis(400)).unwrap();
        recorder.join().unwrap();
        assert!((length - 2.0).abs() < 0.01, "{length}");
        let file = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let video = boxes(child(&file, &[b"moov"]).unwrap()).into_iter().filter(|(n, _)| n == b"trak").nth(1).unwrap().1;
        // from second 3 on, of which the first 0.4 are only there for the decoder
        let hidden = number(child(video, &[b"edts", b"elst"]).unwrap(), 16, 8).unwrap();
        assert!((235..=260).contains(&hidden), "{hidden}");
        let count = number(child(video, &[b"mdia", b"minf", b"stbl", b"stsz"]).unwrap(), 8, 4).unwrap();
        assert!((24..=25).contains(&count), "nothing after the key was pressed: {count}");
    }

    #[test]
    fn a_moment_that_has_already_passed() {
        let buffer = Buffer::new(2);
        buffer.push(&init());
        (0..5).for_each(|n| assert!(buffer.push(&second(n))));
        let path = target("passed");
        let length = buffer.save(&path, Instant::now().checked_sub(Duration::from_secs(1)).unwrap()).unwrap();
        let file = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!((length - 2.0).abs() < 0.01, "{length}");
        let sound = child(&file, &[b"moov", b"trak", b"mdia", b"minf", b"stbl", b"stsz"]).unwrap();
        assert!((40..=42).contains(&number(sound, 8, 4).unwrap()), "without the last second");
    }

    #[test]
    fn nothing_to_save_is_an_error_and_not_an_empty_file() {
        let path = target("empty");
        assert!(Buffer::new(30).save(&path, Instant::now()).is_err());
        let buffer = Buffer::new(30);
        assert!(buffer.push(&init()));
        buffer.close();
        assert!(buffer.save(&path, Instant::now()).is_err());
        assert!(!path.exists());
        assert!(!Buffer::new(30).push(&[0; 20]), "not a stream");
    }
}
