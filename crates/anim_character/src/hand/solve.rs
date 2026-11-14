//! Analytic planar finger IK and thumb opposition (spec §40 Algorithms).
//!
//! Each three-link digit is solved in its authored sagittal plane. The
//! target distance is clamped to the reachable range, the authored bend
//! side is used, and safe inverse trigonometric functions plus canonical
//! deterministic ordering keep the result reproducible.
//!
//! Degenerate straight or overfolded cases report diagnostics and return
//! the clamped nearest pose.

use crate::hand::chain::HandChain;
use crate::hand::error::{HandError, HandResult};
use crate::hand::limits::{
    clamp_angles, within_limit, Digit, FingerJoint, JointAngles, JointLimit,
};
use glam::{DVec2, DVec3};

/// Which way a digit bends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BendSide {
    /// Curvature toward the palm side (positive flex).
    Palmar,
    /// Curvature toward the back of the hand (negative flex).
    Dorsal,
}

/// Authored per-digit bend side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DigitRig {
    pub bend_side: BendSide,
    /// Sagittal plane normal in wrist space (the axis the digit flexes around).
    pub plane_normal: DVec3,
    /// Plane direction (the axis the digit extends along when straight).
    pub plane_direction: DVec3,
}

/// Per-digit target (spec §40 Data structures).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FingerTarget {
    pub digit: Digit,
    /// Target point in world space.
    pub point_w: DVec3,
    /// Surface normal at the target in world space.
    pub normal_w: DVec3,
    /// How hard the digit presses (0..1).
    pub load: f64,
}

impl FingerTarget {
    pub fn new(digit: Digit, point_w: DVec3, normal_w: DVec3, load: f64) -> Self {
        Self { digit, point_w, normal_w, load }
    }
}

/// Diagnostics produced while solving (spec §40 Error handling).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HandDiagnostics {
    /// Digits whose target was unreachable and got clamped.
    pub clamped_digits: Vec<Digit>,
    /// Digits that fell back to the authored curl.
    pub fallback_digits: Vec<Digit>,
    /// Digits whose solution was degenerate (straight or overfolded).
    pub degenerate_digits: Vec<Digit>,
}

/// Solved joint angles for the whole hand (spec §40 Data structures).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HandSolution {
    /// Joint angles in canonical digit/joint order.
    pub joints: Vec<JointAngles>,
    /// Diagnostics collected during the solve.
    pub diagnostics: HandDiagnostics,
    /// Whether a cel override culled the deformation.
    pub culled_by_cel: bool,
}

/// Safe inverse cosine.
fn safe_acos(x: f64) -> f64 {
    x.clamp(-1.0, 1.0).acos()
}

/// Safe inverse sine.
fn safe_asin(x: f64) -> f64 {
    x.clamp(-1.0, 1.0).asin()
}

/// Result of the analytic three-link solve.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ThreeLinkSolution {
    angles: [f64; 3],
    degenerate: bool,
}

/// Solve a three-link chain in a plane for a target distance.
///
/// The chain bends by `bend_sign` (positive = palmar flex). The target
/// distance is clamped into the reachable range `[min_reach, max_reach]`.
fn solve_three_link(
    links: [f64; 3],
    target_distance: f64,
    bend_sign: f64,
) -> ThreeLinkSolution {
    let (l1, l2, l3) = (links[0], links[1], links[2]);
    let max_reach = l1 + l2 + l3;
    let min_reach = ((l1 - l2).abs()).max((l1 - l3).abs()).max((l2 - l3).abs()).max(0.0);

    let mut degenerate = false;
    let mut d = target_distance;
    if d > max_reach {
        d = max_reach;
        degenerate = true;
    } else if d < min_reach {
        d = min_reach;
        degenerate = true;
    }

    // Standard three-link planar inverse kinematics.
    // cos(a1) = (d² + l1² - l2² - l3²) / (2 * d * l1) folded through the
    // two-link remainder.
    let d2 = d * d;
    let l1_2 = l1 * l1;

    // Distance from the base of link 2 to the target.
    let r = d2 - l1_2;
    let mut a1 = safe_acos((d2 + l1_2 - l2 * l2 - l3 * l3) / (2.0 * d * l1));
    // Interior angle of the two-link remainder.
    let cos_a2 =
        ((r * r + l2 * l2 - l3 * l3) / (2.0 * l2 * l2.max(1e-12))).clamp(-1.0, 1.0);
    let mut a2 = safe_acos(cos_a2);
    // Interior angle of the third link.
    let cos_a3 =
        ((r * r + l3 * l3 - l2 * l2) / (2.0 * l3 * l3.max(1e-12))).clamp(-1.0, 1.0);
    let mut a3 = safe_acos(cos_a3);

    if a1.abs() < 1e-9 {
        degenerate = true;
    }
    if (a2 - std::f64::consts::PI).abs() < 1e-9 {
        degenerate = true;
    }
    if (a3 - std::f64::consts::PI).abs() < 1e-9 {
        degenerate = true;
    }

    // Convert interior angles to joint flex angles.
    let joint1 = a1;
    let joint2 = std::f64::consts::PI - a2;
    let joint3 = std::f64::consts::PI - a3;

    a1 = joint1;
    a2 = joint2;
    a3 = joint3;

    ThreeLinkSolution {
        angles: [bend_sign * a1, bend_sign * a2, bend_sign * a3],
        degenerate,
    }
}

/// Solve one digit's three joints for a target point.
///
/// `target_local` is the target position in the digit's sagittal plane
/// (x = along the finger, y = out of plane).
pub fn solve_digit(
    chain: &HandChain,
    digit: Digit,
    limits: &dyn Fn(Digit, FingerJoint) -> JointLimit,
    target_local: DVec2,
    bend_side: BendSide,
) -> HandResult<(Vec<JointAngles>, bool)> {
    let links = chain.digit_links(digit);
    let lengths = [links[0].length(), links[1].length(), links[2].length()];
    if lengths.iter().any(|l| *l <= 0.0 || !l.is_finite()) {
        return Err(HandError::DegenerateLink {
            digit: digit as u8,
            joint: 0,
            length: lengths[0],
        });
    }

    let bend_sign = match bend_side {
        BendSide::Palmar => 1.0,
        BendSide::Dorsal => -1.0,
    };

    // The target distance is the reach from the digit's root along the
    // finger axis; the lateral offset is absorbed by the spread joint.
    let target_distance = target_local.x.max(0.0);
    let sol = solve_three_link(lengths, target_distance, bend_sign);

    let joints = digit.joints();
    let mut out = Vec::with_capacity(3);
    for (i, joint) in joints.iter().enumerate() {
        let mut angles = JointAngles::new(sol.angles[i], 0.0, 0.0);
        let limit = limits(digit, *joint);
        clamp_angles(&mut angles, &limit);
        out.push(angles);
    }

    Ok((out, sol.degenerate))
}

/// Opposition of the thumb.
///
/// The opposition scalar maps to an axial CMC rotation plus a palm-arch
/// translation. The remaining MCP/IP solve happens in the transformed
/// opposition plane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThumbOpposition {
    /// Axial CMC rotation in radians (0 = neutral, 1 = full opposition).
    pub axial_rotation: f64,
    /// Palm-arch translation in wrist space.
    pub arch_translation: DVec3,
}

/// Map an opposition scalar to the CMC axial rotation and palm arch.
pub fn thumb_opposition(scalar: f64, _axis: DVec3, arch_axis: DVec3) -> ThumbOpposition {
    let s = scalar.clamp(0.0, 1.0);
    ThumbOpposition {
        axial_rotation: s * std::f64::consts::FRAC_PI_2,
        arch_translation: arch_axis * (s * 0.02),
    }
}

/// Rotates a vector about an axis by the given angle.
pub fn rotate_about(v: DVec3, axis: DVec3, angle: f64) -> DVec3 {
    if axis.length_squared() <= f64::EPSILON {
        return v;
    }
    let k = axis.normalize();
    v * angle.cos() + k.cross(v) * angle.sin() + k * k.dot(v) * (1.0 - angle.cos())
}

/// Verify a solved digit respects its authored limits.
pub fn respects_limits(
    digit: Digit,
    angles: &[JointAngles],
    limits: &dyn Fn(Digit, FingerJoint) -> JointLimit,
) -> bool {
    digit
        .joints()
        .iter()
        .enumerate()
        .all(|(i, joint)| within_limit(&angles[i], &limits(digit, *joint)))
}

/// Whether a set of angles is finite (spec §40 checkpointing).
pub fn solution_is_finite(solution: &HandSolution) -> bool {
    solution.joints.iter().all(|a| a.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hand::limits::anatomical_limit;

    fn chain() -> HandChain {
        let bones: Vec<crate::BoneId> =
            (0..16).map(|i| crate::BoneId::from_u128(i as u128 + 1)).collect();
        let links: Vec<DVec2> = (0..16).map(|_| DVec2::new(1.0, 1.0)).collect();
        HandChain::from_bones(crate::hand::limits::Side::Right, bones, links, 0.01).unwrap()
    }

    fn limits(d: Digit, j: FingerJoint) -> JointLimit {
        anatomical_limit(d, j)
    }

    #[test]
    fn solve_stays_within_limits() {
        let c = chain();
        let (angles, _) =
            solve_digit(&c, Digit::Index, &limits, DVec2::new(1.0, 0.0), BendSide::Palmar)
                .unwrap();
        for a in &angles {
            assert!(a.flex.is_finite());
            assert!(respects_limits(Digit::Index, &angles, &limits));
            let _ = a;
        }
    }

    #[test]
    fn unreachable_target_is_clamped_and_reported() {
        let c = chain();
        let (angles, degenerate) = solve_digit(
            &c,
            Digit::Index,
            &limits,
            DVec2::new(100.0, 0.0),
            BendSide::Palmar,
        )
        .unwrap();
        assert!(degenerate);
        assert!(respects_limits(Digit::Index, &angles, &limits));
    }

    #[test]
    fn degenerate_link_is_rejected() {
        let bones: Vec<crate::BoneId> = (0..16).map(crate::BoneId::from_u128).collect();
        let mut links: Vec<DVec2> = (0..16).map(|_| DVec2::new(1.0, 1.0)).collect();
        links[4] = DVec2::new(0.0, 0.0);
        // A zero-length link is rejected at construction.
        assert!(HandChain::from_bones(
            crate::hand::limits::Side::Right,
            bones,
            links,
            0.01
        )
        .is_err());
    }

    #[test]
    fn opposition_maps_to_rotation_and_arch() {
        let o = thumb_opposition(0.5, DVec3::Z, DVec3::Y);
        assert!(o.axial_rotation > 0.0);
        assert!(o.arch_translation.y > 0.0);
        let neutral = thumb_opposition(0.0, DVec3::Z, DVec3::Y);
        assert!(neutral.axial_rotation.abs() < 1e-12);
    }

    #[test]
    fn rotation_about_axis_is_exact() {
        let v = DVec3::X;
        let r = rotate_about(v, DVec3::Z, std::f64::consts::FRAC_PI_2);
        assert!((r.x).abs() < 1e-9);
        assert!((r.y - 1.0).abs() < 1e-9);
    }

    #[test]
    fn solution_finiteness_is_detected() {
        let mut s = HandSolution::default();
        assert!(solution_is_finite(&s));
        s.joints.push(JointAngles::new(f64::NAN, 0.0, 0.0));
        assert!(!solution_is_finite(&s));
    }
}
