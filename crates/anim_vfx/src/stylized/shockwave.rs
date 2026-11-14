//! Shockwave (spec §29 Shockwave).
//!
//! An expanding ring from an impact. The radius grows analytically over
//! the wave's life and the intensity decays; neither depends on accumulated
//! float time.

use anim_core::FramePos;
use glam::DVec2;
use serde::{Deserialize, Serialize};

/// The shockwave duration in seconds.
pub const SHOCKWAVE_DURATION_SECONDS: f64 = 0.4;

/// An expanding ring from an impact.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShakeWave {
    pub position: DVec2,
    pub radius: f64,
    pub max_radius: f64,
    pub intensity: f64,
    pub frame: FramePos,
}

impl ShakeWave {
    pub fn new(
        position: DVec2,
        radius: f64,
        max_radius: f64,
        intensity: f64,
        frame: FramePos,
    ) -> Self {
        Self { position, radius, max_radius, intensity, frame }
    }

    /// The normalized life of the wave at a frame, 0..1.
    pub fn t_at(&self, at: FramePos) -> f64 {
        let elapsed = at.to_f64() - self.frame.to_f64();
        if elapsed < 0.0 {
            return 0.0;
        }
        (elapsed / SHOCKWAVE_DURATION_SECONDS).clamp(0.0, 1.0)
    }

    /// The radius of the wave at a frame.
    ///
    /// The radius grows from the authored radius to the maximum with an
    /// ease-out — the ring decelerates as it expands.
    pub fn radius_at(&self, at: FramePos) -> f64 {
        let t = self.t_at(at);
        let eased = 1.0 - (1.0 - t) * (1.0 - t);
        self.radius + (self.max_radius - self.radius) * eased
    }

    /// The intensity of the wave at a frame.
    pub fn intensity_at(&self, at: FramePos) -> f64 {
        let t = self.t_at(at);
        ((1.0 - t) * self.intensity.clamp(0.0, 1.0)).max(0.0)
    }

    /// Whether the wave is still alive at a frame.
    pub fn is_alive(&self, at: FramePos) -> bool {
        let elapsed = at.to_f64() - self.frame.to_f64();
        (0.0..=SHOCKWAVE_DURATION_SECONDS).contains(&elapsed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave() -> ShakeWave {
        ShakeWave::new(DVec2::ZERO, 5.0, 100.0, 0.8, FramePos::from_f64(12.0))
    }

    #[test]
    fn the_radius_expands_towards_the_maximum() {
        let w = wave();
        let r0 = w.radius_at(FramePos::from_f64(12.0));
        let r1 = w.radius_at(FramePos::from_f64(12.2));
        assert!(r1 > r0);
        assert!(r1 <= w.max_radius + 1e-9);
    }

    #[test]
    fn the_intensity_decays() {
        let w = wave();
        let i0 = w.intensity_at(FramePos::from_f64(12.0));
        let i1 = w.intensity_at(FramePos::from_f64(12.2));
        assert!(i1 < i0);
        assert!(w.intensity_at(FramePos::from_f64(100.0)).abs() < 1e-12);
    }

    #[test]
    fn the_wave_is_not_alive_before_its_frame() {
        let w = wave();
        assert!(!w.is_alive(FramePos::from_f64(11.0)));
        assert!(w.is_alive(FramePos::from_f64(12.0)));
        assert!(!w.is_alive(FramePos::from_f64(100.0)));
    }
}
