//! Noise filter for the user's microphone: microphone -> RNNoise or DPDFNet -> virtual microphone.
//! Only the microphone passes through here, never game or music audio. Everything stays on this computer.
use crate::i18n::tr;
use crate::strong::Strong;
use crate::voice::is_whistle;
use cpal::traits::{DeviceTrait, HostTrait};
use nnnoiseless::DenoiseState;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub const RATE: u32 = 48_000;
const FRAME: usize = DenoiseState::FRAME_SIZE; // 10 ms
/// The audio waits this many blocks so the start of a whistle can still be removed
const DELAY: usize = 3;

/// From this probability on a block counts as voice
const VOICE: f32 = 0.6;
/// Run-on after the last word, 300 ms
const HOLD: usize = 30;
const PAUSE: f32 = 0.03;

/// The model takes steady hiss, such as a fan, for a voice now and then and lets all of it through.
/// How evenly the sound is spread over the frequencies tells them apart: over a quarter of a second,
/// hiss had 0.32 to 0.57 in the measurements, and every one of 667 recordings of voices less than 0.25.
const HISS: f32 = 0.3;
const HISS_BLOCKS: usize = 25;
/// So many blocks are enough where there was hiss a moment ago
const HISS_AGAIN: usize = 8;
/// A single block with a voice in it, even over the hiss
const NOT_HISS: f32 = 0.2;
/// So much complete silence within a block, 1 ms, is a dropout: a real microphone always has some noise
const DROPOUT: usize = 48;

/// Takes audio at any sample rate and returns cleaned audio at 48 kHz.
pub struct Cleaner {
    model: Box<DenoiseState<'static>>,
    /// Cleans instead of `model`
    strong: Option<Strong>,
    resample: Resampler,
    input: Vec<f32>,
    /// last 50 ms for whistle detection
    recent: VecDeque<f32>,
    delayed: VecDeque<[f32; FRAME]>,
    whistling: usize,
    /// Blocks that stay open after the last voice
    open: usize,
    /// what the model made of the last 30 ms
    cleaned: VecDeque<f32>,
    /// flatness of the last blocks that the model took for a voice
    flat: VecDeque<f32>,
    hiss: bool,
    since_hiss: usize,
    /// Blocks for which the last dropout still disturbs the spectrum
    dropout: usize,
    fft: Arc<dyn realfft::RealToComplex<f32>>,
    gain: f32,
}

impl Cleaner {
    pub fn new(rate: u32) -> Self {
        Cleaner::with(rate, None)
    }

    pub fn with(rate: u32, strong: Option<Strong>) -> Self {
        Cleaner {
            model: DenoiseState::new(),
            strong,
            resample: Resampler::new(rate, RATE),
            input: Vec::new(),
            recent: VecDeque::new(),
            delayed: VecDeque::new(),
            whistling: 0,
            open: 0,
            cleaned: VecDeque::from([0.0; 3 * FRAME]),
            flat: VecDeque::new(),
            hiss: false,
            since_hiss: HISS_BLOCKS,
            dropout: 0,
            fft: realfft::RealFftPlanner::new().plan_fft_forward(3 * FRAME),
            gain: 0.0,
        }
    }

    /// Is it really a voice what the model lets through, or only hiss?
    fn is_hiss(&mut self) -> bool {
        let flat = self.flatness();
        self.flat.push_back(flat);
        if self.flat.len() > HISS_BLOCKS {
            self.flat.pop_front();
        }
        if self.hiss {
            // a dropout is no sign of a voice
            self.hiss = flat > NOT_HISS || self.dropout > 0;
            self.since_hiss = 0;
        } else {
            self.since_hiss += 1;
            let needed = if self.since_hiss <= HISS_BLOCKS { HISS_AGAIN } else { HISS_BLOCKS };
            let last = self.flat.iter().rev().take(needed);
            self.hiss = self.flat.len() >= needed && self.since_hiss >= HISS_AGAIN && last.sum::<f32>() / needed as f32 > HISS;
        }
        self.hiss
    }

    /// Geometric by arithmetic mean of the spectrum from 100 to 8000 Hz: 0 for a tone, high for noise
    fn flatness(&self) -> f32 {
        let size = self.cleaned.len();
        let window = |i: usize| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / size as f32).cos();
        let mut input: Vec<f32> = self.cleaned.iter().enumerate().map(|(i, s)| s * window(i)).collect();
        let mut spectrum = self.fft.make_output_vec();
        if self.fft.process(&mut input, &mut spectrum).is_err() {
            return 0.0;
        }
        let bin = |hz: usize| hz * size / RATE as usize;
        let power: Vec<f32> = spectrum[bin(100)..bin(8000)].iter().map(|c| c.norm_sqr() + 1e-9).collect();
        let count = power.len() as f32;
        (power.iter().map(|p| p.ln()).sum::<f32>() / count).exp() / (power.iter().sum::<f32>() / count)
    }

    pub fn push(&mut self, samples: &[f32], mut out: impl FnMut(&[f32])) {
        self.resample.push(samples, &mut self.input);
        while self.input.len() >= FRAME {
            let raw: Vec<f32> = self.input.drain(..FRAME).collect();
            self.recent.extend(&raw);
            while self.recent.len() > 5 * FRAME {
                self.recent.pop_front();
            }
            if let Some(strong) = &mut self.strong {
                // comes later than it takes to notice a whistle, and needs no help in pauses
                let clean = strong.clean(&std::array::from_fn(|i| raw[i].clamp(-1.0, 1.0)));
                let whistling = self.whistles();
                out(&self.fade(clean, if whistling { 0.0 } else { 1.0 }));
                continue;
            }
            let silent = raw.chunk_by(|a, b| *a == 0.0 && *b == 0.0).map(<[f32]>::len).max().unwrap_or(0);
            self.dropout = if silent > DROPOUT { 2 * DELAY } else { self.dropout.saturating_sub(1) };
            // the model expects values like 16-bit audio
            let scaled: Vec<f32> = raw.iter().map(|s| s.clamp(-1.0, 1.0) * 32767.0).collect();
            let mut clean = [0.0; FRAME];
            let voice = self.model.process_frame(&mut clean, &scaled);
            let clean = clean.map(|s| (s / 32767.0).clamp(-1.0, 1.0));
            self.cleaned.drain(..FRAME);
            self.cleaned.extend(clean);
            self.open = if voice <= VOICE {
                self.open.saturating_sub(1)
            } else if self.is_hiss() {
                0
            } else {
                DELAY + HOLD
            };
            self.delayed.push_back(clean);

            let whistling = self.whistles();
            if self.delayed.len() > DELAY {
                let frame = self.delayed.pop_front().unwrap_or([0.0; FRAME]);
                // almost silent in pauses, but not dead: that sounds more natural
                let target = if whistling {
                    0.0
                } else if self.open > 0 {
                    1.0
                } else {
                    PAUSE
                };
                out(&self.fade(frame, target));
            }
        }
    }

    /// To the models, whistles sound similar to voice, hence a separate detection
    fn whistles(&mut self) -> bool {
        let (a, b) = self.recent.as_slices();
        let window = [a, b].concat();
        let tail = &window[window.len().saturating_sub(3 * FRAME)..];
        self.whistling = if is_whistle(tail, RATE) { DELAY + 4 } else { self.whistling.saturating_sub(1) };
        self.whistling > 0
    }

    /// Changes the volume smoothly, so nothing clicks
    fn fade(&mut self, mut frame: [f32; FRAME], target: f32) -> [f32; FRAME] {
        let (from, step) = (self.gain, (target - self.gain) / FRAME as f32);
        frame.iter_mut().enumerate().for_each(|(i, s)| *s *= from + step * i as f32);
        self.gain = target;
        frame
    }
}

/// Linear sample rate conversion; good enough for speech.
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
            // position: distance of the next output value from the previous input value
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
    /// There is no virtual microphone yet (Windows only)
    NeedsCable,
    Running,
    Failed(String),
}

/// Name under which other programs see the filtered microphone. On Windows the driver's own name follows.
pub const OUTPUT_NAME: &str = "OpenGameBar Microphone";
/// The same for PulseAudio and PipeWire
pub const SOURCE: &str = "opengamebar_mic";

fn is_virtual(name: &str) -> bool {
    let name = name.to_lowercase();
    ["cable", "voicemeeter", "opengamebar"].iter().any(|v| name.contains(v))
}

/// One end of the virtual cable. Depending on version and language it is called "CABLE Input",
/// "Speakers (VB-Audio Virtual Cable)" or what OpenGameBar has named it. The second pair with
/// 16 channels is not the one.
pub fn is_cable(name: &str) -> bool {
    let name = name.to_lowercase();
    let ours = ["vb-audio virtual cable", "cable input", "cable output"].iter().any(|v| name.contains(v)) || cfg!(windows) && name.starts_with("opengamebar");
    ours && !name.contains("16 ch") && !name.contains("16ch")
}

/// The microphone that voice chats and games have to choose, by its full name. None: not set up yet
pub fn virtual_microphone() -> Option<String> {
    if cfg!(target_os = "linux") {
        return Some(OUTPUT_NAME.into()); // appears with the filter
    }
    cpal::default_host().input_devices().ok()?.map(|d| name(&d)).find(|n| is_cable(n))
}

/// Has the virtual device become the one that plays all sound? Then nothing can be heard.
pub fn swallows_sound(output: &str) -> bool {
    cfg!(windows) && is_virtual(output) && !output.to_lowercase().contains("voicemeeter")
}

/// The wanted microphone, else the default device, but never the virtual one: otherwise the
/// filter hears itself. Some installations make the cable the default unasked.
fn pick(names: &[String], default: Option<usize>, wanted: &str) -> Option<usize> {
    let real = |i: &usize| !is_virtual(&names[*i]);
    names.iter().position(|n| n == wanted).filter(real).or(default.filter(real)).or((0..names.len()).find(real))
}

fn name(device: &cpal::Device) -> String {
    device.description().map(|d| d.name().to_string()).unwrap_or_default()
}

/// Name of the device that plays the sound of all programs. None: not known on this system
pub fn output() -> Option<String> {
    #[cfg(target_os = "linux")]
    return crate::platform::default_device(true);
    #[cfg(not(target_os = "linux"))]
    cpal::default_host().default_output_device().map(|d| name(&d)).filter(|n| !n.is_empty())
}

/// The microphone that is really used right now. None: unknown, or it is the virtual one
pub fn input(wanted: &str) -> Option<String> {
    #[cfg(target_os = "linux")]
    return crate::platform::default_device(false).filter(|_| wanted.is_empty());
    #[cfg(not(target_os = "linux"))]
    {
        let device = if wanted.is_empty() { cpal::default_host().default_input_device() } else { microphone(wanted).ok() };
        device.map(|d| name(&d)).filter(|n| !n.is_empty() && !is_virtual(n))
    }
}

/// Real microphones to choose from
pub fn microphones() -> Vec<String> {
    #[cfg(target_os = "linux")]
    return Vec::new(); // on Linux the system's default microphone is used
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

/// The user's own voice for a recording: this microphone, or what the running filter makes of it
#[derive(Clone, Debug, PartialEq)]
pub struct Voice {
    pub microphone: String,
    pub cleaned: bool,
}

pub fn device_of(voice: &Voice) -> Result<cpal::Device, String> {
    let clean = || cpal::default_host().input_devices().ok()?.find(|d| is_cable(&name(d)));
    voice.cleaned.then(clean).flatten().map_or_else(|| microphone(&voice.microphone), Ok)
}

/// Runs as long as it is held.
pub struct Filter {
    /// The strong level was wanted, but this computer is too slow for it
    pub too_slow: bool,
    lost: Arc<AtomicBool>,
    _parts: io::Parts,
}

impl Filter {
    pub fn start(input: &str, strong: bool) -> Result<Filter, Status> {
        let lost = Arc::new(AtomicBool::new(false));
        let model = if strong { Some(Strong::new().map_err(Status::Failed)?) } else { None };
        let model = model.and_then(|mut m| m.is_fast_enough().then_some(m));
        Ok(Filter { too_slow: strong && model.is_none(), _parts: io::start(input, model, lost.clone())?, lost })
    }

    /// A device is gone, the filter has to be restarted.
    pub fn lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }
}

/// Connects two devices whose clocks never run exactly alike.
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
        // more than 100 ms behind: cut down to 30 ms
        if self.queue.len() > self.rate / 10 {
            self.queue.drain(..self.queue.len() - self.rate * 3 / 100);
        }
    }

    fn next(&mut self) -> f32 {
        // after a gap, collect 20 ms again first
        self.ready = if self.ready { !self.queue.is_empty() } else { self.queue.len() >= self.rate / 50 };
        if self.ready { self.queue.pop_front().unwrap_or(0.0) } else { 0.0 }
    }
}

/// Windows: through a virtual audio cable, for example VB-CABLE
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

    pub fn start(input: &str, mut strong: Option<Strong>, lost: Arc<AtomicBool>) -> Result<Parts, Status> {
        let failed = |e: String| Status::Failed(e);
        let outputs = cpal::default_host().output_devices().map_err(|e| failed(e.to_string()))?;
        let cable = outputs.into_iter().find(|d| is_cable(&name(d))).ok_or(Status::NeedsCable)?;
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
            cleaner.get_or_insert_with(|| Cleaner::with(rate, strong.take())).push(data, |frame| resample.push(frame, &mut ready));
            buffer.lock().unwrap_or_else(|e| e.into_inner()).push(&ready);
        })
        .map_err(failed)?;
        Ok((source, output))
    }
}

/// Linux: PulseAudio and PipeWire can create a virtual microphone themselves
#[cfg(target_os = "linux")]
mod io {
    use super::*;
    use std::io::{Read, Write};
    use std::os::unix::fs::OpenOptionsExt;
    use std::process::{Child, Command, Stdio};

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

    /// Also remove leftovers of a crash
    fn unload() {
        for line in pactl(&["list", "short", "modules"]).unwrap_or_default().lines().filter(|l| l.contains(SOURCE)) {
            pactl(&["unload-module", line.split_whitespace().next().unwrap_or_default()]);
        }
    }

    pub fn start(_: &str, strong: Option<Strong>, lost: Arc<AtomicBool>) -> Result<Parts, Status> {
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
        // do not block: if nobody is listening, the audio is just dropped (0o4000 = O_NONBLOCK)
        let mut pipe = std::fs::OpenOptions::new().write(true).custom_flags(0o4000).open(&pipe).map_err(|e| failed(e.to_string()))?;
        let mut recorder = Command::new("parec")
            .args(["--raw", "--format=float32le", "--rate=48000", "--channels=1", "--latency-msec=20", "--client-name=OpenGameBar"])
            .arg(format!("--device={}", names[source]))
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| failed(format!("parec: {e}")))?;
        let mut sound = recorder.stdout.take().expect("stdout is piped");
        std::thread::spawn(move || {
            let mut cleaner = Cleaner::with(RATE, strong);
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

    /// The model alone takes most of these for a voice and leaves them as they are
    #[test]
    fn a_steady_hiss_is_never_let_through_for_long() {
        for seed in 1..=12 {
            let (mut white, mut a, mut b, mut c) = (noise(seed * 7919), 0.0, 0.0, 0.0);
            // pink noise, which is close to a fan: Paul Kellet's filter
            let mut pink = || {
                let w = white();
                a = 0.99765 * a + w * 0.0990460;
                b = 0.963 * b + w * 0.2965164;
                c = 0.57 * c + w * 1.0526913;
                0.03 * (a + b + c + w * 0.1848)
            };
            let sound: Vec<f32> = (0..4 * RATE).map(|_| pink()).collect();
            // on a busy computer 10 ms are missing now and then
            let mut torn = sound.clone();
            torn.chunks_mut(RATE as usize / 3).for_each(|part| part[5000..5480].fill(0.0));
            let start = 2 * RATE as usize;
            for (name, sound) in [("whole", sound), ("torn", torn)] {
                let gain = db(&clean(&sound, RATE)[start..]) - db(&sound[start..]);
                assert!(gain < -15.0, "{name}, seed {seed}: {gain:.1} dB");
            }
        }
    }

    #[test]
    fn a_voice_is_heard_again_right_after_the_hiss() {
        let mut white = noise(5);
        let mut cleaner = Cleaner::new(RATE);
        (0..HISS_BLOCKS).for_each(|_| {
            cleaner.cleaned = (0..3 * FRAME).map(|_| white() * 0.05).collect();
            cleaner.is_hiss();
        });
        assert!(cleaner.hiss);
        cleaner.cleaned = (0..3 * FRAME).map(|i| (1..9).map(|n| (TAU * 150.0 * n as f32 * i as f32 / RATE as f32).sin() / n as f32).sum::<f32>() * 0.1 + white() * 0.01).collect();
        assert!(!cleaner.is_hiss());
    }

    #[test]
    fn noises_disappear() {
        for (name, sound) in sounds() {
            let out = clean(&sound, RATE);
            // during the first half second the model learns the noise
            let gain = db(&out[24_000..]) - db(&sound[24_000..]);
            assert!(gain < -25.0, "{name}: {gain:.1} dB");
        }
    }

    /// With a real speech file (WAV, 48 kHz, 16 bit, mono) in OPENGAMEBAR_SPEECH
    #[test]
    fn voice_is_preserved() {
        let Ok(path) = std::env::var("OPENGAMEBAR_SPEECH") else { return };
        let data = std::fs::read(path).unwrap();
        let speech: Vec<f32> = data[44..].as_chunks().0.iter().map(|b| i16::from_le_bytes(*b) as f32 / 32768.0).collect();
        let loss = db(&clean(&speech, RATE)) - db(&speech);
        assert!(loss.abs() < 1.0, "{loss:.1} dB");
    }

    #[test]
    fn never_picks_its_own_cable_as_microphone() {
        let names = ["CABLE Output (VB-Audio Virtual Cable)", "Headset", "Webcam"].map(String::from);
        assert_eq!(pick(&names, Some(0), ""), Some(1)); // the cable has made itself the default
        assert_eq!(pick(&names, Some(2), ""), Some(2));
        assert_eq!(pick(&names, Some(2), "Headset"), Some(1));
        assert_eq!(pick(&names, Some(2), "unplugged"), Some(2));
        assert_eq!(pick(&names, Some(2), "CABLE Output (VB-Audio Virtual Cable)"), Some(2));
        assert_eq!(pick(&names[..1], Some(0), ""), None);
    }

    #[test]
    fn knows_the_cable_by_all_its_names() {
        for name in [
            "CABLE Input (VB-Audio Virtual Cable)",
            "Speakers (VB-Audio Virtual Cable)",
            "Lautsprecher (VB-Audio Virtual Cable)",
            "OpenGameBar Microphone (VB-Audio Virtual Cable)",
        ] {
            assert!(is_cable(name) && is_virtual(name), "{name}");
        }
        for name in ["CABLE In 16 Ch (VB-Audio Virtual Cable)", "Headset", "VoiceMeeter Input (VB-Audio VoiceMeeter VAIO)", "Cable Matters USB Audio"] {
            assert!(!is_cable(name), "{name}");
        }
        assert_eq!(swallows_sound("Speakers (VB-Audio Virtual Cable)"), cfg!(windows));
        assert!(!swallows_sound("Speakers (Realtek Audio)"));
    }

    #[test]
    fn buffer_compensates_for_different_clocks() {
        let mut b = Buffer::new(48_000);
        assert_eq!(b.next(), 0.0); // collect first
        b.push(&[0.5; 960]);
        assert_eq!(b.next(), 0.5);
        b.push(&[0.5; 48_000]);
        assert!(b.queue.len() <= 4800, "the delay does not grow");
        while !b.queue.is_empty() {
            b.next();
        }
        b.next();
        b.push(&[0.5; 100]);
        assert_eq!(b.next(), 0.0);
    }

    #[test]
    fn sample_rate_is_converted() {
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
