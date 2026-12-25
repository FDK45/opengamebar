//! Trainingsdaten fuer `training/train.py`: Merkmale aus Aufnahmen, wie sie die App hoeren wuerde.
//! Aufruf: effort_features <Ordner mit AVID-Saetzen (16 kHz)> <Ordner mit Geraeuschen (48 kHz)> <Ziel.csv>
use opengamebar::effort::{self, WINDOW};
use opengamebar::voice::{Block, Ear};
use std::io::Write;
use std::sync::Mutex;

struct Rng(u64);
impl Rng {
    fn unit(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 40) as f32 / (1_u64 << 24) as f32
    }
    fn range(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.unit()
    }
}

fn wav(path: &std::path::Path) -> Vec<f32> {
    let data = std::fs::read(path).unwrap();
    let start = data.windows(4).position(|w| w == b"data").unwrap() + 8;
    data[start..].as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect()
}

/// Ein Mikrofon: Abstand, Nahbesprechung, Klangfarbe, Rauschen, Uebersteuern
struct Mic {
    gain: f32,
    bass: f32,
    tilt: f32,
    noise: f32,
}

fn hear(mic: &Mic, speech: &[f32], noise: &[f32], rng: &mut Rng) -> Vec<Block> {
    let peak = speech.iter().fold(0.01_f32, |a, s| a.max(s.abs()));
    let (mut low, mut last) = (0.0, 0.0);
    let offset = (rng.unit() * noise.len().max(1) as f32) as usize;
    let data: Vec<f32> = speech
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let s = s / peak * mic.gain;
            low += 0.075 * (s - low); // 200 Hz bei 16 kHz
            let tilted = s + mic.tilt * (s - last);
            last = s;
            let n = noise.get((offset + i * 3) % noise.len().max(1)).copied().unwrap_or(0.0);
            (tilted + mic.bass * low + n * mic.noise * mic.gain).clamp(-1.0, 1.0)
        })
        .collect();
    let mut out = Vec::new();
    Ear::new(16_000).push(&data, |b| out.push(b));
    out
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut people = std::collections::BTreeMap::<u32, Vec<(f32, Vec<f32>)>>::new();
    let mut paths: Vec<_> = std::fs::read_dir(&args[1]).unwrap().flatten().map(|f| f.path()).collect();
    paths.sort();
    for path in paths {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let speaker = name[2..].split('_').next().unwrap().parse().unwrap();
        let effort = match name.rsplit('_').next().unwrap() {
            "soft" => -1.0,
            "normal" => 0.0,
            "loud" => 1.0,
            _ => 2.0,
        };
        people.entry(speaker).or_default().push((effort, wav(&path)));
    }
    let noises: Vec<Vec<f32>> = std::fs::read_dir(&args[2]).unwrap().flatten().map(|f| wav(&f.path())).collect();
    let jobs = Mutex::new(people.into_iter().collect::<Vec<_>>());
    let out = Mutex::new(std::io::BufWriter::new(std::fs::File::create(&args[3]).unwrap()));
    std::thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| {
                while let Some((speaker, list)) = { jobs.lock().unwrap().pop() } {
                    let mut rng = Rng(speaker as u64 * 7919 + 1);
                    let normal: Vec<&Vec<f32>> = list.iter().filter(|(e, _)| *e == 0.0).map(|(_, s)| s).collect();
                    let mut lines = String::new();
                    for round in 0..6 {
                        // gleiches Mikrofon beim Einmessen und danach, aber anderer Abstand
                        let tilt = rng.range(-0.3, 1.0);
                        let quiet = |rng: &mut Rng| Mic { gain: rng.range(0.05, 0.6), bass: rng.range(0.0, 1.0), tilt, noise: 0.0 };
                        let mut learned = Vec::new();
                        for _ in 0..5 {
                            let pick = (rng.unit() * normal.len() as f32) as usize;
                            let mic = quiet(&mut rng);
                            learned.extend(hear(&mic, normal[pick], &[], &mut rng));
                        }
                        let Some(base) = effort::mean(learned.iter().filter_map(|b| b.sound.as_ref())) else { continue };
                        for (effort, speech) in &list {
                            let mut mic = quiet(&mut rng);
                            mic.gain = if round % 2 == 0 { rng.range(0.03, 1.0) } else { rng.range(1.0, 8.0) };
                            mic.bass = rng.range(0.0, 2.0);
                            mic.noise = if round % 3 == 0 { rng.range(0.0, 0.5) } else { 0.0 };
                            let noise = &noises[(rng.unit() * noises.len() as f32) as usize];
                            let voiced: Vec<Block> = hear(&mic, speech, noise, &mut rng).into_iter().filter(|b| b.sound.is_some()).collect();
                            for window in voiced.chunks(WINDOW).filter(|w| w.len() >= WINDOW / 2) {
                                let now = effort::mean(window.iter().filter_map(|b| b.sound.as_ref())).unwrap();
                                let clipped = window.iter().filter(|b| b.clipped).count() as f32 / window.len() as f32;
                                let row = effort::features(&base, &now, clipped);
                                lines += &format!("{speaker},{effort},{}", (mic.gain > 1.0) as u8);
                                row.iter().for_each(|v| lines += &format!(",{v:.3}"));
                                lines.push('\n');
                            }
                        }
                    }
                    out.lock().unwrap().write_all(lines.as_bytes()).unwrap();
                }
            });
        }
    });
}
