//! Transition math shared by the playback recipe and the renderer.
//!
//! Progress is exact project frames; the renderer receives an `f32` only at the
//! GPU boundary. Endpoints are pinned: progress 0 is the outgoing view and
//! progress 1 is the incoming view for every shape.

use anim_core::Rational;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WipeShape {
    Linear,
    Radial,
    Iris,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Transition {
    /// A hard boundary: the incoming view is the only view on its first frame.
    Cut,
    CrossFade {
        progress: Rational,
    },
    Wipe {
        shape: WipeShape,
        progress: Rational,
    },
}

impl Transition {
    pub fn cut() -> Self {
        Self::Cut
    }

    pub fn progress(&self) -> Rational {
        match self {
            Self::Cut => Rational::new(1, 1).expect("one is representable"),
            Self::CrossFade { progress } | Self::Wipe { progress, .. } => *progress,
        }
    }

    pub fn is_cut(&self) -> bool {
        matches!(self, Self::Cut)
    }

    /// Normalised [0, 1] progress as the GPU consumes it.
    pub fn progress_f32(&self) -> f32 {
        self.progress().to_f64().clamp(0.0, 1.0) as f32
    }

    pub fn into_render(self) -> anim_render::SceneTransition {
        let progress = self.progress();
        match self {
            Self::Cut => anim_render::SceneTransition {
                kind: anim_render::SceneTransitionKind::CrossFade,
                progress,
            },
            Self::CrossFade { .. } => anim_render::SceneTransition {
                kind: anim_render::SceneTransitionKind::CrossFade,
                progress,
            },
            Self::Wipe { shape, .. } => anim_render::SceneTransition {
                kind: match shape {
                    WipeShape::Linear => anim_render::SceneTransitionKind::WipeLinear,
                    WipeShape::Radial => anim_render::SceneTransitionKind::WipeRadial,
                    WipeShape::Iris => anim_render::SceneTransitionKind::WipeIris,
                },
                progress,
            },
        }
    }
}

/// CPU reference for the wipe mask. `uv` is normalised pixel coordinates in
/// [0, 1] with the origin at the top-left, matching `position.xy / size` in the
/// WGSL blend. Returns the incoming view's weight.
///
/// This mirrors `face.wgsl::incoming_weight` exactly, including the iris
/// feather, so a test can compare the two at the endpoints without a GPU. The
/// feather width matches the shader constant: `0.01` in normalised units,
/// transition at `clamp((radius - d) / feather + 0.5, 0, 1)`.
pub fn wipe_mask(shape: WipeShape, progress: Rational, uv: (f64, f64)) -> f64 {
    let p = progress.to_f64().clamp(0.0, 1.0);
    if p <= 0.0 {
        return 0.0;
    }
    if p >= 1.0 {
        return 1.0;
    }
    match shape {
        WipeShape::Linear => (uv.0 <= p) as u8 as f64,
        WipeShape::Radial | WipeShape::Iris => {
            let dx = uv.0 - 0.5;
            let dy = uv.1 - 0.5;
            let distance = (dx * dx + dy * dy).sqrt();
            // Reach the corners at progress 1: half the unit square's diagonal.
            let radius = p * std::f64::consts::FRAC_1_SQRT_2;
            if shape == WipeShape::Radial {
                (distance <= radius) as u8 as f64
            } else {
                const FEATHER: f64 = 0.01;
                ((radius - distance) / FEATHER + 0.5).clamp(0.0, 1.0)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ratio(n: i128, d: i128) -> Rational {
        Rational::new(n, d).unwrap()
    }

    #[test]
    fn every_shape_starts_on_the_outgoing_and_ends_on_the_incoming_view() {
        for shape in [WipeShape::Linear, WipeShape::Radial, WipeShape::Iris] {
            for uv in [(0.0, 0.0), (0.5, 0.5), (1.0, 1.0)] {
                assert_eq!(wipe_mask(shape, ratio(0, 1), uv), 0.0);
                assert_eq!(wipe_mask(shape, ratio(1, 1), uv), 1.0);
            }
        }
        assert_eq!(Transition::Cut.progress_f32(), 1.0);
        assert_eq!(Transition::CrossFade { progress: ratio(1, 4) }.progress_f32(), 0.25);
    }

    #[test]
    fn linear_wipe_moves_left_to_right_and_radial_grows_from_the_centre() {
        let half = ratio(1, 2);
        assert_eq!(wipe_mask(WipeShape::Linear, half, (0.1, 0.5)), 1.0);
        assert_eq!(wipe_mask(WipeShape::Linear, half, (0.9, 0.5)), 0.0);
        assert_eq!(wipe_mask(WipeShape::Radial, half, (0.5, 0.5)), 1.0);
        assert_eq!(wipe_mask(WipeShape::Radial, half, (0.0, 0.0)), 0.0);
    }
}
