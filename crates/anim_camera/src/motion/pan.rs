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
///
/// The result HOLDS at the endpoints: before the span the pan has not
/// started (0 delta), after the span the full delta is held. Returning
/// None outside the span made the composed camera snap the entire pan
/// delta backwards one frame after the last key (ADR-0022 T2.d item 16).
pub fn pan_at(layer: &MotionLayer, at: FramePos) -> Option<crate::Rational> {
    match layer.kind {
        MotionKind::Pan { ref delta } => {
            let dt = layer.span.1.to_f64() - layer.span.0.to_f64();
            if dt == 0.0 {
                Some(*delta)
            } else {
                let u = ((at.to_f64() - layer.span.0.to_f64()) / dt).clamp(0.0, 1.0);
                let u_rat = Rational::new((u * 1000.0) as i128, 1000).unwrap();
                delta.checked_mul(u_rat).ok()
            }
        }
        _ => None,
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
    fn pan_at_out_of_span_holds() {
        let layer = pan_layer(
            MotionLayerId::from_u64(1),
            FramePos::new(0, Rational::zero()).unwrap(),
            FramePos::new(100, Rational::zero()).unwrap(),
            90.0,
            0,
        );
        // The PRE-fix test asserted is_none() here — pinning the bug
        // that made the finished pan vanish (ADR-0022 T2.d item 16).
        let after = pan_at(&layer, FramePos::new(200, Rational::zero()).unwrap())
            .expect("a finished pan holds its delta");
        assert!((after.to_f64() - 90.0).abs() < 1e-6, "{after}");
        let before = pan_at(&layer, FramePos::new(-20, Rational::zero()).unwrap())
            .expect("an unstarted pan evaluates as zero");
        assert!(before.to_f64().abs() < 1e-6, "{before}");
    }
}
