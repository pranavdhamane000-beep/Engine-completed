//! Versioned hand-pose library (spec §40).
//!
//! Poses are authored data with a version. Resolution mirrors the pose for
//! the opposite hand so left/right poses produce mirrored solutions.

use crate::hand::error::{HandError, HandResult};
use crate::hand::limits::{Digit, FingerJoint, JointAngles, Side};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Version of the hand-pose schema.
pub const HAND_POSE_VERSION: u32 = 1;

/// Identifier of a hand pose.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct HandPoseId(pub u64);

impl HandPoseId {
    pub fn from_u64(v: u64) -> Self {
        Self(v)
    }
}

/// A pose key — the index into the flat joint-angle array.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct HandPoseKey(pub u32);

/// Authored hand pose (versioned).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HandPose {
    pub id: HandPoseId,
    pub version: u32,
    pub name: String,
    /// Joint angles in canonical digit/joint order (15 entries).
    pub angles: Vec<JointAngles>,
}

/// A pose resolved for one side.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedHandPose {
    pub id: HandPoseId,
    pub side: Side,
    /// Joint angles in canonical digit/joint order.
    pub angles: Vec<JointAngles>,
}

/// Library of authored hand poses.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct HandPoseLibrary {
    pub poses: BTreeMap<HandPoseId, HandPose>,
}

/// Number of joint slots in a hand pose (5 digits × 3 joints).
pub const POSE_JOINT_COUNT: usize = 15;

impl HandPoseLibrary {
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert (or replace) an authored pose.
    pub fn insert(&mut self, pose: HandPose) -> HandResult<()> {
        if pose.version != HAND_POSE_VERSION {
            return Err(HandError::UnsupportedPoseVersion(pose.version));
        }
        if pose.angles.len() != POSE_JOINT_COUNT {
            return Err(HandError::InvalidLimit {
                digit: 0,
                joint: pose.angles.len() as u8,
            });
        }
        self.poses.insert(pose.id, pose);
        Ok(())
    }

    /// Remove an authored pose.
    pub fn remove(&mut self, id: HandPoseId) -> Option<HandPose> {
        self.poses.remove(&id)
    }

    /// Resolve a pose for a side.
    ///
    /// The library stores right-hand poses; resolving for the left mirrors
    /// the lateral (spread) component.
    pub fn resolve(&self, id: HandPoseId, side: Side) -> HandResult<ResolvedHandPose> {
        let pose = self.poses.get(&id).ok_or(HandError::PoseNotFound(id.0))?;
        if pose.version != HAND_POSE_VERSION {
            return Err(HandError::UnsupportedPoseVersion(pose.version));
        }
        let sign = side.mirror_sign();
        let angles = pose
            .angles
            .iter()
            .map(|a| JointAngles::new(a.flex, a.spread * sign, a.roll * sign))
            .collect();
        Ok(ResolvedHandPose { id: pose.id, side, angles })
    }

    /// Number of authored poses.
    pub fn len(&self) -> usize {
        self.poses.len()
    }

    pub fn is_empty(&self) -> bool {
        self.poses.is_empty()
    }
}

/// A built-in flat open-hand pose (all digits extended).
pub fn open_hand_pose(id: HandPoseId) -> HandPose {
    let mut angles = Vec::with_capacity(POSE_JOINT_COUNT);
    for _ in 0..POSE_JOINT_COUNT {
        angles.push(JointAngles::new(0.0, 0.0, 0.0));
    }
    HandPose { id, version: HAND_POSE_VERSION, name: "Open".into(), angles }
}

/// A built-in flat fist pose (all digits fully flexed).
pub fn fist_pose(id: HandPoseId) -> HandPose {
    let mut angles = Vec::with_capacity(POSE_JOINT_COUNT);
    for _ in 0..POSE_JOINT_COUNT {
        angles.push(JointAngles::new(std::f64::consts::FRAC_PI_2, 0.0, 0.0));
    }
    HandPose { id, version: HAND_POSE_VERSION, name: "Fist".into(), angles }
}

/// Convenience accessor for a pose's angle at a digit/joint.
pub fn pose_angle(
    pose: &HandPose,
    digit: Digit,
    joint: FingerJoint,
) -> Option<JointAngles> {
    let base = match digit {
        Digit::Thumb => 0,
        Digit::Index => 3,
        Digit::Middle => 6,
        Digit::Ring => 9,
        Digit::Pinky => 12,
    };
    let offset = match joint {
        FingerJoint::Cmc | FingerJoint::Mcp => 0,
        FingerJoint::Pip | FingerJoint::Ip => 1,
        FingerJoint::Dip => 2,
    };
    pose.angles.get(base + offset).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_resolves_and_mirrors() {
        let mut lib = HandPoseLibrary::new();
        lib.insert(open_hand_pose(HandPoseId::from_u64(1))).unwrap();
        let right = lib.resolve(HandPoseId::from_u64(1), Side::Right).unwrap();
        let left = lib.resolve(HandPoseId::from_u64(1), Side::Left).unwrap();
        assert_eq!(right.angles.len(), POSE_JOINT_COUNT);
        assert_eq!(left.angles.len(), POSE_JOINT_COUNT);
    }

    #[test]
    fn missing_pose_is_rejected() {
        let lib = HandPoseLibrary::new();
        assert!(lib.resolve(HandPoseId::from_u64(9), Side::Right).is_err());
    }

    #[test]
    fn unsupported_version_is_rejected() {
        let mut lib = HandPoseLibrary::new();
        let mut pose = open_hand_pose(HandPoseId::from_u64(1));
        pose.version = 99;
        assert!(lib.insert(pose).is_err());
    }

    #[test]
    fn wrong_angle_count_is_rejected() {
        let mut lib = HandPoseLibrary::new();
        let mut pose = open_hand_pose(HandPoseId::from_u64(1));
        pose.angles.pop();
        assert!(lib.insert(pose).is_err());
    }

    #[test]
    fn mirror_flips_spread_sign() {
        let mut lib = HandPoseLibrary::new();
        let mut pose = open_hand_pose(HandPoseId::from_u64(1));
        pose.angles[0].spread = 0.3;
        lib.insert(pose).unwrap();
        let right = lib.resolve(HandPoseId::from_u64(1), Side::Right).unwrap();
        let left = lib.resolve(HandPoseId::from_u64(1), Side::Left).unwrap();
        assert!((right.angles[0].spread - 0.3).abs() < 1e-12);
        assert!((left.angles[0].spread + 0.3).abs() < 1e-12);
    }

    #[test]
    fn remove_deletes_the_pose() {
        let mut lib = HandPoseLibrary::new();
        lib.insert(open_hand_pose(HandPoseId::from_u64(1))).unwrap();
        assert_eq!(lib.len(), 1);
        assert!(lib.remove(HandPoseId::from_u64(1)).is_some());
        assert!(lib.is_empty());
    }
}
