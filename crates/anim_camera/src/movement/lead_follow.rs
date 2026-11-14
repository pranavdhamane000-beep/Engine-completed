//! Lead/follow layer (spec §32).
//!
//! The camera leads the subject by a velocity-derived offset and follows
//! it with a damped lag. Lead and follow are blended by an explicit weight
//! so the animator can bias toward either.

use glam::DVec3;

/// Lead offset derived from subject velocity.
///
/// The lead pushes the camera *ahead* of the subject's motion so the
/// subject stays framed when it moves fast.
pub fn lead_offset(velocity: DVec3, lead_seconds: f64) -> DVec3 {
    if lead_seconds <= 0.0 {
        return DVec3::ZERO;
    }
    velocity * lead_seconds
}
/// Follow target with exponential damping toward the desired position.
///
/// `smoothing` is the retention factor: 0.9 keeps 90% of the previous
/// follow position each tick.
pub fn follow_target(current: DVec3, desired: DVec3, smoothing: f64) -> DVec3 {
    let s = smoothing.clamp(0.0, 1.0);
    current + (desired - current) * (1.0 - s)
}

/// Blend the lead and follow contributions into one camera offset.
pub fn blend_lead_follow(lead: DVec3, follow: DVec3, lead_weight: f64) -> DVec3 {
    let w = lead_weight.clamp(0.0, 1.0);
    lead * w + follow * (1.0 - w)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lead_scales_with_velocity() {
        let v = DVec3::new(10.0, 0.0, 0.0);
        let lead = lead_offset(v, 0.5);
        assert!((lead.x - 5.0).abs() < 1e-6);
        assert!(lead_offset(v, 0.0) == DVec3::ZERO);
    }

    #[test]
    fn follow_converges_to_desired() {
        let mut cur = DVec3::ZERO;
        for _ in 0..500 {
            cur = follow_target(cur, DVec3::new(10.0, 0.0, 0.0), 0.9);
        }
        assert!((cur.x - 10.0).abs() < 1e-3);
    }

    #[test]
    fn blend_weights_sum_to_one() {
        let lead = DVec3::new(10.0, 0.0, 0.0);
        let follow = DVec3::new(0.0, 10.0, 0.0);
        let b = blend_lead_follow(lead, follow, 0.5);
        assert!((b.x - 5.0).abs() < 1e-6);
        assert!((b.y - 5.0).abs() < 1e-6);
    }

    #[test]
    fn blend_is_deterministic() {
        let a = blend_lead_follow(DVec3::X, DVec3::Y, 0.25);
        let b = blend_lead_follow(DVec3::X, DVec3::Y, 0.25);
        assert_eq!(a, b);
    }
}
