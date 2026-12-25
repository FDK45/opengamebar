//! Messung mit echten Aufnahmen. Sie liegen wegen ihrer Lizenzen nicht im Projekt; siehe CONTRIBUTING.md.
//! OPENGAMEBAR_SOUNDS zeigt auf einen Ordner mit voice/, noise/ und whistle/ (WAV, 48 kHz, 16 Bit, mono).
use opengamebar::effort::Sound;
use opengamebar::filter::Cleaner;
use opengamebar::voice::{Block, Detector, Ear, learn};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn folder() -> Option<PathBuf> {
    std::env::var_os("OPENGAMEBAR_SOUNDS").map(PathBuf::from)
}

fn sounds(kind: &str) -> Vec<(String, Vec<f32>)> {
    let mut list: Vec<_> = std::fs::read_dir(folder().unwrap().join(kind))
        .unwrap()
        .flatten()
        .filter(|f| f.path().extension().is_some_and(|e| e == "wav"))
        .map(|f| {
            let data = std::fs::read(f.path()).unwrap();
            let start = data.windows(4).position(|w| w == b"data").unwrap() + 8;
            let samples = data[start..].as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
            (f.path().file_stem().unwrap().to_string_lossy().into_owned(), samples)
        })
        .collect();
    list.sort_by(|a, b| a.0.cmp(&b.0));
    list
}

fn db(s: &[f32]) -> f32 {
    10.0 * (s.iter().map(|x| x * x).sum::<f32>() / s.len().max(1) as f32).max(1e-9).log10()
}

fn blocks(sound: &[f32]) -> Vec<Block> {
    let (mut out, mut ear) = (Vec::new(), Ear::new(48_000));
    ear.push(sound, |b| out.push(b));
    out
}

/// Laeuft wie in der App durch die Erkennung. true = Warnung
fn warns(normal: &Sound, sound: &[f32], gain: f32, bass: f32) -> bool {
    let (mut detector, start, mut low) = (Detector::default(), Instant::now(), 0.0);
    let near: Vec<f32> = sound
        .iter()
        .map(|s| {
            low += 0.026 * (s * gain - low); // Nahbesprechung hebt alles unter 200 Hz an
            (s * gain + bass * low).clamp(-1.0, 1.0)
        })
        .collect();
    blocks(&near).iter().enumerate().any(|(i, block)| {
        detector.update(start + Duration::from_millis(50 * i as u64), block, Some(normal), opengamebar::config::Config::default().loud_limit);
        detector.loud.is_some()
    })
}

/// Verstaerkung, bei der die lautesten Stellen um `over` ueber den Anschlag gehen
fn overdrive(sound: &[f32], over: f32) -> f32 {
    over / sound.iter().fold(0.01_f32, |a, s| a.max(s.abs()))
}

#[test]
fn zu_laut_mit_echten_stimmen() {
    if folder().is_none() {
        return;
    }
    let mut people: BTreeMap<String, [Vec<Vec<f32>>; 2]> = BTreeMap::new();
    for (name, sound) in sounds("voice") {
        people.entry(name[..4].into()).or_default()[name.contains("_ANG_") as usize].push(sound);
    }
    let noises: Vec<_> = sounds("noise").into_iter().chain(sounds("whistle")).collect();
    let mut count: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for (person, [normal, loud]) in &people {
        // mit der einen Haelfte der normalen Saetze einmessen, mit der anderen pruefen
        let learned: Vec<Block> = normal.iter().step_by(2).flat_map(|s| blocks(s)).collect();
        let profile = learn(&learned).expect("genug Stimme");
        let mut add = |what, hits: usize, all: usize| {
            let c = count.entry(what).or_default();
            *c = (c.0 + hits, c.1 + all);
            print!("{what} {hits}/{all}  ");
        };
        print!("{person}: ");
        let run = |list: &[Vec<f32>], gain, bass| list.iter().filter(|s| warns(&profile, s, gain, bass)).count();
        let n: Vec<Vec<f32>> = normal.iter().skip(1).step_by(2).cloned().collect();
        let l = loud.clone();
        add("normal", run(&n, 1.0, 0.0), n.len());
        add("normal nah", run(&n, 4.0, 1.5), n.len());
        add("laut", run(&l, 1.0, 0.0), l.len());
        add("laut leiser gestellt", run(&l, 0.4, 0.0), l.len());
        let over = |list: &[Vec<f32>], over| list.iter().filter(|s| warns(&profile, s, overdrive(s, over), 0.0)).count();
        add("normal uebersteuert", over(&n, 3.0), n.len());
        add("normal stark uebersteuert", over(&n, 8.0), n.len());
        add("laut uebersteuert", over(&l, 4.0), l.len());
        let wrong: Vec<_> = noises.iter().filter(|(_, s)| warns(&profile, s, 1.0, 0.0)).map(|(n, _)| n.as_str()).collect();
        add("Geraeusch", wrong.len(), noises.len());
        println!("{wrong:?}");
    }
    println!("== {count:?}");
}

#[test]
fn rauschfilter_mit_echten_aufnahmen() {
    if folder().is_none() {
        return;
    }
    let clean = |s: &[f32]| {
        let (mut out, mut c) = (Vec::new(), Cleaner::new(48_000));
        c.push(s, |f| out.extend_from_slice(f));
        out
    };
    let mut groups: BTreeMap<String, Vec<f32>> = BTreeMap::new();
    for kind in ["noise", "whistle", "voice"] {
        for (name, sound) in sounds(kind) {
            let group = if kind == "noise" { name.rsplit_once('_').unwrap().0.to_string() } else { kind.to_string() };
            groups.entry(group).or_default().push(db(&clean(&sound)) - db(&sound));
        }
    }
    for (name, mut gains) in groups {
        gains.sort_by(f32::total_cmp);
        println!("== {name}: Mitte {:.1} dB, schlechtester {:.1} dB", gains[gains.len() / 2], if name == "voice" { gains[0] } else { gains[gains.len() - 1] });
    }
}
