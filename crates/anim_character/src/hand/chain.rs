//! Hand chain construction and canonical bone mapping (spec §40).
//!
//! `HandChain` is built from validated rig data. The canonical mapping is
//! deterministic: digits are stored in ascending digit order and the bones
//! of each digit are stored in joint order.

use crate::hand::error::{HandError, HandResult};
use crate::hand::limits::{Digit, FingerJoint, JointLimit, Side};
use crate::BoneId;
use glam::DVec2;
use serde::{Deserialize, Serialize};

/// Identifier of a hand (the wrist node).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct HandId(pub anim_core::NodeId);

impl HandId {
    pub fn from_u128(v: u128) -> Self {
        Self(anim_core::NodeId::from_u128(v))
    }
}

/// Number of bones a canonical hand chain contains.
///
/// Four fingers × 3 bones + thumb × 3 bones + 1 wrist = 16 bones.
pub const HAND_BONE_COUNT: usize = 16;

/// A hand chain: side, canonical bone order, link lengths and pad thickness.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HandChain {
    /// Which side of the body this hand is.
    pub side: Side,
    /// Canonical bone order: wrist, then digits in ascending digit order
    /// and joints in joint order.
    pub bone_ids: Vec<BoneId>,
    /// Link lengths in the same order as `bone_ids` (the wrist has none).
    pub link_lengths: Vec<DVec2>,
    /// Finger pad thickness in world units (offset for object fit).
    pub pad_thickness: f64,
}

impl HandChain {
    /// Build a hand chain from validated rig data.
    ///
    /// `bone_ids` must contain exactly [`HAND_BONE_COUNT`] entries in the
    /// canonical order: wrist first, then each digit in ascending digit
    /// order with its joints in joint order.
    pub fn from_bones(
        side: Side,
        bone_ids: Vec<BoneId>,
        link_lengths: Vec<DVec2>,
        pad_thickness: f64,
    ) -> HandResult<Self> {
        if bone_ids.len() != HAND_BONE_COUNT {
            return Err(HandError::IncompleteChain {
                hand: side as u8,
                count: bone_ids.len(),
            });
        }
        if link_lengths.len() != HAND_BONE_COUNT {
            return Err(HandError::IncompleteChain {
                hand: side as u8,
                count: link_lengths.len(),
            });
        }
        // Degenerate link lengths are a hard error (spec §40 Error handling).
        for (i, l) in link_lengths.iter().enumerate() {
            if l.x <= 0.0 || l.y <= 0.0 || !l.x.is_finite() || !l.y.is_finite() {
                return Err(HandError::DegenerateLink {
                    digit: (i / 3) as u8,
                    joint: (i % 3) as u8,
                    length: l.x,
                });
            }
        }
        Ok(Self { side, bone_ids, link_lengths, pad_thickness })
    }

    /// The wrist bone.
    pub fn wrist(&self) -> BoneId {
        self.bone_ids[0]
    }

    /// Bone index of a digit's joint in the canonical order.
    ///
    /// The wrist occupies index 0; the thumb occupies 1..4; the remaining
    /// digits follow in ascending order. Within a digit the bones are
    /// stored in joint order — the thumb uses Cmc/Mcp/Ip and the other
    /// digits use Mcp/Pip/Dip.
    pub fn bone_index(digit: Digit, joint: FingerJoint) -> usize {
        let digit_base = match digit {
            Digit::Thumb => 1,
            Digit::Index => 4,
            Digit::Middle => 7,
            Digit::Ring => 10,
            Digit::Pinky => 13,
        };
        let joint_offset = match (digit, joint) {
            (Digit::Thumb, FingerJoint::Cmc) => 0,
            (Digit::Thumb, FingerJoint::Mcp) => 1,
            (Digit::Thumb, FingerJoint::Ip) => 2,
            (_, FingerJoint::Mcp) => 0,
            (_, FingerJoint::Pip) => 1,
            (_, FingerJoint::Dip) => 2,
            (_, FingerJoint::Cmc) => 0,
            (_, FingerJoint::Ip) => 1,
        };
        digit_base + joint_offset
    }

    /// Bone of a digit's joint.
    pub fn bone(&self, digit: Digit, joint: FingerJoint) -> BoneId {
        self.bone_ids[Self::bone_index(digit, joint)]
    }

    /// Link length of a digit's joint (segment from that joint to the next).
    pub fn link_length(&self, digit: Digit, joint: FingerJoint) -> DVec2 {
        self.link_lengths[Self::bone_index(digit, joint)]
    }

    /// The three link lengths of a digit, in joint order.
    pub fn digit_links(&self, digit: Digit) -> [DVec2; 3] {
        let base = match digit {
            Digit::Thumb => 1,
            Digit::Index => 4,
            Digit::Middle => 7,
            Digit::Ring => 10,
            Digit::Pinky => 13,
        };
        [self.link_lengths[base], self.link_lengths[base + 1], self.link_lengths[base + 2]]
    }

    /// Maximum reach of the longest digit (wrist to fingertip).
    pub fn max_reach(&self) -> f64 {
        Digit::ALL
            .iter()
            .map(|d| {
                let links = self.digit_links(*d);
                links[0].length() + links[1].length() + links[2].length()
            })
            .fold(0.0_f64, f64::max)
    }

    /// Mirror the chain to the opposite side (spec §40 Validation: left/right
    /// mirrored poses produce mirrored solutions).
    pub fn mirrored(&self) -> Self {
        let mut link_lengths = self.link_lengths.clone();
        // Mirroring flips the lateral (x) component of each link.
        for l in link_lengths.iter_mut() {
            l.x = -l.x;
        }
        Self {
            side: self.side.mirrored(),
            bone_ids: self.bone_ids.clone(),
            link_lengths,
            pad_thickness: self.pad_thickness,
        }
    }
}

/// Per-character authored joint limits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HandLimitTable {
    /// Limits indexed by digit then joint: `[digit][joint]`.
    pub limits: [[JointLimit; 5]; 5],
}

impl Default for HandLimitTable {
    fn default() -> Self {
        let base = crate::hand::limits::anatomical_limit(Digit::Index, FingerJoint::Mcp);
        let mut limits = [[base; 5]; 5];
        for (d, digit) in Digit::ALL.iter().enumerate() {
            for (j, joint) in digit.joints().iter().enumerate() {
                limits[d][j] = crate::hand::limits::anatomical_limit(*digit, *joint);
            }
        }
        Self { limits }
    }
}

impl HandLimitTable {
    /// The limit for a digit/joint pair.
    pub fn limit(&self, digit: Digit, joint: FingerJoint) -> JointLimit {
        self.limits[digit.index()][crate::hand::limits::joint_slot(digit, joint)]
    }

    /// Validate every authored limit.
    pub fn validate(&self) -> HandResult<()> {
        for digit in Digit::ALL {
            for joint in digit.joints() {
                self.limit(digit, *joint).validate(digit, *joint)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain(side: Side) -> HandChain {
        let bones: Vec<BoneId> =
            (0..HAND_BONE_COUNT).map(|i| BoneId::from_u128(i as u128 + 1)).collect();
        let links: Vec<DVec2> =
            (0..HAND_BONE_COUNT).map(|_| DVec2::new(1.0, 1.0)).collect();
        HandChain::from_bones(side, bones, links, 0.01).unwrap()
    }

    #[test]
    fn chain_requires_the_canonical_bone_count() {
        let short_bones: Vec<BoneId> =
            (0..5).map(|i| BoneId::from_u128(i as u128)).collect();
        let short_links: Vec<DVec2> = (0..5).map(|_| DVec2::new(1.0, 1.0)).collect();
        assert!(HandChain::from_bones(Side::Left, short_bones, short_links, 0.01).is_err());

        let bones: Vec<BoneId> =
            (0..HAND_BONE_COUNT).map(|i| BoneId::from_u128(i as u128)).collect();
        let links: Vec<DVec2> =
            (0..HAND_BONE_COUNT).map(|_| DVec2::new(1.0, 1.0)).collect();
        assert!(HandChain::from_bones(Side::Left, bones, links, 0.01).is_ok());
    }

    #[test]
    fn degenerate_links_are_rejected() {
        let bones: Vec<BoneId> =
            (0..HAND_BONE_COUNT).map(|i| BoneId::from_u128(i as u128)).collect();
        let mut links: Vec<DVec2> =
            (0..HAND_BONE_COUNT).map(|_| DVec2::new(1.0, 1.0)).collect();
        links[3] = DVec2::new(0.0, 1.0);
        assert!(HandChain::from_bones(Side::Left, bones, links, 0.01).is_err());
    }

    #[test]
    fn bone_indices_are_contiguous_and_unique() {
        let mut seen = std::collections::BTreeSet::new();
        for digit in Digit::ALL {
            for joint in digit.joints() {
                let idx = HandChain::bone_index(digit, *joint);
                assert!(idx < HAND_BONE_COUNT);
                assert!(seen.insert(idx), "bone index {idx} reused");
            }
        }
    }

    #[test]
    fn mirroring_flips_the_lateral_axis() {
        let c = chain(Side::Left);
        let m = c.mirrored();
        assert_eq!(m.side, Side::Right);
        assert_eq!(m.link_lengths.len(), c.link_lengths.len());
        assert!((m.link_lengths[1].x + c.link_lengths[1].x).abs() < 1e-12);
        assert!((m.link_lengths[1].y - c.link_lengths[1].y).abs() < 1e-12);
    }

    #[test]
    fn limit_table_defaults_are_valid() {
        let table = HandLimitTable::default();
        assert!(table.validate().is_ok());
    }
}
