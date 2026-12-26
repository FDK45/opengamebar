//! Hoert auf das Mikrofon und erkennt, ob jemand spricht und ob er zu laut ist.
//!
//! Erst entfernt der Rauschfilter alles, was keine Stimme ist, dann beurteilt `effort` den Klang.
//! Der Pegel spielt fuer das Urteil keine Rolle. Es wird nichts gespeichert oder verschickt.
use crate::effort::{self, Sound};
use crate::filter::{Cleaner, RATE};
use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::collections::VecDeque;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

/// None = das Mikrofon ist weggefallen
pub type Message = Option<Block>;

#[derive(Clone, Copy, Debug)]
pub struct Block {
    pub db: f32,
    /// Stimmhoehe in Halbtoenen ueber 55 Hz; Geraeusche haben keine
    pub pitch: Option<f32>,
    /// Klang der Stimme ohne Pegel, fuer `effort`
    pub sound: Option<Sound>,
    /// reiner hoher Ton, also Pfeifen
    pub whistle: bool,
    /// Das Mikrofon war uebersteuert: Verzerrung klingt scharf, ohne dass jemand ruft
    pub clipped: bool,
}

pub fn analyze(samples: &[f32], rate: u32) -> Block {
    let db = decibel(samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32);
    let whistle = db > -50.0 && is_whistle(samples, rate);
    // nach dem Rauschfilter ist Stille fast still, leise Mikrofone zaehlen deshalb auch
    let pitch = (db > -65.0 && !whistle).then(|| pitch(samples, rate)).flatten().map(|hz| 12.0 * (hz / 55.0).log2());
    let sound = pitch.map(|p| effort::sound(samples, rate, p));
    Block { db, pitch, sound, whistle, clipped: is_clipped(samples) }
}

/// Beim Uebersteuern bleiben mehrere Werte hintereinander am Anschlag stehen.
fn is_clipped(samples: &[f32]) -> bool {
    let peak = samples.iter().fold(0.0_f32, |a, s| a.max(s.abs()));
    let flat = samples.windows(3).filter(|w| w.iter().all(|s| s.abs() > peak * 0.995)).count();
    peak > 0.5 && flat * 100 > samples.len()
}

/// Was die Erkennung hoert: Rauschfilter zuerst, damit Staubsauger, Pfeifen und Tippen gar nicht
/// erst wie eine Stimme aussehen koennen. Danach Bloecke von 50 ms.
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
            // das Uebersteuern steckt im Original; ein Block Nachlauf gleicht die Verzoegerung aus
            let now = is_clipped(&self.raw);
            self.raw.clear();
            let block: Vec<f32> = self.clean.drain(..SIZE).collect();
            on_block(Block { clipped: now || self.clipped, ..analyze(&block, RATE) });
            self.clipped = now;
        }
    }
}

/// Fasst auf etwa 12 kHz zusammen und entfernt zweimal alles unterhalb von `cut` Hz.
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

/// Pfeifen ist fast ein reiner Sinus: Jeder Messwert folgt dann aus den beiden davor.
/// Eine Stimme hat Obertoene, Rauschen ist gar nicht vorhersagbar.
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
    // Breite des Tons: beim Sinus fast null, bei Stimme und Rauschen gross
    let width = ((power - c * cross) / middle).max(0.0).sqrt() / (2.0 * angle.sin());
    let hz = angle * rate / std::f32::consts::TAU;
    width < 0.13 && (650.0..4500.0).contains(&hz)
}

fn decibel(power: f32) -> f32 {
    10.0 * power.max(1e-10).log10()
}

/// Stimmhoehe zwischen 70 und 500 Hz, oder None bei Geraeuschen.
///
/// Pusten ins Mikrofon ist tiefes Rauschen: Es ist sich selbst ueber kurze Zeit auch aehnlich,
/// aber ohne den Einbruch zwischen zwei Schwingungen. Den verlangen wir deshalb.
fn pitch(samples: &[f32], rate: u32) -> Option<f32> {
    // Wind und Griffgeraeusche liegen vor allem unter 100 Hz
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
    // erste gute Spitze nehmen, sonst landet man eine Oktave zu tief
    let mut index = start + scores[start..].iter().position(|s| *s >= best * 0.9)?;
    while index + 1 < scores.len() && scores[index + 1] > scores[index] {
        index += 1;
    }
    // am Rand ist es keine echte Spitze
    (index > start && index + 1 < scores.len()).then(|| rate / (first + index) as f32)
}

/// Lernt die normale Stimme. Gezaehlt wird, was als Stimme ankommt, nicht die Zeit auf der Uhr:
/// Wer Pausen macht oder ein leises Mikrofon hat, braucht nur etwas laenger.
#[derive(Default)]
pub struct Lesson {
    sounds: Vec<Sound>,
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Learned {
    /// Anteil der noetigen Stimme
    Listening(f32),
    Done(Sound),
    TooLittle,
}

impl Lesson {
    /// drei Sekunden Stimme in Bloecken von 50 ms
    const WANTED: usize = 60;
    /// reicht zur Not, wenn die Zeit um ist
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

/// Oeffnet das Mikrofon beim Sprechen. Es zaehlt schon der erste Block, in dem nach dem Rauschfilter
/// eine Stimme zu hoeren ist, sonst fehlte der Wortanfang.
#[derive(Default)]
pub struct Gate(Option<Instant>);

impl Gate {
    /// Sprechpausen zwischen zwei Saetzen schliessen nicht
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

/// Wie weit jemand ueber seiner Grenze liegt
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Grade {
    Little,
    Much,
    Extreme,
}

/// Wo die Grenze liegen darf: knapp ueber der normalen Stimme bis kurz vor dem lautesten Schreien
pub const LIMITS: std::ops::RangeInclusive<f32> = 0.1..=1.8;

/// Der Nutzer sagt, wie er seinen lautesten Moment `peak` eben fand; danach passt die Grenze dazu.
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

/// Abstand ueber der Grenze. Die Warnung beginnt nie darunter; laeuft sie schon, muss man etwas
/// leiser werden als die Grenze, sonst flackert sie. Auch bei der kleinsten Grenze endet sie bei 0.
fn over(score: f32, limit: f32, warned: bool) -> Option<f32> {
    let end = if warned { limit - (limit * 0.4).min(0.08) } else { limit };
    (score > end).then_some((score - limit).max(0.0))
}

/// Urteilt ueber die letzten Sekunden Stimme und entscheidet mit etwas Traegheit.
#[derive(Default)]
pub struct Detector {
    recent: VecDeque<(Instant, Block)>,
    /// 0 = normale Stimme, 1 = laut, 2 = sehr laut
    pub score: f32,
    /// Abstand ueber der Grenze, solange es zu laut ist
    pub loud: Option<f32>,
}

impl Detector {
    /// Genug Stimme, deren Hoehe ruhig verlaeuft. Bei Geraeuschen springt sie wild umher.
    pub fn speaking(&self) -> bool {
        let Some((last, _)) = self.recent.back() else { return false };
        let pitches: Vec<f32> = self.recent.iter().filter(|(t, _)| last.duration_since(*t) <= Duration::from_millis(900)).filter_map(|(_, b)| b.pitch).collect();
        let steady = pitches.windows(2).filter(|w| (w[0] - w[1]).abs() < 3.0).count();
        pitches.len() >= 6 && steady * 3 >= pitches.len() * 2 - 2
    }

    pub fn update(&mut self, now: Instant, block: &Block, normal: Option<&Sound>, limit: f32) {
        self.recent.push_back((now, *block));
        while self.recent.front().is_some_and(|(t, _)| now.duration_since(*t) > Duration::from_millis(1500)) {
            self.recent.pop_front();
        }
        // einzelne laute Silben (weniger als 6 Bloecke = 0,3 s) loesen nichts aus
        self.score = match normal {
            Some(normal) if self.speaking() => {
                let mut voiced: Vec<Block> = self.recent.iter().map(|(_, b)| *b).filter(|b| b.sound.is_some()).collect();
                voiced.drain(..voiced.len().saturating_sub(effort::WINDOW));
                effort::estimate(normal, &voiced).unwrap_or(0.0).max(0.0)
            }
            _ => 0.0,
        };
        self.loud = over(self.score, limit, self.loud.is_some());
    }
}

/// Ist der Ton nach dieser Meldung wirklich weg? Aussetzer meldet manches Mikrofon schon beim Oeffnen,
/// danach laeuft es weiter.
pub fn ends(error: &cpal::Error) -> bool {
    use cpal::ErrorKind::*;
    !matches!(error.kind(), Xrun | RealtimeDenied | DeviceChanged)
}

/// Liest ein Mikrofon als Mono-Ton. `on_data(None)` = es ist weggefallen.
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
                // der lauteste Kanal zaehlt, das Mikrofon haengt nicht immer an Eingang 1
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
    let config = device.default_input_config().map_err(|e| e.to_string())?;
    let stream = match config.sample_format() {
        SampleFormat::F32 => open::<f32>(device, config.config(), on_data),
        SampleFormat::I16 => open::<i16>(device, config.config(), on_data),
        SampleFormat::I32 => open::<i32>(device, config.config(), on_data),
        SampleFormat::U16 => open::<u16>(device, config.config(), on_data),
        other => return Err(format!("{}: {other}", crate::i18n::tr("Unsupported microphone format", "Mikrofonformat wird nicht unterstützt"))),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

/// Hoert auf das Mikrofon des Nutzers; der Stream laeuft, solange er gehalten wird.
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

    /// Stimmaehnlicher Klang: `press` nahe 1 = viele Obertoene
    fn voice(hz: f32, amplitude: f32, press: f32) -> impl FnMut(usize) -> f32 {
        move |i| {
            // leichtes Schwanken wie bei echter Sprache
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
    fn misst_stimmhoehe() {
        let pitch = analyze(&take(voice(150.0, 0.1, 0.5)), 48_000).pitch.unwrap();
        assert!((pitch - 12.0 * (150.0_f32 / 55.0).log2()).abs() < 0.8, "{pitch}");
        assert!(analyze(&[0.0; 2400], 48_000).pitch.is_none());
    }

    #[test]
    fn klang_haengt_nicht_vom_pegel_ab() {
        let sound = |amplitude| analyze(&take(voice(150.0, amplitude, 0.6)), 48_000).sound.unwrap();
        let (quiet, close) = (sound(0.01), sound(0.4));
        assert!(quiet.iter().zip(&close).all(|(a, b)| (a - b).abs() < 0.2), "{quiet:?} {close:?}");
    }

    #[test]
    fn erkennt_uebersteuern() {
        assert!(!analyze(&take(voice(150.0, 0.2, 0.6)), 48_000).clipped);
        let mut loud = voice(150.0, 3.0, 0.6);
        assert!(analyze(&take(|i| loud(i).clamp(-1.0, 1.0)), 48_000).clipped);
    }

    /// Einfacher Zufall, damit die Tests immer gleich laufen
    struct Noise(u32);
    impl Noise {
        fn next(&mut self) -> f32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (self.0 >> 8) as f32 / (1 << 23) as f32 - 1.0
        }
    }

    /// Laesst drei Sekunden Klang durch die ganze Erkennung laufen; true = gilt als Sprechen.
    fn speaks(mut sound: impl FnMut(usize) -> f32) -> bool {
        let (mut detector, mut ear, start) = (Detector::default(), Ear::new(48_000), Instant::now());
        let data: Vec<f32> = (0..144_000).map(|i| sound(i).clamp(-1.0, 1.0)).collect();
        let (mut any, mut time) = (false, 0);
        ear.push(&data, |block| {
            time += 50;
            detector.update(start + Duration::from_millis(time), &block, None, 0.6);
            any |= detector.speaking();
        });
        any
    }

    #[test]
    fn stoergeraeusche_sind_keine_stimme() {
        for seed in 1..=3 {
            // Pusten: starkes tiefes Rauschen, verschieden dumpf, bis zur Uebersteuerung
            for (cut, gain) in [(0.003, 25.0), (0.01, 15.0), (0.05, 8.0), (0.2, 3.0)] {
                let (mut noise, mut one, mut two) = (Noise(seed), 0.0, 0.0);
                assert!(
                    !speaks(|_| {
                        one += cut * (noise.next() - one);
                        two += cut * (one - two);
                        two * gain + one * gain * 0.2
                    }),
                    "Pusten {cut} {seed}"
                );
            }
            let mut noise = Noise(seed);
            assert!(!speaks(|_| noise.next() * 0.3), "Rauschen");
            // Tastatur: kurze abklingende Klicks mit 3 kHz, zehnmal je Sekunde
            assert!(
                !speaks(|i| {
                    let t = (i % 4800) as f32 / 48_000.0;
                    (-t * 200.0).exp() * ((t * 3000.0 * TAU).sin() + noise.next()) * 0.8
                }),
                "Tastatur"
            );
            for hz in [800.0_f32, 1200.0, 1900.0, 2700.0] {
                assert!(!speaks(|i| 0.2 * (TAU * hz * i as f32 / 48_000.0 + 3.0 * (i as f32 / 9600.0).sin()).sin() + noise.next() * 0.01), "Pfeifen {hz}");
            }
        }
    }

    #[test]
    fn urteil_braucht_genug_stimme_und_endet_mit_ihr() {
        let start = Instant::now();
        let block = analyze(&take(voice(150.0, 0.1, 0.5)), 48_000);
        let silent = analyze(&[0.0; 2400], 48_000);
        let mut detector = Detector::default();
        let mut at = |i: u64, block: &Block| {
            // Grenze unter null: jede Stimme gilt als zu laut
            detector.update(start + Duration::from_millis(i * 50), block, block.sound.as_ref(), -0.5);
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
        // vom Nutzer gemeldet: Grenze 1,38, Balken bei 1,05
        assert_eq!(over(1.05, 1.38, false), None);
        assert_eq!(over(1.379, 1.38, false), None);
        assert!(over(1.4, 1.38, false).is_some());
        assert_eq!(over(1.35, 1.38, true), Some(0.0), "just below: still on, but not growing faster");
        assert_eq!(over(1.05, 1.38, true), None, "clearly below: ends at once");
    }

    #[test]
    fn the_warning_ends_in_silence_even_with_the_lowest_limit() {
        let mut detector = Detector { loud: Some(0.5), ..Detector::default() };
        detector.update(Instant::now(), &analyze(&[0.0; 2400], 48_000), None, *LIMITS.start());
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
    fn stufen() {
        assert_eq!([0.0, 0.4, 1.0].map(Grade::new), [Grade::Little, Grade::Much, Grade::Extreme]);
    }
}
