//! Rail motion layer (spec §27).
//!
//! Rail moves the camera along a centripetal Catmull-Rom path by distance.

use crate::motion::{MotionKind, MotionLayer, MotionLayerId};
use crate::track::{CameraKeyframe, Easing};
use anim_core::{FramePos, Rational};

/// Create a rail motion layer.
pub fn rail_layer(
    id: MotionLayerId,
    start: FramePos,
    end: FramePos,
    path: crate::PathId,
    distance: crate::Rational,
    priority: u16,
) -> MotionLayer {
    MotionLayer {
        id,
        kind: MotionKind::Rail { path, distance },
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

/// Evaluate rail at time `at`: returns the distance along the path.
pub fn rail_at(layer: &MotionLayer, at: FramePos) -> Option<crate::Rational> {
    if at.to_f64() >= layer.span.0.to_f64() && at.to_f64() <= layer.span.1.to_f64() {
        match layer.kind {
            MotionKind::Rail { ref distance, .. } => {
                let dt = layer.span.1.to_f64() - layer.span.0.to_f64();
                if dt == 0.0 {
                    Some(*distance)
                } else {
                    let u = (at.to_f64() - layer.span.0.to_f64()) / dt;
                    let u_rat = Rational::new((u * 1000.0) as i128, 1000).unwrap();
                    Some((*distance).checked_mul(u_rat).unwrap())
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
    fn rail_at_in_span() {
        let layer = rail_layer(
            MotionLayerId::from_u64(1),
            FramePos::new(0, Rational::zero()).unwrap(),
            FramePos::new(100, Rational::zero()).unwrap(),
            crate::PathId::from_u64(1),
            Rational::new(100, 1).unwrap(),
            0,
        );
        let at = FramePos::new(50, Rational::zero()).unwrap();
        let result = rail_at(&layer, at).unwrap();
        assert!((result.to_f64() - 50.0).abs() < 1e-5);
    }

    #[test]
    fn rail_at_out_of_span() {
        let layer = rail_layer(
            MotionLayerId::from_u64(1),
            FramePos::new(0, Rational::zero()).unwrap(),
            FramePos::new(100, Rational::zero()).unwrap(),
            crate::PathId::from_u64(1),
            Rational::new(100, 1).unwrap(),
            0,
        );
        let at = FramePos::new(200, Rational::zero()).unwrap();
        assert!(rail_at(&layer, at).is_none());
    }
}
