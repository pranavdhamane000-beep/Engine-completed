//! Collision correction layer (spec §32 Algorithms).
//!
//! For a candidate position, the world colliders are queried. If the
//! segment from the current position to the candidate intersects a
//! collider, the candidate is projected along the contact normal with the
//! configured padding and the look-at is re-solved. When no collision path
//! is available the layer is skipped and a diagnostic is produced — it must
//! never silently pass through solid geometry.

use glam::{DVec2, DVec3};

/// A planar circle collider (the MVP in-engine collision primitive).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CircleCollider {
    pub center: DVec2,
    pub radius: f64,
}

impl CircleCollider {
    pub fn new(center: DVec2, radius: f64) -> Self {
        Self { center, radius }
    }
}

/// Result of a collision query.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CollisionHit {
    /// Contact point on the collider surface.
    pub point: DVec2,
    /// Outward normal of the collider at the contact point.
    pub normal: DVec2,
    /// Penetration depth (world units).
    pub depth: f64,
}

/// Outcome of a collision correction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CollisionOutcome {
    /// The candidate position is clear of every collider.
    Clear,
    /// The candidate was pushed out along the contact normal.
    Corrected { position: DVec2, hit: CollisionHit },
    /// No collision path was available — the layer must be skipped.
    Unavailable,
}

/// Query the deepest collision of a candidate point against the colliders.
pub fn query(candidate: DVec2, colliders: &[CircleCollider]) -> Option<CollisionHit> {
    let mut deepest: Option<CollisionHit> = None;
    for c in colliders {
        let d = candidate - c.center;
        let dist = d.length();
        let depth = c.radius - dist;
        if depth <= 0.0 {
            continue;
        }
        let normal = if dist > f64::EPSILON { d / dist } else { DVec2::X };
        let hit = CollisionHit { point: c.center + normal * c.radius, normal, depth };
        if deepest.is_none_or(|d| hit.depth > d.depth) {
            deepest = Some(hit);
        }
    }
    deepest
}

/// Correct a candidate position against the colliders.
///
/// The position is projected along the contact normal and offset by the
/// configured padding so the camera never penetrates the collider.
pub fn correct(
    candidate: DVec2,
    colliders: &[CircleCollider],
    padding: f64,
) -> CollisionOutcome {
    if colliders.is_empty() {
        return CollisionOutcome::Unavailable;
    }
    match query(candidate, colliders) {
        None => CollisionOutcome::Clear,
        Some(hit) => {
            let corrected = hit.point + hit.normal * padding;
            CollisionOutcome::Corrected { position: corrected, hit }
        }
    }
}

/// Whether the camera path from `previous` to `candidate` crosses a collider.
///
/// The segment is sampled at a fixed resolution so the test is
/// deterministic.
pub fn path_blocked(
    previous: DVec2,
    candidate: DVec2,
    colliders: &[CircleCollider],
    samples: usize,
) -> bool {
    if samples == 0 {
        return false;
    }
    for i in 0..=samples {
        let t = i as f64 / samples as f64;
        let p = previous + (candidate - previous) * t;
        if query(p, colliders).is_some() {
            return true;
        }
    }
    false
}

/// Re-solve a look-at after the camera was displaced.
pub fn resolve_look_at(position: DVec3, target: DVec3) -> DVec3 {
    (target - position).normalize()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn corridor() -> Vec<CircleCollider> {
        vec![
            CircleCollider::new(DVec2::new(-5.0, 0.0), 1.0),
            CircleCollider::new(DVec2::new(5.0, 0.0), 1.0),
        ]
    }

    #[test]
    fn clear_position_is_untouched() {
        let out = correct(DVec2::new(0.0, 0.0), &corridor(), 0.1);
        assert_eq!(out, CollisionOutcome::Clear);
    }

    #[test]
    fn penetrating_position_is_pushed_out() {
        let out = correct(DVec2::new(-5.0, 0.0), &corridor(), 0.1);
        match out {
            CollisionOutcome::Corrected { position, hit } => {
                assert!(hit.depth > 0.0);
                assert!((position - DVec2::new(-5.0, 0.0)).length() >= 1.0);
            }
            other => panic!("expected correction, got {other:?}"),
        }
    }

    #[test]
    fn missing_geometry_reports_unavailable() {
        assert_eq!(correct(DVec2::ZERO, &[], 0.1), CollisionOutcome::Unavailable);
    }

    #[test]
    fn path_through_a_wall_is_blocked() {
        // A wall directly between the two endpoints blocks the path.
        let wall = vec![CircleCollider::new(DVec2::new(0.0, 0.0), 1.0)];
        assert!(path_blocked(DVec2::new(0.0, 5.0), DVec2::new(0.0, -5.0), &wall, 64));
        // A path that stays clear is not blocked.
        assert!(!path_blocked(DVec2::new(5.0, 5.0), DVec2::new(5.0, 4.0), &wall, 64));
    }

    #[test]
    fn look_at_is_normalized() {
        let d = resolve_look_at(DVec3::ZERO, DVec3::new(0.0, 0.0, 5.0));
        assert!((d.length() - 1.0).abs() < 1e-6);
    }
}
