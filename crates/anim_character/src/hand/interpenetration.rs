//! Interpenetration diagnostics (spec §40 Algorithms).
//!
//! Capsule proxies are used for digit segments, the palm and prop collision
//! volumes. The worst penetration depth, pair IDs and severity are reported.
//! Optional soft correction is bounded to a configured maximum angular delta
//! and may be disabled for strict deterministic review.

use serde::{Deserialize, Serialize};

/// Severity of an interpenetration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PenetrationSeverity {
    None = 0,
    Minor = 1,
    Moderate = 2,
    Severe = 3,
}

/// A capsule proxy (a segment with a radius).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CapsuleProxy {
    pub id: u64,
    /// Segment start.
    pub a: glam::DVec3,
    /// Segment end.
    pub b: glam::DVec3,
    /// Capsule radius.
    pub radius: f64,
}

impl CapsuleProxy {
    pub fn new(id: u64, a: glam::DVec3, b: glam::DVec3, radius: f64) -> Self {
        Self { id, a, b, radius }
    }
}

/// A reported interpenetration.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PenetrationReport {
    /// Id of the first proxy.
    pub first_id: u64,
    /// Id of the second proxy.
    pub second_id: u64,
    /// Penetration depth in world units.
    pub depth: f64,
    pub severity: PenetrationSeverity,
}

/// Bounded soft-correction configuration.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SoftCorrectionConfig {
    /// Whether soft correction is applied at all.
    pub enabled: bool,
    /// Maximum angular delta per correction, in radians.
    pub max_angular_delta: f64,
}

impl Default for SoftCorrectionConfig {
    fn default() -> Self {
        Self { enabled: false, max_angular_delta: 0.05 }
    }
}

/// Squared distance from a point to a segment.
fn point_segment_distance_sq(p: glam::DVec3, a: glam::DVec3, b: glam::DVec3) -> f64 {
    let ab = b - a;
    let len_sq = ab.length_squared();
    if len_sq <= f64::EPSILON {
        return (p - a).length_squared();
    }
    let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    let closest = a + ab * t;
    (p - closest).length_squared()
}

/// Penetration depth between two capsule proxies.
///
/// Zero when the capsules do not overlap.
pub fn capsule_penetration(a: &CapsuleProxy, b: &CapsuleProxy) -> f64 {
    // Sample the second capsule's endpoints and the first's against the
    // other's segment — a deterministic approximation of the true minimum.
    let mut min_dist_sq = f64::INFINITY;
    for p in [a.a, a.b] {
        min_dist_sq = min_dist_sq.min(point_segment_distance_sq(p, b.a, b.b));
    }
    for p in [b.a, b.b] {
        min_dist_sq = min_dist_sq.min(point_segment_distance_sq(p, a.a, a.b));
    }
    let surface = a.radius + b.radius;
    (surface - min_dist_sq.sqrt()).max(0.0)
}

/// Severity of a penetration depth.
pub fn severity_of(depth: f64) -> PenetrationSeverity {
    if depth <= 0.0 {
        PenetrationSeverity::None
    } else if depth < 0.001 {
        PenetrationSeverity::Minor
    } else if depth < 0.005 {
        PenetrationSeverity::Moderate
    } else {
        PenetrationSeverity::Severe
    }
}

/// Run bounded interpenetration diagnostics over a set of proxies.
///
/// The worst penetration is reported first; the rest follow in canonical
/// proxy order.
pub fn diagnose(proxies: &[CapsuleProxy]) -> Vec<PenetrationReport> {
    let mut reports = Vec::new();
    for i in 0..proxies.len() {
        for j in (i + 1)..proxies.len() {
            let depth = capsule_penetration(&proxies[i], &proxies[j]);
            if depth > 0.0 {
                reports.push(PenetrationReport {
                    first_id: proxies[i].id,
                    second_id: proxies[j].id,
                    depth,
                    severity: severity_of(depth),
                });
            }
        }
    }
    // Worst first, then stable by id.
    reports.sort_by(|a, b| {
        b.depth
            .partial_cmp(&a.depth)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.first_id.cmp(&b.first_id))
            .then(a.second_id.cmp(&b.second_id))
    });
    reports
}

/// Bounded soft correction of a joint angle.
///
/// The correction is clamped to the configured maximum angular delta and is
/// skipped entirely when disabled.
pub fn soft_correct(angle: f64, desired: f64, config: &SoftCorrectionConfig) -> f64 {
    if !config.enabled {
        return angle;
    }
    let delta =
        (desired - angle).clamp(-config.max_angular_delta, config.max_angular_delta);
    angle + delta
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec3;

    #[test]
    fn overlapping_capsules_report_depth() {
        let a = CapsuleProxy::new(1, DVec3::ZERO, DVec3::X, 0.1);
        let b = CapsuleProxy::new(
            2,
            DVec3::new(0.05, 0.0, 0.0),
            DVec3::new(0.15, 0.0, 0.0),
            0.1,
        );
        let depth = capsule_penetration(&a, &b);
        assert!(depth > 0.0);
    }

    #[test]
    fn separated_capsules_do_not_penetrate() {
        let a = CapsuleProxy::new(1, DVec3::ZERO, DVec3::X, 0.05);
        let b = CapsuleProxy::new(
            2,
            DVec3::new(0.0, 5.0, 0.0),
            DVec3::new(1.0, 5.0, 0.0),
            0.05,
        );
        assert!(capsule_penetration(&a, &b).abs() < 1e-12);
    }

    #[test]
    fn diagnostics_are_worst_first_and_stable() {
        let proxies = vec![
            CapsuleProxy::new(1, DVec3::ZERO, DVec3::X, 0.1),
            CapsuleProxy::new(
                2,
                DVec3::new(0.05, 0.0, 0.0),
                DVec3::new(0.15, 0.0, 0.0),
                0.1,
            ),
            CapsuleProxy::new(
                3,
                DVec3::new(0.08, 0.0, 0.0),
                DVec3::new(0.18, 0.0, 0.0),
                0.1,
            ),
        ];
        let r1 = diagnose(&proxies);
        let r2 = diagnose(&proxies);
        assert_eq!(r1, r2);
        assert!(r1[0].depth >= r1[1].depth);
    }

    #[test]
    fn severity_thresholds() {
        assert_eq!(severity_of(0.0), PenetrationSeverity::None);
        assert_eq!(severity_of(0.0005), PenetrationSeverity::Minor);
        assert_eq!(severity_of(0.002), PenetrationSeverity::Moderate);
        assert_eq!(severity_of(0.01), PenetrationSeverity::Severe);
    }

    #[test]
    fn soft_correction_is_bounded_and_optional() {
        let config = SoftCorrectionConfig { enabled: true, max_angular_delta: 0.1 };
        let corrected = soft_correct(0.0, 1.0, &config);
        assert!((corrected - 0.1).abs() < 1e-12);

        let disabled = SoftCorrectionConfig::default();
        assert!(soft_correct(0.0, 1.0, &disabled).abs() < 1e-12);
    }
}
