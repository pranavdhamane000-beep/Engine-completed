//! Pan motion layer (spec §27).
//!
//! Pan rotates the camera around its local Y axis by a delta angle.

use crate::motion::{MotionKind, MotionLayer, MotionLayerId};
use crate::track::{CameraKeyframe, Easing};
use anim_core::{FramePos, Rational};

/// Create a pan motion layer.
pub fn pan_layer(
    id: MotionLayerId,
    start: FramePos,
    end: FramePos,
    delta_degrees: f64,
    priority: u16,
) -> MotionLayer {
    MotionLayer {
        id,
        kind: MotionKind::Pan {
            delta: Rational::new((delta_degrees * 1000.0) as i128, 1000).unwrap(),
        },
        span: (start, end),
        amount: CameraKeyframe {
            time: start,
            position: glam::Vec3::ZERO,
            rotation: glam::Quat::IDENTITY,
            roll: 0.0,
            fov_vertical: Rational::new(45, 1).unwrap(),
            easing: Easing::Linear,
        },
        reference: crate::component::FrameReference::CameraLocal,
        priority,
    }
}

/// Evaluate pan at time `at`: returns the cumulative pan angle within the span.
pub fn pan_at(layer: &MotionLayer, at: FramePos) -> Option<crate::Rational> {
    if at.to_f64() >= layer.span.0.to_f64() && at.to_f64() <= layer.span.1.to_f64() {
        match layer.kind {
            MotionKind::Pan { ref delta } => {
                let dt = layer.span.1.to_f64() - layer.span.0.to_f64();
                if dt == 0.0 {
                    Some(*delta)
                } else {
                    let u = (at.to_f64() - layer.span.0.to_f64()) / dt;
                    let u_rat = Rational::new((u * 1000.0) as i128, 1000).unwrap();
                    Some((*delta).checked_mul(u_rat).unwrap())
                }
            }
            _ => None,
        }
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::MotionLayerId;
    use anim_core::{FramePos, Rational};

    #[test]
    fn pan_at_in_span() {
        let layer = pan_layer(
            MotionLayerId::from_u64(1),
            FramePos::new(0, Rational::zero()).unwrap(),
            FramePos::new(100, Rational::zero()).unwrap(),
            90.0,
            0,
        );
        let at = FramePos::new(50, Rational::zero()).unwrap();
        let result = pan_at(&layer, at).unwrap();
        assert!((result.to_f64() - 45.0).abs() < 1e-5, "got {}", result.to_f64());
    }

    #[test]
    fn pan_at_out_of_span() {
        let layer = pan_layer(
            MotionLayerId::from_u64(1),
            FramePos::new(0, Rational::zero()).unwrap(),
            FramePos::new(100, Rational::zero()).unwrap(),
            90.0,
            0,
        );
        let at = FramePos::new(200, Rational::zero()).unwrap();
        assert!(pan_at(&layer, at).is_none());
    }
}
