//! Detailed hands, fingers and object grips (spec §40).
//!
//! WP18 adds Level 3 hand mechanics on top of WP12 full-body IK: independent
//! finger and thumb control, anatomical joint limits, reusable hand-pose
//! libraries, grip presets, object-conforming finger targets, fingertip/palm
//! contact points, secondary-hand grip planning, interpenetration
//! diagnostics, extreme-pose cel overrides and LOD control.
//!
//! WP18 does not invent prop motion — WP13 owns weapon attachment and
//! WP12 owns wrist and full-body pose. WP18 consumes their results and adds
//! digit-level acting.

pub mod chain;
pub mod contacts;
pub mod error;
pub mod grips;
pub mod interpenetration;
pub mod limits;
pub mod lod;
pub mod object_fit;
pub mod pose_library;
pub mod secondary;
pub mod solve;

pub use chain::{HandChain, HandId, HandLimitTable};
pub use contacts::{
    evaluate_contacts, status_at, ContactPoint, ContactSiteId, ContactStatus,
    ContactTarget, ContactTargetSet, ContactThresholds,
};
pub use error::{HandError, HandResult};
pub use grips::{
    builtin_presets, EnvelopeShape, GripEnvelope, GripKind, GripLibrary, GripPreset,
    GripPresetId, ObjectFitSpec, SecondaryHandPlan,
};
pub use interpenetration::{
    capsule_penetration, diagnose, severity_of, soft_correct, CapsuleProxy,
    PenetrationReport, PenetrationSeverity, SoftCorrectionConfig,
};
pub use limits::{
    anatomical_limit, clamp_angles, within_limit, Digit, FingerJoint, JointAngles,
    JointLimit, Side,
};
pub use lod::{select_hand_lod, HandLod, HandRect, LodHysteresis, LodThresholds};
pub use object_fit::{fit_grip, sample_contact_band, GripFrame};
pub use pose_library::{
    fist_pose, open_hand_pose, pose_angle, HandPose, HandPoseId, HandPoseKey,
    HandPoseLibrary, ResolvedHandPose,
};
pub use secondary::{
    remaining_free_interval, validate_no_overlap, FreeInterval, HandleOccupancy,
};
pub use solve::{
    rotate_about, solve_digit, thumb_opposition, BendSide, DigitRig, FingerTarget,
    HandDiagnostics, HandSolution, ThumbOpposition,
};

use anim_core::FramePos;
use serde::{Deserialize, Serialize};

/// Overrides the authored curl with a synkinesis coupling between digits.
///
/// Synkinesis is authored data: the coupled digit follows the driver digit at
/// a fixed ratio.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SynkinesisCoupling {
    pub driver: Digit,
    pub follower: Digit,
    /// Flex ratio of the follower relative to the driver.
    pub ratio: f64,
}

/// Checkpointed solver state (spec §40 Data structures).
///
/// The solver is stateless except for documented smoothing state and the
/// grip-cursor position. Both are checkpointed so a seek restores a valid
/// checkpoint and replays forward — it never continues a mutable generator
/// stream across a boundary.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct HandSolverState {
    /// Grip cursor position along the handle.
    pub grip_cursor: u64,
    /// Curl EMA per hand side, per digit.
    pub curl_ema: [[f64; 5]; 2],
    /// The canonical frame the state was seeded at.
    pub seeded_tick: FramePos,
}

impl HandSolverState {
    /// A fresh state seeded at a frame.
    pub fn seeded(tick: FramePos) -> Self {
        Self { grip_cursor: 0, curl_ema: [[0.0; 5]; 2], seeded_tick: tick }
    }

    /// Advance the curl EMA toward `target` for one side.
    ///
    /// The EMA coefficient is the retention factor.
    pub fn update_curl(&mut self, side: Side, digit: Digit, target: f64, retention: f64) {
        let idx = side as usize;
        let d = digit.index();
        let r = retention.clamp(0.0, 1.0);
        self.curl_ema[idx][d] =
            self.curl_ema[idx][d] + (target - self.curl_ema[idx][d]) * (1.0 - r);
    }

    /// The current smoothed curl for a side and digit.
    pub fn curl(&self, side: Side, digit: Digit) -> f64 {
        self.curl_ema[side as usize][digit.index()]
    }

    /// Whether every value is finite (spec §40 checkpointing).
    pub fn is_finite(&self) -> bool {
        self.curl_ema.iter().all(|row| row.iter().all(|v| v.is_finite()))
    }
}

/// Apply an authored synkinesis coupling to a set of solved angles.
///
/// The follower's flex is set to the driver's flex scaled by the ratio,
/// then re-clamped to its own limit.
pub fn apply_synkinesis(
    angles: &mut [JointAngles],
    limits: &HandLimitTable,
    coupling: SynkinesisCoupling,
) {
    let driver_idx = coupling.driver.index() * 3;
    let follower_idx = coupling.follower.index() * 3;
    if driver_idx >= angles.len() || follower_idx >= angles.len() {
        return;
    }
    let driver_flex = angles[driver_idx].flex;
    let mut follower = angles[follower_idx];
    follower.flex = driver_flex * coupling.ratio;
    let limit = limits.limit(coupling.follower, coupling.follower.joints()[0]);
    clamp_angles(&mut follower, &limit);
    angles[follower_idx] = follower;
}

/// A cel override record (spec §40 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HandCelOverride {
    pub id: u64,
    /// The frame range the override covers.
    pub range: (FramePos, FramePos),
    /// The pose key the override replaces.
    pub pose_key: HandPoseKey,
    /// The cel asset reference.
    pub cel: String,
    /// Priority — higher wins when overrides overlap.
    pub priority: i16,
    /// Which deform channels the override culls.
    pub cull_mask: u32,
}

impl HandCelOverride {
    /// Whether the override covers a tick.
    pub fn covers(&self, at: FramePos) -> bool {
        let t = at.to_f64();
        t >= self.range.0.to_f64() && t <= self.range.1.to_f64()
    }
}

/// Select the winning cel override for a tick.
///
/// The highest priority wins; ties break on the override id so the result is
/// deterministic.
pub fn select_cel_override(
    overrides: &[HandCelOverride],
    at: FramePos,
) -> Option<&HandCelOverride> {
    let t = at.to_f64();
    overrides
        .iter()
        .filter(|o| {
            let s = o.range.0.to_f64();
            let e = o.range.1.to_f64();
            t >= s && t <= e
        })
        .max_by(|a, b| a.priority.cmp(&b.priority).then(a.id.cmp(&b.id)))
}

/// Input to the hand solver (spec §40 Interfaces).
#[derive(Debug, Clone)]
pub struct HandInput {
    /// The wrist transform from WP12.
    pub wrist_w: glam::DVec3,
    /// The wrist orientation from WP12.
    pub wrist_rotation: glam::DQuat,
    /// The chain to solve.
    pub chain: HandChain,
    /// The per-digit targets.
    pub targets: Vec<FingerTarget>,
    /// The authored limits.
    pub limits: HandLimitTable,
    /// The bend side per digit.
    pub bend_sides: Vec<(Digit, BendSide)>,
}

/// Solve the hand.
///
/// Digits are solved in ascending digit order. A per-digit failure falls
/// back to the authored curl with diagnostics — one digit must not corrupt
/// the entire hand.
pub fn solve_hand(
    input: &HandInput,
    state: &mut HandSolverState,
    solution: &mut HandSolution,
) -> HandResult<()> {
    let mut angles: Vec<JointAngles> = Vec::with_capacity(15);
    let mut diagnostics = HandDiagnostics::default();

    for digit in Digit::ALL {
        let target = input.targets.iter().find(|t| t.digit == digit);
        let bend = input
            .bend_sides
            .iter()
            .find(|(d, _)| *d == digit)
            .map(|(_, b)| *b)
            .unwrap_or(BendSide::Palmar);

        match target {
            Some(t) => {
                // The target is expressed in world space; project it into
                // the digit's sagittal plane through the wrist.
                let local = t.point_w - input.wrist_w;
                let reach = local.x.max(0.0);
                match solve_digit(
                    &input.chain,
                    digit,
                    &|d, j| input.limits.limit(d, j),
                    glam::DVec2::new(reach, 0.0),
                    bend,
                ) {
                    Ok((solved, degenerate)) => {
                        if degenerate {
                            diagnostics.clamped_digits.push(digit);
                        }
                        angles.extend(solved);
                    }
                    Err(_) => {
                        diagnostics.fallback_digits.push(digit);
                        let fallback = state.curl(input.chain.side, digit);
                        angles.push(JointAngles::new(fallback, 0.0, 0.0));
                    }
                }
            }
            None => {
                // No target: hold the authored curl for every joint.
                let fallback = state.curl(input.chain.side, digit);
                for _ in 0..3 {
                    angles.push(JointAngles::new(fallback, 0.0, 0.0));
                }
            }
        }
    }

    solution.joints = angles;
    solution.diagnostics = diagnostics;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BoneId;
    use glam::DVec2;

    fn chain() -> HandChain {
        let bones: Vec<BoneId> =
            (0..16).map(|i| BoneId::from_u128(i as u128 + 1)).collect();
        let links: Vec<DVec2> = (0..16).map(|_| DVec2::new(0.01, 0.01)).collect();
        HandChain::from_bones(Side::Right, bones, links, 0.002).unwrap()
    }

    #[test]
    fn solver_state_is_seeded_and_finite() {
        let s = HandSolverState::seeded(FramePos::from_f64(10.0));
        assert_eq!(s.seeded_tick, FramePos::from_f64(10.0));
        assert!(s.is_finite());
    }

    #[test]
    fn curl_ema_converges() {
        let mut s = HandSolverState::seeded(FramePos::from_f64(0.0));
        for _ in 0..500 {
            s.update_curl(Side::Right, Digit::Index, 1.0, 0.9);
        }
        assert!((s.curl(Side::Right, Digit::Index) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn solve_produces_fifteen_joint_angles() {
        let mut state = HandSolverState::seeded(FramePos::from_f64(0.0));
        let mut solution = HandSolution::default();
        let input = HandInput {
            wrist_w: glam::DVec3::ZERO,
            wrist_rotation: glam::DQuat::IDENTITY,
            chain: chain(),
            targets: Vec::new(),
            limits: HandLimitTable::default(),
            bend_sides: Vec::new(),
        };
        solve_hand(&input, &mut state, &mut solution).unwrap();
        assert_eq!(solution.joints.len(), 15);
    }

    #[test]
    fn synkinesis_couples_the_follower() {
        let mut angles = vec![JointAngles::new(1.0, 0.0, 0.0); 15];
        let limits = HandLimitTable::default();
        apply_synkinesis(
            &mut angles,
            &limits,
            SynkinesisCoupling { driver: Digit::Index, follower: Digit::Ring, ratio: 0.5 },
        );
        assert!((angles[Digit::Ring.index() * 3].flex - 0.5).abs() < 1e-9);
    }

    #[test]
    fn cel_override_selection_is_deterministic() {
        let overrides = vec![
            HandCelOverride {
                id: 1,
                range: (FramePos::from_f64(0.0), FramePos::from_f64(10.0)),
                pose_key: HandPoseKey(0),
                cel: "a".into(),
                priority: 5,
                cull_mask: 0b1111,
            },
            HandCelOverride {
                id: 2,
                range: (FramePos::from_f64(5.0), FramePos::from_f64(15.0)),
                pose_key: HandPoseKey(1),
                cel: "b".into(),
                priority: 9,
                cull_mask: 0b1111,
            },
        ];
        let at = FramePos::from_f64(7.0);
        let chosen = select_cel_override(&overrides, at).unwrap();
        assert_eq!(chosen.id, 2);
    }
}
