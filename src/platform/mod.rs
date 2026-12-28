//! Everything OS-specific behind a common interface.
#[cfg(windows)]
mod clip;
#[cfg(windows)]
mod encoder;
#[cfg(windows)]
mod player;
#[cfg(windows)]
mod recorder;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use self::{
    clip::{can_hevc, cut_video, video_frames, video_length, video_look},
    player::Player,
    recorder::{Recorder, Replay},
    windows::*,
};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
mod linux_player;
#[cfg(target_os = "linux")]
pub use self::{linux::*, linux_player::Player};

#[cfg(not(any(windows, target_os = "linux")))]
mod other;
#[cfg(not(any(windows, target_os = "linux")))]
pub use self::other::*;

/// A volume key press that Windows does not get.
pub struct Native {
    pub key: u32,
    pub mods: u8,
}

/// Usage in percent
#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub struct Usage {
    pub cpu: f32,
    pub ram: f32,
    pub gpu: Option<f32>,
}

pub const ICON_SIZE: usize = 32;

/// The mark: a bar that is also a gamepad. Left, top, right, bottom, radius
/// on a 32 x 32 grid; orange, dark, orange in turn. The same is in `docs/logo.svg`.
pub const MARK: [(f32, f32, f32, f32, f32, [u8; 3]); 6] = [
    (0.0, 0.0, 32.0, 32.0, 7.0, ORANGE),
    (3.5, 9.0, 28.5, 23.0, 7.0, INK),
    (7.0, 14.7, 14.4, 17.3, 0.4, ORANGE),
    (9.4, 12.3, 12.0, 19.7, 0.4, ORANGE),
    (17.4, 15.6, 21.0, 19.2, 1.8, ORANGE),
    (21.6, 12.6, 25.2, 16.2, 1.8, ORANGE),
];
const ORANGE: [u8; 3] = [242, 122, 53];
const INK: [u8; 3] = [31, 31, 33];

/// The program icon as RGBA, with smoothed edges
pub fn icon() -> Vec<u8> {
    let color = |x: f32, y: f32| {
        MARK.iter().rev().find(|(left, top, right, bottom, r, _)| {
            let dx = (left + r - x).max(x - (right - r)).max(0.0);
            let dy = (top + r - y).max(y - (bottom - r)).max(0.0);
            dx * dx + dy * dy <= r * r
        })
    };
    let mut pixels = Vec::with_capacity(ICON_SIZE * ICON_SIZE * 4);
    for i in 0..ICON_SIZE * ICON_SIZE {
        let hits: Vec<_> = (0..16).filter_map(|k| color((i % ICON_SIZE) as f32 + (k % 4) as f32 / 4.0 + 0.125, (i / ICON_SIZE) as f32 + (k / 4) as f32 / 4.0 + 0.125)).collect();
        for channel in 0..3 {
            pixels.push((hits.iter().map(|h| h.5[channel] as usize).sum::<usize>() / hits.len().max(1)) as u8);
        }
        pixels.push((hits.len() * 255 / 16) as u8);
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_is_an_orange_tile_with_round_corners_and_a_dark_gamepad() {
        let icon = icon();
        let at = |x: usize, y: usize| &icon[(y * ICON_SIZE + x) * 4..][..4];
        assert_eq!(at(0, 0)[3], 0);
        assert_eq!(at(16, 4), [242, 122, 53, 255]);
        assert_eq!(at(16, 11), [31, 31, 33, 255]);
        assert_eq!(at(10, 16), [242, 122, 53, 255]);
    }
}
