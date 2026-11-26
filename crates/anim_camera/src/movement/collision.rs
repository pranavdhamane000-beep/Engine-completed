//! Collision correction layer (spec §32 Algorithms).
//!
//! For a candidate position, the world colliders are queried. If the
//! segment from the current position to the candidate intersects a
//! collider, the candidate is projected along the contact normal with the
//! configured padding and the look-at is re-solved. When no collision path
//! is available the layer is skipped and a diagnostic is produced — it must
//! never silently pass through solid geometry.

use anim_project::schema::secondary::{ColliderId, ColliderShape};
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

/// Whether the path crosses a circle. A zero sample count keeps the
/// legacy opt-out. Positive counts select the analytic test.
pub fn path_blocked(
    previous: DVec2,
    candidate: DVec2,
    colliders: &[CircleCollider],
    samples: usize,
) -> bool {
    samples != 0
        && colliders.iter().any(|c| {
            WorldShape::Circle { center: c.center, radius: c.radius }
                .entry(previous, candidate, 0.0)
                .is_some()
        })
}

/// Re-solve a look-at after the camera was displaced.
pub fn resolve_look_at(position: DVec3, target: DVec3) -> DVec3 {
    (target - position).normalize()
}

/// An authored scene collider used for swept planar camera clearance.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraCollider {
    pub id: ColliderId,
    shape: WorldShape,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum WorldShape {
    Circle { center: DVec2, radius: f64 },
    Capsule { a: DVec2, b: DVec2, radius: f64 },
    Plane { normal: DVec2, distance: f64 },
    Ellipse { center: DVec2, radii: DVec2 },
}

impl CameraCollider {
    pub fn from_authored(
        id: ColliderId,
        shape: ColliderShape,
    ) -> crate::CameraResult<Self> {
        if !shape.valid_camera_geometry() {
            return Err(crate::CameraError::InvalidTrack(format!(
                "invalid camera collider {id:?}"
            )));
        }
        let point = |p: [f32; 2]| DVec2::new(p[0].into(), p[1].into());
        let shape = match shape {
            ColliderShape::Sphere { center, radius } => {
                WorldShape::Circle { center: point(center), radius: radius.into() }
            }
            ColliderShape::Capsule { a, b, radius } if a == b => {
                WorldShape::Circle { center: point(a), radius: radius.into() }
            }
            ColliderShape::Capsule { a, b, radius } => {
                WorldShape::Capsule { a: point(a), b: point(b), radius: radius.into() }
            }
            ColliderShape::Plane { normal, distance } => {
                let normal = point(normal);
                WorldShape::Plane {
                    normal: normal.normalize(),
                    distance: f64::from(distance) / normal.length(),
                }
            }
            ColliderShape::Ellipsoid { center, radii } => {
                WorldShape::Ellipse { center: point(center), radii: point(radii) }
            }
        };
        Ok(Self { id, shape })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SweepHit {
    pub id: ColliderId,
    pub fraction: f64,
    collider: CameraCollider,
}

pub(crate) fn clear(point: DVec2, colliders: &[CameraCollider], padding: f64) -> bool {
    point.is_finite()
        && colliders.iter().all(|collider| collider.shape.clear(point, padding))
}

pub(crate) fn sweep(
    from: DVec2,
    to: DVec2,
    colliders: &[CameraCollider],
    padding: f64,
) -> Option<SweepHit> {
    colliders
        .iter()
        .filter_map(|collider| {
            collider.shape.entry(from, to, padding).map(|fraction| SweepHit {
                id: collider.id,
                fraction,
                collider: *collider,
            })
        })
        .min_by(|a, b| a.fraction.total_cmp(&b.fraction).then_with(|| a.id.cmp(&b.id)))
}

/// Return a clear, representable point at the first hit. When contact rounding
/// or overlap defeats the normal correction, retreat along the incoming path.
pub(crate) fn corrected(
    from: DVec2,
    to: DVec2,
    hit: SweepHit,
    colliders: &[CameraCollider],
    padding: f64,
) -> Option<DVec2> {
    let contact = from.lerp(to, hit.fraction);
    let (surface, normal) = hit.collider.shape.surface(contact);
    let boundary = surface + normal * padding;
    let as_camera = |p: DVec2| p.as_vec2().as_dvec2();
    let at_contact = as_camera(boundary);
    if clear(at_contact, colliders, padding)
        && (hit.fraction == 0.0 || sweep(from, at_contact, colliders, padding).is_none())
    {
        return Some(at_contact);
    }
    let rounding_guard =
        2.0 * f64::from(f32::EPSILON) * boundary.abs().max_element().max(1.0);
    let pushed = as_camera(boundary + normal * rounding_guard);
    if clear(pushed, colliders, padding)
        && (hit.fraction == 0.0 || sweep(from, pushed, colliders, padding).is_none())
    {
        return Some(pushed);
    }
    if !clear(from, colliders, padding) {
        return None;
    }
    let mut search = (0.0, hit.fraction);
    let mut last_clear = from;
    for _ in 0..48 {
        let middle = (search.0 + search.1) * 0.5;
        let point = as_camera(from.lerp(to, middle));
        if clear(point, colliders, padding)
            && sweep(from, point, colliders, padding).is_none()
        {
            search.0 = middle;
            last_clear = point;
        } else {
            search.1 = middle;
        }
    }
    Some(last_clear)
}

impl WorldShape {
    fn clear(self, point: DVec2, padding: f64) -> bool {
        match self {
            Self::Circle { center, radius } => {
                (point - center).length() >= radius + padding
            }
            Self::Capsule { a, b, radius } => {
                (point - nearest_axis(point, a, b)).length() >= radius + padding
            }
            Self::Plane { normal, distance } => normal.dot(point) >= distance + padding,
            Self::Ellipse { center, radii } => {
                let local = point - center;
                if padding == 0.0 {
                    (local / radii).length_squared() >= 1.0
                } else {
                    ellipse_offset(local, radii).length() >= padding
                }
            }
        }
    }

    fn entry(self, from: DVec2, to: DVec2, padding: f64) -> Option<f64> {
        if !self.clear(from, padding) {
            return Some(0.0);
        }
        match self {
            Self::Circle { center, radius } => {
                circle_entry(from - center, to - center, radius + padding)
            }
            Self::Capsule { a, b, radius } => {
                let radius = radius + padding;
                let axis = b - a;
                let length = axis.length();
                let x = axis / length;
                let project = |p: DVec2| DVec2::new((p - a).dot(x), x.perp_dot(p - a));
                [
                    circle_entry(from - a, to - a, radius),
                    circle_entry(from - b, to - b, radius),
                    strip_entry(project(from), project(to), length, radius),
                ]
                .into_iter()
                .flatten()
                .min_by(f64::total_cmp)
            }
            Self::Plane { normal, distance } => {
                let end = normal.dot(to) - distance - padding;
                if end >= 0.0 {
                    None
                } else {
                    let start = (normal.dot(from) - distance - padding).max(0.0);
                    Some(start / (start - end))
                }
            }
            Self::Ellipse { center, radii } if padding == 0.0 => {
                circle_entry((from - center) / radii, (to - center) / radii, 1.0)
            }
            Self::Ellipse { center, radii } => {
                padded_ellipse_entry(from - center, to - center, radii, padding)
            }
        }
    }

    fn surface(self, point: DVec2) -> (DVec2, DVec2) {
        match self {
            Self::Circle { center, radius } => {
                let normal = (point - center).try_normalize().unwrap_or(DVec2::X);
                (center + normal * radius, normal)
            }
            Self::Capsule { a, b, radius } => {
                let axis = nearest_axis(point, a, b);
                let normal = (point - axis)
                    .try_normalize()
                    .unwrap_or_else(|| (b - a).perp().normalize());
                (axis + normal * radius, normal)
            }
            Self::Plane { normal, distance } => {
                (point + normal * (distance - normal.dot(point)), normal)
            }
            Self::Ellipse { center, radii } => {
                let local = point - center;
                let boundary = if (local / radii).length_squared() > 1.0 {
                    local - ellipse_offset(local, radii)
                } else {
                    let direction = (local / radii)
                        .try_normalize()
                        .unwrap_or(if radii.x <= radii.y { DVec2::X } else { DVec2::Y });
                    direction * radii
                };
                (center + boundary, (boundary / radii / radii).normalize())
            }
        }
    }
}

fn nearest_axis(p: DVec2, a: DVec2, b: DVec2) -> DVec2 {
    let axis = b - a;
    a + axis * ((p - a).dot(axis) / axis.length_squared()).clamp(0.0, 1.0)
}

/// Earliest entry into the open disk. Tangency alone does not penetrate.
fn circle_entry(from: DVec2, to: DVec2, radius: f64) -> Option<f64> {
    let delta = to - from;
    let length = delta.length();
    if length == 0.0 {
        return None;
    }
    let direction = delta / length;
    let perpendicular = from.perp_dot(direction).abs();
    if perpendicular >= radius {
        return None;
    }
    let center = -from.dot(direction);
    let half = ((radius - perpendicular) * (radius + perpendicular)).sqrt();
    let entry = center - half;
    let exit = center + half;
    (entry < length && exit > 0.0).then_some(entry.max(0.0) / length)
}

/// Intersection with the straight part of a capsule in axis coordinates.
fn strip_entry(from: DVec2, to: DVec2, length: f64, radius: f64) -> Option<f64> {
    let delta = to - from;
    let (mut begin, mut end) = (0.0_f64, 1.0_f64);
    for (p, d, min, max) in
        [(from.x, delta.x, 0.0, length), (from.y, delta.y, -radius, radius)]
    {
        if d == 0.0 {
            if p <= min || p >= max {
                return None;
            }
        } else {
            let (l, r) = ((min - p) / d, (max - p) / d);
            begin = begin.max(l.min(r));
            end = end.min(l.max(r));
        }
    }
    (begin < end).then_some(begin)
}

/// Offset from the closest point of the solid ellipse. For exterior points,
/// the Lagrange multiplier solves the axis-scaled boundary equation.
fn ellipse_offset(point: DVec2, radii: DVec2) -> DVec2 {
    if (point / radii).length_squared() <= 1.0 {
        return DVec2::ZERO;
    }
    let squared = radii * radii;
    let outside = |lambda| {
        let projected = radii * point / (squared + DVec2::splat(lambda));
        projected.length_squared() > 1.0
    };
    // Find a relative bracket even for highly eccentric shapes. An absolute
    // bracket can lose a small but physically significant minor-axis offset.
    let mut upper = (radii * point).length();
    while upper * 0.5 > 0.0 && !outside(upper * 0.5) {
        upper *= 0.5;
    }
    let mut bracket = (upper * 0.5, upper);
    for _ in 0..56 {
        let lambda = (bracket.0 + bracket.1) * 0.5;
        if outside(lambda) {
            bracket.0 = lambda;
        } else {
            bracket.1 = lambda;
        }
    }
    // Use the inner bracket endpoint so the measured distance is conservative.
    point * (DVec2::splat(bracket.0) / (squared + DVec2::splat(bracket.0)))
}

fn padded_ellipse_entry(from: DVec2, to: DVec2, radii: DVec2, padding: f64) -> Option<f64> {
    let outer = radii.max_element() + padding;
    // The enclosing circle rejects disjoint paths. Refine all surviving paths
    // against the true distance to the solid ellipse in world units.
    if from.length() >= outer && circle_entry(from, to, outer).is_none() {
        return None;
    }
    let delta = to - from;
    let offset = |t| ellipse_offset(from + delta * t, radii);
    // The squared distance to a convex set is convex along the segment.
    // Find its minimum from the sign of its derivative.
    let mut minimum = (0.0, 1.0);
    for _ in 0..56 {
        let mid = (minimum.0 + minimum.1) * 0.5;
        if offset(mid).dot(delta) < 0.0 {
            minimum.0 = mid;
        } else {
            minimum.1 = mid;
        }
    }
    if offset(minimum.1).length() >= padding {
        return None;
    }
    let mut entry = (0.0, minimum.1);
    for _ in 0..56 {
        let mid = (entry.0 + entry.1) * 0.5;
        if offset(mid).length() < padding {
            entry.1 = mid;
        } else {
            entry.0 = mid;
        }
    }
    Some(entry.0)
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
