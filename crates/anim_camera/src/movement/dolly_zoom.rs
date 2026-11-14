//! Dolly zoom layer (spec §32 Algorithms).
//!
//! To maintain a constant projected subject half-height `h`, distance and
//! vertical field of view obey
//!
//! ```text
//! fov(z) = 2 * atan(tan(fov_0 / 2) * z_0 / z)
//! ```
//!
//! Distance, FOV and change rate are clamped *before* the calculation.
//! Near-zero and negative distances are validation errors.

use crate::error::CameraError;

/// Smallest distance the dolly zoom accepts (world units).
pub const MIN_DOLLY_DISTANCE: f64 = 1e-4;

/// Dolly-zoom FOV for a target distance (spec §32 Algorithms).
///
/// `fov(z) = 2 * atan(tan(fov_0 / 2) * z_0 / z)`
pub fn dolly_zoom_fov(base_fov_rad: f64, base_distance: f64, distance: f64) -> f64 {
    if distance <= 0.0 {
        return base_fov_rad;
    }
    2.0 * ((base_fov_rad / 2.0).tan() * base_distance / distance).atan()
}

/// Distance required to project a subject of half-height `h` at `fov_rad`.
pub fn dolly_zoom_distance(target_half_height: f64, fov_rad: f64) -> f64 {
    let t = (fov_rad / 2.0).tan();
    if t.abs() <= f64::EPSILON {
        return 0.0;
    }
    target_half_height / t
}

/// Clamp the camera distance into the configured range.
pub fn clamp_distance(distance: f64, min: f64, max: f64) -> f64 {
    distance.clamp(min.min(max), max.max(min))
}

/// Clamp the per-tick distance change rate (world units per tick).
pub fn clamp_rate(previous: f64, next: f64, max_rate: f64) -> f64 {
    if max_rate <= 0.0 {
        return previous;
    }
    let delta = next - previous;
    if delta.abs() <= max_rate {
        return next;
    }
    previous + delta.signum() * max_rate
}

/// Validate a dolly-zoom distance (spec §32 Error handling).
pub fn validate_distance(distance: f64) -> Result<f64, CameraError> {
    if !distance.is_finite() {
        return Err(CameraError::NonFiniteParameter {
            context: "dolly zoom distance".into(),
            value: distance,
        });
    }
    if distance <= 0.0 {
        return Err(CameraError::NonFiniteParameter {
            context: "dolly zoom distance must be positive".into(),
            value: distance,
        });
    }
    if distance < MIN_DOLLY_DISTANCE {
        return Err(CameraError::NonFiniteParameter {
            context: "dolly zoom distance is near zero".into(),
            value: distance,
        });
    }
    Ok(distance)
}

/// Projected subject half-height at a distance and FOV.
pub fn projected_half_height(_target_half_height: f64, distance: f64, fov_rad: f64) -> f64 {
    distance * (fov_rad / 2.0).tan()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dolly_zoom_keeps_subject_height_constant() {
        let fov_0 = 45.0_f64.to_radians();
        let z_0 = 10.0_f64;
        let h = z_0 * (fov_0 / 2.0).tan();
        for z in [5.0_f64, 10.0, 20.0, 40.0] {
            let fov = dolly_zoom_fov(fov_0, z_0, z);
            let h_z = projected_half_height(h, z, fov);
            assert!((h - h_z).abs() < 1e-9, "h={h} h_z={h_z} z={z}");
        }
    }

    #[test]
    fn distance_round_trips_through_fov() {
        let fov_0 = 50.0_f64.to_radians();
        let z_0 = 12.0_f64;
        let h = projected_half_height(1.0, z_0, fov_0);
        let z = 30.0_f64;
        let fov = dolly_zoom_fov(fov_0, z_0, z);
        let d = dolly_zoom_distance(h, fov);
        assert!((d - z).abs() < 1e-9);
    }

    #[test]
    fn near_zero_distance_is_rejected() {
        assert!(validate_distance(0.0).is_err());
        assert!(validate_distance(-1.0).is_err());
        assert!(validate_distance(1e-9).is_err());
        assert!(validate_distance(5.0).is_ok());
    }

    #[test]
    fn nonfinite_distance_is_rejected() {
        assert!(validate_distance(f64::NAN).is_err());
        assert!(validate_distance(f64::INFINITY).is_err());
    }

    #[test]
    fn rate_clamp_limits_step() {
        assert!((clamp_rate(10.0, 100.0, 1.0) - 11.0).abs() < 1e-12);
        assert!((clamp_rate(10.0, 10.5, 1.0) - 10.5).abs() < 1e-12);
        assert!((clamp_rate(10.0, 100.0, 0.0) - 10.0).abs() < 1e-12);
    }

    #[test]
    fn distance_clamp_respects_bounds() {
        assert!((clamp_distance(50.0, 1.0, 10.0) - 10.0).abs() < 1e-12);
        assert!((clamp_distance(0.5, 1.0, 10.0) - 1.0).abs() < 1e-12);
    }
}
