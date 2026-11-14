//! Choreography types (spec §31 Data structures).
//!
//! All identifiers use typed newtype wrappers for stability and clarity.
//! Shot boundaries use canonical rational FramePos arithmetic.

use crate::{CameraId, FramePos};
use anim_core::{NodeId, Rational};
use glam::{DQuat, DVec2, DVec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

macro_rules! typed_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        pub struct $name(pub u64);

        impl $name {
            pub fn from_u64(v: u64) -> Self {
                Self(v)
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self(0)
            }
        }
    };
}

typed_id!(/// Shot identifier.
ShotId);
typed_id!(/// Shot segment identifier.
SegmentId);
typed_id!(/// Shot plan identifier.
ShotPlanId);
typed_id!(/// Cut point identifier.
CutPointId);
typed_id!(/// Override keyframe identifier.
OverrideKeyframeId);
typed_id!(/// Beat tag identifier.
BeatTagId);
typed_id!(/// Re-plan token identifier.
ReplanTokenId);

/// Shot distance levels (spec §31 Data structures).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DistanceLevel {
    ExtremeLong,
    Long,
    #[default]
    Medium,
    Close,
    ExtremeClose,
}

impl DistanceLevel {
    /// Multiplier for framing target half-width/height.
    pub fn multiplier(&self) -> f64 {
        match self {
            DistanceLevel::ExtremeLong => 4.0,
            DistanceLevel::Long => 2.0,
            DistanceLevel::Medium => 1.0,
            DistanceLevel::Close => 0.6,
            DistanceLevel::ExtremeClose => 0.3,
        }
    }
}

/// Beat tags for emphasis (spec §31 Data structures).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BeatTag {
    Impact,
    Reveal,
    Climax,
}

/// Reason for subject selection (spec §31 Data structures).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SelectionReason {
    Authored,
    CombatActive,
    Contact,
    AnimationBeat,
    Default,
}

/// Override field categories (spec §31 Data structures).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OverrideField {
    Position,
    Orientation,
    Fov,
    OrthoSize,
    CutTiming,
}

/// Override value (spec §31 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum OverrideValue {
    Position(DVec3),
    Orientation(DQuat),
    Fov(Rational),
    OrthoSize(Rational),
    CutTiming(FramePos),
}

/// Rule source for conflict resolution (spec §31 Data structures).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuleSource {
    Override,
    Eyeline,
    ScreenDirection,
    Beat,
    DistanceTransition,
    Default,
}

/// Subject selection for a shot segment (spec §31 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubjectSelection {
    pub primary: Option<NodeId>,
    pub secondary: Option<NodeId>,
    pub reason: SelectionReason,
}

/// Framing target in world space (spec §31 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FramingTarget {
    pub center: DVec2,
    pub half_width: f64,
    pub half_height: f64,
}

/// Camera solution for a segment (spec §31 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraSolution {
    pub position: DVec3,
    pub orientation: DQuat,
    pub fov: Rational,
    pub ortho_size: Option<Rational>,
    pub aspect: f64,
    pub distance_level: DistanceLevel,
}

/// Shot segment with framing and camera solution (spec §31 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShotSegment {
    pub id: SegmentId,
    pub shot_id: ShotId,
    pub start: FramePos,
    pub end: FramePos,
    pub subject: SubjectSelection,
    pub distance: DistanceLevel,
    pub beat_tag: Option<BeatTag>,
    pub camera_solution: CameraSolution,
    pub cut_at_start: bool,
}

/// Override keyframe protecting user-authored channels (spec §31 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OverrideKeyframe {
    pub id: OverrideKeyframeId,
    pub shot_id: ShotId,
    pub field: OverrideField,
    pub value: OverrideValue,
    pub frame_range: (FramePos, FramePos),
}

/// Conflict record for resolved rule conflicts (spec §31 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConflictRecord {
    pub frame_range: (FramePos, FramePos),
    pub winning_rule: RuleSource,
    pub suppressed: Vec<RuleSource>,
}

/// Re-plan token for incremental re-planning (spec §31 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplanToken {
    pub id: ReplanTokenId,
    pub affected_start: FramePos,
    pub affected_end: FramePos,
    pub reason: String,
}

/// Dry-run result showing proposed commands without applying (spec §31 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DryRunResult {
    pub commands: Vec<String>, // Placeholder - will be CommandEnvelope
    pub conflicts: Vec<ConflictRecord>,
    pub segments: Vec<ShotSegment>,
}

/// Choreography configuration (spec §31 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChoreographyConfig {
    pub min_cut_gap_frames: u32,
    pub eyeline_tolerance_radians: f64,
    pub camera_z_clamp: (f64, f64),
    pub screen_aspect: f64,
    pub default_distance: DistanceLevel,
}

impl Default for ChoreographyConfig {
    fn default() -> Self {
        Self {
            min_cut_gap_frames: 12,
            eyeline_tolerance_radians: 0.05,
            camera_z_clamp: (0.5, 500.0),
            screen_aspect: 16.0 / 9.0,
            default_distance: DistanceLevel::Medium,
        }
    }
}

/// Action-aware camera planner (spec §31 Internal logic).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionAwareCameraPlanner {
    pub camera_id: CameraId,
    pub config: ChoreographyConfig,
    pub last_processed: FramePos,
    pub segments: Vec<ShotSegment>,
    pub overrides: BTreeMap<OverrideKeyframeId, OverrideKeyframe>,
    pub conflict_log: Vec<ConflictRecord>,
}

impl ActionAwareCameraPlanner {
    pub fn new(camera_id: CameraId, config: ChoreographyConfig) -> Self {
        Self {
            camera_id,
            config,
            last_processed: FramePos::new(0, Rational::zero()).unwrap_or_default(),
            segments: Vec::new(),
            overrides: BTreeMap::new(),
            conflict_log: Vec::new(),
        }
    }

    /// Dry-run: propose command batch without mutating project state (spec §31 Interfaces).
    ///
    /// NOT IMPLEMENTED (ADR-0022) — returns `Err(Unsupported)` instead of
    /// the previous `todo!()`, which aborted the caller's process. The
    /// signature is now fallible so callers must handle the absence.
    pub fn dry_run(
        &self,
        _now: FramePos,
        _snapshot: &crate::SceneSnapshot,
        _sim: &crate::SimState,
        _events: &[crate::SceneEvent],
    ) -> crate::error::CameraResult<DryRunResult> {
        Err(crate::error::CameraError::Unsupported(
            "dry_run requires scene queries and the planner implementation (see ADR-0022)"
                .into(),
        ))
    }

    /// Run: validate and apply command batch through CommandProcessor (spec §31 Interfaces).
    ///
    /// NOT IMPLEMENTED (ADR-0022): typed `Err(Unsupported)`, never `todo!()`.
    pub fn run(
        &mut self,
        _now: FramePos,
        _snapshot: &crate::SceneSnapshot,
        _sim: &crate::SimState,
        _events: &[crate::SceneEvent],
        _processor: &mut crate::CommandProcessor,
    ) -> crate::error::CameraResult<()> {
        Err(crate::error::CameraError::Unsupported(
            "run requires the planner implementation and CommandProcessor wiring (see ADR-0022)"
                .into(),
        ))
    }

    /// Set manual override protecting a camera channel (spec §31 Interfaces).
    pub fn set_override(
        &mut self,
        keyframe: OverrideKeyframe,
    ) -> crate::error::CameraResult<()> {
        self.overrides.insert(keyframe.id, keyframe);
        Ok(())
    }

    /// Clear manual override for a shot and field (spec §31 Interfaces).
    pub fn clear_override(&mut self, shot_id: ShotId, field: OverrideField) {
        self.overrides.retain(|_, k| !(k.shot_id == shot_id && k.field == field));
    }

    /// Full re-plan: regenerate all segments from scratch (spec §31 Interfaces).
    ///
    /// NOT IMPLEMENTED (ADR-0022): typed `Err(Unsupported)`, never `todo!()`.
    pub fn replan_all(
        &mut self,
        _snapshot: &crate::SceneSnapshot,
        _sim: &crate::SimState,
        _events: &[crate::SceneEvent],
        _processor: &mut crate::CommandProcessor,
    ) -> crate::error::CameraResult<()> {
        Err(crate::error::CameraError::Unsupported(
            "replan_all requires the full planner implementation (see ADR-0022)".into(),
        ))
    }

    /// Incremental re-plan from a token (spec §31 Interfaces).
    ///
    /// NOT IMPLEMENTED (ADR-0022): typed `Err(Unsupported)`, never `todo!()`.
    pub fn replan_from(
        &mut self,
        _token: ReplanToken,
        _snapshot: &crate::SceneSnapshot,
        _sim: &crate::SimState,
        _events: &[crate::SceneEvent],
        _processor: &mut crate::CommandProcessor,
    ) -> crate::error::CameraResult<()> {
        Err(crate::error::CameraError::Unsupported(
            "replan_from requires the incremental planner implementation (see ADR-0022)"
                .into(),
        ))
    }

    /// Query current plan segments (spec §31 Interfaces).
    pub fn plan_query(&self) -> &[ShotSegment] {
        &self.segments
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CameraId, FramePos};
    use anim_core::Rational;

    #[test]
    fn distance_level_multiplier() {
        assert_eq!(DistanceLevel::ExtremeLong.multiplier(), 4.0);
        assert_eq!(DistanceLevel::Long.multiplier(), 2.0);
        assert_eq!(DistanceLevel::Medium.multiplier(), 1.0);
        assert_eq!(DistanceLevel::Close.multiplier(), 0.6);
        assert_eq!(DistanceLevel::ExtremeClose.multiplier(), 0.3);
    }

    #[test]
    fn choreography_config_default() {
        let config = ChoreographyConfig::default();
        assert_eq!(config.min_cut_gap_frames, 12);
        assert_eq!(config.default_distance, DistanceLevel::Medium);
    }

    #[test]
    fn planner_new() {
        let planner = ActionAwareCameraPlanner::new(
            CameraId::from_u64(1),
            ChoreographyConfig::default(),
        );
        assert_eq!(planner.camera_id, CameraId::from_u64(1));
        assert!(planner.segments.is_empty());
    }

    #[test]
    fn typed_ids() {
        let sid1 = ShotId::from_u64(1);
        let sid2 = ShotId::from_u64(2);
        assert_ne!(sid1, sid2);
    }
}
