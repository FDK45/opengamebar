//! Listens to the microphone and detects whether someone is talking and whether they are too loud.
//!
//! First the noise filter removes everything that is not voice, then `effort` rates the sound.
//! The level plays no part in the verdict. Nothing is stored or sent.
use crate::effort::{self, Sound};
use crate::filter::{Cleaner, RATE};
use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::collections::VecDeque;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

/// None = the microphone is gone
pub type Message = Option<Block>;

#[derive(Clone, Copy, Debug)]
pub struct Block {
    pub db: f32,
    /// Pitch in semitones above 55 Hz; noises have none
    pub pitch: Option<f32>,
    /// Sound of the voice without level, for `effort`
    pub sound: Option<Sound>,
    /// pure high tone, i.e. whistling
    pub whistle: bool,
    /// The microphone clipped: distortion sounds harsh without anyone shouting
    pub clipped: bool,
}

pub fn analyze(samples: &[f32], rate: u32) -> Block {
    let db = decibel(samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32);
    let whistle = db > -50.0 && is_whistle(samples, rate);
    // after the noise filter silence is almost silent, so quiet microphones count too
    let pitch = (db > -65.0 && !whistle).then(|| pitch(samples, rate)).flatten().map(|hz| 12.0 * (hz / 55.0).log2());
    let sound = pitch.map(|p| effort::sound(samples, rate, p));
    Block { db, pitch, sound, whistle, clipped: is_clipped(samples) }
}

/// When clipping, several consecutive values stay stuck at full scale.
fn is_clipped(samples: &[f32]) -> bool {
    let peak = samples.iter().fold(0.0_f32, |a, s| a.max(s.abs()));
    let flat = samples.windows(3).filter(|w| w.iter().all(|s| s.abs() > peak * 0.995)).count();
    peak > 0.5 && flat * 100 > samples.len()
}

/// What detection hears: noise filter first, so vacuum cleaners, whistling and typing cannot
/// even look like a voice. Then blocks of 50 ms.
pub struct Ear {
    cleaner: Cleaner,
    raw: Vec<f32>,
    clean: Vec<f32>,
    clipped: bool,
}

impl Ear {
    pub fn new(rate: u32) -> Self {
        Ear { cleaner: Cleaner::new(rate), raw: Vec::new(), clean: Vec::new(), clipped: false }
    }

    pub fn push(&mut self, samples: &[f32], mut on_block: impl FnMut(Block)) {
        const SIZE: usize = (RATE / 20) as usize;
        self.raw.extend_from_slice(samples);
        self.cleaner.push(samples, |frame| self.clean.extend_from_slice(frame));
        while self.clean.len() >= SIZE {
            // the clipping is in the original; one block of run-on compensates for the delay
            let now = is_clipped(&self.raw);
            self.raw.clear();
            let block: Vec<f32> = self.clean.drain(..SIZE).collect();
            on_block(Block { clipped: now || self.clipped, ..analyze(&block, RATE) });
            self.clipped = now;
        }
    }
}

/// Downsamples to about 12 kHz and twice removes everything below `cut` Hz.
fn prepare(samples: &[f32], rate: u32, cut: f32) -> (Vec<f32>, f32) {
    let skip = (rate / 12_000).max(1) as usize;
    let mut data: Vec<f32> = samples.chunks(skip).map(|c| c.iter().sum::<f32>() / c.len() as f32).collect();
    let rate = rate as f32 / skip as f32;
    let a = 1.0 - (-std::f32::consts::TAU * cut / rate).exp();
    for _ in 0..2 {
        let mut low = 0.0;
        for s in &mut data {
            low += a * (*s - low);
            *s -= low;
        }
    }
    (data, rate)
}

/// Whistling is almost a pure sine: each sample then follows from the two before it.
/// A voice has overtones, noise cannot be predicted at all.
pub fn is_whistle(samples: &[f32], rate: u32) -> bool {
    let (data, rate) = prepare(samples, rate, 500.0);
    let (mut cross, mut middle, mut power) = (0.0, 0.0, 0.0);
    for w in data.windows(3) {
        cross += (w[0] + w[2]) * w[1];
        middle += w[1] * w[1];
        power += (w[0] + w[2]).powi(2);
    }
    if middle < 1e-6 * data.len() as f32 {
        return false;
    }
    let c = (cross / middle).clamp(-1.99, 1.99);
    let angle = (c / 2.0).acos();
    // width of the tone: almost zero for a sine, large for voice and noise
    let width = ((power - c * cross) / middle).max(0.0).sqrt() / (2.0 * angle.sin());
    let hz = angle * rate / std::f32::consts::TAU;
    width < 0.13 && (650.0..4500.0).contains(&hz)
}

fn decibel(power: f32) -> f32 {
    10.0 * power.max(1e-10).log10()
}

/// Pitch between 70 and 500 Hz, or None for noises.
///
/// Blowing into the microphone is low noise: it also resembles itself over short spans,
/// but without the dip between two oscillations. So we require that dip.
fn pitch(samples: &[f32], rate: u32) -> Option<f32> {
    // wind and handling noise are mostly below 100 Hz
    let (data, rate) = prepare(samples, rate, 90.0);
    let (low, high) = ((rate / 500.0) as usize, (rate / 70.0) as usize);
    if data.len() <= high + 1 {
        return None;
    }
    let first = low / 3;
    let scores: Vec<f32> = (first..=high)
        .map(|lag| {
            let (a, b) = (&data[..data.len() - lag], &data[lag..]);
            let cross: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
            let energy = a.iter().map(|x| x * x).sum::<f32>() * b.iter().map(|x| x * x).sum::<f32>();
            cross / energy.sqrt().max(1e-9)
        })
        .collect();
    let dip = scores.iter().position(|s| *s < 0.35)?;
    let start = dip.max(low - first);
    let best = scores[start..].iter().copied().fold(0.0_f32, f32::max);
    if best < 0.65 {
        return None;
    }
    // take the first good peak, otherwise we end up an octave too low
    let mut index = start + scores[start..].iter().position(|s| *s >= best * 0.9)?;
    while index + 1 < scores.len() && scores[index + 1] > scores[index] {
        index += 1;
    }
    // at the edge it is not a real peak
    (index > start && index + 1 < scores.len()).then(|| rate / (first + index) as f32)
}

/// Learns the normal voice. What counts is what arrives as voice, not the time on the clock:
/// people who pause or have a quiet microphone just need a bit longer.
#[derive(Default)]
pub struct Lesson {
    sounds: Vec<Sound>,
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Learned {
    /// Share of the voice needed
    Listening(f32),
    Done(Sound),
    TooLittle,
}

impl Lesson {
    /// three seconds of voice in blocks of 50 ms
    const WANTED: usize = 60;
    /// enough in a pinch when time is up
    const ENOUGH: usize = 40;
    pub const PATIENCE: Duration = Duration::from_secs(40);

    pub fn push(&mut self, block: &Block) {
        self.sounds.extend(block.sound);
    }

    pub fn state(&self, elapsed: Duration) -> Learned {
        let voiced = self.sounds.len();
        let over = elapsed >= Self::PATIENCE;
        if voiced < Self::ENOUGH && over {
            return Learned::TooLittle;
        }
        if voiced < Self::WANTED && !over {
            return Learned::Listening(voiced as f32 / Self::WANTED as f32);
        }
        effort::mean(self.sounds.iter()).map_or(Learned::TooLittle, Learned::Done)
    }
}

/// Opens the microphone when talking. The very first block with a voice after the noise filter
/// already counts, otherwise the start of the word would be missing.
#[derive(Default)]
pub struct Gate(Option<Instant>);

impl Gate {
    /// pauses between two sentences do not close it
    const HOLD: Duration = Duration::from_millis(1200);

    pub fn push(&mut self, now: Instant, block: &Block) {
        if block.pitch.is_some() && !block.whistle {
            self.0 = Some(now);
        }
    }

    pub fn open(&self, now: Instant) -> bool {
        self.0.is_some_and(|t| now.duration_since(t) < Self::HOLD)
    }
}

/// How far someone is above their limit
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Grade {
    Little,
    Much,
    Extreme,
}

/// Where the limit may be: just above the normal voice up to just short of the loudest shouting
pub fn is_night(hour: u8, from: u8, to: u8) -> bool {
    if from <= to { (from..to).contains(&hour) } else { hour >= from || hour < to }
}

/// Is it the time to warn? The same hour twice means that no night is set, then it always is.
pub fn is_time(hour: u8, only_at_night: bool, from: u8, to: u8) -> bool {
    !only_at_night || from == to || is_night(hour, from, to)
}

/// The limit that applies right now: lower at night, from the hour `from` until `to`
pub fn limit_at(hour: u8, limit: f32, night: f32, from: u8, to: u8) -> f32 {
    if is_night(hour, from, to) { (limit - night).max(*LIMITS.start()) } else { limit }
}

pub const LIMITS: std::ops::RangeInclusive<f32> = 0.1..=1.8;

/// The user says how they found their loudest moment `peak`; the limit is adjusted to match.
pub fn judged(limit: f32, peak: f32, fine: bool) -> f32 {
    let new = if fine { limit.max(peak + 0.05) } else { limit.min(peak - 0.1) };
    new.clamp(*LIMITS.start(), *LIMITS.end())
}

impl Grade {
    pub fn new(excess: f32) -> Self {
        match excess {
            x if x < 0.35 => Grade::Little,
            x if x < 0.8 => Grade::Much,
            _ => Grade::Extreme,
        }
    }
}

/// Distance above the limit. The warning never starts below it; once it is on, you have to get a bit
/// quieter than the limit, otherwise it flickers. Even with the lowest limit it ends at 0.
fn over(score: f32, limit: f32, warned: bool) -> Option<f32> {
    let end = if warned { limit - (limit * 0.4).min(0.08) } else { limit };
    (score > end).then_some((score - limit).max(0.0))
}

/// Judges the last seconds of voice and decides with some inertia.
#[derive(Default)]
pub struct Detector {
    recent: VecDeque<(Instant, Block)>,
    /// 0 = normal voice, 1 = loud, 2 = very loud
    pub score: f32,
    /// Distance above the limit while it is too loud
    pub loud: Option<f32>,
}

impl Detector {
    /// Enough voice with a steadily moving pitch. With noises it jumps around wildly.
    pub fn speaking(&self) -> bool {
        let Some((last, _)) = self.recent.back() else { return false };
        let pitches: Vec<f32> = self.recent.iter().filter(|(t, _)| last.duration_since(*t) <= Duration::from_millis(900)).filter_map(|(_, b)| b.pitch).collect();
        let steady = pitches.windows(2).filter(|w| (w[0] - w[1]).abs() < 3.0).count();
        pitches.len() >= 6 && steady * 3 >= pitches.len() * 2 - 2
    }

    pub fn update(&mut self, now: Instant, block: &Block, normal: Option<&Sound>, limit: f32, walls: bool) {
        self.recent.push_back((now, *block));
        while self.recent.front().is_some_and(|(t, _)| now.duration_since(*t) > Duration::from_millis(1500)) {
            self.recent.pop_front();
        }
        // single loud syllables (fewer than 6 blocks = 0.3 s) trigger nothing
        self.score = match normal {
            Some(normal) if self.speaking() => {
                let mut voiced: Vec<Block> = self.recent.iter().map(|(_, b)| *b).filter(|b| b.sound.is_some()).collect();
                voiced.drain(..voiced.len().saturating_sub(effort::WINDOW));
                let score = effort::estimate(normal, &voiced).unwrap_or(0.0).max(0.0);
                if walls { effort::behind_a_wall(score, normal, &voiced) } else { score }
            }
            _ => 0.0,
        };
        self.loud = over(self.score, limit, self.loud.is_some());
    }
}

/// Is the audio really gone after this error? Some microphones report dropouts as soon as they open
/// and keep running afterwards.
pub fn ends(error: &cpal::Error) -> bool {
    use cpal::ErrorKind::*;
    !matches!(error.kind(), Xrun | RealtimeDenied | DeviceChanged)
}

/// What the user can do something about, in their language
fn plain(error: cpal::Error) -> String {
    let text = error.to_string();
    // Windows reports its privacy switch as E_ACCESSDENIED, which arrives without a kind of its own
    let denied = error.kind() == cpal::ErrorKind::PermissionDenied || text.contains("-2147024891");
    match error.kind() {
        _ if denied => crate::i18n::tr("The system does not allow access to the microphone", "Das System erlaubt den Zugriff auf das Mikrofon nicht").into(),
        cpal::ErrorKind::DeviceNotAvailable => crate::i18n::tr("Microphone not connected", "Mikrofon nicht angeschlossen").into(),
        _ => text,
    }
}

/// Reads a microphone as mono audio. `on_data(None)` = it is gone.
pub fn capture(device: &cpal::Device, on_data: impl FnMut(Option<&[f32]>, u32) + Send + 'static) -> Result<cpal::Stream, String> {
    fn open<T: SizedSample>(device: &cpal::Device, config: cpal::StreamConfig, on_data: impl FnMut(Option<&[f32]>, u32) + Send + 'static) -> Result<cpal::Stream, cpal::Error>
    where
        f32: FromSample<T>,
    {
        let channels = config.channels as usize;
        let rate = config.sample_rate;
        let mut mono = Vec::new();
        let on_data = std::sync::Arc::new(std::sync::Mutex::new(on_data));
        let lost = on_data.clone();
        device.build_input_stream(
            config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                mono.clear();
                // the loudest channel counts, the microphone is not always on input 1
                mono.extend(data.chunks(channels).map(|frame| frame.iter().map(|s| f32::from_sample_(*s)).fold(0.0_f32, |a, b| if b.abs() > a.abs() { b } else { a })));
                on_data.lock().unwrap_or_else(|e| e.into_inner())(Some(&mono), rate);
            },
            move |error| {
                if ends(&error) {
                    lost.lock().unwrap_or_else(|e| e.into_inner())(None, rate);
                }
            },
            None,
        )
    }
    let config = device.default_input_config().map_err(plain)?;
    let stream = match config.sample_format() {
        SampleFormat::F32 => open::<f32>(device, config.config(), on_data),
        SampleFormat::I16 => open::<i16>(device, config.config(), on_data),
        SampleFormat::I32 => open::<i32>(device, config.config(), on_data),
        SampleFormat::U16 => open::<u16>(device, config.config(), on_data),
        other => return Err(format!("{}: {other}", crate::i18n::tr("Unsupported microphone format", "Mikrofonformat wird nicht unterstützt"))),
    }
    .map_err(plain)?;
    stream.play().map_err(plain)?;
    Ok(stream)
}

/// Listens to the user's microphone; the stream runs as long as it is held.
pub fn listen(input: &str, sender: Sender<Message>) -> Result<cpal::Stream, String> {
    let device = crate::filter::microphone(input)?;
    let mut ear = None;
    capture(&device, move |data, rate| {
        let Some(data) = data else {
            let _ = sender.send(None);
            return;
        };
        ear.get_or_insert_with(|| Ear::new(rate)).push(data, |block| {
            let _ = sender.send(Some(block));
        });
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    #[test]
    fn the_limit_is_lower_at_night() {
        let at = |hour, from, to| limit_at(hour, 1.0, 0.3, from, to);
        assert_eq!([21, 22, 0, 6, 7].map(|h| at(h, 22, 7)), [1.0, 0.7, 0.7, 0.7, 1.0]);
        assert_eq!([0, 1, 5].map(|h| at(h, 1, 5)), [1.0, 0.7, 1.0]);
        assert_eq!(at(3, 8, 8), 1.0, "no night at all");
        assert_eq!(limit_at(23, 0.2, 1.0, 22, 7), *LIMITS.start(), "never below what can be set");
    }

    #[test]
    fn it_can_warn_only_at_night() {
        assert_eq!([21, 22, 0, 6, 7].map(|h| is_time(h, true, 22, 7)), [false, true, true, true, false]);
        assert!(is_time(12, false, 22, 7));
        assert!(is_time(12, true, 8, 8), "no night set: rather warn than never");
    }

    /// Voice-like sound: `press` close to 1 = many overtones
    fn voice(hz: f32, amplitude: f32, press: f32) -> impl FnMut(usize) -> f32 {
        move |i| {
            // slight wobble as in real speech
            let t = i as f32 / 48_000.0;
            let phase = TAU * (hz * t + 0.4 * (t * 4.0).sin());
            amplitude * (1..20).map(|k| press.powi(k - 1) * (phase * k as f32).sin()).sum::<f32>()
        }
    }

    fn take(mut sound: impl FnMut(usize) -> f32) -> Vec<f32> {
        (0..2400).map(&mut sound).collect()
    }

    #[test]
    fn a_dropout_does_not_end_the_microphone() {
        use cpal::ErrorKind::*;
        assert!(![Xrun, RealtimeDenied, DeviceChanged].into_iter().any(|kind| ends(&kind.into())));
        assert!([DeviceNotAvailable, StreamInvalidated, PermissionDenied].into_iter().all(|kind| ends(&kind.into())));
    }

    #[test]
    fn measures_pitch() {
        let pitch = analyze(&take(voice(150.0, 0.1, 0.5)), 48_000).pitch.unwrap();
        assert!((pitch - 12.0 * (150.0_f32 / 55.0).log2()).abs() < 0.8, "{pitch}");
        assert!(analyze(&[0.0; 2400], 48_000).pitch.is_none());
    }

    #[test]
    fn sound_does_not_depend_on_the_level() {
        let sound = |amplitude| analyze(&take(voice(150.0, amplitude, 0.6)), 48_000).sound.unwrap();
        let (quiet, close) = (sound(0.01), sound(0.4));
        assert!(quiet.iter().zip(&close).all(|(a, b)| (a - b).abs() < 0.2), "{quiet:?} {close:?}");
    }

    #[test]
    fn detects_clipping() {
        assert!(!analyze(&take(voice(150.0, 0.2, 0.6)), 48_000).clipped);
        let mut loud = voice(150.0, 3.0, 0.6);
        assert!(analyze(&take(|i| loud(i).clamp(-1.0, 1.0)), 48_000).clipped);
    }

    /// Simple randomness, so the tests always run the same way
    struct Noise(u32);
    impl Noise {
        fn next(&mut self) -> f32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (self.0 >> 8) as f32 / (1 << 23) as f32 - 1.0
        }
    }

    /// Runs three seconds of sound through the whole detection; true = counts as talking.
    fn speaks(mut sound: impl FnMut(usize) -> f32) -> bool {
        let (mut detector, mut ear, start) = (Detector::default(), Ear::new(48_000), Instant::now());
        let data: Vec<f32> = (0..144_000).map(|i| sound(i).clamp(-1.0, 1.0)).collect();
        let (mut any, mut time) = (false, 0);
        ear.push(&data, |block| {
            time += 50;
            detector.update(start + Duration::from_millis(time), &block, None, 0.6, false);
            any |= detector.speaking();
        });
        any
    }

    #[test]
    fn noises_are_not_a_voice() {
        for seed in 1..=3 {
            // blowing: strong low noise, muffled to varying degrees, up to clipping
            for (cut, gain) in [(0.003, 25.0), (0.01, 15.0), (0.05, 8.0), (0.2, 3.0)] {
                let (mut noise, mut one, mut two) = (Noise(seed), 0.0, 0.0);
                assert!(
                    !speaks(|_| {
                        one += cut * (noise.next() - one);
                        two += cut * (one - two);
                        two * gain + one * gain * 0.2
                    }),
                    "blowing {cut} {seed}"
                );
            }
            let mut noise = Noise(seed);
            assert!(!speaks(|_| noise.next() * 0.3), "hiss");
            // keyboard: short decaying clicks at 3 kHz, ten times a second
            assert!(
                !speaks(|i| {
                    let t = (i % 4800) as f32 / 48_000.0;
                    (-t * 200.0).exp() * ((t * 3000.0 * TAU).sin() + noise.next()) * 0.8
                }),
                "keyboard"
            );
            for hz in [800.0_f32, 1200.0, 1900.0, 2700.0] {
                assert!(!speaks(|i| 0.2 * (TAU * hz * i as f32 / 48_000.0 + 3.0 * (i as f32 / 9600.0).sin()).sin() + noise.next() * 0.01), "whistling {hz}");
            }
        }
    }

    #[test]
    fn verdict_needs_enough_voice_and_ends_with_it() {
        let start = Instant::now();
        let block = analyze(&take(voice(150.0, 0.1, 0.5)), 48_000);
        let silent = analyze(&[0.0; 2400], 48_000);
        let mut detector = Detector::default();
        let mut at = |i: u64, block: &Block| {
            // limit below zero: any voice counts as too loud
            detector.update(start + Duration::from_millis(i * 50), block, block.sound.as_ref(), -0.5, false);
            (detector.speaking(), detector.loud.is_some())
        };
        assert!((0..5).all(|i| !at(i, &block).0));
        assert_eq!(at(5, &block), (true, true));
        assert!((6..30).any(|i| !at(i, &silent).0));
    }

    #[test]
    fn learning_waits_for_enough_voice_instead_of_watching_the_clock() {
        let voiced = analyze(&take(voice(150.0, 0.1, 0.5)), 48_000);
        let silent = analyze(&[0.0; 2400], 48_000);
        // like a user reported: normal talking, but only every third block is voice
        let mut lesson = Lesson::default();
        let mut blocks = 0;
        while let Learned::Listening(part) = lesson.state(Duration::from_millis(blocks * 50)) {
            assert!((0.0..1.0).contains(&part));
            lesson.push(if blocks % 3 == 0 { &voiced } else { &silent });
            blocks += 1;
        }
        assert!(matches!(lesson.state(Duration::from_secs(9)), Learned::Done(_)));
        assert!((8_500..10_000).contains(&(blocks * 50)), "{} ms", blocks * 50);

        let mut lesson = Lesson::default();
        (0..39).for_each(|_| lesson.push(&voiced));
        assert_eq!(lesson.state(Lesson::PATIENCE), Learned::TooLittle);
        lesson.push(&voiced);
        assert!(matches!(lesson.state(Lesson::PATIENCE), Learned::Done(_)));
    }

    #[test]
    fn the_limit_follows_what_the_user_says() {
        assert_eq!(judged(0.5, 0.8, true), 0.85, "that was fine: no warning up to there");
        assert_eq!(judged(1.0, 0.8, true), 1.0, "already allowed");
        assert!((judged(1.0, 0.6, false) - 0.5).abs() < 1e-6, "that was too loud: warn from there");
        assert_eq!(judged(0.3, 0.6, false), 0.3, "already warned");
        assert_eq!((judged(1.0, 0.0, false), judged(1.0, 2.4, true)), (*LIMITS.start(), *LIMITS.end()));
    }

    #[test]
    fn a_warning_never_begins_below_the_limit() {
        // reported by the user: limit 1.38, bar at 1.05
        assert_eq!(over(1.05, 1.38, false), None);
        assert_eq!(over(1.379, 1.38, false), None);
        assert!(over(1.4, 1.38, false).is_some());
        assert_eq!(over(1.35, 1.38, true), Some(0.0), "just below: still on, but not growing faster");
        assert_eq!(over(1.05, 1.38, true), None, "clearly below: ends at once");
    }

    #[test]
    fn the_warning_ends_in_silence_even_with_the_lowest_limit() {
        let mut detector = Detector { loud: Some(0.5), ..Detector::default() };
        detector.update(Instant::now(), &analyze(&[0.0; 2400], 48_000), None, *LIMITS.start(), false);
        assert_eq!(detector.loud, None);
    }

    #[test]
    fn talking_opens_the_microphone_and_silence_closes_it() {
        let voiced = analyze(&take(voice(150.0, 0.1, 0.5)), 48_000);
        let silent = analyze(&[0.0; 2400], 48_000);
        let (mut gate, start) = (Gate::default(), Instant::now());
        let at = |ms| start + Duration::from_millis(ms);
        gate.push(at(0), &silent);
        assert!(!gate.open(at(0)));
        gate.push(at(50), &voiced);
        assert!(gate.open(at(50)), "open with the first sound");
        (2..20).for_each(|i| gate.push(at(50 * i), &silent));
        assert!(gate.open(at(1_000)), "a short pause");
        assert!(!gate.open(at(1_300)));
        gate.push(at(1_400), &voiced);
        assert!(gate.open(at(1_400)), "and again");
    }

    #[test]
    fn a_quiet_microphone_is_heard_too() {
        assert!(analyze(&take(voice(150.0, 0.001, 0.6)), 48_000).sound.is_some());
    }

    #[test]
    fn grades() {
        assert_eq!([0.0, 0.4, 1.0].map(Grade::new), [Grade::Little, Grade::Much, Grade::Extreme]);
    }
}
