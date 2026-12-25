//! Alles Betriebssystem-Spezifische hinter einer gemeinsamen Schnittstelle.
#[cfg(windows)]
mod recorder;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use self::{recorder::Recorder, windows::*};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use self::linux::*;

#[cfg(not(any(windows, target_os = "linux")))]
mod other;
#[cfg(not(any(windows, target_os = "linux")))]
pub use self::other::*;

/// Ein Lautstaerke-Tastendruck, den Windows nicht bekommt.
pub struct Native {
    pub key: u32,
    pub mods: u8,
}

/// Auslastung in Prozent
#[derive(Default, Clone, Copy)]
pub struct Usage {
    pub cpu: f32,
    pub ram: f32,
    pub gpu: Option<f32>,
}

pub const ICON_SIZE: usize = 32;

/// Das Programmsymbol als RGBA: drei Balken auf dunklem Grund, wie im Fenster.
pub fn icon() -> Vec<u8> {
    let mut pixels = Vec::with_capacity(ICON_SIZE * ICON_SIZE * 4);
    for y in 0..ICON_SIZE as i32 {
        for x in 0..ICON_SIZE as i32 {
            let corner = |v: i32| (6 - v).max(v - 25).max(0);
            let inside = corner(x).pow(2) + corner(y).pow(2) <= 36;
            let slider = [(8, 24), (14, 17), (20, 21)].iter().any(|&(top, right)| (top..top + 4).contains(&y) && (7..=right).contains(&x));
            pixels.extend(match (inside, slider) {
                (false, _) => [0, 0, 0, 0],
                (true, true) => [242, 122, 53, 255],
                (true, false) => [31, 31, 33, 255],
            });
        }
    }
    pixels
}
