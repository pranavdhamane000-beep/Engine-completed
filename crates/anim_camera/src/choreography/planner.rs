//! Deterministic read-only planning and atomic publication.

use super::*;
use crate::{CameraError, CameraResult};
use anim_commands::{Command, CommandEnvelope, CommandProcessor};
use anim_core::{ProjectId, Revision, SceneId};
use anim_project::schema::camera::{
    AuthoredCamera, CameraKey, CameraOrthoKeyV1, CameraOverrideValueV1, CameraPlanV1,
    CameraProtectedEditV1, ProjectionMode, ShotBoardV1, ShotTransitionV1, ShotV1,
};
use anim_project::Easing;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlanSubject {
    pub origin: DVec3,
    pub min: DVec3,
    pub max: DVec3,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlanSample {
    pub at: FramePos,
    /// Only visible nodes, with solved world bounds (including descendants for a rig root).
    pub subjects: BTreeMap<NodeId, PlanSubject>,
    pub visible_characters: BTreeSet<NodeId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PlanCueKind {
    ExplicitCut,
    Contact,
    Action,
    Beat,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlanCue {
    pub id: u128,
    pub at: FramePos,
    pub until: FramePos,
    /// Greater values win among derived cuts.
    pub priority: i32,
    pub kind: PlanCueKind,
    pub primary: Option<NodeId>,
    pub secondary: Option<NodeId>,
    pub beat: Option<BeatTag>,
}

/// Frozen snapshot of one camera and its scene across a half-open interval.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanInput {
    pub project: ProjectId,
    pub revision: Revision,
    pub scene: SceneId,
    pub camera_node: NodeId,
    pub camera: AuthoredCamera,
    pub shot_board: ShotBoardV1,
    pub aspect: Rational,
    pub start: FramePos,
    pub end: FramePos,
    pub samples: Vec<PlanSample>,
    pub cues: Vec<PlanCue>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PlanDiagnostic {
    MissingSubject { at: FramePos },
    FramingClamped { at: FramePos, required: f64, actual: f64 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraPlanProposal {
    pub project: ProjectId,
    pub base_revision: Revision,
    pub scene: SceneId,
    pub camera_node: NodeId,
    pub camera: AuthoredCamera,
    pub shot_board: ShotBoardV1,
    pub conflicts: Vec<ConflictRecord>,
    pub diagnostics: Vec<PlanDiagnostic>,
    pub segments: Vec<ShotSegment>,
    #[serde(skip)]
    cache: Vec<CachedSegment>,
}

#[derive(Debug, Clone, PartialEq)]
struct Boundary {
    at: FramePos,
    source: u128,
    shot: ShotId,
    uuid: anim_core::NodeId,
    priority: i32,
    rule: RuleSource,
    compulsory: bool,
    protected: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct SegmentInput {
    start: FramePos,
    end: FramePos,
    boundary: Boundary,
    subject: SubjectSelection,
    bounds: Option<PlanSubject>,
    axis: Option<(DVec2, DVec2)>,
    beat: Option<BeatTag>,
    edits: Vec<OverrideKeyframe>,
    baseline: CameraSolution,
    projection: ProjectionMode,
    near: f64,
    clamp: (f64, f64),
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct CachedSegment {
    input: SegmentInput,
    previous_eye: Option<DVec3>,
    segment: ShotSegment,
    conflicts: Vec<ConflictRecord>,
    diagnostics: Vec<PlanDiagnostic>,
}

impl ActionAwareCameraPlanner {
    pub(super) fn build(
        &self,
        input: &PlanInput,
        token: Option<&ReplanToken>,
    ) -> CameraResult<CameraPlanProposal> {
        self.validate_input(input)?;
        if token.is_some_and(|token| token.affected_start > token.affected_end) {
            return Err(invalid("replan interval ends before it starts"));
        }
        let mut edits: BTreeMap<_, _> = input
            .camera
            .plan
            .iter()
            .flat_map(|plan| &plan.protected)
            .map(read_edit)
            .filter(|edit| !self.removed.contains(&(edit.shot_id, edit.field)))
            .map(|edit| (edit.id, edit))
            .collect();
        edits.extend(self.overrides.iter().map(|(&id, value)| (id, value.clone())));
        for edit in edits.values() {
            validate_edit(edit)?;
        }
        let mut conflicts = Vec::new();
        let cuts =
            choose_cuts(input, &edits, self.config.min_cut_gap_frames, &mut conflicts)?;
        let mut baseline = input.camera.clone();
        baseline.plan = None;
        let mut cache = Vec::new();
        let mut previous_eye = None;
        let refresh_from = token.map(|token| {
            let involving = self
                .cache
                .partition_point(|entry| entry.segment.start <= token.affected_start);
            self.cache
                .get(involving.saturating_sub(2))
                .map_or(input.start, |entry| entry.segment.start)
        });
        for (index, cut) in cuts.iter().enumerate() {
            let end = cuts.get(index + 1).map_or(input.end, |next| next.at);
            let mut splits = BTreeSet::from([cut.at, end]);
            let applies = |edit: &&OverrideKeyframe| {
                edit.field != OverrideField::CutTiming
                    && (edit.shot_id == ShotId(0) || edit.shot_id == cut.shot)
                    && edit.frame_range.0 < end
                    && edit.frame_range.1 > cut.at
            };
            let relevant: Vec<_> = edits.values().filter(applies).collect();
            for edit in &relevant {
                splits.insert(edit.frame_range.0.max(cut.at));
                splits.insert(edit.frame_range.1.min(end));
            }
            let splits: Vec<_> = splits.into_iter().collect();
            for pair in splits.windows(2) {
                let start = pair[0];
                let end = pair[1];
                let operative = relevant.iter().copied().filter(|edit| {
                    edit.frame_range.0 <= start && start < edit.frame_range.1
                });
                let mut protected = BTreeMap::<_, OverrideKeyframe>::new();
                for edit in operative {
                    if let Some(other) = protected.insert(edit.field, edit.clone()) {
                        if other.value != edit.value {
                            return Err(CameraError::ShotConflict(format!(
                                "protected edits {} and {} disagree on {:?} at {start:?}",
                                other.id.0, edit.id.0, edit.field
                            )));
                        }
                    }
                }
                let job = segment_input(
                    input,
                    &baseline,
                    cut,
                    start,
                    end,
                    protected.into_values().collect(),
                    &self.config,
                )?;
                let reuse = token
                    .is_some_and(|token| {
                        start < refresh_from.expect("incremental start")
                            || start >= token.affected_end
                    })
                    .then(|| {
                        self.cache
                            .binary_search_by_key(&start, |entry| entry.segment.start)
                            .ok()
                            .and_then(|index| self.cache.get(index))
                    })
                    .flatten()
                    .filter(|entry| {
                        entry.input == job && entry.previous_eye == previous_eye
                    });
                let entry = if let Some(entry) = reuse {
                    entry.clone()
                } else {
                    solve(job, previous_eye)?
                };
                previous_eye = Some(entry.segment.camera_solution.position);
                cache.push(entry);
            }
        }
        let segments: Vec<_> = cache.iter().map(|entry| entry.segment.clone()).collect();
        conflicts.extend(cache.iter().flat_map(|entry| entry.conflicts.iter().cloned()));
        let diagnostics =
            cache.iter().flat_map(|entry| entry.diagnostics.iter().cloned()).collect();
        let (camera, shot_board) = build_tracks(input, &cuts, &segments, edits.values())?;
        Ok(CameraPlanProposal {
            project: input.project,
            base_revision: input.revision,
            scene: input.scene,
            camera_node: input.camera_node,
            camera,
            shot_board,
            conflicts,
            diagnostics,
            segments,
            cache,
        })
    }

    /// Commit the reviewed values as a single undo step, provided their source is current.
    pub fn apply_proposal(
        &mut self,
        proposal: CameraPlanProposal,
        processor: &mut CommandProcessor,
    ) -> CameraResult<()> {
        let document = processor.document();
        if document.project_id != proposal.project
            || document.revision != proposal.base_revision
        {
            return Err(invalid(
                "the camera proposal's source document or revision has changed",
            ));
        }
        if crate::authored::camera_stream_id(proposal.camera_node) != self.camera_id.0 {
            return Err(invalid("the proposal targets a different camera"));
        }
        let scene = document
            .scenes
            .get(&proposal.scene)
            .ok_or_else(|| invalid("planning scene no longer exists"))?;
        let mut commands = Vec::new();
        if scene.authored_cameras.get(&proposal.camera_node) != Some(&proposal.camera) {
            commands.push(Command::SetCamera {
                scene_id: proposal.scene,
                node_id: proposal.camera_node,
                camera: Some(proposal.camera),
            });
        }
        if scene.shot_board != proposal.shot_board {
            commands.push(Command::SetShotBoard {
                scene_id: proposal.scene,
                board: proposal.shot_board,
            });
        }
        if !commands.is_empty() {
            let envelope = CommandEnvelope::new(document, "Plan camera shots", commands);
            processor.apply(envelope).map_err(|error| invalid(error.to_string()))?;
        }
        self.last_processed =
            proposal.segments.last().map_or(FramePos::zero(), |segment| segment.end);
        self.segments = proposal.segments;
        self.conflict_log = proposal.conflicts;
        self.cache = proposal.cache;
        self.overrides.clear();
        self.removed.clear();
        Ok(())
    }

    fn validate_input(&self, input: &PlanInput) -> CameraResult<()> {
        let (near, far) = self.config.camera_z_clamp;
        if !near.is_finite()
            || !far.is_finite()
            || near <= 0.0
            || near > far
            || !self.config.eyeline_tolerance_radians.is_finite()
            || self.config.eyeline_tolerance_radians < 0.0
            || input.aspect <= Rational::zero()
            || !input.aspect.to_f64().is_finite()
        {
            return Err(invalid("invalid planning distance, aspect, or eyeline tolerance"));
        }
        if input.start >= input.end
            || input.samples.first().map(|sample| sample.at) != Some(input.start)
            || input.samples.windows(2).any(|pair| pair[0].at >= pair[1].at)
            || input.samples.last().is_some_and(|sample| sample.at >= input.end)
        {
            return Err(invalid(
                "planning needs ordered samples covering a nonempty interval",
            ));
        }
        if input.samples.iter().flat_map(|sample| sample.subjects.values()).any(|subject| {
            !subject.origin.is_finite()
                || !subject.min.is_finite()
                || !subject.max.is_finite()
                || !subject.min.cmple(subject.max).all()
        }) {
            return Err(invalid("planning input has invalid subject bounds"));
        }
        if crate::authored::camera_stream_id(input.camera_node) != self.camera_id.0 {
            return Err(invalid("planning input targets a different camera"));
        }
        input.camera.validate().map_err(|error| invalid(error.to_string()))
    }
}

fn invalid(message: impl Into<String>) -> CameraError {
    CameraError::InvalidTrack(message.into())
}

fn digest_id(domain: &str, camera: NodeId, id: u128, at: Option<FramePos>) -> u128 {
    let mut bytes = Vec::from(camera.0.as_bytes().as_slice());
    bytes.extend_from_slice(&id.to_be_bytes());
    if let Some(at) = at {
        bytes.extend_from_slice(&at.frame().to_be_bytes());
        bytes.extend_from_slice(&at.subframe().num().to_be_bytes());
        bytes.extend_from_slice(&at.subframe().den().to_be_bytes());
    }
    let hash = anim_core::domain_hash(domain, &bytes);
    u128::from_be_bytes(hash[..16].try_into().expect("digest prefix"))
}

fn boundary(
    input: &PlanInput,
    at: FramePos,
    source: u128,
    priority: i32,
    rule: RuleSource,
    compulsory: bool,
) -> Boundary {
    let uuid = digest_id("anim_camera.planned_shot.v1", input.camera_node, source, None);
    Boundary {
        at,
        source,
        priority,
        rule,
        compulsory,
        shot: ShotId(uuid as u64),
        uuid: NodeId::from_u128(uuid),
        protected: false,
    }
}

fn distance(a: FramePos, b: FramePos) -> CameraResult<Rational> {
    let (lo, hi) = (a.min(b), a.max(b));
    Rational::new(i128::from(hi.frame()) - i128::from(lo.frame()), 1)
        .and_then(|whole| whole.checked_add(*hi.subframe()))
        .and_then(|value| value.checked_sub(*lo.subframe()))
        .map_err(|error| invalid(error.to_string()))
}

fn choose_cuts(
    input: &PlanInput,
    edits: &BTreeMap<OverrideKeyframeId, OverrideKeyframe>,
    gap: u32,
    conflicts: &mut Vec<ConflictRecord>,
) -> CameraResult<Vec<Boundary>> {
    let first =
        digest_id("anim_camera.plan_start.v1", input.camera_node, 0, Some(input.start));
    let mut candidates =
        vec![boundary(input, input.start, first, i32::MAX, RuleSource::Default, true)];
    for cue in input.cues.iter().filter(|cue| input.start <= cue.at && cue.at < input.end) {
        candidates.push(boundary(
            input,
            cue.at,
            cue.id,
            cue.priority,
            match cue.kind {
                PlanCueKind::ExplicitCut => RuleSource::AuthoredCut,
                PlanCueKind::Contact => RuleSource::Contact,
                PlanCueKind::Action => RuleSource::Action,
                PlanCueKind::Beat => RuleSource::Beat,
            },
            cue.kind == PlanCueKind::ExplicitCut,
        ));
    }
    let mut ids = BTreeSet::new();
    if candidates.iter().any(|cut| cut.shot == ShotId(0) || !ids.insert(cut.shot)) {
        return Err(invalid("duplicate planning boundary identity"));
    }
    for edit in edits.values() {
        let OverrideValue::CutTiming(at) = edit.value else { continue };
        let Some(cut) = candidates.iter_mut().find(|cut| cut.shot == edit.shot_id) else {
            continue;
        };
        if cut.protected && cut.at != at {
            return Err(CameraError::ShotConflict(
                "protected edits disagree on the same cut".into(),
            ));
        }
        if cut.compulsory && !cut.protected && cut.at != at {
            return Err(CameraError::ShotConflict(
                "a protected edit cannot move a compulsory cut".into(),
            ));
        }
        if cut.at == at && cut.compulsory && !cut.protected {
            continue;
        }
        if cut.at < edit.frame_range.0
            || cut.at >= edit.frame_range.1
            || at < input.start
            || at >= input.end
        {
            return Err(CameraError::ShotConflict(
                "protected cut is outside its authored range or the planning interval"
                    .into(),
            ));
        }
        cut.at = at;
        cut.compulsory = true;
        cut.protected = true;
        cut.rule = RuleSource::Override;
    }
    let gap = Rational::new(i128::from(gap), 1).expect("u32 frame count");
    let (mut kept, mut derived): (Vec<_>, Vec<_>) =
        candidates.into_iter().partition(|cut| cut.compulsory);
    kept.sort_by_key(|cut| (cut.at, cut.source));
    for pair in kept.windows(2) {
        if (pair[0].protected || pair[1].protected)
            && (pair[0].at == pair[1].at || distance(pair[0].at, pair[1].at)? < gap)
        {
            return Err(CameraError::ShotConflict(format!(
                "protected cut {} conflicts with compulsory cut {}",
                pair[0].source, pair[1].source
            )));
        }
    }
    // Several explicit markers at the same position are one cut. The first
    // sample still anchors the interval even when a marker shares its time.
    kept.sort_by_key(|cut| (cut.at, cut.source != first, cut.source));
    kept.dedup_by_key(|cut| cut.at);
    derived.sort_by_key(|cut| (std::cmp::Reverse(cut.priority), cut.at, cut.source));
    for cut in derived {
        let mut conflict = None;
        for winner in &kept {
            if winner.at == cut.at || distance(winner.at, cut.at)? < gap {
                conflict = Some(winner);
                break;
            }
        }
        if let Some(winner) = conflict {
            conflicts.push(ConflictRecord {
                frame_range: (winner.at.min(cut.at), winner.at.max(cut.at)),
                winning_rule: winner.rule,
                suppressed: vec![cut.rule],
                winning_boundary: Some(winner.source),
                suppressed_boundaries: vec![cut.source],
            });
        } else {
            kept.push(cut);
        }
    }
    kept.sort_by_key(|cut| cut.at);
    Ok(kept)
}

fn read_edit(wire: &CameraProtectedEditV1) -> OverrideKeyframe {
    let (field, value) = match wire.value {
        CameraOverrideValueV1::Position(value) => {
            (OverrideField::Position, OverrideValue::Position(DVec3::from_array(value)))
        }
        CameraOverrideValueV1::Orientation(value) => (
            OverrideField::Orientation,
            OverrideValue::Orientation(DQuat::from_array(value)),
        ),
        CameraOverrideValueV1::Fov(value) => {
            (OverrideField::Fov, OverrideValue::Fov(value))
        }
        CameraOverrideValueV1::OrthoSize(value) => {
            (OverrideField::OrthoSize, OverrideValue::OrthoSize(value))
        }
        CameraOverrideValueV1::CutTiming(value) => {
            (OverrideField::CutTiming, OverrideValue::CutTiming(value))
        }
    };
    OverrideKeyframe {
        id: OverrideKeyframeId(wire.id),
        shot_id: ShotId(wire.shot),
        field,
        value,
        frame_range: (wire.start, wire.end),
    }
}

fn write_edit(edit: &OverrideKeyframe) -> CameraProtectedEditV1 {
    let value = match edit.value {
        OverrideValue::Position(value) => CameraOverrideValueV1::Position(value.to_array()),
        OverrideValue::Orientation(value) => {
            CameraOverrideValueV1::Orientation(value.to_array())
        }
        OverrideValue::Fov(value) => CameraOverrideValueV1::Fov(value),
        OverrideValue::OrthoSize(value) => CameraOverrideValueV1::OrthoSize(value),
        OverrideValue::CutTiming(value) => CameraOverrideValueV1::CutTiming(value),
    };
    CameraProtectedEditV1 {
        id: edit.id.0,
        shot: edit.shot_id.0,
        start: edit.frame_range.0,
        end: edit.frame_range.1,
        value,
    }
}

pub(super) fn validate_edit(edit: &OverrideKeyframe) -> CameraResult<()> {
    let valid = match (&edit.field, &edit.value) {
        (OverrideField::Position, OverrideValue::Position(value)) => {
            value.as_vec3().is_finite()
        }
        (OverrideField::Orientation, OverrideValue::Orientation(value)) => {
            (value.length_squared() - 1.0).abs() <= 1e-6
        }
        (OverrideField::Fov, OverrideValue::Fov(value)) => {
            value.to_f64() > 1.0 && value.to_f64() < 140.0
        }
        (OverrideField::OrthoSize, OverrideValue::OrthoSize(value)) => {
            *value > Rational::zero()
        }
        (OverrideField::CutTiming, OverrideValue::CutTiming(value)) => {
            edit.shot_id != ShotId(0)
                && edit.frame_range.0 <= *value
                && *value < edit.frame_range.1
        }
        _ => false,
    };
    if !valid || edit.frame_range.0 >= edit.frame_range.1 {
        return Err(invalid(format!("invalid protected edit {}", edit.id.0)));
    }
    Ok(())
}

fn pick_subject(
    input: &PlanInput,
    sample: &PlanSample,
    at: FramePos,
) -> (SubjectSelection, Option<BeatTag>) {
    let authored = input.camera.movement.as_ref().map(|movement| &movement.subjects);
    let visible = |id: NodeId| sample.subjects.contains_key(&id);
    if let Some(primary) =
        authored.and_then(|subjects| subjects.primary).filter(|&id| visible(id))
    {
        return (
            SubjectSelection {
                primary: Some(primary),
                secondary: authored
                    .and_then(|subjects| subjects.secondary)
                    .filter(|&id| visible(id)),
                reason: SelectionReason::Authored,
            },
            None,
        );
    }
    for (kind, reason) in [
        (PlanCueKind::Contact, SelectionReason::Contact),
        (PlanCueKind::Action, SelectionReason::CombatActive),
        (PlanCueKind::Beat, SelectionReason::AnimationBeat),
    ] {
        let candidate = input
            .cues
            .iter()
            .filter(|cue| {
                cue.kind == kind && cue.at <= at && (at == cue.at || at < cue.until)
            })
            .filter(|cue| {
                cue.primary.is_some_and(visible)
                    && (kind != PlanCueKind::Contact || cue.secondary.is_some_and(visible))
            })
            .min_by_key(|cue| (std::cmp::Reverse(cue.priority), cue.at, cue.id));
        if let Some(cue) = candidate {
            return (
                SubjectSelection {
                    primary: cue.primary,
                    secondary: cue.secondary.filter(|&id| visible(id)),
                    reason,
                },
                cue.beat,
            );
        }
    }
    (
        SubjectSelection {
            primary: sample.visible_characters.iter().copied().find(|&id| visible(id)),
            secondary: None,
            reason: SelectionReason::Default,
        },
        None,
    )
}

fn segment_input(
    input: &PlanInput,
    baseline: &AuthoredCamera,
    cut: &Boundary,
    start: FramePos,
    end: FramePos,
    edits: Vec<OverrideKeyframe>,
    config: &ChoreographyConfig,
) -> CameraResult<SegmentInput> {
    let first = input.samples.partition_point(|sample| sample.at <= start) - 1;
    let sample = &input.samples[first];
    let (subject, beat) = pick_subject(input, sample, start);
    let selected = [subject.primary, subject.secondary];
    let mut bounds = None::<PlanSubject>;
    for sample in input.samples[first..].iter().take_while(|sample| sample.at < end) {
        for node in selected.iter().flatten() {
            if let Some(&geometry) = sample.subjects.get(node) {
                bounds = Some(match bounds {
                    Some(old) => PlanSubject {
                        min: old.min.min(geometry.min),
                        max: old.max.max(geometry.max),
                        ..old
                    },
                    None => geometry,
                });
            }
        }
    }
    let axis = subject.primary.zip(subject.secondary).map(|(a, b)| {
        (sample.subjects[&a].origin.truncate(), sample.subjects[&b].origin.truncate())
    });
    let sample = crate::authored::sample_authored_camera(baseline, start, input.aspect)?;
    Ok(SegmentInput {
        start,
        end,
        boundary: cut.clone(),
        subject,
        bounds,
        axis,
        beat,
        edits,
        baseline: CameraSolution {
            position: sample.pose.position.as_dvec3(),
            orientation: sample.pose.rotation.as_dquat()
                * DQuat::from_rotation_z(sample.pose.roll),
            fov: sample.params.fov_vertical,
            ortho_size: Some(sample.params.ortho_size),
            aspect: input.aspect.to_f64(),
            distance_level: config.default_distance,
        },
        projection: baseline.projection,
        near: f64::from(baseline.near),
        clamp: config.camera_z_clamp,
    })
}

fn solve(input: SegmentInput, previous_eye: Option<DVec3>) -> CameraResult<CachedSegment> {
    let mut solution = input.baseline.clone();
    let mut conflicts = Vec::new();
    let mut diagnostics = Vec::new();
    let mut position = None;
    let mut orientation = None;
    let mut ortho = None;
    for edit in &input.edits {
        match edit.value {
            OverrideValue::Position(value) => position = Some(value),
            OverrideValue::Orientation(value) => orientation = Some(value),
            OverrideValue::Fov(value) => solution.fov = value,
            OverrideValue::OrthoSize(value) => ortho = Some(value),
            OverrideValue::CutTiming(_) => unreachable!("timing edits apply to boundaries"),
        }
    }
    if let Some(bounds) = input.bounds {
        let center = (bounds.min + bounds.max) * 0.5;
        let side = input
            .axis
            .and_then(|(a, b)| (b - a).try_normalize())
            .map_or(DVec2::ZERO, |axis| DVec2::new(-axis.y, axis.x));
        let crosses = |eye: DVec3| {
            previous_eye.zip(input.axis).is_some_and(|(prior, (a, b))| {
                crate::transitions::check_180_crossing(
                    prior.truncate().as_vec2(),
                    eye.truncate().as_vec2(),
                    a.as_vec2(),
                    b.as_vec2(),
                )
                .crossing_detected
            })
        };
        let mut offset = side * 0.25;
        if position.is_none()
            && orientation.is_none()
            && crosses(center + offset.extend(-1.0))
        {
            offset = -offset;
            conflicts.push(rule_conflict(
                &input,
                RuleSource::ScreenDirection,
                RuleSource::Default,
            ));
        }
        let forward = (-offset).extend(1.0).normalize();
        let fitted_orientation =
            orientation.unwrap_or_else(|| DQuat::from_rotation_arc(DVec3::Z, forward));
        let view_forward = fitted_orientation * DVec3::Z;
        // For a protected backwards angle, keep its orientation and still place
        // the unprotected position within the ordinary camera depth limits.
        let ray = if view_forward.z > 1e-6 { view_forward } else { forward };
        let fit = crate::framing::fit_planned_bounds(
            bounds.min,
            bounds.max,
            center,
            fitted_orientation,
            ray,
            solution.aspect,
            solution.fov.to_f64(),
            (1.2 * solution.distance_level.multiplier()).max(1.0),
            input.near,
            input.projection,
        );
        let actual = fit.depth.clamp(input.clamp.0, input.clamp.1);
        if actual < fit.depth {
            diagnostics.push(PlanDiagnostic::FramingClamped {
                at: input.start,
                required: fit.depth,
                actual,
            });
        }
        solution.position = position.unwrap_or(center - ray * (actual / ray.z));
        solution.orientation = if let Some(protected) = orientation {
            protected
        } else if position.is_some() {
            (center - solution.position)
                .try_normalize()
                .map_or(fitted_orientation, |direction| {
                    DQuat::from_rotation_arc(DVec3::Z, direction)
                })
        } else {
            fitted_orientation
        };
        if input.projection == ProjectionMode::Orthographic {
            solution.ortho_size = Some(round_height(fit.ortho_height)?);
        }
        if crosses(solution.position) && (position.is_some() || orientation.is_some()) {
            conflicts.push(rule_conflict(
                &input,
                RuleSource::Override,
                RuleSource::ScreenDirection,
            ));
        }
    } else {
        diagnostics.push(PlanDiagnostic::MissingSubject { at: input.start });
        solution.position = position.unwrap_or(solution.position);
        solution.orientation = orientation.unwrap_or(solution.orientation);
    }
    if let Some(size) = ortho {
        solution.ortho_size = Some(size);
    }
    if !solution.position.as_vec3().is_finite() || !solution.orientation.is_finite() {
        return Err(invalid("planned camera pose is not representable"));
    }
    let segment_id = if input.start == input.boundary.at {
        input.boundary.shot.0
    } else {
        digest_id(
            "anim_camera.planned_segment.v1",
            input.boundary.uuid,
            input.boundary.source,
            Some(input.start),
        ) as u64
    };
    let segment = ShotSegment {
        id: SegmentId(segment_id),
        shot_id: input.boundary.shot,
        start: input.start,
        end: input.end,
        subject: input.subject.clone(),
        distance: solution.distance_level,
        beat_tag: input.beat,
        camera_solution: solution,
        cut_at_start: input.start == input.boundary.at,
    };
    Ok(CachedSegment { input, previous_eye, segment, conflicts, diagnostics })
}

fn rule_conflict(
    input: &SegmentInput,
    winner: RuleSource,
    loser: RuleSource,
) -> ConflictRecord {
    ConflictRecord {
        frame_range: (input.start, input.end),
        winning_rule: winner,
        suppressed: vec![loser],
        winning_boundary: None,
        suppressed_boundaries: Vec::new(),
    }
}

fn round_height(height: f64) -> CameraResult<Rational> {
    let scaled = (height * 1_000_000.0).ceil().max(1.0);
    if !scaled.is_finite() || scaled >= i128::MAX as f64 {
        return Err(invalid("orthographic framing height overflows the camera track"));
    }
    Rational::new(scaled as i128, 1_000_000).map_err(|error| invalid(error.to_string()))
}

fn build_tracks<'a>(
    input: &PlanInput,
    cuts: &[Boundary],
    segments: &[ShotSegment],
    edits: impl Iterator<Item = &'a OverrideKeyframe>,
) -> CameraResult<(AuthoredCamera, ShotBoardV1)> {
    let mut camera = input.camera.clone();
    let mut board = input.shot_board.clone();
    let owned: BTreeSet<_> =
        camera.plan.iter().flat_map(|plan| &plan.shots).copied().collect();
    board
        .shots
        .retain(|shot| shot.camera != input.camera_node || !owned.contains(&shot.id));
    if let Some(shot) =
        board.shots.iter().find(|shot| shot.start < input.end && shot.end > input.start)
    {
        return Err(CameraError::ShotConflict(format!(
            "planning interval overlaps authored shot {}",
            shot.id
        )));
    }
    let mut ids = Vec::new();
    for (index, cut) in cuts.iter().enumerate() {
        ids.push(cut.uuid.0);
        board.shots.push(ShotV1 {
            id: cut.uuid.0,
            camera: input.camera_node,
            start: cut.at,
            end: cuts.get(index + 1).map_or(input.end, |next| next.at),
            priority: 0,
            transition_out: Some(ShotTransitionV1::HardCut),
            simulate_when_inactive: false,
            rig_override: None,
        });
    }
    board.shots.sort_by_key(|shot| (shot.start, shot.id));
    let mut segment_ids = BTreeSet::new();
    if segments.iter().any(|segment| !segment_ids.insert(segment.id)) {
        return Err(invalid("duplicate generated camera segment identity"));
    }
    camera.plan = Some(Box::new(CameraPlanV1 {
        start: input.start,
        end: input.end,
        keys: segments
            .iter()
            .map(|segment| CameraKey {
                at: segment.start,
                position: segment.camera_solution.position.as_vec3().to_array(),
                rotation: segment
                    .camera_solution
                    .orientation
                    .as_quat()
                    .normalize()
                    .to_array(),
                roll: 0.0,
                fov_vertical: segment.camera_solution.fov,
                easing: Easing::Step,
            })
            .collect(),
        ortho_keys: segments
            .iter()
            .filter_map(|segment| {
                segment
                    .camera_solution
                    .ortho_size
                    .map(|height| CameraOrthoKeyV1 { at: segment.start, height })
            })
            .collect(),
        shots: ids,
        protected: edits.map(write_edit).collect(),
    }));
    camera.validate().map_err(|error| invalid(error.to_string()))?;
    Ok((camera, board))
}
