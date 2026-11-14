//! Follow specification (spec §27).
//!
//! Follow attaches the camera to a subject with optional predictive lead.
//! Predict subject position as position + velocity * lead. Smooth aim with
//! a critically damped second-order response using canonical time.

use serde::{Deserialize, Serialize};

/// Follow specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FollowSpec {
    pub subject: crate::NodeId,
    pub lead_seconds: crate::Rational,
    pub offset: glam::Vec3,
    pub enabled: bool,
}

impl Default for FollowSpec {
    fn default() -> Self {
        Self {
            subject: crate::NodeId::from_u128(0),
            lead_seconds: crate::Rational::zero(),
            offset: glam::Vec3::ZERO,
            enabled: false,
        }
    }
}

/// Follow aim: compute the camera aim position given subject state.
pub fn follow_aim(
    subject_position: glam::Vec3,
    subject_velocity: glam::Vec3,
    spec: &FollowSpec,
    current_camera_position: glam::Vec3,
    dt: f64,
) -> glam::Vec3 {
    if !spec.enabled {
        return current_camera_position;
    }

    // Predict subject position
    let lead = spec.lead_seconds.num() as f64 / spec.lead_seconds.den() as f64;
    let predicted = subject_position + subject_velocity * lead as f32;

    // Smooth aim with critically damped second-order response
    // Critically damped: x(t) = target + (v0 + w0*t) * exp(-w0*t)
    // with w0 = 2.0 (canonical damping)
    let w0 = 2.0;
    let error = predicted - current_camera_position;
    let smoothed = current_camera_position + error * ((1.0 - (-w0 * dt).exp()) as f32);

    smoothed + spec.offset
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_core::Rational;

    #[test]
    fn follow_disabled_returns_current() {
        let spec = FollowSpec { enabled: false, ..Default::default() };
        let current = glam::Vec3::new(10.0, 5.0, 2.0);
        let result =
            follow_aim(glam::Vec3::ZERO, glam::Vec3::ZERO, &spec, current, 1.0 / 60.0);
        assert!((result - current).length() < 1e-5);
    }

    #[test]
    fn follow_moves_toward_subject() {
        let spec = FollowSpec {
            enabled: true,
            subject: crate::NodeId::from_u128(1),
            lead_seconds: Rational::zero(),
            offset: glam::Vec3::ZERO,
        };
        let current = glam::Vec3::new(0.0, 0.0, 10.0);
        let current_clone = current;
        let subject_pos = glam::Vec3::new(10.0, 0.0, 0.0);
        let result = follow_aim(subject_pos, glam::Vec3::ZERO, &spec, current, 1.0);
        // Should move closer to subject (z decreases, x increases)
        assert!(result.z < current_clone.z);
        assert!(result.x > current_clone.x);
    }

    #[test]
    fn follow_with_lead() {
        let spec = FollowSpec {
            enabled: true,
            subject: crate::NodeId::from_u128(1),
            lead_seconds: Rational::new(1, 1).unwrap(),
            offset: glam::Vec3::ZERO,
        };
        let current = glam::Vec3::ZERO;
        let subject_pos = glam::Vec3::new(0.0, 0.0, 0.0);
        let subject_vel = glam::Vec3::new(10.0, 0.0, 0.0);
        let result = follow_aim(subject_pos, subject_vel, &spec, current, 1.0);
        // Should aim ahead of subject (positive x)
        assert!(result.x > 0.0);
    }
}
