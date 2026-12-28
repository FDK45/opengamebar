//! Measurement with real recordings. Their licences keep them out of the project; see CONTRIBUTING.md.
//! OPENGAMEBAR_SOUNDS points to a folder with voice/, noise/ and whistle/ (WAV, 16 bit, mono, any sample rate).
use opengamebar::effort::Sound;
use opengamebar::filter::{Cleaner, Resampler};
use opengamebar::rules::Alarm;
use opengamebar::strong::Strong;
use opengamebar::voice::{Block, Detector, Ear, Learned, Lesson};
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
            // take the rate from the file: read as 48 kHz, 16 kHz recordings sound like Mickey Mouse
            let rate = u32::from_le_bytes(data[24..28].try_into().unwrap());
            assert_eq!((data[22], data[34]), (1, 16), "{:?}: mono, 16 bit", f.path());
            let start = data.windows(4).position(|w| w == b"data").unwrap() + 8;
            let samples: Vec<f32> = data[start..].as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
            let mut sound = Vec::new();
            Resampler::new(rate, 48_000).push(&samples, &mut sound);
            (f.path().file_stem().unwrap().to_string_lossy().into_owned(), sound)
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

/// Runs through detection as in the app. true = warning
fn warns(normal: &Sound, sound: &[f32], gain: f32, bass: f32) -> bool {
    judge(normal, sound, gain, bass).0
}

/// (detected, edge glows)
fn judge(normal: &Sound, sound: &[f32], gain: f32, bass: f32) -> (bool, bool) {
    let (mut detector, start, mut low) = (Detector::default(), Instant::now(), 0.0);
    let (mut alarm, mut heard, mut shown) = (Alarm::default(), false, false);
    let near: Vec<f32> = sound
        .iter()
        .map(|s| {
            low += 0.026 * (s * gain - low); // close talking boosts everything below 200 Hz
            (s * gain + bass * low).clamp(-1.0, 1.0)
        })
        .collect();
    for (i, block) in blocks(&near).iter().enumerate() {
        detector.update(start + Duration::from_millis(50 * i as u64), block, Some(normal), opengamebar::config::Config::default().loud_limit, false);
        heard |= detector.loud.is_some();
        shown |= alarm.update(0.05, detector.loud, opengamebar::config::Config::default().loud_growth) > 0.0;
    }
    (heard, shown)
}

/// Gain at which the loudest parts exceed full scale by `over`
fn overdrive(sound: &[f32], over: f32) -> f32 {
    over / sound.iter().fold(0.01_f32, |a, s| a.max(s.abs()))
}

#[test]
fn too_loud_with_real_voices() {
    if folder().is_none() {
        return;
    }
    let mut people: BTreeMap<String, [Vec<Vec<f32>>; 2]> = BTreeMap::new();
    for (name, sound) in sounds("voice") {
        people.entry(name[..4].into()).or_default()[name.contains("_ANG_") as usize].push(sound);
    }
    let noises: Vec<_> = sounds("noise").into_iter().chain(sounds("whistle")).collect();
    let mut count: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    let mut unheard = 0;
    for (person, [normal, loud]) in &people {
        // calibrate with one half of the normal sentences, test with the other
        let learned: Vec<Block> = normal.iter().step_by(2).flat_map(|s| blocks(s)).collect();
        // as in the app: keep talking until it is enough
        let (mut lesson, mut time) = (Lesson::default(), Duration::ZERO);
        let mut speech = learned.iter().cycle();
        let profile = loop {
            match lesson.state(time) {
                Learned::Done(profile) => break Some(profile),
                Learned::TooLittle => break None,
                Learned::Listening(_) => lesson.push(speech.next().unwrap()),
            }
            time += Duration::from_millis(50);
        };
        let Some(profile) = profile else {
            println!("{person}: too little voice detected after {} s", time.as_secs());
            unheard += 1;
            continue;
        };
        print!("calibrated after {:.0} s, ", time.as_secs_f32());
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
        add("normal close", run(&n, 4.0, 1.5), n.len());
        add("loud", run(&l, 1.0, 0.0), l.len());
        add("loud visible", l.iter().filter(|s| judge(&profile, s, 1.0, 0.0).1).count(), l.len());
        add("loud turned down", run(&l, 0.4, 0.0), l.len());
        let over = |list: &[Vec<f32>], over| list.iter().filter(|s| warns(&profile, s, overdrive(s, over), 0.0)).count();
        add("normal clipped", over(&n, 3.0), n.len());
        add("normal heavily clipped", over(&n, 8.0), n.len());
        add("loud clipped", over(&l, 4.0), l.len());
        let wrong: Vec<_> = noises.iter().filter(|(_, s)| warns(&profile, s, 1.0, 0.0)).map(|(n, _)| n.as_str()).collect();
        add("noise", wrong.len(), noises.len());
        println!("{wrong:?}");
    }
    println!("== {count:?}");
    assert_eq!(unheard, 0, "every voice can be calibrated");
    let share = |what: &str| count[what].0 as f32 / count[what].1 as f32;
    for what in ["loud", "loud turned down", "loud clipped"] {
        assert!(share(what) > 0.6, "{what}: {:.2}", share(what));
    }
    for what in ["normal", "normal close", "normal clipped", "normal heavily clipped", "noise"] {
        assert!(share(what) < 0.15, "{what}: {:.2}", share(what));
    }
}

#[test]
fn noise_filter_with_real_recordings() {
    measure(false);
}

#[test]
fn strong_noise_filter_with_real_recordings() {
    measure(true);
}

fn measure(strong: bool) {
    if folder().is_none() {
        return;
    }
    let clean = |s: &[f32]| {
        let (mut out, mut c) = (Vec::new(), Cleaner::with(48_000, strong.then(|| Strong::new().unwrap())));
        c.push(s, |f| out.extend_from_slice(f));
        out
    };
    let mut groups: BTreeMap<String, Vec<f32>> = BTreeMap::new();
    for kind in ["noise", "whistle", "voice"] {
        let all = sounds(kind);
        let several = |part: &[(String, Vec<f32>)]| part.iter().map(|(name, sound)| (name.clone(), db(&clean(sound)) - db(sound))).collect::<Vec<_>>();
        let gains: Vec<_> = std::thread::scope(|s| {
            let parts: Vec<_> = all.chunks(all.len().div_ceil(6).max(1)).map(|part| s.spawn(|| several(part))).collect();
            parts.into_iter().flat_map(|p| p.join().unwrap()).collect()
        });
        for (name, gain) in gains {
            let group = if kind == "noise" { name.rsplit_once('_').unwrap().0.to_string() } else { kind.to_string() };
            groups.entry(group).or_default().push(gain);
        }
    }
    for (name, mut gains) in groups {
        gains.sort_by(f32::total_cmp);
        println!("== {name}: median {:.1} dB, worst {:.1} dB", gains[gains.len() / 2], if name == "voice" { gains[0] } else { gains[gains.len() - 1] });
    }
}
