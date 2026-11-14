//! Impact flash (spec §29 Impact flash).
//!
//! The flash layers a core, a halo, sparks and a rim envelope, each with an
//! analytic time response. Its peak may reference the same contact frame as
//! the audio, but the audio scheduling stays independent.

use anim_core::FramePos;
use glam::DVec2;
use serde::{Deserialize, Serialize};

/// The flash duration in seconds.
pub const FLASH_DURATION_SECONDS: f64 = 0.25;

/// The analytic envelope of the flash at a normalized time `t` (0..1).
///
/// The core is a sharp spike, the halo is slower, and the rim is the
/// slowest. Each layer has its own analytic response.
pub fn layer_envelope(layer: FlashLayer, t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    match layer {
        // The core: a fast attack, a short decay.
        FlashLayer::Core => (1.0 - t).powi(3),
        // The halo: a slower falloff.
        FlashLayer::Halo => (1.0 - t).powi(2) * (1.0 - t * 0.5),
        // The sparks: a jittery decay.
        FlashLayer::Sparks => (1.0 - t).powi(2),
        // The rim: the slowest response.
        FlashLayer::Rim => 1.0 - t,
    }
}

/// The layers of an impact flash.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FlashLayer {
    /// The bright core.
    Core = 0,
    /// The soft halo around the core.
    Halo = 1,
    /// The spark streaks.
    Sparks = 2,
    /// The outer rim.
    Rim = 3,
}

impl FlashLayer {
    /// Every layer, in the pinned order.
    pub const ALL: [FlashLayer; 4] =
        [FlashLayer::Core, FlashLayer::Halo, FlashLayer::Sparks, FlashLayer::Rim];

    /// The relative intensity of the layer.
    pub fn weight(self) -> f64 {
        match self {
            FlashLayer::Core => 1.0,
            FlashLayer::Halo => 0.6,
            FlashLayer::Sparks => 0.45,
            FlashLayer::Rim => 0.25,
        }
    }
}

/// A contact burst.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImpactFlash {
    pub position: DVec2,
    pub radius: f64,
    pub intensity: f64,
    pub frame: FramePos,
}

impl ImpactFlash {
    pub fn new(position: DVec2, radius: f64, intensity: f64, frame: FramePos) -> Self {
        Self { position, radius, intensity, frame }
    }

    /// The intensity of one layer at a frame.
    ///
    /// The response is analytic in the elapsed time — no accumulated float
    /// time, so the same frame always resolves the same value.
    pub fn layer_intensity(&self, layer: FlashLayer, at: FramePos) -> f64 {
        let elapsed = at.to_f64() - self.frame.to_f64();
        if elapsed < 0.0 {
            return 0.0;
        }
        let t = elapsed / FLASH_DURATION_SECONDS;
        if t > 1.0 {
            return 0.0;
        }
        layer_envelope(layer, t) * layer.weight() * self.intensity.clamp(0.0, 1.0)
    }

    /// The total intensity of all layers at a frame.
    pub fn total_intensity(&self, at: FramePos) -> f64 {
        FlashLayer::ALL.iter().map(|l| self.layer_intensity(*l, at)).sum()
    }

    /// The radius of the flash at a frame — it expands as it fades.
    pub fn radius_at(&self, at: FramePos) -> f64 {
        let elapsed = at.to_f64() - self.frame.to_f64();
        if elapsed < 0.0 {
            return 0.0;
        }
        let t = (elapsed / FLASH_DURATION_SECONDS).clamp(0.0, 1.0);
        self.radius * (0.5 + 0.5 * t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flash() -> ImpactFlash {
        ImpactFlash::new(DVec2::ZERO, 10.0, 1.0, FramePos::from_f64(10.0))
    }

    #[test]
    fn the_flash_peaks_at_the_contact_frame() {
        let f = flash();
        assert!(f.layer_intensity(FlashLayer::Core, FramePos::from_f64(10.0)) > 0.99);
        assert!(f.layer_intensity(FlashLayer::Core, FramePos::from_f64(11.0)) < 1.0);
    }

    #[test]
    fn the_flash_is_zero_before_the_contact() {
        let f = flash();
        assert!(f.layer_intensity(FlashLayer::Core, FramePos::from_f64(9.0)).abs() < 1e-12);
    }

    #[test]
    fn the_flash_is_zero_after_it_fades() {
        let f = flash();
        assert!(
            f.layer_intensity(FlashLayer::Core, FramePos::from_f64(100.0)).abs() < 1e-12
        );
    }

    #[test]
    fn the_layers_have_distinct_responses() {
        let f = flash();
        let at = FramePos::from_f64(10.1);
        let core = f.layer_intensity(FlashLayer::Core, at);
        let rim = f.layer_intensity(FlashLayer::Rim, at);
        assert!(core > rim, "the core must decay faster than the rim");
    }

    #[test]
    fn the_radius_expands_as_it_fades() {
        let f = flash();
        let r0 = f.radius_at(FramePos::from_f64(10.0));
        let r1 = f.radius_at(FramePos::from_f64(10.1));
        assert!(r1 > r0);
    }
}
