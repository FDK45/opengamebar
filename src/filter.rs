//! Rauschfilter fuers eigene Mikrofon: Mikrofon -> RNNoise -> virtuelles Mikrofon.
//! Nur das Mikrofon laeuft hier durch, nie der Ton von Spielen oder Musik. Alles bleibt auf dem Rechner.
use crate::i18n::tr;
use crate::voice::is_whistle;
use cpal::traits::{DeviceTrait, HostTrait};
use nnnoiseless::DenoiseState;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub const RATE: u32 = 48_000;
const FRAME: usize = DenoiseState::FRAME_SIZE; // 10 ms
/// So viele Bloecke wartet der Ton, damit der Anfang eines Pfiffs noch wegfaellt
const DELAY: usize = 3;

/// Ab dieser Wahrscheinlichkeit gilt ein Block als Stimme
const VOICE: f32 = 0.6;
/// Nachlauf nach dem letzten Wort, 300 ms
const HOLD: usize = 30;
const PAUSE: f32 = 0.03;

/// Nimmt Ton mit beliebiger Abtastrate und liefert gereinigten Ton mit 48 kHz.
pub struct Cleaner {
    model: Box<DenoiseState<'static>>,
    resample: Resampler,
    input: Vec<f32>,
    /// letzte 50 ms fuer die Pfeif-Erkennung
    recent: VecDeque<f32>,
    delayed: VecDeque<[f32; FRAME]>,
    whistling: usize,
    /// Bloecke, die nach der letzten Stimme noch offen bleiben
    open: usize,
    gain: f32,
}

impl Cleaner {
    pub fn new(rate: u32) -> Self {
        Cleaner {
            model: DenoiseState::new(),
            resample: Resampler::new(rate, RATE),
            input: Vec::new(),
            recent: VecDeque::new(),
            delayed: VecDeque::new(),
            whistling: 0,
            open: 0,
            gain: 0.0,
        }
    }

    pub fn push(&mut self, samples: &[f32], mut out: impl FnMut(&[f32])) {
        self.resample.push(samples, &mut self.input);
        while self.input.len() >= FRAME {
            let raw: Vec<f32> = self.input.drain(..FRAME).collect();
            self.recent.extend(&raw);
            while self.recent.len() > 5 * FRAME {
                self.recent.pop_front();
            }
            // das Modell erwartet Werte wie bei 16-Bit-Ton
            let scaled: Vec<f32> = raw.iter().map(|s| s.clamp(-1.0, 1.0) * 32767.0).collect();
            let mut clean = [0.0; FRAME];
            let voice = self.model.process_frame(&mut clean, &scaled);
            self.open = if voice > VOICE { DELAY + HOLD } else { self.open.saturating_sub(1) };
            self.delayed.push_back(clean.map(|s| (s / 32767.0).clamp(-1.0, 1.0)));

            // Pfiffe klingen fuer das Modell aehnlich wie Stimme, deshalb eigene Erkennung
            let (a, b) = self.recent.as_slices();
            let window = [a, b].concat();
            let tail = &window[window.len().saturating_sub(3 * FRAME)..];
            self.whistling = if is_whistle(tail, RATE) { DELAY + 4 } else { self.whistling.saturating_sub(1) };
            if self.delayed.len() > DELAY {
                let mut frame = self.delayed.pop_front().unwrap_or([0.0; FRAME]);
                // in Sprechpausen fast still, aber nicht tot: das klingt natuerlicher
                let target = if self.whistling > 0 {
                    0.0
                } else if self.open > 0 {
                    1.0
                } else {
                    PAUSE
                };
                let (from, step) = (self.gain, (target - self.gain) / FRAME as f32);
                for (i, s) in frame.iter_mut().enumerate() {
                    *s *= from + step * i as f32; // weich, damit nichts knackt
                }
                self.gain = target;
                out(&frame);
            }
        }
    }
}

/// Lineare Umrechnung der Abtastrate; fuer Sprache reicht das.
pub struct Resampler {
    step: f64,
    position: f64,
    last: f32,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        Resampler { step: from as f64 / to as f64, position: 1.0, last: 0.0 }
    }

    pub fn push(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        for &s in samples {
            // position: Abstand des naechsten Ausgabewerts vom vorigen Eingabewert
            while self.position <= 1.0 {
                out.push(self.last + (s - self.last) * self.position as f32);
                self.position += self.step;
            }
            self.position -= 1.0;
            self.last = s;
        }
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub enum Status {
    #[default]
    Off,
    /// Es gibt noch kein virtuelles Mikrofon (nur Windows)
    NeedsCable,
    Running,
    Failed(String),
}

/// Name, unter dem andere Programme das gefilterte Mikrofon sehen
pub const OUTPUT_NAME: &str = if cfg!(target_os = "linux") { "OpenGameBar Microphone" } else { "CABLE Output" };

fn is_virtual(name: &str) -> bool {
    let name = name.to_lowercase();
    ["cable", "voicemeeter", "opengamebar"].iter().any(|v| name.contains(v))
}

/// Das gewuenschte Mikrofon, sonst das Standardgeraet, aber nie das virtuelle: sonst hoert der
/// Filter sich selbst. Manche Installationen machen das Kabel ungefragt zum Standard.
fn pick(names: &[String], default: Option<usize>, wanted: &str) -> Option<usize> {
    let real = |i: &usize| !is_virtual(&names[*i]);
    names.iter().position(|n| n == wanted).filter(real).or(default.filter(real)).or((0..names.len()).find(real))
}

fn name(device: &cpal::Device) -> String {
    device.description().map(|d| d.name().to_string()).unwrap_or_default()
}

/// Echte Mikrofone zur Auswahl
pub fn microphones() -> Vec<String> {
    #[cfg(target_os = "linux")]
    return Vec::new(); // unter Linux gilt das Standardmikrofon des Systems
    #[cfg(not(target_os = "linux"))]
    cpal::default_host().input_devices().map(|d| d.map(|d| name(&d)).filter(|n| !n.is_empty() && !is_virtual(n)).collect()).unwrap_or_default()
}

pub fn microphone(wanted: &str) -> Result<cpal::Device, String> {
    let none = || tr("No microphone found", "Kein Mikrofon gefunden").to_string();
    let host = cpal::default_host();
    let default = host.default_input_device();
    if cfg!(target_os = "linux") {
        return default.ok_or_else(none);
    }
    let mut devices: Vec<_> = host.input_devices().map_err(|e| e.to_string())?.collect();
    let names: Vec<_> = devices.iter().map(name).collect();
    let default = default.map(|d| name(&d)).and_then(|d| names.iter().position(|n| *n == d));
    pick(&names, default, wanted).map(|i| devices.swap_remove(i)).ok_or_else(none)
}

/// Laeuft, solange er gehalten wird.
pub struct Filter {
    lost: Arc<AtomicBool>,
    _parts: io::Parts,
}

impl Filter {
    pub fn start(input: &str) -> Result<Filter, Status> {
        let lost = Arc::new(AtomicBool::new(false));
        Ok(Filter { _parts: io::start(input, lost.clone())?, lost })
    }

    /// Ein Geraet ist weggefallen, der Filter muss neu gestartet werden.
    pub fn lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }
}

/// Verbindet zwei Geraete, deren Uhren nie ganz gleich laufen.
#[cfg_attr(target_os = "linux", allow(dead_code))]
struct Buffer {
    queue: VecDeque<f32>,
    rate: usize,
    ready: bool,
}

#[cfg_attr(target_os = "linux", allow(dead_code))]
impl Buffer {
    fn new(rate: u32) -> Self {
        Buffer { queue: VecDeque::new(), rate: rate as usize, ready: false }
    }

    fn push(&mut self, samples: &[f32]) {
        self.queue.extend(samples);
        // ueber 100 ms Rueckstand: auf 30 ms kuerzen
        if self.queue.len() > self.rate / 10 {
            self.queue.drain(..self.queue.len() - self.rate * 3 / 100);
        }
    }

    fn next(&mut self) -> f32 {
        // nach einer Luecke erst wieder 20 ms sammeln
        self.ready = if self.ready { !self.queue.is_empty() } else { self.queue.len() >= self.rate / 50 };
        if self.ready { self.queue.pop_front().unwrap_or(0.0) } else { 0.0 }
    }
}

/// Windows: ueber ein virtuelles Audiokabel, zum Beispiel VB-CABLE
#[cfg(not(target_os = "linux"))]
mod io {
    use super::*;
    use cpal::traits::StreamTrait;
    use cpal::{FromSample, SampleFormat, SizedSample};
    use std::sync::Mutex;

    pub type Parts = (cpal::Stream, cpal::Stream);

    fn play<T: SizedSample + FromSample<f32>>(
        cable: &cpal::Device,
        config: cpal::StreamConfig,
        buffer: Arc<Mutex<Buffer>>,
        lost: Arc<AtomicBool>,
    ) -> Result<cpal::Stream, cpal::Error> {
        let channels = config.channels as usize;
        cable.build_output_stream(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                let mut buffer = buffer.lock().unwrap_or_else(|e| e.into_inner());
                data.chunks_mut(channels).for_each(|frame| frame.fill(T::from_sample_(buffer.next())));
            },
            move |error| {
                if crate::voice::ends(&error) {
                    lost.store(true, Ordering::Relaxed);
                }
            },
            None,
        )
    }

    pub fn start(input: &str, lost: Arc<AtomicBool>) -> Result<Parts, Status> {
        let failed = |e: String| Status::Failed(e);
        let outputs = cpal::default_host().output_devices().map_err(|e| failed(e.to_string()))?;
        let cable = outputs.into_iter().find(|d| name(d).to_lowercase().contains("cable input")).ok_or(Status::NeedsCable)?;
        let config = cable.default_output_config().map_err(|e| failed(e.to_string()))?;
        let rate = config.sample_rate();
        let buffer = Arc::new(Mutex::new(Buffer::new(rate)));
        let output = match config.sample_format() {
            SampleFormat::F32 => play::<f32>(&cable, config.config(), buffer.clone(), lost.clone()),
            SampleFormat::I16 => play::<i16>(&cable, config.config(), buffer.clone(), lost.clone()),
            SampleFormat::I32 => play::<i32>(&cable, config.config(), buffer.clone(), lost.clone()),
            other => return Err(failed(other.to_string())),
        }
        .map_err(|e| failed(e.to_string()))?;
        output.play().map_err(|e| failed(e.to_string()))?;

        let (mut cleaner, mut resample, mut ready) = (None, Resampler::new(RATE, rate), Vec::new());
        let source = crate::voice::capture(&microphone(input).map_err(failed)?, move |data, rate| {
            let Some(data) = data else { return lost.store(true, Ordering::Relaxed) };
            ready.clear();
            cleaner.get_or_insert_with(|| Cleaner::new(rate)).push(data, |frame| resample.push(frame, &mut ready));
            buffer.lock().unwrap_or_else(|e| e.into_inner()).push(&ready);
        })
        .map_err(failed)?;
        Ok((source, output))
    }
}

/// Linux: PulseAudio und PipeWire koennen selbst ein virtuelles Mikrofon anlegen
#[cfg(target_os = "linux")]
mod io {
    use super::*;
    use std::io::{Read, Write};
    use std::os::unix::fs::OpenOptionsExt;
    use std::process::{Child, Command, Stdio};

    const SOURCE: &str = "opengamebar_mic";

    pub struct Parts {
        recorder: Child,
    }

    impl Drop for Parts {
        fn drop(&mut self) {
            let _ = self.recorder.kill();
            let _ = self.recorder.wait();
            unload();
        }
    }

    fn pactl(arguments: &[&str]) -> Option<String> {
        let out = Command::new("pactl").args(arguments).stderr(Stdio::null()).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    /// Auch Reste eines Absturzes entfernen
    fn unload() {
        for line in pactl(&["list", "short", "modules"]).unwrap_or_default().lines().filter(|l| l.contains(SOURCE)) {
            pactl(&["unload-module", line.split_whitespace().next().unwrap_or_default()]);
        }
    }

    pub fn start(_: &str, lost: Arc<AtomicBool>) -> Result<Parts, Status> {
        let failed = |e: String| Status::Failed(e);
        unload();
        let sources = pactl(&["list", "short", "sources"]).ok_or_else(|| failed(tr("Needs pactl", "Benötigt pactl").into()))?;
        let names: Vec<String> = sources.lines().filter_map(|l| l.split('\t').nth(1)).filter(|n| !n.ends_with(".monitor")).map(String::from).collect();
        let default = pactl(&["get-default-source"]).and_then(|d| names.iter().position(|n| *n == d));
        let source = pick(&names, default, "").ok_or_else(|| failed(tr("No microphone found", "Kein Mikrofon gefunden").into()))?;

        let folder = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).unwrap_or_else(crate::config::folder);
        let pipe = folder.join("opengamebar-mic");
        let _ = std::fs::remove_file(&pipe);
        pactl(&[
            "load-module",
            "module-pipe-source",
            &format!("source_name={SOURCE}"),
            &format!("file={}", pipe.display()),
            "format=float32le",
            "rate=48000",
            "channels=1",
            "source_properties=\"device.description='OpenGameBar Microphone'\"",
        ])
        .ok_or_else(|| failed(tr("The virtual microphone could not be created", "Das virtuelle Mikrofon ließ sich nicht anlegen").into()))?;
        // nicht blockieren: hoert niemand zu, faellt der Ton einfach weg (0o4000 = O_NONBLOCK)
        let mut pipe = std::fs::OpenOptions::new().write(true).custom_flags(0o4000).open(&pipe).map_err(|e| failed(e.to_string()))?;
        let mut recorder = Command::new("parec")
            .args(["--raw", "--format=float32le", "--rate=48000", "--channels=1", "--latency-msec=20", "--client-name=OpenGameBar"])
            .arg(format!("--device={}", names[source]))
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| failed(format!("parec: {e}")))?;
        let mut sound = recorder.stdout.take().expect("stdout ist umgeleitet");
        std::thread::spawn(move || {
            let mut cleaner = Cleaner::new(RATE);
            let mut bytes = [0_u8; FRAME * 4];
            while sound.read_exact(&mut bytes).is_ok() {
                let samples: Vec<f32> = bytes.as_chunks().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
                cleaner.push(&samples, |frame| {
                    let _ = pipe.write(&frame.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>());
                });
            }
            lost.store(true, Ordering::Relaxed);
        });
        Ok(Parts { recorder })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn clean(input: &[f32], rate: u32) -> Vec<f32> {
        let mut out = Vec::new();
        let mut cleaner = Cleaner::new(rate);
        input.chunks(441).for_each(|c| cleaner.push(c, |f| out.extend_from_slice(f)));
        out
    }

    fn db(s: &[f32]) -> f32 {
        10.0 * (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).max(1e-12).log10()
    }

    fn noise(seed: u32) -> impl FnMut() -> f32 {
        let mut state = seed;
        move || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) as f32 / (1 << 23) as f32 - 1.0
        }
    }

    fn sounds() -> Vec<(&'static str, Vec<f32>)> {
        let n = 3 * RATE as usize;
        let t = |i: usize| i as f32 / RATE as f32;
        let (mut a, mut b, mut c, mut d) = (noise(1), noise(2), noise(3), noise(4));
        let mut low = 0.0;
        vec![
            ("fan", (0..n).map(|_| a() * 0.02).collect()),
            (
                "blow",
                (0..n)
                    .map(|_| {
                        low += 0.01 * (b() - low);
                        low * 6.0
                    })
                    .collect(),
            ),
            (
                "keys",
                (0..n)
                    .map(|i| {
                        let t = t(i % 7200);
                        (-t * 200.0).exp() * ((t * 3000.0 * TAU).sin() + c()) * 0.3
                    })
                    .collect(),
            ),
            ("whistle", (0..n).map(|i| 0.2 * (TAU * 1500.0 * t(i) + 30.0 * (t(i) * 5.0).sin()).sin() + d() * 0.01).collect()),
        ]
    }

    #[test]
    fn geraeusche_verschwinden() {
        for (name, sound) in sounds() {
            let out = clean(&sound, RATE);
            // die erste halbe Sekunde lernt das Modell das Geraeusch
            let gain = db(&out[24_000..]) - db(&sound[24_000..]);
            assert!(gain < -25.0, "{name}: {gain:.1} dB");
        }
    }

    /// Mit einer echten Sprachdatei (WAV, 48 kHz, 16 Bit, mono) in OPENGAMEBAR_SPEECH
    #[test]
    fn stimme_bleibt_erhalten() {
        let Ok(path) = std::env::var("OPENGAMEBAR_SPEECH") else { return };
        let data = std::fs::read(path).unwrap();
        let speech: Vec<f32> = data[44..].as_chunks().0.iter().map(|b| i16::from_le_bytes(*b) as f32 / 32768.0).collect();
        let loss = db(&clean(&speech, RATE)) - db(&speech);
        assert!(loss.abs() < 1.0, "{loss:.1} dB");
    }

    #[test]
    fn nimmt_nie_das_eigene_kabel_als_mikrofon() {
        let names = ["CABLE Output (VB-Audio Virtual Cable)", "Headset", "Webcam"].map(String::from);
        assert_eq!(pick(&names, Some(0), ""), Some(1)); // das Kabel hat sich zum Standard gemacht
        assert_eq!(pick(&names, Some(2), ""), Some(2));
        assert_eq!(pick(&names, Some(2), "Headset"), Some(1));
        assert_eq!(pick(&names, Some(2), "abgezogen"), Some(2));
        assert_eq!(pick(&names, Some(2), "CABLE Output (VB-Audio Virtual Cable)"), Some(2));
        assert_eq!(pick(&names[..1], Some(0), ""), None);
    }

    #[test]
    fn puffer_gleicht_verschiedene_uhren_aus() {
        let mut b = Buffer::new(48_000);
        assert_eq!(b.next(), 0.0); // erst sammeln
        b.push(&[0.5; 960]);
        assert_eq!(b.next(), 0.5);
        b.push(&[0.5; 48_000]);
        assert!(b.queue.len() <= 4800, "Verzoegerung waechst nicht");
        while !b.queue.is_empty() {
            b.next();
        }
        b.next();
        b.push(&[0.5; 100]);
        assert_eq!(b.next(), 0.0);
    }

    #[test]
    fn abtastrate_wird_umgerechnet() {
        for rate in [16_000, 44_100, 48_000, 96_000] {
            let input: Vec<f32> = (0..rate).map(|i| (TAU * 440.0 * i as f32 / rate as f32).sin()).collect();
            let mut out = Vec::new();
            let mut r = Resampler::new(rate, RATE);
            input.chunks(333).for_each(|c| r.push(c, &mut out));
            assert!((out.len() as i64 - RATE as i64).abs() <= 3, "{rate}: {}", out.len());
            let crossings = out.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
            assert!((438..=441).contains(&crossings), "{rate}: {crossings}");
        }
    }
}
