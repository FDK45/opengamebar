//! Screen recording as MP4 with sound, via the Windows capture interface.
//! The graphics card's encoder is used if there is one.
use super::windows::{capture_monitor, file_name, init_thread, target_folder};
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

pub struct Recorder {
    stop: Arc<AtomicBool>,
    path: PathBuf,
    thread: std::thread::JoinHandle<std::result::Result<PathBuf, String>>,
}

impl Recorder {
    pub fn start(game: Option<&str>) -> std::result::Result<Self, String> {
        let folder = target_folder(true, game)?;
        let stop = Arc::new(AtomicBool::new(false));
        let (ready, started) = channel();
        let flag = stop.clone();
        let thread = std::thread::spawn(move || {
            init_thread();
            let name = file_name("mp4");
            record(&folder, &name, flag, |path| {
                let _ = ready.send(path);
            })
            .map_err(|e| e.to_string())
        });
        match started.recv_timeout(Duration::from_secs(8)) {
            Ok(path) => Ok(Recorder { stop, path, thread }),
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

    pub fn stop(self) -> std::result::Result<PathBuf, String> {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.join().unwrap_or_else(|_| Err("recorder".into()))
    }
}

struct Sound {
    rate: u32,
    samples: Arc<Mutex<VecDeque<f32>>>,
    _stream: cpal::Stream,
}

/// Capture of the default output in stereo; None if that does not work.
fn listen() -> Option<Sound> {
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

fn record(folder: &std::path::Path, name: &str, stop: Arc<AtomicBool>, ready: impl FnOnce(PathBuf)) -> Result<PathBuf> {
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

    let sound = listen();
    let source = match &sound {
        Some(s) => MediaStreamSource::CreateFromDescriptors(&video, &AudioStreamDescriptor::Create(&AudioEncodingProperties::CreatePcm(s.rate, 2, 16)?)?)?,
        None => {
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
    let queue = sound.as_ref().map(|s| (s.samples.clone(), s.rate));
    if let Some((samples, _)) = &queue {
        samples.lock().unwrap_or_else(|e| e.into_inner()).clear();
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
        } else if let Some((samples, rate)) = &queue {
            let number = chunks.fetch_add(1, Ordering::Relaxed);
            let time = number * AUDIO_CHUNK_MS * 1000;
            wait_until(start, time + (AUDIO_CHUNK_MS + AUDIO_DELAY_MS) * 1000);
            let count = (*rate as u64 * AUDIO_CHUNK_MS / 1000) as usize * 2;
            let mut bytes = Vec::with_capacity(count * 2);
            {
                let mut samples = samples.lock().unwrap_or_else(|e| e.into_inner());
                // Windows delivers nothing during silence, so it gets padded
                for _ in 0..count {
                    let value = samples.pop_front().unwrap_or(0.0);
                    bytes.extend(((value.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
                }
            }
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
