//! The strong level of the noise filter: DPDFNet-2 by Ceva, see assets/dpdfnet.
use crate::network::{Network, Tensor};
use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealToComplex};
use std::f32::consts::{FRAC_PI_2, PI};
use std::sync::Arc;
use std::time::{Duration, Instant};

static MODEL: &[u8] = include_bytes!("../assets/dpdfnet/dpdfnet2.model");
pub const LICENSE: &str = include_str!("../assets/dpdfnet/LICENSE");
/// 10 ms at 48 kHz
pub const BLOCK: usize = 480;
const WINDOW: usize = 2 * BLOCK;
/// A block has to be done in 10 ms. From this time on, a game next to it could make it stutter.
const TOO_SLOW: Duration = Duration::from_millis(4);

pub struct Strong {
    network: Network,
    start: Vec<f32>,
    state: Tensor,
    window: Vec<f32>,
    forward: Arc<dyn RealToComplex<f32>>,
    back: Arc<dyn ComplexToReal<f32>>,
    /// The block before
    last: Vec<f32>,
    /// What the block before adds to the next one
    rest: Vec<f32>,
}

impl Strong {
    pub fn new() -> Result<Self, String> {
        let network = Network::read(MODEL)?;
        let list =
            |name: &str| network.about.get(name).map(|l| l.split(',').filter_map(|n| n.trim().parse::<f32>().ok()).collect::<Vec<_>>()).ok_or(format!("the model has no {name}"));
        let mut start = [list("erb_norm_init")?, list("spec_norm_init")?].concat();
        let size = list("state_size")?.first().map_or(0, |n| *n as usize);
        start.resize(size, 0.0);
        let mut plan = realfft::RealFftPlanner::new();
        let sine = |i: usize| (PI * (i as f32 + 0.5) / WINDOW as f32).sin();
        Ok(Strong {
            network,
            state: Tensor::new(&[size], start.clone()),
            start,
            window: (0..WINDOW).map(|i| (FRAC_PI_2 * sine(i) * sine(i)).sin()).collect(),
            forward: plan.plan_fft_forward(WINDOW),
            back: plan.plan_fft_inverse(WINDOW),
            last: vec![0.0; BLOCK],
            rest: vec![0.0; BLOCK],
        })
    }

    /// Can this computer keep up?
    pub fn is_fast_enough(&mut self) -> bool {
        let mut times: Vec<Duration> = (0..25)
            .map(|i| {
                let sound = std::array::from_fn(|k| ((i * BLOCK + k) as f32 * 0.03).sin() * 0.1);
                let start = Instant::now();
                self.clean(&sound);
                start.elapsed()
            })
            .collect();
        times.sort_unstable();
        self.reset();
        times[times.len() / 2] < TOO_SLOW
    }

    fn reset(&mut self) {
        self.state = Tensor::new(&[self.start.len()], self.start.clone());
        self.last.fill(0.0);
        self.rest.fill(0.0);
    }

    /// Takes and returns 10 ms. The result comes 50 ms later than the sound that went in.
    pub fn clean(&mut self, sound: &[f32; BLOCK]) -> [f32; BLOCK] {
        let mut frame: Vec<f32> = self.last.iter().chain(sound).zip(&self.window).map(|(s, w)| s * w).collect();
        self.last.copy_from_slice(sound);
        let mut spectrum = self.forward.make_output_vec();
        let _ = self.forward.process(&mut frame, &mut spectrum); // the sizes are fixed
        let input = Tensor::new(&[1, 1, spectrum.len(), 2], spectrum.iter().flat_map(|c| [c.re, c.im]).collect());
        let mut output = self.network.run(vec![input, std::mem::take(&mut self.state)]).into_iter();
        let (clean, state) = (output.next().unwrap_or_default(), output.next().unwrap_or_default());
        self.state = state;
        if clean.data.iter().any(|x| !x.is_finite()) || self.state.data.iter().any(|x| !x.is_finite()) {
            self.reset(); // never stays broken because of one bad block
            return [0.0; BLOCK];
        }
        spectrum.iter_mut().zip(clean.data.as_chunks().0).for_each(|(c, [re, im])| *c = Complex::new(*re, *im));
        // these two have no phase
        spectrum[0].im = 0.0;
        spectrum[BLOCK].im = 0.0;
        let _ = self.back.process(&mut spectrum, &mut frame);
        frame.iter_mut().zip(&self.window).for_each(|(s, w)| *s *= w / WINDOW as f32);
        let out = std::array::from_fn(|i| self.rest[i] + frame[i]);
        self.rest.copy_from_slice(&frame[BLOCK..]);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    const LENGTH: usize = 48_000 * 3 / 2;

    /// An artificial voice: overtones, shaped by a mouth that moves between two vowels four times a second
    fn voice() -> Vec<f32> {
        let mouth = [(700.0, 300.0, 80.0, 1.0), (1200.0, 2300.0, 110.0, 0.6), (2600.0, 3000.0, 160.0, 0.35), (3500.0, 3500.0, 250.0, 0.2)];
        let sound = |i: usize| {
            let t = i as f32 / 48_000.0;
            let turns = 130.0 * t - 15.0 / (TAU * 3.1) * (TAU * 3.1 * t).cos();
            let open = 0.5 - 0.5 * (TAU * 2.0 * t).cos();
            let overtone = |n: i32| {
                let height = |(from, to, width, loud): (f32, f32, f32, f32)| loud / (1.0 + ((n as f32 * 130.0 - from - (to - from) * open) / width).powi(2));
                (TAU * (turns * n as f32).fract()).sin() * mouth.into_iter().map(height).sum::<f32>() / (n as f32).powf(0.3)
            };
            (1..40).map(overtone).sum::<f32>() * ((TAU * 4.0 * t).sin() * 1.5 + 0.6).clamp(0.0, 1.0) * 0.15
        };
        (0..LENGTH).map(sound).collect()
    }

    fn db(s: &[f32]) -> f32 {
        10.0 * (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32 + 1e-12).log10()
    }

    #[test]
    fn keeps_a_voice_and_removes_a_buzz() {
        let mut strong = Strong::new().unwrap();
        let mut clean = |sound: &[f32]| sound.as_chunks().0.iter().flat_map(|b| strong.clean(b)).collect::<Vec<f32>>();
        let voice = voice();
        let out = clean(&voice);
        let loss = db(&out[24_000..]) - db(&voice[24_000..]);
        assert!(loss.abs() < 4.0, "{loss:.1} dB");
        let same = |late: usize| out[24_000 + late..].iter().zip(&voice[24_000..]).map(|(a, b)| a * b).sum::<f32>();
        let late = (0..4_000).step_by(4).max_by(|a, b| same(*a).total_cmp(&same(*b))).unwrap();
        assert!(late.abs_diff(2_400) < 20, "{late} instead of 50 ms late");

        let buzz: Vec<f32> = (0..LENGTH).map(|i| (1..18).map(|n| (TAU * (140 * n * i % 48_000) as f32 / 48_000.0).sin() / n as f32).sum::<f32>() * 0.1).collect();
        assert!(db(&clean(&buzz)[24_000..]) < db(&buzz) - 40.0);
        clean(&[f32::NAN; BLOCK]);
        assert!(db(&clean(&voice)[24_000..]) > db(&out[24_000..]) - 3.0, "recovers from a broken block");
    }
}
