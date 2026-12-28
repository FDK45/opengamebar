//! Screen recording as MP4 with sound, via the Windows capture interface.
//! The graphics card's encoder is used if there is one.
use super::windows::{capture_monitor, file_name, init_thread, target_folder};
use crate::filter::Voice;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Graphics::Capture::*;
use windows::Graphics::DirectX::Direct3D11::{IDirect3DDevice, IDirect3DSurface};
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Media::Core::*;
use windows::Media::MediaProperties::*;
use windows::Media::Transcoding::MediaTranscoder;
use windows::Storage::Streams::DataWriter;
use windows::Storage::{CreationCollisionOption, FileAccessMode, StorageFolder};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGISurface};
use windows::Win32::System::WinRT::Direct3D11::*;
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::core::{HSTRING, Interface, Result};

const FPS: u64 = 60;
const AUDIO_CHUNK_MS: u64 = 20;
/// how long audio may be in flight before silence is inserted
const AUDIO_DELAY_MS: u64 = 120;

/// Whether anything but silence has arrived so far
#[derive(Clone, Default)]
struct Heard {
    game: Arc<AtomicBool>,
    voice: Arc<AtomicBool>,
    /// The microphone could be opened
    open: Arc<AtomicBool>,
}

fn notice(flag: &AtomicBool, samples: &[f32], quiet: f32) {
    if !flag.load(Ordering::Relaxed) && samples.iter().any(|s| s.abs() > quiet) {
        flag.store(true, Ordering::Relaxed);
    }
}

pub struct Recorder {
    stop: Arc<AtomicBool>,
    path: PathBuf,
    heard: Heard,
    thread: std::thread::JoinHandle<std::result::Result<PathBuf, String>>,
}

impl Recorder {
    pub fn start(game: Option<&str>, voice: Option<Voice>) -> std::result::Result<Self, String> {
        let folder = target_folder(true, game)?;
        let stop = Arc::new(AtomicBool::new(false));
        let (ready, started) = channel();
        let flag = stop.clone();
        let heard = Heard::default();
        let ears = heard.clone();
        let thread = std::thread::spawn(move || {
            init_thread();
            let name = file_name("mp4");
            record(&folder, &name, flag, voice, &ears, |path| {
                let _ = ready.send(path);
            })
            .map_err(|e| e.to_string())
        });
        match started.recv_timeout(Duration::from_secs(8)) {
            Ok(path) => Ok(Recorder { stop, path, heard, thread }),
            Err(_) => {
                stop.store(true, Ordering::Relaxed);
                if thread.is_finished() { Err(thread.join().ok().and_then(|r| r.err()).unwrap_or_default()) } else { Err("timeout".into()) }
            }
        }
    }

    /// The file that is being written
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// Neither sound of the programs nor the voice has been silent all the time: (sound, voice)
    pub fn heard(&self) -> (bool, bool) {
        (self.heard.game.load(Ordering::Relaxed), self.heard.voice.load(Ordering::Relaxed))
    }

    pub fn has_voice(&self) -> bool {
        self.heard.open.load(Ordering::Relaxed)
    }

    pub fn stop(self) -> std::result::Result<PathBuf, String> {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.join().unwrap_or_else(|_| Err("recorder".into()))
    }
}

type Queue = Arc<Mutex<VecDeque<f32>>>;

struct Sound {
    rate: u32,
    samples: Queue,
    _stream: cpal::Stream,
}

/// Capture of the default output in stereo; None if that does not work.
fn listen(heard: Arc<AtomicBool>) -> Option<Sound> {
    let device = cpal::default_host().default_output_device()?;
    let config = device.default_output_config().ok()?;
    if config.sample_format() != cpal::SampleFormat::F32 {
        return None;
    }
    let config = config.config();
    let (channels, rate) = (config.channels as usize, config.sample_rate);
    let samples = Arc::new(Mutex::new(VecDeque::new()));
    let target = samples.clone();
    let stream = device
        .build_input_stream(
            config,
            move |data: &[f32], _: &cpal::InputCallbackInfo| {
                notice(&heard, data, 1e-4);
                let mut queue = target.lock().unwrap_or_else(|e| e.into_inner());
                for frame in data.chunks(channels) {
                    queue.push_back(frame[0]);
                    queue.push_back(*frame.get(1).unwrap_or(&frame[0]));
                }
                // keep at most two seconds
                let excess = queue.len().saturating_sub(rate as usize * 4);
                queue.drain(..excess);
            },
            |_| {},
            None,
        )
        .ok()?;
    stream.play().ok()?;
    Some(Sound { rate, samples, _stream: stream })
}

/// The user's microphone, one channel at `rate`
fn listen_to_voice(voice: &Voice, rate: u32, heard: Arc<AtomicBool>) -> std::result::Result<(Queue, cpal::Stream), String> {
    let device = crate::filter::device_of(voice)?;
    let samples = Queue::default();
    let target = samples.clone();
    let (mut resample, mut ready) = (None, Vec::new());
    let stream = crate::voice::capture(&device, move |data, from| {
        let Some(data) = data else { return };
        // a microphone that is switched off delivers exact zeros, an open one always has some noise
        notice(&heard, data, 1e-6);
        ready.clear();
        resample.get_or_insert_with(|| crate::filter::Resampler::new(from, rate)).push(data, &mut ready);
        let mut queue = target.lock().unwrap_or_else(|e| e.into_inner());
        queue.extend(&ready);
        // the clocks of two devices never run exactly alike: catch up instead of falling behind
        if queue.len() > rate as usize * 2 / 5 {
            let excess = queue.len() - rate as usize * AUDIO_DELAY_MS as usize / 1000;
            queue.drain(..excess);
        }
    })?;
    Ok((samples, stream))
}

/// The next `frames` of both as 16-bit stereo. What is missing is silence.
fn blend(game: &mut VecDeque<f32>, voice: &mut VecDeque<f32>, frames: usize) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(frames * 4);
    for _ in 0..frames {
        let voice = voice.pop_front().unwrap_or(0.0);
        for _ in 0..2 {
            let value = game.pop_front().unwrap_or(0.0) + voice;
            bytes.extend(((value.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
        }
    }
    bytes
}

struct Picture {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    latest: Mutex<Option<ID3D11Texture2D>>,
}

// The device runs in thread-safe mode (SetMultithreadProtected).
unsafe impl Send for Picture {}
unsafe impl Sync for Picture {}

impl Picture {
    fn copy(&self, source: &ID3D11Texture2D) -> Result<ID3D11Texture2D> {
        unsafe {
            let mut description = D3D11_TEXTURE2D_DESC::default();
            source.GetDesc(&mut description);
            description.BindFlags = (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32;
            description.MiscFlags = 0;
            description.Usage = D3D11_USAGE_DEFAULT;
            description.CPUAccessFlags = 0;
            let mut texture = None;
            self.device.CreateTexture2D(&description, None, Some(&mut texture))?;
            let texture = texture.ok_or_else(windows::core::Error::empty)?;
            self.context.CopyResource(&texture, source);
            Ok(texture)
        }
    }

    fn sample(&self, time: TimeSpan) -> Result<Option<MediaStreamSample>> {
        let latest = self.latest.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let Some(texture) = latest else { return Ok(None) };
        let surface: IDXGISurface = self.copy(&texture)?.cast()?;
        let surface: IDirect3DSurface = unsafe { CreateDirect3D11SurfaceFromDXGISurface(&surface)? }.cast()?;
        MediaStreamSample::CreateFromDirect3D11Surface(&surface, time).map(Some)
    }
}

fn span(micros: u64) -> TimeSpan {
    TimeSpan { duration: micros as i64 * 10 }
}

fn wait_until(start: Instant, micros: u64) {
    let target = start + Duration::from_micros(micros);
    if let Some(rest) = target.checked_duration_since(Instant::now()) {
        std::thread::sleep(rest);
    }
}

fn record(folder: &std::path::Path, name: &str, stop: Arc<AtomicBool>, voice: Option<Voice>, heard: &Heard, ready: impl FnOnce(PathBuf)) -> Result<PathBuf> {
    let (monitor, _) = capture_monitor();
    let (device, context) = unsafe {
        let (mut device, mut context) = (None, None);
        let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
        D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), flags, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))?;
        (device.ok_or_else(windows::core::Error::empty)?, context.ok_or_else(windows::core::Error::empty)?)
    };
    unsafe {
        let _ = device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
    }
    let winrt: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&device.cast::<IDXGIDevice>()?)? }.cast()?;
    let item: GraphicsCaptureItem = unsafe { windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?.CreateForMonitor(monitor)? };
    let size = item.Size()?;
    let picture = Arc::new(Picture { device, context, latest: Mutex::new(None) });

    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, size)?;
    let session = pool.CreateCaptureSession(&item)?;
    let _ = session.SetIsBorderRequired(false);
    let target = picture.clone();
    pool.FrameArrived(&TypedEventHandler::new(move |pool: windows::core::Ref<Direct3D11CaptureFramePool>, _| {
        if let Some(pool) = pool.as_ref() {
            let frame = pool.TryGetNextFrame()?;
            let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
            let texture = target.copy(&unsafe { access.GetInterface::<ID3D11Texture2D>()? })?;
            *target.latest.lock().unwrap_or_else(|e| e.into_inner()) = Some(texture);
            frame.Close()?;
        }
        Ok(())
    }))?;

    // H.264 needs even side lengths
    let (width, height) = (size.Width as u32 & !1, size.Height as u32 & !1);
    let raw = VideoEncodingProperties::CreateUncompressed(&MediaEncodingSubtypes::Bgra8()?, size.Width as u32, size.Height as u32)?;
    raw.FrameRate()?.SetNumerator(FPS as u32)?;
    raw.FrameRate()?.SetDenominator(1)?;
    let video = VideoStreamDescriptor::Create(&raw)?;
    let profile = MediaEncodingProfile::CreateMp4(VideoEncodingQuality::HD1080p)?;
    let output = profile.Video()?;
    output.SetWidth(width)?;
    output.SetHeight(height)?;
    output.SetBitrate((width as u64 * height as u64 * 6).clamp(8_000_000, 50_000_000) as u32)?;
    output.FrameRate()?.SetNumerator(FPS as u32)?;
    output.FrameRate()?.SetDenominator(1)?;

    let sound = listen(heard.game.clone());
    let rate = sound.as_ref().map_or(48_000, |s| s.rate);
    // without the microphone the recording is still worth having; the user is told that it is silent
    let voice = voice.and_then(|v| listen_to_voice(&v, rate, heard.voice.clone()).ok());
    heard.open.store(voice.is_some(), Ordering::Relaxed);
    let source = match sound.is_some() || voice.is_some() {
        true => MediaStreamSource::CreateFromDescriptors(&video, &AudioStreamDescriptor::Create(&AudioEncodingProperties::CreatePcm(rate, 2, 16)?)?)?,
        false => {
            profile.SetAudio(None)?;
            MediaStreamSource::CreateFromDescriptor(&video)?
        }
    };
    source.SetBufferTime(span(0))?;
    source.SetIsLive(true)?;

    session.StartCapture()?;
    // without a first frame the video would start black
    let begin = Instant::now();
    while picture.latest.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
        if begin.elapsed() > Duration::from_secs(3) {
            return Err(windows::core::Error::new(windows::Win32::Foundation::E_FAIL, "no picture"));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let game = sound.as_ref().map(|s| s.samples.clone()).unwrap_or_default();
    let mine = voice.as_ref().map(|(samples, _)| samples.clone()).unwrap_or_default();
    for queue in [&game, &mine] {
        queue.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    let start = Instant::now();
    let (frames, chunks) = (AtomicU64::new(0), AtomicU64::new(0));
    let ending = stop.clone();
    source.SampleRequested(&TypedEventHandler::new(move |_, arguments: windows::core::Ref<MediaStreamSourceSampleRequestedEventArgs>| {
        let Some(arguments) = arguments.as_ref() else { return Ok(()) };
        if ending.load(Ordering::Relaxed) {
            return Ok(()); // no sample = end of the recording
        }
        let request = arguments.Request()?;
        if request.StreamDescriptor()?.cast::<VideoStreamDescriptor>().is_ok() {
            // if the encoder falls behind, frames are dropped instead of piling up
            let now = start.elapsed().as_micros() as u64 * FPS / 1_000_000;
            let number = frames.load(Ordering::Relaxed).max(now.saturating_sub(4));
            frames.store(number + 1, Ordering::Relaxed);
            let time = number * 1_000_000 / FPS;
            wait_until(start, time);
            if let Some(sample) = picture.sample(span(time))? {
                sample.SetDuration(span(1_000_000 / FPS))?;
                request.SetSample(&sample)?;
            }
        } else {
            let number = chunks.fetch_add(1, Ordering::Relaxed);
            let time = number * AUDIO_CHUNK_MS * 1000;
            wait_until(start, time + (AUDIO_CHUNK_MS + AUDIO_DELAY_MS) * 1000);
            let bytes = {
                let mut game = game.lock().unwrap_or_else(|e| e.into_inner());
                let mut mine = mine.lock().unwrap_or_else(|e| e.into_inner());
                blend(&mut game, &mut mine, (u64::from(rate) * AUDIO_CHUNK_MS / 1000) as usize)
            };
            let writer = DataWriter::new()?;
            writer.WriteBytes(&bytes)?;
            let sample = MediaStreamSample::CreateFromBuffer(&writer.DetachBuffer()?, span(time))?;
            sample.SetDuration(span(AUDIO_CHUNK_MS * 1000))?;
            request.SetSample(&sample)?;
        }
        Ok(())
    }))?;

    let folder = StorageFolder::GetFolderFromPathAsync(&HSTRING::from(folder))?.join()?;
    let file = folder.CreateFileAsync(&HSTRING::from(name), CreationCollisionOption::GenerateUniqueName)?.join()?;
    let stream = file.OpenAsync(FileAccessMode::ReadWrite)?.join()?;
    let transcoder = MediaTranscoder::new()?;
    transcoder.SetHardwareAccelerationEnabled(true)?;
    let job = transcoder.PrepareMediaStreamSourceTranscodeAsync(&source, &stream, &profile)?.join()?;
    if !job.CanTranscode()? {
        return Err(windows::core::Error::new(windows::Win32::Foundation::E_FAIL, format!("encoder: {:?}", job.FailureReason()?)));
    }
    // with a name that was taken, Windows chose another
    let path = PathBuf::from(file.Path()?.to_os_string());
    ready(path.clone());
    let result = job.TranscodeAsync()?.join();
    session.Close()?;
    pool.Close()?;
    stream.Close()?;
    result.map(|_| path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_voice_joins_the_game_on_both_sides() {
        let (mut game, mut voice) = (VecDeque::from([0.1, -0.1, 0.9, 0.0]), VecDeque::from([0.2, 0.5, 0.25]));
        let bytes = blend(&mut game, &mut voice, 4);
        let values: Vec<f32> = bytes.as_chunks::<2>().0.iter().map(|b| (f32::from(i16::from_le_bytes(*b)) / 327.67).round() / 100.0).collect();
        assert_eq!(values, [0.3, 0.1, 1.0, 0.5, 0.25, 0.25, 0.0, 0.0], "never beyond the limit, and silence where nothing is left");
        assert!(game.is_empty() && voice.is_empty());
    }

    /// Records the screen, so only for the test machine: there a tone comes back through the virtual microphone.
    #[test]
    #[ignore = "records the screen"]
    fn a_recording_has_picture_sound_and_voice() {
        // one tone for what everyone hears, one for the virtual cable, which returns it as the microphone
        let host = cpal::default_host();
        let cable = host.output_devices().unwrap().find(|d| crate::filter::is_cable(d.description().unwrap().name())).expect("no virtual cable");
        let tones = [host.default_output_device().unwrap(), cable].map(|device| {
            let config = device.default_output_config().unwrap().config();
            println!("a tone for {} at {} Hz", device.description().unwrap(), config.sample_rate);
            let (channels, rate, mut at) = (config.channels as usize, config.sample_rate as f32, 0.0_f32);
            let tone = move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                for frame in data.chunks_mut(channels) {
                    at = (at + 440.0 / rate).fract();
                    frame.fill(0.2 * (at * std::f32::consts::TAU).sin());
                }
            };
            let stream = device.build_output_stream(config, tone, |e| println!("{e}"), None).unwrap();
            stream.play().unwrap();
            stream
        });
        let voice = Voice { microphone: String::new(), cleaned: true };
        drop(listen_to_voice(&voice, 48_000, Arc::default()).expect("the microphone opens"));
        let recorder = Recorder::start(Some("Test"), Some(voice)).unwrap();
        std::thread::sleep(Duration::from_secs(4));
        assert_eq!(recorder.heard(), (true, true));
        drop(tones);
        let path = recorder.stop().unwrap();
        let look = crate::platform::video_look(&path).unwrap();
        assert!(look.width > 0 && look.fps > 1.0, "{look:?}");
        println!("{look:?}, {} bytes", std::fs::metadata(&path).unwrap().len());
    }

    #[test]
    fn silence_is_noticed() {
        let flag = AtomicBool::new(false);
        notice(&flag, &[0.0; 100], 1e-6);
        assert!(!flag.load(Ordering::Relaxed));
        notice(&flag, &[0.0, 1e-5], 1e-6);
        assert!(flag.load(Ordering::Relaxed));
    }
}
