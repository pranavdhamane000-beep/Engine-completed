//! Anti-interpenetration diagnostics (spec §27 Algorithms).
//!
//! Queries attacker weapon capsules against defender body capsules.
//! Reports penetration depth and separating direction.

use crate::error::{CombatError, CombatResult};
use crate::types::{BoneId, Capsule2, WeaponId};

/// Penetration depth of two planar capsules, or None when separated.
///
/// The REAL geometry: `depth = (r1 + r2) - d(axis1, axis2)` where d is
/// the exact segment-segment distance. The pre-fix function took only
/// ids (no capsules, no poses — nothing to query), ignored them, and
/// answered `Ok(None)` "no penetration by default" — a clean bill of
/// health fabricated from absence (ADR-0022 T2.e).
pub fn check_anti_penetration(
    weapon: &Capsule2,
    body: &Capsule2,
) -> CombatResult<Option<f64>> {
    Ok(penetration_with_direction(weapon, body)?.map(|(depth, _)| depth))
}

/// Depth and direction for translating the body away from the prop.
pub fn penetration_with_direction(
    weapon: &Capsule2,
    body: &Capsule2,
) -> CombatResult<Option<(f64, glam::DVec2)>> {
    for (context, c) in [("weapon", weapon), ("body", body)] {
        for (what, p) in [("point1", c.point1), ("point2", c.point2)] {
            if !p.x.is_finite() || !p.y.is_finite() {
                return Err(CombatError::NonFinite {
                    context: format!("{context} capsule {what}"),
                    value: f64::NAN,
                });
            }
        }
        if !c.radius.is_finite() || c.radius < 0.0 {
            return Err(CombatError::NonFinite {
                context: format!("{context} capsule radius"),
                value: c.radius,
            });
        }
    }
    let toward_weapon =
        segment_segment_delta(weapon.point1, weapon.point2, body.point1, body.point2);
    let depth = weapon.radius + body.radius - toward_weapon.length();
    if !depth.is_finite() {
        return Err(CombatError::NonFinite {
            context: "capsule separation".into(),
            value: depth,
        });
    }
    if depth <= 0.0 {
        return Ok(None);
    }
    let axis = weapon.point2 - weapon.point1;
    let direction = (-toward_weapon)
        .try_normalize()
        .or_else(|| glam::DVec2::new(-axis.y, axis.x).try_normalize())
        .unwrap_or(glam::DVec2::X);
    Ok(Some((depth, direction)))
}

/// One authored weapon-vs-body capsule pair to query.
pub type WeaponBodyPair = ((WeaponId, Capsule2), (BoneId, Capsule2));

/// Run the capsule query over authored pairs, reporting every real
/// violation in canonical (weapon, bone) order.
pub fn check_all_anti_penetration(
    weapon_bone_pairs: &[WeaponBodyPair],
) -> CombatResult<Vec<(WeaponId, BoneId, f64)>> {
    let mut out = Vec::new();
    for ((weapon_id, wc), (bone_id, bc)) in weapon_bone_pairs {
        if let Some(depth) = check_anti_penetration(wc, bc)? {
            out.push((*weapon_id, *bone_id, depth));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    Ok(out)
}

/// Exact segment-segment distance (Ericson, Real-Time Collision
/// Detection, closest-point clamp formulation). Deterministic plain
/// f64 arithmetic; degenerate (zero-length) segments fall through to
/// the point/segment cases naturally.
fn segment_segment_delta(
    a1: glam::DVec2,
    a2: glam::DVec2,
    b1: glam::DVec2,
    b2: glam::DVec2,
) -> glam::DVec2 {
    let d1 = a2 - a1;
    let d2 = b2 - b1;
    let r = a1 - b1;
    let a = d1.dot(d1);
    let e = d2.dot(d2);
    let f = d2.dot(r);
    let (mut s, mut t);
    if a <= 1e-12 && e <= 1e-12 {
        return r;
    }
    if a <= 1e-12 {
        s = 0.0;
        t = (f / e).clamp(0.0, 1.0);
    } else {
        let c = d1.dot(r);
        if e <= 1e-12 {
            t = 0.0;
            s = (-c / a).clamp(0.0, 1.0);
        } else {
            let b = d1.dot(d2);
            let denom = a * e - b * b;
            s = if denom != 0.0 { ((b * f - c * e) / denom).clamp(0.0, 1.0) } else { 0.0 };
            t = (b * s + f) / e;
            if t < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            }
        }
    }
    r + d1 * s - d2 * t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_capsules_report_real_depth() {
        let w = Capsule2::new(glam::DVec2::ZERO, glam::DVec2::new(1.0, 0.0), 0.5);
        let b = Capsule2::new(glam::DVec2::new(0.5, 0.0), glam::DVec2::new(1.5, 0.0), 0.5);
        // Axes intersect => depth = r1 + r2 = 1.0.
        let d = check_anti_penetration(&w, &b).unwrap().unwrap();
        assert!((d - 1.0).abs() < 1e-12, "{d}");
    }

    #[test]
    fn separated_capsules_report_none_by_distance() {
        let w = Capsule2::new(glam::DVec2::ZERO, glam::DVec2::new(1.0, 0.0), 0.1);
        let b = Capsule2::new(glam::DVec2::new(3.0, 0.0), glam::DVec2::new(4.0, 0.0), 0.1);
        assert_eq!(check_anti_penetration(&w, &b).unwrap(), None);
    }

    #[test]
    fn touching_capsules_are_not_penetrating() {
        let w = Capsule2::new(glam::DVec2::ZERO, glam::DVec2::new(1.0, 0.0), 0.5);
        let b = Capsule2::new(glam::DVec2::new(2.0, 0.0), glam::DVec2::new(3.0, 0.0), 0.5);
        // axis distance 1.0 == r1 + r2 exactly.
        assert_eq!(check_anti_penetration(&w, &b).unwrap(), None);
    }

    #[test]
    fn non_finite_geometry_is_refused() {
        let w = Capsule2::new(glam::DVec2::ZERO, glam::DVec2::new(f64::NAN, 0.0), 0.5);
        let b = Capsule2::new(glam::DVec2::ZERO, glam::DVec2::new(1.0, 0.0), 0.5);
        assert!(matches!(
            check_anti_penetration(&w, &b),
            Err(CombatError::NonFinite { .. })
        ));
    }
}
