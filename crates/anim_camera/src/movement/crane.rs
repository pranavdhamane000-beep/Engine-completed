//! Crane layer (spec §32).
//!
//! Crane moves the camera along a boom arc: a vertical pedestal combined
//! with a horizontal truck, following a versioned easing curve over the
//! configured duration.

use glam::DVec3;

/// Version of the crane easing curve.
pub const CRANE_VERSION: u32 = 1;

/// The displacement produced by a crane move at normalized progress `t`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CraneDelta {
    pub translation: DVec3,
    pub boom_angle: f64,
}

/// Evaluate the crane boom angle at normalized progress `t`.
pub fn crane_boom_angle(boom_angle: f64, t: f64, easing: crate::Easing) -> f64 {
    let t = t.clamp(0.0, 1.0);
    let eased = match easing {
        crate::Easing::Linear => t,
        crate::Easing::Step => {
            if t < 1.0 {
                0.0
            } else {
                1.0
            }
        }
        crate::Easing::EaseIn => t * t,
        crate::Easing::EaseOut => 1.0 - (1.0 - t) * (1.0 - t),
        crate::Easing::EaseInOut => {
            if t < 0.5 {
                2.0 * t * t
            } else {
                1.0 - (-2.0 * t + 2.0).powi(2) / 2.0
            }
        }
    };
    boom_angle * eased
}

/// Evaluate the crane displacement at normalized progress `t`.
///
/// The boom translates up and back along its arc as the angle grows.
pub fn crane_delta(boom_angle: f64, t: f64, easing: crate::Easing) -> CraneDelta {
    let angle = crane_boom_angle(boom_angle, t, easing);
    let rad = angle.to_radians();
    // Boom of unit length: vertical rise sin(angle), horizontal pull cos(angle).
    let translation = DVec3::new(0.0, rad.sin(), rad.cos() - 1.0);
    CraneDelta { translation, boom_angle: angle }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boom_angle_endpoints_are_exact() {
        assert!(crane_boom_angle(0.5, 0.0, crate::Easing::Linear).abs() < 1e-12);
        assert!((crane_boom_angle(0.5, 1.0, crate::Easing::Linear) - 0.5).abs() < 1e-12);
    }

    #[test]
    fn boom_angle_is_monotonic() {
        let mut prev = f64::NEG_INFINITY;
        for i in 0..=50 {
            let v = crane_boom_angle(1.0, i as f64 / 50.0, crate::Easing::EaseInOut);
            assert!(v >= prev);
            prev = v;
        }
    }

    #[test]
    fn delta_starts_at_origin() {
        let d = crane_delta(0.5, 0.0, crate::Easing::Linear);
        assert!(d.translation.length() < 1e-12);
    }

    #[test]
    fn delta_rises_with_the_boom() {
        let d = crane_delta(1.0, 1.0, crate::Easing::Linear);
        assert!(d.translation.y > 0.0);
        assert!(d.boom_angle > 0.0);
    }
}
