//! Plays videos inside the app with ffmpeg: it decodes, plays the sound and hands over the pictures.
use super::linux::{video_length, video_look};
use crate::i18n::tr;
use crate::share::Look;
use eframe::egui::{Color32, ColorImage};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Raw pictures of this size go through a pipe, so not too large
const LARGEST: u32 = 1280;

struct Stage {
    latest: Mutex<Option<ColorImage>>,
    playing: AtomicBool,
    news: Box<dyn Fn() + Send + Sync>,
}

impl Stage {
    fn put(&self, look: Look, data: &[u8]) {
        let pixels = data.as_chunks::<4>().0.iter().map(|[r, g, b, _]| Color32::from_rgb(*r, *g, *b)).collect();
        *self.latest.lock().unwrap_or_else(|e| e.into_inner()) = Some(ColorImage::new([look.width as usize, look.height as usize], pixels));
        (self.news)();
    }
}

struct Run {
    child: Child,
    start: Duration,
    pictures: Arc<AtomicU64>,
    ended: Arc<AtomicBool>,
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub struct Player {
    path: PathBuf,
    look: Look,
    length: Duration,
    sound: bool,
    volume: f32,
    /// ffmpeg has to start again for another volume, so only once it stays
    louder: Option<Instant>,
    at: Duration,
    run: Option<Run>,
    stage: Arc<Stage>,
    stills: Sender<Duration>,
}

fn small(look: Look) -> Look {
    let scale = (f64::from(LARGEST) / f64::from(look.width.max(look.height).max(1))).min(1.0);
    let size = |n: u32| ((f64::from(n) * scale) as u32 & !1).max(2);
    Look { width: size(look.width), height: size(look.height), fps: look.fps.clamp(5.0, 60.0) }
}

fn ffmpeg(path: &Path, at: Duration, look: Look, live: bool) -> Command {
    let mut command = Command::new("ffmpeg");
    command.args(["-loglevel", "error", "-nostdin"]);
    if live {
        command.arg("-re");
    }
    command.args(["-ss", &format!("{:.3}", at.as_secs_f64()), "-i"]).arg(path);
    command.args(["-map", "0:v:0", "-vf", &format!("fps={},scale={}:{}", look.fps, look.width, look.height), "-pix_fmt", "rgba", "-f", "rawvideo"]);
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    command
}

impl Player {
    /// Opens the video and shows its first picture. `news`: there is a new picture
    pub fn open(path: &Path, news: impl Fn() + Send + Sync + 'static) -> Result<Player, String> {
        let (length, look) = (video_length(path)?, small(video_look(path)?));
        let ask = ["-v", "error", "-select_streams", "a", "-show_entries", "stream=index", "-of", "csv=p=0"];
        let sound = Command::new("ffprobe").args(ask).arg(path).output().is_ok_and(|o| !o.stdout.is_empty());
        let stage = Arc::new(Stage { latest: Mutex::new(None), playing: AtomicBool::new(false), news: Box::new(news) });
        let (stills, wanted) = channel::<Duration>();
        let (to, file) = (stage.clone(), path.to_path_buf());
        std::thread::spawn(move || {
            while let Ok(first) = wanted.recv() {
                // while the user drags, only the last place counts
                let at = wanted.try_iter().last().unwrap_or(first);
                let picture = ffmpeg(&file, at, look, false).args(["-frames:v", "1", "pipe:1"]).output();
                let size = (look.width * look.height * 4) as usize;
                if let Ok(picture) = picture.map(|p| p.stdout)
                    && picture.len() == size
                    && !to.playing.load(Ordering::Relaxed)
                {
                    to.put(look, &picture);
                }
            }
        });
        let player = Player { path: path.into(), look, length, sound, volume: 1.0, louder: None, at: Duration::ZERO, run: None, stage, stills };
        let _ = player.stills.send(Duration::ZERO);
        Ok(player)
    }

    pub fn failed(&self) -> bool {
        false
    }

    pub fn picture(&mut self) -> Option<ColorImage> {
        // a computer without a sound server: then without sound
        if self.sound && self.run.as_ref().is_some_and(|r| r.ended.load(Ordering::Relaxed) && r.pictures.load(Ordering::Relaxed) == 0) {
            self.sound = false;
            self.play();
        }
        if self.louder.is_some_and(|since| since.elapsed() > Duration::from_millis(150)) {
            self.louder = None;
            if self.playing() {
                self.at = self.position();
                self.play();
            }
        }
        self.stage.latest.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    pub fn waiting(&self) -> bool {
        false
    }

    pub fn length(&self) -> Duration {
        self.length
    }

    pub fn position(&self) -> Duration {
        let played = self.run.as_ref().map(|r| r.start + Duration::from_secs_f64(r.pictures.load(Ordering::Relaxed) as f64 / f64::from(self.look.fps)));
        played.unwrap_or(self.at).min(self.length)
    }

    pub fn seek(&mut self, to: Duration) {
        self.at = to.min(self.length);
        if self.playing() {
            self.play();
        } else {
            self.run = None;
            let _ = self.stills.send(self.at);
        }
    }

    pub fn playing(&self) -> bool {
        self.run.as_ref().is_some_and(|r| !r.ended.load(Ordering::Relaxed))
    }

    pub fn play(&mut self) {
        if let Some(run) = self.run.take()
            && !run.ended.load(Ordering::Relaxed)
        {
            drop(run);
        }
        let mut command = ffmpeg(&self.path, self.at, self.look, true);
        command.arg("pipe:1");
        if self.sound {
            command.args(["-map", "0:a:0", "-af", &format!("volume={:.2}", self.volume), "-f", "pulse", "-name", "OpenGameBar", tr("Video", "Video")]);
        }
        let Ok(mut child) = command.spawn() else { return };
        let Some(mut pipe) = child.stdout.take() else { return };
        let (pictures, ended) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
        let (count, end, stage, look) = (pictures.clone(), ended.clone(), self.stage.clone(), self.look);
        self.stage.playing.store(true, Ordering::Relaxed);
        std::thread::spawn(move || {
            let mut data = vec![0; (look.width * look.height * 4) as usize];
            while pipe.read_exact(&mut data).is_ok() {
                count.fetch_add(1, Ordering::Relaxed);
                stage.put(look, &data);
            }
            end.store(true, Ordering::Relaxed);
            (stage.news)();
        });
        self.run = Some(Run { child, start: self.at, pictures, ended });
    }

    pub fn pause(&mut self) {
        self.at = self.position();
        self.run = None;
        self.stage.playing.store(false, Ordering::Relaxed);
    }

    pub fn volume(&mut self, volume: f32) {
        let new = volume.clamp(0.0, 1.0);
        if new != self.volume {
            self.volume = new;
            self.louder = Some(Instant::now());
        }
    }
}
