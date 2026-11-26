//! Per-view camera replay: one history, one movement controller, one sample.
//!
//! Two things here are deliberate:
//!
//! 1. `PreviousFrameState` is keyed by `ViewId`, not by camera. A cut that
//!    names the SAME camera is still a new shot, and the blueprint's acceptance
//!    test is exactly that: sharing one history across the two views of a
//!    transition must change the result. Keying by `(camera, shot)` makes that
//!    impossible by construction rather than by discipline.
//! 2. Movement controllers are stepped on the canonical tick stream, including
//!    shots that are inactive but declare `simulate_when_inactive`. An inactive
//!    camera therefore re-enters with the trauma/handheld state a continuous
//!    play would have, instead of a fresh controller.

use crate::error::{PlaybackError, PlaybackResult};
use anim_camera::authored::{
    sample_authored_camera, sample_movement_camera, AuthoredMovement, AuthoredMovementTick,
};
use anim_camera::choreography::{
    CameraSolution, DistanceLevel, SegmentId, SelectionReason, ShotId, ShotSegment,
    SubjectSelection,
};
use anim_camera::movement::{MovementImpact, SubjectGeometry};
use anim_camera::{CameraId, MovementController, MovementFrame};
use anim_core::{FramePos, FrameRate, NodeId, Rational};
use anim_project::schema::camera::AuthoredCamera;
use anim_render::camera::CameraView;
use anim_render::draw_list::PreviousFrameState;
use anim_scene::SceneSnapshot;
use anim_sim::SimTick;
use glam::{DVec3, Mat4, Vec3};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Identity of one camera view inside the display frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ViewId {
    /// The scene node that owns the authored camera.
    pub camera: NodeId,
    /// 1-based shot ordinal from the shot board; `0` for the legacy
    /// cut-marker path, where a cut marker already separates histories.
    pub shot: u64,
}

impl ViewId {
    pub fn legacy(camera: NodeId) -> Self {
        Self { camera, shot: 0 }
    }
}

/// A caller-supplied authored sampler, kept so constructed `ExportJob`s with a
/// fake sampler keep working. Production uses `Shared`.
pub type LegacySampler =
    fn(&AuthoredCamera, FramePos, Rational) -> PlaybackResult<CameraView>;

#[derive(Clone, Copy)]
pub enum CameraSampler {
    /// `anim_camera::authored::sample_authored_camera`.
    Shared,
    /// The pre-Task-24 function pointer (tests and embedding callers).
    Legacy(LegacySampler),
}

impl std::fmt::Debug for CameraSampler {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Shared => formatter.write_str("CameraSampler::Shared"),
            Self::Legacy(_) => formatter.write_str("CameraSampler::Legacy"),
        }
    }
}

struct CameraController {
    authored: AuthoredCamera,
    movement: AuthoredMovement,
    controller: MovementController,
    start: FramePos,
    end: FramePos,
    simulate_when_inactive: bool,
    last: Option<MovementFrame>,
    last_tick: Option<SimTick>,
}

/// Owns every per-view camera input the frame recipe needs.
pub struct CameraSession {
    aspect: Rational,
    sampler: CameraSampler,
    history: BTreeMap<ViewId, PreviousFrameState>,
    controllers: BTreeMap<ViewId, CameraController>,
    previous_subjects: BTreeMap<NodeId, DVec3>,
}

impl CameraSession {
    pub fn new(aspect: Rational, sampler: CameraSampler) -> Self {
        Self {
            aspect,
            sampler,
            history: BTreeMap::new(),
            controllers: BTreeMap::new(),
            previous_subjects: BTreeMap::new(),
        }
    }

    pub fn aspect(&self) -> Rational {
        self.aspect
    }

    /// Register a movement-driven camera. The authored camera is cloned because
    /// the base pose for every tick is sampled from its keys.
    pub fn insert_movement(
        &mut self,
        view: ViewId,
        authored: AuthoredCamera,
        movement: AuthoredMovement,
        start: FramePos,
        end: FramePos,
        simulate_when_inactive: bool,
    ) -> PlaybackResult<()> {
        let controller = MovementController::new(
            CameraId::from_u64(anim_camera::authored::camera_stream_id(view.camera)),
            movement.config.clone(),
        )?;
        self.controllers.insert(
            view,
            CameraController {
                authored,
                movement,
                controller,
                start,
                end,
                simulate_when_inactive,
                last: None,
                last_tick: None,
            },
        );
        Ok(())
    }

    /// Advance each live view, including shots configured to simulate offscreen.
    #[allow(clippy::too_many_arguments)]
    pub fn tick(
        &mut self,
        tick: SimTick,
        position: FramePos,
        snapshot: &Arc<SceneSnapshot>,
        scene: &anim_project::SceneData,
        state: &anim_sim::state::SimState,
        fps: FrameRate,
        ticks_per_frame: i64,
        active: &[ViewId],
        impacts: &[MovementImpact],
    ) -> PlaybackResult<()> {
        if !self.controllers.iter().any(|(id, controller)| {
            active.contains(id) || controller.simulate_when_inactive
        }) {
            self.previous_subjects.clear();
            return Ok(());
        }
        let seconds_per_frame = Rational::new(i128::from(fps.den), i128::from(fps.num))
            .map_err(|error| PlaybackError::Invalid(error.to_string()))?;
        let tick_seconds = seconds_per_frame
            .checked_div(
                Rational::new(i128::from(ticks_per_frame), 1)
                    .map_err(|error| PlaybackError::Invalid(error.to_string()))?,
            )
            .map_err(|error| PlaybackError::Invalid(error.to_string()))?;
        let subjects = subject_geometry(snapshot, scene, state)?;
        let seconds = tick_seconds.to_f64();
        let subject_views: Vec<SubjectGeometry<'_>> = subjects
            .iter()
            .map(|subject| SubjectGeometry {
                id: subject.id,
                origin: subject.origin,
                velocity: self
                    .previous_subjects
                    .get(&subject.id)
                    .map_or(DVec3::ZERO, |previous| (subject.origin - previous) / seconds),
                rigid_corners: &subject.corners,
                mesh_vertices: &subject.mesh,
            })
            .collect();
        for (&view, controller) in &mut self.controllers {
            let live = active.contains(&view);
            if !live && !controller.simulate_when_inactive {
                continue;
            }
            if controller
                .last_tick
                .is_some_and(|last| last.0.checked_add(1) != Some(tick.0))
            {
                controller.controller.reset(tick)?;
            }
            let sample =
                sample_authored_camera(&controller.authored, position, self.aspect)?;
            let segment = ShotSegment {
                id: SegmentId::from_u64(view.shot.max(1)),
                shot_id: ShotId::from_u64(view.shot.max(1)),
                start: controller.start,
                end: controller.end,
                subject: SubjectSelection {
                    primary: controller.movement.subjects.primary,
                    secondary: controller.movement.subjects.secondary,
                    reason: SelectionReason::Authored,
                },
                distance: DistanceLevel::Medium,
                beat_tag: None,
                camera_solution: CameraSolution {
                    position: sample.pose.position.as_dvec3(),
                    orientation: sample.pose.rotation.as_dquat(),
                    fov: sample.params.fov_vertical,
                    ortho_size: Some(sample.params.ortho_size),
                    aspect: self.aspect.to_f64(),
                    distance_level: DistanceLevel::Medium,
                },
                cut_at_start: !controller.simulate_when_inactive
                    && position == controller.start,
            };
            let base = anim_camera::MovementInput {
                snapshot: snapshot.clone(),
                segment,
                base_pose: sample.pose,
                events: snapshot.events.to_vec(),
            };
            let mut evaluated = controller.movement.evaluate_input_in_scene(
                AuthoredMovementTick {
                    base: &base,
                    params: &sample.params,
                    frame_rate: fps,
                    tick_seconds,
                    subjects: &subject_views,
                    impacts,
                },
                Some(scene),
            )?;
            apply_plan_protection(
                &controller.authored,
                scene,
                view,
                position,
                &mut evaluated.protected,
            );
            let frame = controller.controller.step_evaluated(tick, &evaluated)?;
            controller.last = Some(frame);
            controller.last_tick = Some(tick);
        }
        self.previous_subjects = subjects.into_iter().map(|s| (s.id, s.origin)).collect();
        Ok(())
    }

    /// Sample one view's camera for `position`. A movement controller that has
    /// produced a frame for this camera owns the result; otherwise the authored
    /// keys (or the caller's legacy sampler) do.
    pub fn sample(
        &self,
        view: ViewId,
        authored: &AuthoredCamera,
        at: FramePos,
    ) -> PlaybackResult<CameraView> {
        if let Some(controller) = self.controllers.get(&view) {
            if let Some(frame) = &controller.last {
                let base = sample_authored_camera(authored, at, self.aspect)?;
                let sampled = sample_movement_camera(
                    frame,
                    &base.params,
                    controller.movement.config.active_layers,
                )?;
                return Ok(view_from(sampled, authored));
            }
        }
        match self.sampler {
            CameraSampler::Shared => {
                let sampled = sample_authored_camera(authored, at, self.aspect)?;
                Ok(view_from(sampled, authored))
            }
            CameraSampler::Legacy(sample) => sample(authored, at, self.aspect),
        }
    }

    /// The history for one view, created fresh on first use.
    pub fn previous(&mut self, view: ViewId, tick: SimTick) -> &PreviousFrameState {
        let previous = self.history.entry(view).or_insert_with(PreviousFrameState::fresh);
        if previous.history.previous_tick != Some(tick) {
            *previous = PreviousFrameState::fresh();
        }
        previous
    }

    /// Commit a successfully submitted view. The generation is the playback
    /// copy's own bookkeeping: mesh history is keyed by it consistently, and
    /// the renderer keeps its own separate `PreviousFrameState`.
    pub fn commit(&mut self, view: ViewId, frame: &anim_render::draw_list::RenderFrame) {
        self.history
            .entry(view)
            .or_insert_with(PreviousFrameState::fresh)
            .record_successful_submission(frame, 0);
    }

    /// Drop one view's history (seek, reload, resize).
    pub fn invalidate(&mut self, view: ViewId) {
        self.history.remove(&view);
    }

    pub fn invalidate_all(&mut self) {
        self.history.clear();
    }
}

fn apply_plan_protection(
    camera: &AuthoredCamera,
    scene: &anim_project::SceneData,
    view: ViewId,
    at: FramePos,
    channels: &mut anim_camera::movement::ProtectedChannels,
) {
    use anim_project::schema::camera::CameraOverrideValueV1;
    let Some(plan) = &camera.plan else { return };
    if at < plan.start || at >= plan.end {
        return;
    }
    let Some(shot) =
        view.shot.checked_sub(1).and_then(|i| scene.shot_board.shots.get(i as usize))
    else {
        return;
    };
    if !plan.shots.contains(&shot.id) {
        return;
    }
    let id = shot.id.as_u128() as u64;
    for edit in &plan.protected {
        if (edit.shot != 0 && edit.shot != id) || at < edit.start || at >= edit.end {
            continue;
        }
        match edit.value {
            CameraOverrideValueV1::Position(value) => {
                channels.position = Some(DVec3::from_array(value))
            }
            CameraOverrideValueV1::Orientation(value) => {
                channels.orientation = Some(glam::DQuat::from_array(value))
            }
            CameraOverrideValueV1::Fov(value) => channels.fov = Some(value),
            CameraOverrideValueV1::OrthoSize(value) => channels.ortho_size = Some(value),
            CameraOverrideValueV1::CutTiming(_) => {}
        }
    }
}

/// Freeze solved subject bounds and effective action beats for a planner request.
/// Extra samples can include pending protected edit boundaries. Sampling never
/// publishes a plan or changes the caller's document or playback session.
pub fn camera_plan_input(
    document: &anim_project::ProjectDocument,
    scene_id: anim_core::SceneId,
    camera_node: NodeId,
    start: FramePos,
    end: FramePos,
    aspect: Rational,
    extra_samples: &[FramePos],
) -> PlaybackResult<anim_camera::choreography::PlanInput> {
    use anim_camera::choreography::{
        BeatTag, PlanCue, PlanCueKind, PlanInput, PlanSample, PlanSubject,
    };
    use anim_core::hash::Canonical;
    use anim_project::{EventKind, MarkerKind};
    use std::collections::BTreeSet;

    if start < FramePos::zero() || end <= start {
        return Err(PlaybackError::Invalid(
            "planning interval must be nonempty and nonnegative".into(),
        ));
    }
    let scene = document
        .scenes
        .get(&scene_id)
        .ok_or_else(|| PlaybackError::Invalid("planning scene is missing".into()))?;
    let camera = scene.authored_cameras.get(&camera_node).ok_or_else(|| {
        PlaybackError::Camera("planning camera has no authored track".into())
    })?;
    let mut context = anim_sim::SimulationContext::build(document.clone(), scene_id, 0, 1)?;
    let mut state = context.initial()?;
    let schedule = context.schedule.clone();
    let clock = state.clock;
    let rate = Rational::new(clock.rate.num.into(), clock.rate.den.into())
        .map_err(|error| PlaybackError::Invalid(error.to_string()))?;
    let ticks = |at: FramePos| {
        clock
            .frame_rate
            .time_of(at)
            .and_then(|at| at.checked_mul(rate))
            .map_err(|error| PlaybackError::Invalid(error.to_string()))
    };
    let mut cues = Vec::new();
    for beat in context.combat_beats()? {
        cues.push(PlanCue {
            id: beat.id,
            at: beat.at,
            until: beat.until,
            priority: if beat.target.is_some() { 100 } else { 50 },
            kind: if beat.target.is_some() {
                PlanCueKind::Contact
            } else {
                PlanCueKind::Action
            },
            primary: Some(beat.actor),
            secondary: beat.target,
            beat: beat.target.map(|_| BeatTag::Impact),
        });
    }
    for marker in &scene.markers {
        let mut bytes = Vec::from(scene_id.0.as_bytes().as_slice());
        marker.at.append_canonical(&mut bytes);
        bytes.push(if marker.kind == MarkerKind::Cut { 0 } else { 1 });
        bytes.extend_from_slice(marker.name.as_bytes());
        let digest = anim_core::domain_hash("anim_playback.camera_cut_marker.v1", &bytes);
        let explicit = marker.kind == MarkerKind::Cut;
        let subject = scene
            .nodes
            .iter()
            .find(|(_, node)| node.name == marker.name)
            .map(|(&id, _)| id);
        let beat = match marker.name.to_ascii_lowercase().as_str() {
            "impact" => Some(BeatTag::Impact),
            "reveal" => Some(BeatTag::Reveal),
            "climax" => Some(BeatTag::Climax),
            _ => None,
        };
        cues.push(PlanCue {
            id: u128::from_be_bytes(digest[..16].try_into().expect("digest prefix")),
            at: marker.at,
            until: if explicit { marker.at } else { end },
            priority: if explicit { i32::MAX } else { 0 },
            kind: if explicit { PlanCueKind::ExplicitCut } else { PlanCueKind::Beat },
            primary: if explicit { None } else { subject },
            secondary: None,
            beat,
        });
    }
    for (&id, event) in
        scene.events.iter().filter(|(_, event)| event.kind == EventKind::Note)
    {
        for (index, &time) in event.times.iter().enumerate() {
            let at = clock
                .frame_rate
                .frame_containing(time)
                .map_err(|error| PlaybackError::Invalid(error.to_string()))?;
            let occurrence =
                anim_sim::events::derive_event_occurrence_id(&id, index as u32);
            cues.push(PlanCue {
                id: occurrence.0.as_u128(),
                at,
                until: end,
                priority: event.priority.saturating_neg(),
                kind: PlanCueKind::Beat,
                primary: Some(event.source),
                secondary: None,
                beat: None,
            });
        }
    }
    let mut positions = BTreeSet::from([start]);
    positions.extend(extra_samples.iter().copied().filter(|&at| start <= at && at < end));
    positions.extend(cues.iter().map(|cue| cue.at).filter(|&at| start <= at && at < end));
    if let Some(plan) = &camera.plan {
        positions.extend(
            plan.protected
                .iter()
                .flat_map(|edit| [edit.start, edit.end])
                .filter(|&at| start <= at && at < end),
        );
    }
    let first = ticks(start)?
        .ceil_to_i64()
        .map_err(|error| PlaybackError::Invalid(error.to_string()))?;
    let last = ticks(end)?
        .ceil_to_i64()
        .map_err(|error| PlaybackError::Invalid(error.to_string()))?;
    for tick in first..last {
        let at = clock
            .frame_rate
            .frame_containing(clock.time_of_tick(SimTick(tick))?)
            .map_err(|error| PlaybackError::Invalid(error.to_string()))?;
        positions.insert(at);
    }
    let character_ids: BTreeSet<_> = scene
        .characters
        .keys()
        .copied()
        .chain(scene.combat.participants.values().map(|participant| participant.entity))
        .collect();
    let mut samples = Vec::new();
    for at in positions {
        let target_tick = ticks(at)?
            .floor_to_i64()
            .map_err(|error| PlaybackError::Invalid(error.to_string()))?;
        while state.tick.0 < target_tick {
            anim_sim::step_once(&mut state, &schedule, &mut context)?;
        }
        let snapshot = anim_scene::SceneEvaluator::evaluate(document, scene_id, at)
            .map_err(|error| PlaybackError::Simulation(error.to_string()))?;
        let geometry = subject_geometry(&snapshot, scene, &state)?;
        let parents: BTreeMap<_, _> =
            snapshot.nodes.iter().map(|node| (node.id, node.parent)).collect();
        let mut subjects: BTreeMap<_, _> = geometry
            .iter()
            .map(|subject| {
                (
                    subject.id,
                    PlanSubject {
                        origin: subject.origin,
                        min: subject.origin,
                        max: subject.origin,
                    },
                )
            })
            .collect();
        for subject in &geometry {
            if subject.corners.is_empty() && subject.mesh.is_empty() {
                continue;
            }
            let mut id = Some(subject.id);
            let mut min = DVec3::splat(f64::INFINITY);
            let mut max = DVec3::splat(f64::NEG_INFINITY);
            for &point in subject.corners.iter().chain(&subject.mesh) {
                min = min.min(point);
                max = max.max(point);
            }
            while let Some(node) = id {
                if let Some(bounds) = subjects.get_mut(&node) {
                    bounds.min = bounds.min.min(min);
                    bounds.max = bounds.max.max(max);
                }
                id = parents[&node];
            }
        }
        let visible_characters = character_ids
            .iter()
            .copied()
            .filter(|node| subjects.contains_key(node))
            .collect();
        samples.push(PlanSample { at, subjects, visible_characters });
    }
    Ok(PlanInput {
        project: document.project_id,
        revision: document.revision,
        scene: scene_id,
        camera_node,
        camera: camera.clone(),
        shot_board: scene.shot_board.clone(),
        aspect,
        start,
        end,
        samples,
        cues,
    })
}

fn view_from(
    sampled: anim_camera::authored::AuthoredCameraSample,
    authored: &AuthoredCamera,
) -> CameraView {
    CameraView {
        view_proj: sampled.view_proj,
        view: sampled.view,
        close_up: authored.close_up,
        perspective: sampled.params.projection
            == anim_camera::params::ProjectionMode::Perspective,
        optics: sampled.optics,
    }
}

/// Solved geometry in the same world space used by the authored camera.
struct SolvedSubject {
    id: NodeId,
    origin: DVec3,
    corners: Vec<DVec3>,
    mesh: Vec<DVec3>,
}

fn subject_geometry(
    snapshot: &SceneSnapshot,
    scene: &anim_project::SceneData,
    state: &anim_sim::state::SimState,
) -> PlaybackResult<Vec<SolvedSubject>> {
    use anim_render::draw_list::extract_project_frame_for_view;
    use anim_render::skinning::MeshKey;

    // Use the same rigid attachments, simulated props and weighted skinning as
    // the display recipe. Identity matrices leave those results in world space.
    let world = CameraView {
        view_proj: Mat4::IDENTITY,
        view: Mat4::IDENTITY,
        close_up: false,
        perspective: true,
        optics: None,
    };
    let sim = anim_sim::state::extract_frame(state)?;
    let frame = extract_project_frame_for_view(
        scene,
        snapshot,
        &sim,
        &PreviousFrameState::fresh(),
        anim_render::RenderQuality::Preview,
        Some(&world),
        Some(NodeId::from_u128(0)),
        false,
    )?;
    let art: BTreeMap<_, _> = frame
        .items
        .iter()
        .filter(|item| item.asset.is_some())
        .map(|item| (item.entity, item))
        .collect();
    let mut subjects = Vec::new();
    for node in snapshot.nodes.iter().filter(|node| node.visible) {
        let item = art.get(&node.id);
        let transform = item.map_or_else(
            || anim_render::draw_list::scene_node_transform(node, Some(&world)),
            |item| item.current_transform,
        );
        let mesh: Vec<_> = item
            .and_then(|item| {
                frame.meshes.get(&MeshKey { entity: node.id, draw_index: item.draw_index })
            })
            .into_iter()
            .flat_map(|mesh| &mesh.vertices)
            .map(|vertex| Vec3::from_array(vertex.current).as_dvec3())
            .collect();
        let corners = if item.is_some() && mesh.is_empty() {
            [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)]
                .into_iter()
                .map(|(x, y)| transform.transform_point3(Vec3::new(x, y, 0.0)).as_dvec3())
                .collect()
        } else {
            Vec::new()
        };
        let origin = if mesh.is_empty() {
            transform.w_axis.truncate().as_dvec3()
        } else {
            mesh.iter().sum::<DVec3>() / mesh.len() as f64
        };
        subjects.push(SolvedSubject { id: node.id, origin, corners, mesh });
    }
    Ok(subjects)
}
