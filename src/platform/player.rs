//! Plays videos inside the app: Windows decodes and plays the sound, the pictures come here.
use super::clip::open_file;
use eframe::egui::{Color32, ColorImage};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Graphics::DirectX::Direct3D11::IDirect3DSurface;
use windows::Media::Core::MediaSource;
use windows::Media::Playback::{MediaPlaybackState, MediaPlayer};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows::Win32::System::WinRT::Direct3D11::CreateDirect3D11SurfaceFromDXGISurface;
use windows::core::{Interface, Result};

/// Larger pictures cost more than they show in a window
const LARGEST: u32 = 1920;

struct Screen {
    context: ID3D11DeviceContext,
    texture: ID3D11Texture2D,
    surface: IDirect3DSurface,
    readable: ID3D11Texture2D,
    size: (u32, u32),
}

// SAFETY: the device is set to be used by several threads, and a lock guards the rest
unsafe impl Send for Screen {}

impl Screen {
    fn new(width: u32, height: u32) -> Result<Screen> {
        let none = windows::core::Error::empty;
        let scale = (f64::from(LARGEST) / f64::from(width.max(height).max(1))).min(1.0);
        let small = |n: u32| ((f64::from(n) * scale) as u32).max(2);
        let size = (small(width), small(height));
        let about = |usage, bind: D3D11_BIND_FLAG, access: D3D11_CPU_ACCESS_FLAG| D3D11_TEXTURE2D_DESC {
            Width: size.0,
            Height: size.1,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: usage,
            BindFlags: bind.0 as u32,
            CPUAccessFlags: access.0 as u32,
            MiscFlags: 0,
        };
        // SAFETY: plain calls of Direct3D with descriptions that outlive them
        unsafe {
            let (mut device, mut context) = (None, None);
            let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), flags, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))?;
            let (device, context) = (device.ok_or_else(none)?, context.ok_or_else(none)?);
            let _ = device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
            let (mut texture, mut readable) = (None, None);
            device.CreateTexture2D(&about(D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_FLAG(0)), None, Some(&mut texture))?;
            device.CreateTexture2D(&about(D3D11_USAGE_STAGING, D3D11_BIND_FLAG(0), D3D11_CPU_ACCESS_READ), None, Some(&mut readable))?;
            let texture = texture.ok_or_else(none)?;
            let surface = CreateDirect3D11SurfaceFromDXGISurface(&texture.cast::<IDXGISurface>()?)?.cast()?;
            Ok(Screen { context, texture, surface, readable: readable.ok_or_else(none)?, size })
        }
    }

    fn read(&self, player: &MediaPlayer) -> Result<ColorImage> {
        player.CopyFrameToVideoSurface(&self.surface)?;
        let (width, height) = (self.size.0 as usize, self.size.1 as usize);
        let mut pixels = Vec::with_capacity(width * height);
        // SAFETY: the texture is mapped with `RowPitch` bytes for each of its `height` rows until Unmap
        unsafe {
            self.context.CopyResource(&self.readable, &self.texture);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(&self.readable, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            for y in 0..height {
                let row = std::slice::from_raw_parts(map.pData.cast::<u8>().add(y * map.RowPitch as usize), width * 4);
                pixels.extend(row.as_chunks::<4>().0.iter().map(|[b, g, r, _]| Color32::from_rgb(*r, *g, *b)));
            }
            self.context.Unmap(&self.readable, 0);
        }
        Ok(ColorImage::new([width, height], pixels))
    }
}

#[derive(Default)]
struct Stage {
    screen: Mutex<Option<Screen>>,
    latest: Mutex<Option<ColorImage>>,
    pictures: AtomicU32,
    failed: AtomicBool,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Player {
    player: MediaPlayer,
    stage: Arc<Stage>,
    /// where to go and how many pictures there were when this was asked
    going: Option<(Duration, u32, std::time::Instant)>,
    next: Option<Duration>,
}

impl Player {
    /// Opens the video and stays at its first picture. `news`: there is a new picture
    pub fn open(path: &Path, news: impl Fn() + Send + Sync + 'static) -> std::result::Result<Player, String> {
        let open = || -> Result<Player> {
            let file = open_file(path)?;
            let player = MediaPlayer::new()?;
            // otherwise Windows lists the app as a music player and the media keys act on it
            player.CommandManager()?.SetIsEnabled(false)?;
            player.SetAutoPlay(false)?;
            player.SetIsVideoFrameServerEnabled(true)?;
            let stage = Arc::new(Stage::default());
            let news = Arc::new(news);
            let (to, say) = (stage.clone(), news.clone());
            player.VideoFrameAvailable(&TypedEventHandler::new(move |player: windows::core::Ref<MediaPlayer>, _| {
                if let Some(player) = player.as_ref() {
                    let mut screen = lock(&to.screen);
                    if screen.is_none() {
                        let session = player.PlaybackSession()?;
                        *screen = Some(Screen::new(session.NaturalVideoWidth()?, session.NaturalVideoHeight()?)?);
                    }
                    if let Some(screen) = screen.as_ref() {
                        *lock(&to.latest) = Some(screen.read(player)?);
                        to.pictures.fetch_add(1, Ordering::Relaxed);
                        say();
                    }
                }
                Ok(())
            }))?;
            let to = stage.clone();
            player.MediaFailed(&TypedEventHandler::new(move |_, _| {
                to.failed.store(true, Ordering::Relaxed);
                news();
                Ok(())
            }))?;
            player.SetSource(&MediaSource::CreateFromStorageFile(&file)?)?;
            Ok(Player { player, stage, going: None, next: None })
        };
        open().map_err(super::clip::plain)
    }

    /// Windows cannot play this video.
    pub fn failed(&self) -> bool {
        self.stage.failed.load(Ordering::Relaxed)
    }

    /// The newest picture, once
    pub fn picture(&mut self) -> Option<ColorImage> {
        // while the user drags, only the last place counts
        if let Some((_, before, since)) = self.going
            && (self.stage.pictures.load(Ordering::Relaxed) != before || since.elapsed() > Duration::from_millis(400))
        {
            self.going = None;
            if let Some(next) = self.next.take() {
                self.seek(next);
            }
        }
        lock(&self.stage.latest).take()
    }

    /// Is a jump still on its way?
    pub fn waiting(&self) -> bool {
        self.going.is_some()
    }

    pub fn length(&self) -> Duration {
        let length = self.player.PlaybackSession().and_then(|s| s.NaturalDuration());
        Duration::from_nanos(length.map_or(0, |t| t.duration.max(0) as u64 * 100))
    }

    pub fn position(&self) -> Duration {
        if let Some(to) = self.next.or(self.going.map(|(to, ..)| to)) {
            return to;
        }
        let at = self.player.PlaybackSession().and_then(|s| s.Position());
        Duration::from_nanos(at.map_or(0, |t| t.duration.max(0) as u64 * 100))
    }

    pub fn seek(&mut self, to: Duration) {
        if self.going.is_some() {
            self.next = Some(to);
            return;
        }
        self.going = Some((to, self.stage.pictures.load(Ordering::Relaxed), std::time::Instant::now()));
        if let Ok(session) = self.player.PlaybackSession() {
            let _ = session.SetPosition(TimeSpan { duration: (to.as_nanos() / 100) as i64 });
        }
    }

    pub fn playing(&self) -> bool {
        self.player.PlaybackSession().and_then(|s| s.PlaybackState()).is_ok_and(|s| matches!(s, MediaPlaybackState::Playing | MediaPlaybackState::Buffering))
    }

    pub fn play(&mut self) {
        let _ = self.player.Play();
    }

    pub fn pause(&mut self) {
        let _ = self.player.Pause();
    }

    pub fn volume(&mut self, volume: f32) {
        let _ = self.player.SetVolume(f64::from(volume.clamp(0.0, 1.0)));
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.player.Pause();
        let _ = self.player.Close();
    }
}
