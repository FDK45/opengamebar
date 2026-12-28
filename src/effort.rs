//! Estimates from the sound of the voice how loud someone is talking: 0 normal, 1 loud, 2 very loud.
//!
//! The level is deliberately ignored, it mostly depends on the distance to the microphone. The comparison
//! is with the same person's normal voice. Trained with `training/`.
use crate::voice::Block;
use realfft::RealFftPlanner;
use std::cell::RefCell;

/// Limits of the frequency bands in Hz
const EDGES: [f32; 11] = [90.0, 200.0, 350.0, 550.0, 800.0, 1100.0, 1500.0, 2000.0, 2700.0, 3600.0, 5000.0];
/// Pitch and the share of each band
pub const COUNT: usize = EDGES.len();
pub type Sound = [f32; COUNT];
/// This many blocks of 50 ms go into one verdict
pub const WINDOW: usize = 16;

/// Energy distribution over the bands in dB relative to the total, plus the pitch in semitones.
pub fn sound(samples: &[f32], rate: u32, pitch: f32) -> Sound {
    thread_local!(static PLANNER: RefCell<RealFftPlanner<f32>> = RefCell::new(RealFftPlanner::new()));
    let size = samples.len();
    let fft = PLANNER.with(|p| p.borrow_mut().plan_fft_forward(size));
    let mut input: Vec<f32> = samples.iter().enumerate().map(|(i, s)| s * (0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / size as f32).cos())).collect();
    let mut spectrum = fft.make_output_vec();
    let mut power = [1e-9_f32; COUNT - 1];
    if fft.process(&mut input, &mut spectrum).is_ok() {
        for (i, value) in spectrum.iter().enumerate() {
            let hz = i as f32 * rate as f32 / size as f32;
            if let Some(band) = EDGES.windows(2).position(|e| (e[0]..e[1]).contains(&hz)) {
                power[band] += value.norm_sqr();
            }
        }
    }
    let total: f32 = power.iter().sum();
    let mut result = [pitch; COUNT];
    for (r, p) in result[1..].iter_mut().zip(power) {
        *r = (10.0 * (p / total).log10()).max(-50.0);
    }
    result
}

pub fn mean<'a>(list: impl Iterator<Item = &'a Sound>) -> Option<Sound> {
    let (mut sum, mut n) = ([0.0; COUNT], 0);
    for s in list {
        sum.iter_mut().zip(s).for_each(|(a, b)| *a += b);
        n += 1;
    }
    (n > 0).then(|| sum.map(|s| s / n as f32))
}

/// How many dB of a voice are left behind a wall, compared with a sound that has everything at 500 Hz.
/// A plain wall holds back 6 dB more with every doubling of the pitch.
fn through_a_wall(sound: &Sound) -> f32 {
    let part = |(share, edges): (&f32, &[f32])| 10_f32.powf(share / 10.0) * (500.0 * 500.0) / (edges[0] * edges[1]);
    10.0 * sound[1..].iter().zip(EDGES.windows(2)).map(part).sum::<f32>().log10()
}

/// Corrects a verdict for listeners behind a wall: a low voice goes through better than a high one that
/// is just as loud. Louder voices are higher on average, which is not to count: the line of that average
/// comes from the training data. Eight dB are about one step from normal to loud.
pub fn behind_a_wall(score: f32, normal: &Sound, window: &[Block]) -> f32 {
    let Some(now) = mean(window.iter().filter_map(|b| b.sound.as_ref())) else {
        return score;
    };
    let usual = 2.74 - 4.45 * score.clamp(0.0, 2.0);
    let more = through_a_wall(&now) - through_a_wall(normal) - usual;
    score + (more / 8.0).clamp(-0.4, 0.4) * ((score - 0.5) / 0.5).clamp(0.0, 1.0)
}

/// Model input: difference to the normal voice and the normal voice itself.
pub fn features(normal: &Sound, now: &Sound, clipped: f32) -> Vec<f32> {
    now.iter().zip(normal).map(|(a, b)| a - b).chain(normal.iter().copied()).chain([clipped]).collect()
}

#[derive(serde::Deserialize)]
struct Model {
    mean: Vec<f32>,
    scale: Vec<f32>,
    hidden: Vec<Vec<f32>>,
    hidden_bias: Vec<f32>,
    out: Vec<f32>,
    out_bias: f32,
}

/// Verdict on a window of voice blocks, about 0 to 2
pub fn estimate(normal: &Sound, window: &[Block]) -> Option<f32> {
    static MODEL: std::sync::LazyLock<Model> = std::sync::LazyLock::new(|| serde_json::from_str(include_str!("effort_model.json")).expect("the model is verified"));
    let now = mean(window.iter().filter_map(|b| b.sound.as_ref()))?;
    let clipped = window.iter().filter(|b| b.clipped).count() as f32 / window.len() as f32;
    let x: Vec<f32> = features(normal, &now, clipped).iter().zip(&MODEL.mean).zip(&MODEL.scale).map(|((x, m), s)| (x - m) / s).collect();
    let dot = |w: &[f32]| w.iter().zip(&x).map(|(a, b)| a * b).sum::<f32>();
    Some(MODEL.hidden.iter().zip(&MODEL.hidden_bias).zip(&MODEL.out).map(|((w, b), o)| (dot(w) + b).tanh() * o).sum::<f32>() + MODEL.out_bias)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A voice with this much in each band, in dB
    fn voice(tilt: f32) -> Block {
        let mut sound: Sound = std::array::from_fn(|i| if i == 0 { 20.0 } else { -tilt * i as f32 });
        let total = 10.0 * sound[1..].iter().map(|x| 10_f32.powf(x / 10.0)).sum::<f32>().log10();
        sound[1..].iter_mut().for_each(|x| *x -= total);
        Block { sound: Some(sound), db: -20.0, pitch: Some(20.0), whistle: false, clipped: false }
    }

    #[test]
    fn behind_a_wall_a_low_voice_counts_more_than_a_high_one() {
        let normal = voice(2.0).sound.unwrap();
        let heard = |score, tilt| behind_a_wall(score, &normal, &[voice(tilt)]);
        let (low, high) = (heard(1.0, 4.0), heard(1.0, -1.0));
        assert!(low > 1.1 && high < 0.9, "{low} {high}");
        assert!((0.6..=1.4).contains(&low) && (0.6..=1.4).contains(&high), "stays a correction");
        assert_eq!(heard(0.4, 6.0), 0.4, "a normal voice is never too loud because of it");
        assert_eq!(behind_a_wall(1.0, &normal, &[]), 1.0);
    }
}
