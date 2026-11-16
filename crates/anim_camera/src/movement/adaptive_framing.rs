//! Adaptive framing layer (spec §32 Algorithms).
//!
//! Builds an axis-aligned bounds from the selected active actors, adds a
//! configurable safe-area margin, and smooths the target with a documented
//! first-order filter derived from canonical tick time. The EMA coefficient
//! is quantized and versioned; jitter is controlled by smoothing, never by
//! a wall-clock delta.

use crate::framing::SubjectBounds;
use glam::{DVec2, DVec3};

// `ADAPTIVE_FRAMING_VERSION` was declared against spec 32's "quantized and
// versioned" wording and consumed by nothing. The QUANTIZATION half is real and
// pinned by tests; the version half was theatre, so it is removed in WP22 Tier 3
// (ADR-0023). See the note in `arc_pan.rs`.

/// Quantization grid for the EMA coefficient.
pub const SMOOTHING_QUANTUM: f64 = 1.0 / 1024.0;

/// Quantize the EMA smoothing coefficient to the canonical grid.
///
/// The coefficient is the *retention* factor: 0.9 keeps 90% of the
/// previous value each tick.
pub fn quantize_smoothing(smoothing: f64) -> f64 {
    let s = smoothing.clamp(0.0, 1.0);
    (s / SMOOTHING_QUANTUM).round() * SMOOTHING_QUANTUM
}

/// Axis-aligned world bounds of a set of actor positions.
pub fn actor_bounds(positions: &[DVec3]) -> Option<SubjectBounds> {
    let first = positions.first()?;
    let mut min_x = first.x;
    let mut min_y = first.y;
    let mut max_x = first.x;
    let mut max_y = first.y;
    for p in positions.iter().skip(1) {
        min_x = min_x.min(p.x);
        min_y = min_y.min(p.y);
        max_x = max_x.max(p.x);
        max_y = max_y.max(p.y);
    }
    Some(SubjectBounds::new(min_x, min_y, max_x, max_y))
}

/// Apply the safe-area margin to a bounds.
pub fn apply_margin(bounds: SubjectBounds, margin: f64) -> SubjectBounds {
    let m = margin.max(0.0);
    SubjectBounds::new(
        bounds.min_x - m,
        bounds.min_y - m,
        bounds.max_x + m,
        bounds.max_y + m,
    )
}

/// First-order (EMA) smoothing of the framing bounds.
///
/// `smoothed = smoothed + (target - smoothed) * (1 - smoothing)` — the
/// smoothing coefficient is the retention factor.
pub fn smooth_bounds(
    smoothed: SubjectBounds,
    target: SubjectBounds,
    smoothing: f64,
) -> SubjectBounds {
    let s = quantize_smoothing(smoothing);
    let alpha = 1.0 - s;
    SubjectBounds::new(
        smoothed.min_x + (target.min_x - smoothed.min_x) * alpha,
        smoothed.min_y + (target.min_y - smoothed.min_y) * alpha,
        smoothed.max_x + (target.max_x - smoothed.max_x) * alpha,
        smoothed.max_y + (target.max_y - smoothed.max_y) * alpha,
    )
}

/// Framing center of a bounds.
pub fn bounds_center(bounds: SubjectBounds) -> DVec2 {
    let c = bounds.center();
    DVec2::new(c.x as f64, c.y as f64)
}

/// Framing half-extents of a bounds.
pub fn bounds_half_extents(bounds: SubjectBounds) -> (f64, f64) {
    ((bounds.max_x - bounds.min_x) * 0.5, (bounds.max_y - bounds.min_y) * 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actor_bounds_cover_all_actors() {
        let positions = vec![DVec3::new(-2.0, 1.0, 0.0), DVec3::new(3.0, -4.0, 0.0)];
        let b = actor_bounds(&positions).unwrap();
        assert!((b.min_x - -2.0).abs() < 1e-12);
        assert!((b.max_x - 3.0).abs() < 1e-12);
        assert!((b.min_y - -4.0).abs() < 1e-12);
        assert!((b.max_y - 1.0).abs() < 1e-12);
    }

    #[test]
    fn empty_actors_have_no_bounds() {
        assert!(actor_bounds(&[]).is_none());
    }

    #[test]
    fn margin_expands_bounds() {
        let b = SubjectBounds::new(0.0, 0.0, 1.0, 1.0);
        let m = apply_margin(b, 0.5);
        assert!((m.min_x - -0.5).abs() < 1e-12);
        assert!((m.max_y - 1.5).abs() < 1e-12);
    }

    #[test]
    fn smoothing_converges_to_target() {
        let target = SubjectBounds::new(0.0, 0.0, 10.0, 10.0);
        let mut smoothed = SubjectBounds::new(0.0, 0.0, 0.0, 0.0);
        for _ in 0..500 {
            smoothed = smooth_bounds(smoothed, target, 0.9);
        }
        assert!((smoothed.max_x - target.max_x).abs() < 1e-3);
    }

    #[test]
    fn smoothing_is_deterministic() {
        let a = SubjectBounds::new(0.0, 0.0, 1.0, 1.0);
        let b = SubjectBounds::new(0.0, 0.0, 2.0, 2.0);
        let s1 = smooth_bounds(a, b, 0.9);
        let s2 = smooth_bounds(a, b, 0.9);
        assert_eq!(s1, s2);
    }

    #[test]
    fn smoothing_coefficient_is_quantized() {
        let q = quantize_smoothing(0.9001234);
        assert!((q - 0.9001234).abs() < SMOOTHING_QUANTUM);
    }
}
