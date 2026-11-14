//! Dolly motion layer (spec §27).
//!
//! Dolly translates the camera along its local viewing axis (Z).

use crate::motion::{MotionKind, MotionLayer, MotionLayerId};
use crate::track::{CameraKeyframe, Easing};
use anim_core::{FramePos, Rational};

/// Create a dolly motion layer.
pub fn dolly_layer(
    id: MotionLayerId,
    start: FramePos,
    end: FramePos,
    delta: f64,
    priority: u16,
) -> MotionLayer {
    MotionLayer {
        id,
        kind: MotionKind::Dolly { delta },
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

/// Evaluate dolly at time `at`: returns the cumulative dolly distance.
pub fn dolly_at(layer: &MotionLayer, at: FramePos) -> Option<f64> {
    if at.to_f64() >= layer.span.0.to_f64() && at.to_f64() <= layer.span.1.to_f64() {
        match layer.kind {
            MotionKind::Dolly { delta } => {
                let dt = layer.span.1.to_f64() - layer.span.0.to_f64();
                if dt == 0.0 {
                    Some(delta)
                } else {
                    let u = (at.to_f64() - layer.span.0.to_f64()) / dt;
                    Some(delta * u)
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
    fn dolly_at_in_span() {
        let layer = dolly_layer(
            MotionLayerId::from_u64(1),
            FramePos::new(0, Rational::zero()).unwrap(),
            FramePos::new(100, Rational::zero()).unwrap(),
            10.0,
            0,
        );
        let at = FramePos::new(50, Rational::zero()).unwrap();
        let result = dolly_at(&layer, at).unwrap();
        assert!((result - 5.0).abs() < 1e-5);
    }

    #[test]
    fn dolly_at_out_of_span() {
        let layer = dolly_layer(
            MotionLayerId::from_u64(1),
            FramePos::new(0, Rational::zero()).unwrap(),
            FramePos::new(100, Rational::zero()).unwrap(),
            10.0,
            0,
        );
        let at = FramePos::new(200, Rational::zero()).unwrap();
        assert!(dolly_at(&layer, at).is_none());
    }
}
