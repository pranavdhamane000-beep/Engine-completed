//! Whip pan layer (spec §32 Algorithms).
//!
//! A versioned eased yaw trajectory with settle overshoot. The shutter-angle
//! increase is derived from the final angular velocity, so a whip that lands
//! faster opens the shutter further. A whip is bound to a stable cut/segment
//! boundary; if its target segment is overridden the auto whip is suppressed.

// `WHIP_PAN_VERSION` was declared against spec 32's "versioned" wording and
// consumed by nothing: the trajectory has no recorded version field, so a bump
// would have been undetectable in any document. Removed in WP22 Tier 3
// (ADR-0023); the trajectory's shape is pinned by tests instead.

/// Settle overshoot fraction applied after the eased yaw completes.
pub const SETTLE_OVERSHOOT: f64 = 0.08;

/// Eased yaw trajectory of a whip pan (radians).
///
/// `u` is the normalized progress through the whip. The first 75% eases in
/// to the target angle; the remaining 25% applies the settle overshoot and
/// returns exactly to the target.
pub fn whip_yaw(u: f64, arc: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    const OVERSHOOT_START: f64 = 0.75;
    if u <= OVERSHOOT_START {
        let core = u / OVERSHOOT_START;
        let eased = if core < 0.5 {
            2.0 * core * core
        } else {
            1.0 - (-2.0 * core + 2.0).powi(2) / 2.0
        };
        return arc * eased;
    }
    // Settle: overshoot peaks at the middle of the settle window.
    let s = (u - OVERSHOOT_START) / (1.0 - OVERSHOOT_START);
    arc * (1.0 + SETTLE_OVERSHOOT * (std::f64::consts::PI * s).sin())
}

/// Angular velocity (radians per second) at the end of a whip.
///
/// The shutter-angle increase is derived from this value.
pub fn whip_angular_velocity(duration_seconds: f64, arc: f64) -> f64 {
    if duration_seconds <= 0.0 {
        return 0.0;
    }
    (arc * (1.0 + SETTLE_OVERSHOOT)).abs() / duration_seconds
}

/// Shutter-angle multiplier derived from the final angular velocity.
///
/// A faster whip (higher angular velocity) opens the shutter further, up to
/// the configured boost.
pub fn shutter_multiplier(angular_velocity: f64, boost: f64) -> f64 {
    1.0 + boost * angular_velocity.abs().min(1.0)
}

/// Whether an auto whip must be suppressed for the given segment.
///
/// An overridden target segment (manual override present) suppresses the
/// auto whip (spec §32 Algorithms).
pub fn suppress_for_override(has_override: bool) -> bool {
    has_override
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yaw_starts_at_zero_and_ends_at_arc() {
        let arc = 1.5_f64;
        assert!(whip_yaw(0.0, arc).abs() < 1e-12);
        assert!((whip_yaw(1.0, arc) - arc).abs() < 1e-9);
    }

    #[test]
    fn yaw_overshoots_mid_trajectory() {
        let arc = 1.0_f64;
        let mut max_yaw = 0.0_f64;
        for i in 0..=100 {
            let u = i as f64 / 100.0;
            max_yaw = max_yaw.max(whip_yaw(u, arc));
        }
        assert!(max_yaw > arc, "whip must overshoot the target angle");
    }

    #[test]
    fn angular_velocity_scales_with_arc() {
        let slow = whip_angular_velocity(1.0, 1.0);
        let fast = whip_angular_velocity(0.5, 1.0);
        assert!(fast > slow);
        assert!(whip_angular_velocity(0.0, 1.0).abs() < 1e-12);
    }

    #[test]
    fn shutter_multiplier_increases_with_velocity() {
        assert!((shutter_multiplier(0.0, 0.5) - 1.0).abs() < 1e-12);
        assert!(shutter_multiplier(2.0, 0.5) > shutter_multiplier(0.2, 0.5));
    }

    #[test]
    fn override_suppresses_auto_whip() {
        assert!(suppress_for_override(true));
        assert!(!suppress_for_override(false));
    }
}
