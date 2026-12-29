//! H.264 and AAC as a stream of short MP4 pieces, for the last seconds in memory.
//! `MediaTranscoder`, which writes recordings, can only write one finished file.
use crate::replay::Buffer;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use windows::Win32::Foundation::{E_NOTIMPL, E_POINTER};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows::Win32::Media::MediaFoundation::*;
use windows::core::{BOOL, IUnknown, Interface, Ref, Result, implement};

/// Units of time in Media Foundation per second
const TICKS: u64 = 10_000_000;

/// Takes what the encoder writes
#[implement(IMFByteStream)]
struct Output {
    buffer: Buffer,
    at: AtomicU64,
    written: AtomicU32,
}

impl Output_Impl {
    fn take(&self, data: *const u8, size: u32) -> Result<u32> {
        if data.is_null() {
            return Err(E_POINTER.into());
        }
        let bytes = unsafe { std::slice::from_raw_parts(data, size as usize) };
        if !self.buffer.push(bytes) {
            return Err(MF_E_INVALID_FORMAT.into());
        }
        self.at.fetch_add(size.into(), Ordering::Relaxed);
        Ok(size)
    }
}

impl IMFByteStream_Impl for Output_Impl {
    fn GetCapabilities(&self) -> Result<u32> {
        Ok(MFBYTESTREAM_IS_WRITABLE)
    }
    fn GetLength(&self) -> Result<u64> {
        Ok(self.at.load(Ordering::Relaxed))
    }
    fn SetLength(&self, _: u64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn GetCurrentPosition(&self) -> Result<u64> {
        Ok(self.at.load(Ordering::Relaxed))
    }
    fn SetCurrentPosition(&self, position: u64) -> Result<()> {
        if position == self.at.load(Ordering::Relaxed) { Ok(()) } else { Err(E_NOTIMPL.into()) }
    }
    fn IsEndOfStream(&self) -> Result<BOOL> {
        Ok(true.into())
    }
    fn Read(&self, _: *mut u8, _: u32, _: *mut u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn BeginRead(&self, _: *mut u8, _: u32, _: Ref<IMFAsyncCallback>, _: Ref<IUnknown>) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn EndRead(&self, _: Ref<IMFAsyncResult>) -> Result<u32> {
        Err(E_NOTIMPL.into())
    }
    fn Write(&self, data: *const u8, size: u32) -> Result<u32> {
        self.take(data, size)
    }
    fn BeginWrite(&self, data: *const u8, size: u32, callback: Ref<IMFAsyncCallback>, state: Ref<IUnknown>) -> Result<()> {
        self.written.store(self.take(data, size)?, Ordering::Relaxed);
        unsafe {
            let result = MFCreateAsyncResult(None, callback.ok()?, state.as_ref())?;
            MFInvokeCallback(&result)
        }
    }
    fn EndWrite(&self, result: Ref<IMFAsyncResult>) -> Result<u32> {
        unsafe { result.ok()?.GetStatus()? };
        Ok(self.written.load(Ordering::Relaxed))
    }
    fn Seek(&self, _: MFBYTESTREAM_SEEK_ORIGIN, _: i64, _: u32) -> Result<u64> {
        Err(E_NOTIMPL.into())
    }
    fn Flush(&self) -> Result<()> {
        Ok(())
    }
    fn Close(&self) -> Result<()> {
        Ok(())
    }
}

/// What the encoder gets and delivers
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// bits per second
    pub rate: u32,
    /// samples per second in stereo; None = without sound
    pub sound: Option<u32>,
}

pub struct Encoder {
    writer: IMFSinkWriter,
    video: u32,
    audio: u32,
    shape: Shape,
}

fn pair(a: u32, b: u32) -> u64 {
    u64::from(a) << 32 | u64::from(b)
}

fn kind(major: &windows::core::GUID, sub: &windows::core::GUID) -> Result<IMFMediaType> {
    unsafe {
        let kind = MFCreateMediaType()?;
        kind.SetGUID(&MF_MT_MAJOR_TYPE, major)?;
        kind.SetGUID(&MF_MT_SUBTYPE, sub)?;
        Ok(kind)
    }
}

impl Encoder {
    /// `hardware`: only with the encoder of the graphics card, which costs the game next to nothing
    pub fn new(device: &ID3D11Device, shape: Shape, hardware: bool, buffer: Buffer) -> Result<Encoder> {
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
            let mut settings = None;
            MFCreateAttributes(&mut settings, 6)?;
            let settings = settings.ok_or_else(windows::core::Error::empty)?;
            settings.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_FMPEG4)?;
            settings.SetUINT32(&MF_LOW_LATENCY, 1)?;
            settings.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, hardware.into())?;
            settings.SetUINT32(&MF_MPEG4SINK_MIN_FRAGMENT_DURATION, 1000)?;
            if hardware {
                let (mut token, mut manager) = (0, None);
                MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
                let manager = manager.ok_or_else(windows::core::Error::empty)?;
                manager.ResetDevice(device, token)?;
                settings.SetUnknown(&MF_SINK_WRITER_D3D_MANAGER, &manager)?;
            }
            let output: IMFByteStream = Output { buffer, at: AtomicU64::new(0), written: AtomicU32::new(0) }.into();
            let writer = MFCreateSinkWriterFromURL(None, &output, &settings)?;

            let picture = |kind: &IMFMediaType, width, height| -> Result<()> {
                kind.SetUINT64(&MF_MT_FRAME_SIZE, pair(width, height))?;
                kind.SetUINT64(&MF_MT_FRAME_RATE, pair(shape.fps, 1))?;
                kind.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
                kind.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
            };
            let out = kind(&MFMediaType_Video, &MFVideoFormat_H264)?;
            // H.264 needs even side lengths
            picture(&out, shape.width & !1, shape.height & !1)?;
            out.SetUINT32(&MF_MT_AVG_BITRATE, shape.rate)?;
            out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
            // a clip can only begin at a full frame, so there is one every second
            out.SetUINT32(&MF_MT_MAX_KEYFRAME_SPACING, shape.fps)?;
            let video = writer.AddStream(&out)?;
            let input = kind(&MFMediaType_Video, &MFVideoFormat_RGB32)?;
            picture(&input, shape.width & !1, shape.height & !1)?;
            writer.SetInputMediaType(video, &input, None)?;

            let mut audio = 0;
            if let Some(rate) = shape.sound {
                let sound = |sub| -> Result<IMFMediaType> {
                    let kind = kind(&MFMediaType_Audio, sub)?;
                    kind.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate)?;
                    kind.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
                    kind.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                    Ok(kind)
                };
                let out = sound(&MFAudioFormat_AAC)?;
                out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24_000)?;
                audio = writer.AddStream(&out)?;
                let input = sound(&MFAudioFormat_PCM)?;
                input.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
                input.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, rate * 4)?;
                writer.SetInputMediaType(audio, &input, None)?;
            }
            writer.BeginWriting()?;
            Ok(Encoder { writer, video, audio, shape })
        }
    }

    fn write(&self, stream: u32, data: &IMFMediaBuffer, at: u64, length: u64) -> Result<()> {
        unsafe {
            let sample = MFCreateSample()?;
            sample.AddBuffer(data)?;
            sample.SetSampleTime(at as i64)?;
            sample.SetSampleDuration(length as i64)?;
            self.writer.WriteSample(stream, &sample)
        }
    }

    pub fn picture(&self, texture: &ID3D11Texture2D, number: u64) -> Result<()> {
        let fps = u64::from(self.shape.fps);
        unsafe {
            let data = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, texture, 0, false)?;
            data.SetCurrentLength(data.cast::<IMF2DBuffer>()?.GetContiguousLength()?)?;
            self.write(self.video, &data, number * TICKS / fps, TICKS / fps)
        }
    }

    /// 16-bit stereo; `at`: so many samples since the beginning
    pub fn sound(&self, bytes: &[u8], at: u64) -> Result<()> {
        let Some(rate) = self.shape.sound.map(u64::from) else { return Ok(()) };
        unsafe {
            let data = MFCreateMemoryBuffer(bytes.len() as u32)?;
            let mut place = std::ptr::null_mut();
            data.Lock(&mut place, None, None)?;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), place, bytes.len());
            data.Unlock()?;
            data.SetCurrentLength(bytes.len() as u32)?;
            self.write(self.audio, &data, at * TICKS / rate, bytes.len() as u64 / 4 * TICKS / rate)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Graphics::Direct3D::*;
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dxgi::Common::*;

    /// Made-up pictures, so nothing of the screen is recorded
    #[test]
    fn pictures_and_sound_become_a_clip() {
        super::super::windows::init_thread();
        let mut worked = Vec::new();
        for hardware in [true, false] {
            let mut device = None;
            unsafe {
                let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
                D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), flags, None, D3D11_SDK_VERSION, Some(&mut device), None, None).unwrap();
            }
            let device = device.unwrap();
            let _ = unsafe { device.cast::<ID3D11Multithread>().unwrap().SetMultithreadProtected(true) };
            let shape = Shape { width: 641, height: 360, fps: 60, rate: 4_000_000, sound: Some(48_000) };
            let buffer = Buffer::new(2);
            let run = || -> Result<()> {
                let encoder = Encoder::new(&device, shape, hardware, buffer.clone())?;
                // half a second without pictures, as when the graphics card has too much to do
                for number in 0..300u64 {
                    // each second has its own brightness
                    let value = (number / 60 * 50) as u8;
                    let pixels = vec![value; 641 * 360 * 4];
                    let description = D3D11_TEXTURE2D_DESC {
                        Width: 641,
                        Height: 360,
                        MipLevels: 1,
                        ArraySize: 1,
                        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                        ..Default::default()
                    };
                    let data = D3D11_SUBRESOURCE_DATA { pSysMem: pixels.as_ptr().cast(), SysMemPitch: 641 * 4, SysMemSlicePitch: 0 };
                    let mut texture = None;
                    unsafe { device.CreateTexture2D(&description, Some(&data), Some(&mut texture))? };
                    if !(240..270).contains(&number) {
                        encoder.picture(&texture.unwrap(), number)?;
                    }
                    let tone: Vec<u8> = (0..800).flat_map(|i| [(((number * 800 + i) as f32 * 0.06).sin() * 8000.0) as i16; 2]).flat_map(i16::to_le_bytes).collect();
                    encoder.sound(&tone, number * 800)?;
                }
                // the encoder works on its own; a busy computer needs longer than any fixed pause
                let began = Instant::now();
                while began.elapsed() < Duration::from_secs(20) && !matches!(buffer.ends()[..], [picture, sound] if picture > 4.5 && sound > 4.5) {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Ok(())
            };
            let result = run();
            println!("hardware {hardware}: {result:?}, {:.2} s, {} bytes", buffer.seconds(), buffer.size());
            if result.is_err() {
                continue;
            }
            let path = std::env::temp_dir().join(format!("ogb-encoder-{hardware}-{}.mp4", std::process::id()));
            buffer.close();
            let length = buffer.save(&path, Instant::now()).unwrap();
            let look = crate::platform::video_look(&path).unwrap();
            println!("{length:.2} s, {look:?}");
            assert!((length - 2.0).abs() < 0.05, "{length}");
            let ends = buffer.ends();
            assert!((ends[0] - ends[1]).abs() < 0.2, "picture and sound stay together: {ends:?}");
            assert_eq!((look.width, look.height), (640, 360));
            std::fs::remove_file(&path).unwrap();
            worked.push(hardware);
        }
        assert!(worked.contains(&false), "without the graphics card it always works");
    }
}
