//! Anatomical joint limits for hands (spec §40 Algorithms).
//!
//! Four fingers use MCP, PIP and DIP joints. The thumb uses CMC, MCP and IP
//! joints. Actual per-character limits are authored data; the values here
//! are the starting anatomical design limits.
//!
//! Clamp order is flex, then spread, then constrained roll.

use crate::hand::error::{HandError, HandResult};
use serde::{Deserialize, Serialize};

/// Which finger a joint belongs to.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[repr(u8)]
pub enum Digit {
    Thumb = 0,
    Index = 1,
    Middle = 2,
    Ring = 3,
    Pinky = 4,
}

impl Digit {
    /// All digits in canonical solve order (ascending digit order).
    pub const ALL: [Digit; 5] =
        [Digit::Thumb, Digit::Index, Digit::Middle, Digit::Ring, Digit::Pinky];

    /// Whether the digit is the thumb (different joint set).
    pub fn is_thumb(self) -> bool {
        matches!(self, Digit::Thumb)
    }

    /// Canonical joint sequence of the digit (spec §40 Joint model).
    pub fn joints(self) -> &'static [FingerJoint] {
        match self {
            Digit::Thumb => &[FingerJoint::Cmc, FingerJoint::Mcp, FingerJoint::Ip],
            _ => &[FingerJoint::Mcp, FingerJoint::Pip, FingerJoint::Dip],
        }
    }

    /// Index of the digit in the canonical solve order.
    pub fn index(self) -> usize {
        self as usize
    }
}

/// Joint kind within a digit.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[repr(u8)]
pub enum FingerJoint {
    /// Thumb carpometacarpal (axial rotation + palm arch).
    Cmc = 0,
    /// Metacarpophalangeal.
    Mcp = 1,
    /// Proximal interphalangeal.
    Pip = 2,
    /// Distal interphalangeal.
    Dip = 3,
    /// Thumb interphalangeal.
    Ip = 4,
}

/// Side of the body a hand belongs to.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[repr(u8)]
pub enum Side {
    Left = 0,
    Right = 1,
}

impl Side {
    /// The mirrored side.
    pub fn mirrored(self) -> Side {
        match self {
            Side::Left => Side::Right,
            Side::Right => Side::Left,
        }
    }

    /// Sign of the mirroring (left is -1, right is +1).
    pub fn mirror_sign(self) -> f64 {
        match self {
            Side::Left => -1.0,
            Side::Right => 1.0,
        }
    }
}

/// Authored joint limits (spec §40 Data structures).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct JointLimit {
    /// Flex range in radians (min, max).
    pub flex: (f64, f64),
    /// Spread range in radians (min, max).
    pub spread: (f64, f64),
    /// Maximum constrained roll in radians.
    pub roll_max: f64,
}

impl JointLimit {
    pub fn new(flex: (f64, f64), spread: (f64, f64), roll_max: f64) -> Self {
        Self { flex, spread, roll_max }
    }

    /// Validate the authored limit (min must be strictly below max).
    pub fn validate(&self, digit: Digit, joint: FingerJoint) -> HandResult<()> {
        if self.flex.0 >= self.flex.1 {
            return Err(HandError::InvalidLimit { digit: digit as u8, joint: joint as u8 });
        }
        if self.spread.0 >= self.spread.1 {
            return Err(HandError::InvalidLimit { digit: digit as u8, joint: joint as u8 });
        }
        Ok(())
    }
}

/// Solved joint angles (spec §40 Data structures).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct JointAngles {
    pub flex: f64,
    pub spread: f64,
    pub roll: f64,
}

impl JointAngles {
    pub fn new(flex: f64, spread: f64, roll: f64) -> Self {
        Self { flex, spread, roll }
    }

    /// Whether every component is finite.
    pub fn is_finite(&self) -> bool {
        self.flex.is_finite() && self.spread.is_finite() && self.roll.is_finite()
    }
}

fn deg(d: f64) -> f64 {
    d.to_radians()
}

/// Starting anatomical design limits (spec §40 Algorithms, Joint model).
///
/// Index/Ring/Middle MCP ≈ -15°..95°, Pinky MCP ≈ -15°..95°,
/// PIP ≈ 0°..100°, DIP ≈ -5°..80°,
/// Thumb CMC flex ≈ -40°..60°, Thumb MCP ≈ 0°..55°, Thumb IP ≈ 0°..85°.
pub fn anatomical_limit(digit: Digit, joint: FingerJoint) -> JointLimit {
    match (digit, joint) {
        (Digit::Thumb, FingerJoint::Cmc) => {
            JointLimit::new((deg(-40.0), deg(60.0)), (deg(-15.0), deg(15.0)), deg(45.0))
        }
        (Digit::Thumb, FingerJoint::Mcp) => {
            JointLimit::new((deg(0.0), deg(55.0)), (deg(-10.0), deg(10.0)), deg(20.0))
        }
        (Digit::Thumb, FingerJoint::Ip) => {
            JointLimit::new((deg(0.0), deg(85.0)), (deg(-5.0), deg(5.0)), deg(10.0))
        }
        (_, FingerJoint::Mcp) => {
            JointLimit::new((deg(-15.0), deg(95.0)), (deg(-20.0), deg(20.0)), deg(15.0))
        }
        (_, FingerJoint::Pip) => {
            JointLimit::new((deg(0.0), deg(100.0)), (deg(-5.0), deg(5.0)), deg(5.0))
        }
        (_, FingerJoint::Dip) => {
            JointLimit::new((deg(-5.0), deg(80.0)), (deg(-3.0), deg(3.0)), deg(3.0))
        }
        (_, FingerJoint::Cmc) | (_, FingerJoint::Ip) => {
            JointLimit::new((deg(-40.0), deg(60.0)), (deg(-15.0), deg(15.0)), deg(45.0))
        }
    }
}

/// Clamp joint angles to the authored limit.
///
/// Clamp order is flex, then spread, then constrained roll (spec §40).
pub fn clamp_angles(angles: &mut JointAngles, limit: &JointLimit) {
    angles.flex = angles.flex.clamp(limit.flex.0, limit.flex.1);
    angles.spread = angles.spread.clamp(limit.spread.0, limit.spread.1);
    angles.roll = angles.roll.clamp(-limit.roll_max, limit.roll_max);
}

/// The position of a joint within its digit's canonical joint list.
///
/// The thumb uses Cmc/Mcp/Ip and the other digits use Mcp/Pip/Dip, so the
/// slot differs from the raw enum discriminant.
pub fn joint_slot(digit: Digit, joint: FingerJoint) -> usize {
    digit.joints().iter().position(|j| *j == joint).unwrap_or(0)
}

/// Whether every component of the angles is inside the limit.
pub fn within_limit(angles: &JointAngles, limit: &JointLimit) -> bool {
    angles.flex >= limit.flex.0
        && angles.flex <= limit.flex.1
        && angles.spread >= limit.spread.0
        && angles.spread <= limit.spread.1
        && angles.roll.abs() <= limit.roll_max
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anatomical_limits_match_the_spec_table() {
        let index_mcp = anatomical_limit(Digit::Index, FingerJoint::Mcp);
        assert!((index_mcp.flex.0.to_degrees() + 15.0).abs() < 1e-9);
        assert!((index_mcp.flex.1.to_degrees() - 95.0).abs() < 1e-9);

        let pip = anatomical_limit(Digit::Middle, FingerJoint::Pip);
        assert!((pip.flex.0.to_degrees() - 0.0).abs() < 1e-9);
        assert!((pip.flex.1.to_degrees() - 100.0).abs() < 1e-9);

        let dip = anatomical_limit(Digit::Ring, FingerJoint::Dip);
        assert!((dip.flex.0.to_degrees() + 5.0).abs() < 1e-9);
        assert!((dip.flex.1.to_degrees() - 80.0).abs() < 1e-9);

        let cmc = anatomical_limit(Digit::Thumb, FingerJoint::Cmc);
        assert!((cmc.flex.0.to_degrees() + 40.0).abs() < 1e-9);
        assert!((cmc.flex.1.to_degrees() - 60.0).abs() < 1e-9);
    }

    #[test]
    fn thumb_and_fingers_use_different_joint_sets() {
        assert_eq!(Digit::Thumb.joints().len(), 3);
        assert_eq!(Digit::Index.joints().len(), 3);
        assert!(Digit::Thumb.joints().contains(&FingerJoint::Cmc));
        assert!(Digit::Index.joints().contains(&FingerJoint::Mcp));
        assert!(!Digit::Index.joints().contains(&FingerJoint::Cmc));
    }

    #[test]
    fn clamp_order_is_flex_spread_roll() {
        let limit = anatomical_limit(Digit::Index, FingerJoint::Mcp);
        let mut a = JointAngles::new(10.0, 10.0, 10.0);
        clamp_angles(&mut a, &limit);
        assert!(a.flex <= limit.flex.1);
        assert!(a.spread <= limit.spread.1);
        assert!(a.roll.abs() <= limit.roll_max);
    }

    #[test]
    fn invalid_limits_are_rejected() {
        let bad = JointLimit::new((1.0, 0.0), (0.0, 1.0), 0.5);
        assert!(bad.validate(Digit::Index, FingerJoint::Mcp).is_err());
        let good = anatomical_limit(Digit::Index, FingerJoint::Mcp);
        assert!(good.validate(Digit::Index, FingerJoint::Mcp).is_ok());
    }

    #[test]
    fn sides_mirror() {
        assert_eq!(Side::Left.mirrored(), Side::Right);
        assert_eq!(Side::Right.mirrored(), Side::Left);
        assert!((Side::Left.mirror_sign() + 1.0).abs() < 1e-12);
        assert!((Side::Right.mirror_sign() - 1.0).abs() < 1e-12);
    }

    #[test]
    fn within_limit_detects_violations() {
        let limit = anatomical_limit(Digit::Index, FingerJoint::Mcp);
        assert!(within_limit(&JointAngles::new(0.5, 0.0, 0.0), &limit));
        assert!(!within_limit(&JointAngles::new(100.0, 0.0, 0.0), &limit));
    }
}
