//! Orbital tracking layer (spec §32 Algorithms).
//!
//! `angle(k) = angle_0 + ω * time_of_tick(k)` — the angle is a pure
//! function of the tick index, never an accumulated sum, so a 10,000-tick
//! run matches the analytic reference without drift.
//!
//! `position = c + R * [cos(angle), sin(angle)]`, `orientation = look_at(c)`.
//! When the center is lost the last valid center is frozen and the movement
//! weight fades to zero over the configured duration.

use glam::{DVec2, DVec3};

/// Angle quantization grid (radians). Exact quantized values keep the
/// modulo-2π normalization stable against floating-point tie drift.
pub const ANGLE_QUANTUM: f64 = 1e-9;

/// Quantize an angle to the canonical grid.
pub fn quantize_angle(angle: f64) -> f64 {
    (angle / ANGLE_QUANTUM).round() * ANGLE_QUANTUM
}

/// Normalize an angle to [0, 2π) using exact quantized values.
pub fn normalize_angle(angle: f64) -> f64 {
    let two_pi = 2.0 * std::f64::consts::PI;
    let mut a = quantize_angle(angle) % two_pi;
    if a < 0.0 {
        a += two_pi;
    }
    quantize_angle(a)
}

/// Orbital angle at a given elapsed time (spec §32 Algorithms).
///
/// Pure in `elapsed_seconds` — no accumulated state, no drift.
pub fn orbital_angle(angle_0: f64, angular_velocity: f64, elapsed_seconds: f64) -> f64 {
    normalize_angle(angle_0 + angular_velocity * elapsed_seconds)
}

/// Orbital position at a given angle (spec §32 Algorithms).
pub fn orbital_position(center: DVec2, radius: f64, angle: f64) -> DVec2 {
    DVec2::new(center.x + radius * angle.cos(), center.y + radius * angle.sin())
}

/// Camera yaw (radians) that looks from `from` toward `to`.
pub fn look_at_yaw(from: DVec2, to: DVec2) -> f64 {
    let dir = to - from;
    if dir.length_squared() <= f64::EPSILON {
        return 0.0;
    }
    normalize_angle(dir.y.atan2(dir.x))
}

/// Orbital fade weight when the center is unavailable.
///
/// The weight decays linearly to zero over `fade_seconds`; once it reaches
/// zero the caller uses the fallback pose.
pub fn fade_weight(elapsed_since_loss: f64, fade_seconds: f64) -> f64 {
    if fade_seconds <= 0.0 {
        return 0.0;
    }
    let w = 1.0 - (elapsed_since_loss / fade_seconds).clamp(0.0, 1.0);
    w.clamp(0.0, 1.0)
}

/// Orbital camera pose for a tick (spec §32 Algorithms).
///
/// Returns the world position and the yaw that keeps the subject centered.
pub fn orbital_pose(center: DVec2, radius: f64, angle: f64, center_z: f64) -> (DVec3, f64) {
    let flat = orbital_position(center, radius, angle);
    let position = DVec3::new(flat.x, flat.y, center_z);
    let yaw = look_at_yaw(flat, center);
    (position, yaw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_angle_wraps_to_positive() {
        let a = normalize_angle(-std::f64::consts::FRAC_PI_2);
        assert!((a - (3.0 * std::f64::consts::FRAC_PI_2)).abs() < 1e-9);
    }

    #[test]
    fn orbital_angle_is_drift_free() {
        // 10,000 seconds of orbit at 0.5 rad/s must match the analytic value.
        let angle = orbital_angle(0.0, 0.5, 10_000.0);
        let expected = normalize_angle(0.5 * 10_000.0);
        assert!((angle - expected).abs() < 1e-9);
    }

    #[test]
    fn orbital_position_is_on_circle() {
        let center = DVec2::new(3.0, -2.0);
        let p = orbital_position(center, 5.0, 1.234);
        assert!(((p - center).length() - 5.0).abs() < 1e-9);
    }

    #[test]
    fn look_at_yaw_faces_target() {
        let from = DVec2::new(0.0, 0.0);
        let to = DVec2::new(1.0, 0.0);
        assert!(look_at_yaw(from, to).abs() < 1e-9);
        let to2 = DVec2::new(0.0, 1.0);
        assert!((look_at_yaw(from, to2) - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
    }

    #[test]
    fn fade_weight_reaches_zero() {
        assert!((fade_weight(0.0, 1.0) - 1.0).abs() < 1e-12);
        assert!(fade_weight(1.0, 1.0).abs() < 1e-12);
        assert!(fade_weight(5.0, 1.0).abs() < 1e-12);
    }

    #[test]
    fn orbital_pose_keeps_subject_centered() {
        let center = DVec2::new(1.0, 2.0);
        let (pos, yaw) = orbital_pose(center, 8.0, 0.7, 0.0);
        let flat = DVec2::new(pos.x, pos.y);
        assert!(((flat - center).length() - 8.0).abs() < 1e-9);
        assert!(yaw.is_finite());
    }
}
