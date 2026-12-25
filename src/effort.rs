//! Schaetzt am Klang der Stimme, wie laut jemand spricht: 0 normal, 1 laut, 2 sehr laut.
//!
//! Der Pegel geht bewusst nicht ein, er haengt vor allem vom Abstand zum Mikrofon ab. Verglichen
//! wird mit der normalen Stimme derselben Person. Trainiert mit `training/`.
use crate::voice::Block;
use realfft::RealFftPlanner;
use std::cell::RefCell;

/// Grenzen der Frequenzbaender in Hz
const EDGES: [f32; 11] = [90.0, 200.0, 350.0, 550.0, 800.0, 1100.0, 1500.0, 2000.0, 2700.0, 3600.0, 5000.0];
/// Stimmhoehe und der Anteil jedes Bandes
pub const COUNT: usize = EDGES.len();
pub type Sound = [f32; COUNT];
/// So viele Bloecke zu 50 ms fliessen in ein Urteil ein
pub const WINDOW: usize = 16;

/// Verteilung der Energie auf die Baender in dB gegen die Summe, dazu die Stimmhoehe in Halbtoenen.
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

/// Eingang des Modells: Abstand zur normalen Stimme und die normale Stimme selbst.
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

/// Urteil ueber ein Fenster von Stimmbloecken, etwa 0 bis 2
pub fn estimate(normal: &Sound, window: &[Block]) -> Option<f32> {
    static MODEL: std::sync::LazyLock<Model> = std::sync::LazyLock::new(|| serde_json::from_str(include_str!("effort_model.json")).expect("Modell ist geprueft"));
    let now = mean(window.iter().filter_map(|b| b.sound.as_ref()))?;
    let clipped = window.iter().filter(|b| b.clipped).count() as f32 / window.len() as f32;
    let x: Vec<f32> = features(normal, &now, clipped).iter().zip(&MODEL.mean).zip(&MODEL.scale).map(|((x, m), s)| (x - m) / s).collect();
    let dot = |w: &[f32]| w.iter().zip(&x).map(|(a, b)| a * b).sum::<f32>();
    Some(MODEL.hidden.iter().zip(&MODEL.hidden_bias).zip(&MODEL.out).map(|((w, b), o)| (dot(w) + b).tanh() * o).sum::<f32>() + MODEL.out_bias)
}
