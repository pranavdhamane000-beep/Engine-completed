//! Shared frame assembly: simulation, face performance, camera views and the
//! transition recipe consumed by export and the desktop preview.
//!
//! One `PlaybackSession` owns every causal input for a scene: the simulation
//! context and state, the tick schedule, per-view camera histories, movement
//! controllers, the face stream and the authored shot board. `assemble` is a
//! pure function of that state plus the requested frame, so export and preview
//! cannot drift.
//!
//! The session advances through `anim_sim::step::prepare_export_observed` and
//! `advance_observed`: the per-tick observer is how camera controllers and the
//! face stream stay on the canonical tick stream instead of being re-derived
//! outside it.

use crate::camera::{CameraSampler, CameraSession, ViewId};
use crate::composite::{Transition, WipeShape};
use crate::error::{PlaybackError, PlaybackResult};
use crate::face::{resolve_face_cel_to, FaceFraming, FaceOracle, FaceSolveOutput};
use anim_camera::authored::sample_authored_camera;
use anim_core::{FramePos, FrameRate, NodeId, Rational, SceneId};
use anim_project::schema::camera::{ShotTransitionV1, ShotV1, WipeShapeV1};
use anim_project::schema::character_variant::{binding_for_rig, character_face_owner};
use anim_project::schema::face_data::FacePartBinding;
use anim_project::{MarkerKind, ProjectDocument, SceneData};
use anim_render::camera::CameraView;
use anim_render::draw_list::{extract_project_frame_for_view, DrawItem, RenderFrame};
use anim_render::RenderQuality;
use anim_scene::{SceneEvaluator, SceneSnapshot};
use anim_sim::state::{SimState, SimulationContext};
use anim_sim::{SimTick, TickObserver};
use std::sync::Arc;

/// How many rendered frames before a range's first output frame must be
/// produced without encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryPolicy {
    /// Velocity is current-minus-previous, so one frame of history is enough.
    Default,
    /// An explicit declaration by the caller/effect.
    Frames(i64),
    /// The effect declares unbounded or unknown history. A nonzero range is
    /// refused rather than guessed.
    Unknown,
}

impl HistoryPolicy {
    fn declared(self) -> PlaybackResult<i64> {
        match self {
            Self::Default => Ok(1),
            Self::Frames(frames) if frames >= 0 => Ok(frames),
            Self::Frames(frames) => Err(PlaybackError::Invalid(format!(
                "declared playback history {frames} is negative"
            ))),
            Self::Unknown => Err(PlaybackError::UnknownHistory(
                "the range's effects declare unbounded or unknown history".into(),
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaybackConfig {
    pub history: HistoryPolicy,
    pub quality: RenderQuality,
    pub face_strict: bool,
}

impl Default for PlaybackConfig {
    fn default() -> Self {
        Self {
            history: HistoryPolicy::Default,
            quality: RenderQuality::Export,
            face_strict: false,
        }
    }
}

/// A face replacement prepared for the renderer. The base frame stays intact;
/// the replacement list is the same deformed pose with the cel applied.
#[derive(Debug, Clone)]
pub struct FaceBlend {
    pub replacement: Vec<DrawItem>,
    pub weight: Rational,
}

/// One camera view inside a frame recipe.
#[derive(Debug)]
pub struct ViewRecipe {
    pub view: ViewId,
    pub camera_id: Option<NodeId>,
    pub frame: RenderFrame,
    pub face: Option<FaceBlend>,
    pub face_lod: Option<u8>,
}

/// One evaluated display frame: one view, or two views with a transition.
#[derive(Debug)]
pub struct FrameRecipe {
    pub position: FramePos,
    pub tick: SimTick,
    pub outgoing: ViewRecipe,
    pub incoming: Option<ViewRecipe>,
    pub transition: Transition,
}

impl FrameRecipe {
    /// Build the renderer's borrowed recipe from the owned playback recipe.
    ///
    /// Clones are unavoidable here: `FrameRenderRecipe` borrows its draw lists
    /// for the duration of one `render_recipe` call, while the playback recipe
    /// stays owned so `commit` can read the same frames afterwards.
    pub fn render_recipe(&self) -> PlaybackResult<anim_render::FrameRenderRecipe<'_>> {
        let outgoing_face =
            self.outgoing.face.as_ref().map(|face| (face.replacement.clone(), face.weight));
        match &self.incoming {
            None => match outgoing_face {
                Some((replacement, weight)) => Ok(anim_render::FrameRenderRecipe::blend(
                    &self.outgoing.frame,
                    replacement,
                    weight,
                )?),
                None => Ok(anim_render::FrameRenderRecipe::single(&self.outgoing.frame)),
            },
            Some(incoming) => {
                let incoming_face = incoming
                    .face
                    .as_ref()
                    .map(|face| (face.replacement.clone(), face.weight));
                Ok(anim_render::FrameRenderRecipe::two_shot(
                    &self.outgoing.frame,
                    outgoing_face,
                    &incoming.frame,
                    incoming_face,
                    self.transition.into_render(),
                )?)
            }
        }
    }
}

struct PlaybackInputs {
    project: ProjectDocument,
    scene: SceneData,
    scene_id: SceneId,
    fps: FrameRate,
    aspect: Rational,
    config: PlaybackConfig,
    cel_index: anim_scene::face_state::CelAssetIndex,
    face_owner: Option<NodeId>,
    cut_markers: Vec<FramePos>,
    impacts: std::collections::BTreeMap<SimTick, Vec<anim_sim::state::ContactImpact>>,
}

struct FaceNodes<'a> {
    target: anim_scene::face_state::FaceCelTarget<'a>,
    parts: &'a [FacePartBinding],
}

struct SimCore {
    context: SimulationContext,
    state: SimState,
    schedule: anim_sim::events::TickSchedule,
}

struct ViewState {
    camera: CameraSession,
    face: Option<Box<dyn FaceOracle>>,
    last_observed_tick: Option<SimTick>,
    current_frame: i64,
    warmed: bool,
    last_position: Option<FramePos>,
    faces: std::collections::BTreeMap<ViewId, FaceSolveOutput>,
    last_face_position: Option<FramePos>,
    snapshot_cache: Option<(i64, Arc<SceneSnapshot>)>,
}

struct ViewSpec {
    view: ViewId,
    camera_node: Option<NodeId>,
    camera: Option<CameraView>,
    framing: Option<FaceFraming>,
}

struct ActiveViews {
    views: Vec<ViewSpec>,
    transition: Transition,
}

/// One display call's worth of causal state.
pub struct PlaybackSession {
    inputs: PlaybackInputs,
    sim: SimCore,
    view: ViewState,
}

impl PlaybackSession {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        project: ProjectDocument,
        scene_id: SceneId,
        fps: FrameRate,
        aspect: Rational,
        sampler: CameraSampler,
        face: Option<Box<dyn FaceOracle>>,
        config: PlaybackConfig,
    ) -> PlaybackResult<Self> {
        let authored_rate = project.frame_rate;
        let requested = Rational::new(i128::from(fps.num), i128::from(fps.den))
            .map_err(|error| PlaybackError::Invalid(error.to_string()))?;
        let authored =
            Rational::new(i128::from(authored_rate.num), i128::from(authored_rate.den))
                .map_err(|error| PlaybackError::Invalid(error.to_string()))?;
        if requested != authored {
            return Err(PlaybackError::Invalid(format!(
                "playback frame rate {}/{} disagrees with the document frame rate {}/{}",
                fps.num, fps.den, authored_rate.num, authored_rate.den
            )));
        }
        let scene =
            project.scenes.get(&scene_id).cloned().ok_or_else(|| {
                PlaybackError::Invalid("playback scene is missing".into())
            })?;
        let face_owner = character_face_owner(&scene)
            .map_err(|error| PlaybackError::Invalid(error.to_string()))?;
        let mut context = SimulationContext::build(project.clone(), scene_id, 120, 8)
            .map_err(|error| PlaybackError::Simulation(error.to_string()))?;
        let schedule = context.schedule.clone();
        let state = context
            .initial()
            .map_err(|error| PlaybackError::Simulation(error.to_string()))?;
        let cel_index =
            anim_scene::face_state::CelAssetIndex::from_manifest(&project.assets);
        let cut_markers = scene
            .markers
            .iter()
            .filter(|marker| marker.kind == MarkerKind::Cut)
            .map(|marker| marker.at)
            .collect();
        let mut camera = CameraSession::new(aspect, sampler);
        for (node, authored_camera) in scene.authored_cameras.iter() {
            let Some(movement) = &authored_camera.movement else {
                continue;
            };
            let compiled = anim_camera::authored::movement_from_wire(*node, movement)
                .map_err(|error| PlaybackError::Camera(error.to_string()))?;
            let end =
                FramePos::new(i64::MAX / 2, Rational::zero()).expect("valid position");
            camera.insert_movement(
                ViewId::legacy(*node),
                authored_camera.clone(),
                compiled.clone(),
                FramePos::zero(),
                end,
                false,
            )?;
            for (index, shot) in scene.shot_board.shots.iter().enumerate() {
                if shot.camera == *node {
                    camera.insert_movement(
                        ViewId { camera: *node, shot: index as u64 + 1 },
                        authored_camera.clone(),
                        compiled.clone(),
                        shot.start,
                        shot.end,
                        shot.simulate_when_inactive,
                    )?;
                }
            }
        }
        let impacts = context.contact_impacts(state.clock)?;
        Ok(Self {
            inputs: PlaybackInputs {
                project,
                scene,
                scene_id,
                fps,
                aspect,
                config,
                cel_index,
                face_owner,
                cut_markers,
                impacts,
            },
            sim: SimCore { context, state, schedule },
            view: ViewState {
                camera,
                face,
                last_observed_tick: None,
                current_frame: 0,
                warmed: false,
                last_position: None,
                faces: Default::default(),
                last_face_position: None,
                snapshot_cache: None,
            },
        })
    }

    pub fn config(&self) -> PlaybackConfig {
        self.inputs.config
    }

    pub fn aspect(&self) -> Rational {
        self.inputs.aspect
    }

    pub fn schedule(&self) -> &anim_sim::events::TickSchedule {
        &self.sim.schedule
    }

    pub fn state(&self) -> &SimState {
        &self.sim.state
    }

    pub fn current_frame(&self) -> i64 {
        self.view.current_frame
    }

    pub fn scene_id(&self) -> SceneId {
        self.inputs.scene_id
    }

    pub fn ticks_per_frame(&self) -> i64 {
        i64::from(self.sim.state.clock.ticks_per_frame)
    }

    pub fn position(&self, frame: i64) -> PlaybackResult<FramePos> {
        FramePos::new(frame, Rational::zero())
            .map_err(|error| PlaybackError::Invalid(error.to_string()))
    }

    fn tick_for(&self, frame: i64) -> PlaybackResult<SimTick> {
        self.sim
            .state
            .clock
            .frame_to_tick(frame)
            .map_err(|error| PlaybackError::Simulation(error.to_string()))
    }

    /// Rendered frames required before `start` to reproduce a full play.
    pub fn history_frames(&self, start: i64) -> PlaybackResult<i64> {
        if start <= 0 {
            return Ok(0);
        }
        let declared = self.inputs.config.history.declared()?;
        Ok(declared.max(self.transition_overlap_frames(start)?).max(1))
    }

    /// First frame that must be rendered (without encoding) before `start`.
    pub fn first_render_frame(&self, start: i64) -> PlaybackResult<i64> {
        Ok((start - self.history_frames(start)?).max(0))
    }

    fn transition_overlap_frames(&self, start: i64) -> PlaybackResult<i64> {
        let Ok(position) = self.position(start) else {
            return Ok(0);
        };
        let mut overlap = 0i64;
        for pair in self.inputs.scene.shot_board.shots.windows(2) {
            let (outgoing, incoming) = (&pair[0], &pair[1]);
            let Some(transition) = &outgoing.transition_out else {
                continue;
            };
            let duration = match transition {
                ShotTransitionV1::CrossFade { duration }
                | ShotTransitionV1::Wipe { duration, .. } => *duration,
                ShotTransitionV1::HardCut | ShotTransitionV1::MatchCut { .. } => continue,
            };
            let elapsed = frame_position(position)?
                .checked_sub(frame_position(incoming.start)?)
                .map_err(|error| PlaybackError::Invalid(error.to_string()))?;
            if position >= incoming.start && position <= outgoing.end && elapsed <= duration
            {
                let frames = duration
                    .ceil_to_i64()
                    .map_err(|error| PlaybackError::Invalid(error.to_string()))?;
                overlap = overlap.max(frames);
            }
        }
        Ok(overlap)
    }

    /// The production warm-up: `prepare_export` from tick zero through `frame`,
    /// with the per-tick observer solving cameras and the face stream.
    pub fn warm_to(&mut self, frame: i64) -> PlaybackResult<()> {
        if frame < self.view.current_frame {
            return Err(PlaybackError::Invalid(format!(
                "cannot warm backwards from frame {} to {frame}",
                self.view.current_frame
            )));
        }
        let target = self.tick_for(frame)?;
        if self.sim.state.tick.0 > target.0 {
            return Err(PlaybackError::Simulation(format!(
                "state is at tick {} past the requested frame {frame}",
                self.sim.state.tick.0
            )));
        }
        let mut observer = WarmObserver {
            inputs: &self.inputs,
            view: &mut self.view,
            schedule: &self.sim.schedule,
        };
        let state = anim_sim::step::prepare_export_observed(
            &self.sim.state,
            &self.sim.schedule,
            &mut self.sim.context,
            Some(target),
            Some(&mut observer),
        )?;
        self.sim.state = state;
        self.view.current_frame = frame;
        self.view.warmed = true;
        Ok(())
    }

    /// Advance to the NEXT rendered frame. Jumps are refused: the range's first
    /// frame is `warm_to`'s job, and every later frame is the previous render's
    /// tail step. A caller that skips the warm-up therefore fails loudly instead
    /// of silently producing a different history.
    pub fn advance_to(&mut self, frame: i64) -> PlaybackResult<()> {
        if frame != self.view.current_frame + 1 {
            return Err(PlaybackError::Invalid(format!(
                "playback advances one frame at a time; asked for {frame} while at {}",
                self.view.current_frame
            )));
        }
        let target = self.tick_for(frame)?;
        let ticks = target.0 - self.sim.state.tick.0;
        if ticks < 0 {
            return Err(PlaybackError::Simulation(format!(
                "state is at tick {} past the requested frame {frame}",
                self.sim.state.tick.0
            )));
        }
        let mut observer = WarmObserver {
            inputs: &self.inputs,
            view: &mut self.view,
            schedule: &self.sim.schedule,
        };
        anim_sim::step::advance_observed(
            &mut self.sim.state,
            &self.sim.schedule,
            &mut self.sim.context,
            ticks as u64,
            Some(target),
            anim_sim::SimulationMode::WarmUp,
            Some(&mut observer),
        )?;
        self.view.current_frame = frame;
        Ok(())
    }

    fn snapshot_for(&mut self, position: FramePos) -> PlaybackResult<Arc<SceneSnapshot>> {
        let frame = position.frame();
        if let Some((cached, snapshot)) = &self.view.snapshot_cache {
            if *cached == frame {
                return Ok(snapshot.clone());
            }
        }
        let snapshot =
            SceneEvaluator::evaluate(&self.inputs.project, self.inputs.scene_id, position)
                .map_err(|error| PlaybackError::Simulation(error.to_string()))?;
        self.view.snapshot_cache = Some((frame, snapshot.clone()));
        Ok(snapshot)
    }

    /// Assemble the display recipe for `frame`. The caller must have warmed or
    /// advanced the session to this frame; a mismatch is a refusal, not a
    /// silent catch-up.
    pub fn assemble(&mut self, frame: i64) -> PlaybackResult<FrameRecipe> {
        if !self.view.warmed {
            return Err(PlaybackError::Invalid(
                "playback frame assembly requires the range warm-up (prepare_export)"
                    .into(),
            ));
        }
        if frame != self.view.current_frame {
            return Err(PlaybackError::Invalid(format!(
                "playback is at frame {} but assembly asked for {frame}",
                self.view.current_frame
            )));
        }
        let target = self.tick_for(frame)?;
        if self.sim.state.tick.0 != target.0 {
            return Err(PlaybackError::Simulation(format!(
                "frame {frame} needs tick {} but playback is at tick {}",
                target.0, self.sim.state.tick.0
            )));
        }
        let position = self.position(frame)?;
        let snapshot = self.snapshot_for(position)?;
        let sim_state = Some(&self.sim.state);
        let active =
            resolve_views(&self.inputs, &self.view.camera, position, &snapshot, sim_state)?;
        if active.views.is_empty() {
            return Err(PlaybackError::Invalid(
                "no active camera at this playback frame".into(),
            ));
        }
        let sim_frame = anim_sim::state::extract_frame(&self.sim.state)
            .map_err(|error| PlaybackError::Simulation(error.to_string()))?;
        let timeline_cut = self.inputs.scene.shot_board.is_empty()
            && self.view.last_position.is_some_and(|last| {
                self.inputs.cut_markers.iter().any(|at| last < *at && *at <= position)
            });
        let previous_tick = SimTick(target.0 - self.ticks_per_frame());
        let nodes = face_nodes(&self.inputs, &snapshot)?;
        let mut views = Vec::with_capacity(active.views.len());
        for spec in &active.views {
            let mut frame = {
                let previous = self.view.camera.previous(spec.view, previous_tick);
                extract_project_frame_for_view(
                    &self.inputs.scene,
                    &snapshot,
                    &sim_frame,
                    previous,
                    self.inputs.config.quality,
                    spec.camera.as_ref(),
                    spec.camera_node,
                    timeline_cut,
                )
                .map_err(|error| PlaybackError::Render(error.to_string()))?
            };
            let out = self.view.faces.get(&spec.view);
            if let Some(out) = out {
                anim_render::draw_bones::apply_face_deform(&mut frame, &out.deform)
                    .map_err(|error| PlaybackError::FaceDeform(error.to_string()))?;
            }
            let cel = resolve_face_cel_to(
                &self.inputs.project.face,
                &self.inputs.cel_index,
                nodes.target,
                position,
                out.is_some(),
                out,
                self.inputs.config.face_strict,
            )?;
            let face = match cel {
                Some(cel) if !cel.weight.is_zero() => {
                    let (replacement, weight) = anim_render::face_draw::face_render_parts(
                        &frame,
                        &cel,
                        nodes.parts,
                    )
                    .map_err(|error| PlaybackError::FaceDraw(error.to_string()))?;
                    Some(FaceBlend { replacement, weight })
                }
                Some(cel) => {
                    anim_render::face_draw::apply_face_cel(&mut frame, &cel, nodes.parts)
                        .map_err(|error| PlaybackError::FaceDraw(error.to_string()))?;
                    None
                }
                None => None,
            };
            views.push(ViewRecipe {
                view: spec.view,
                camera_id: spec.camera_node,
                frame,
                face,
                face_lod: out.map(|out| out.verdict.lod),
            });
        }
        let transition = active.transition;
        let mut views = views.into_iter();
        let outgoing = views
            .next()
            .ok_or_else(|| PlaybackError::Invalid("no outgoing view".into()))?;
        let incoming = views.next();
        Ok(FrameRecipe {
            position,
            tick: self.sim.state.tick,
            outgoing,
            incoming,
            transition,
        })
    }

    /// Commit the rendered views' histories. Called only after a successful
    /// render submission, so a failed frame cannot poison the next velocity.
    pub fn commit(&mut self, recipe: &FrameRecipe) {
        self.view.last_position = Some(recipe.position);
        self.view.camera.commit(recipe.outgoing.view, &recipe.outgoing.frame);
        if let Some(incoming) = &recipe.incoming {
            self.view.camera.commit(incoming.view, &incoming.frame);
        }
    }

    /// Drop every view's history (seek, reload, resize).
    pub fn invalidate_history(&mut self) {
        self.view.camera.invalidate_all();
        self.view.last_position = None;
    }
}

/// The per-tick observer. It is deliberately NOT a method on
/// `PlaybackSession`: the simulation call borrows `sim.context` mutably, so the
/// observer receives the remaining fields as disjoint borrows.
struct WarmObserver<'a> {
    inputs: &'a PlaybackInputs,
    view: &'a mut ViewState,
    schedule: &'a anim_sim::events::TickSchedule,
}

impl TickObserver for WarmObserver<'_> {
    fn on_tick(
        &mut self,
        tick: SimTick,
        state: &mut SimState,
    ) -> anim_sim::error::SimResult<()> {
        if let Some(previous) = self.view.last_observed_tick {
            if tick == previous {
                return Ok(());
            }
            if tick.0 < previous.0 {
                return Err(anim_sim::SimError::MissingInput(format!(
                    "playback observer cannot move backwards from tick {} to {}",
                    previous.0, tick.0
                )));
            }
        }
        let ticks_per_frame = i64::from(state.clock.ticks_per_frame);
        let frame = tick.0.div_euclid(ticks_per_frame);
        let subframe = Rational::new(
            i128::from(tick.0.rem_euclid(ticks_per_frame)),
            i128::from(ticks_per_frame),
        )
        .map_err(|error| anim_sim::SimError::MissingInput(error.to_string()))?;
        let position = FramePos::new(frame, subframe)
            .map_err(|error| anim_sim::SimError::MissingInput(error.to_string()))?;
        let snapshot =
            SceneEvaluator::evaluate(&self.inputs.project, self.inputs.scene_id, position)
                .map_err(|error| anim_sim::SimError::MissingInput(error.to_string()))?;
        let active = live_cameras(&self.inputs.scene, position, &snapshot);
        let mut impacts = self
            .inputs
            .impacts
            .get(&tick)
            .into_iter()
            .flatten()
            .map(|impact| {
                let prop = state
                    .combat
                    .as_ref()
                    .and_then(|combat| {
                        combat.props.iter().find(|prop| prop.weapon == impact.weapon)
                    })
                    .ok_or_else(|| {
                        anim_sim::SimError::MissingInput(format!(
                            "contact {} has no solved prop",
                            impact.occurrence
                        ))
                    })?;
                let point = prop.contact_point(impact.local_point);
                Ok(anim_camera::movement::MovementImpact {
                    occurrence: impact.occurrence,
                    intensity: impact.intensity,
                    origin: glam::DVec2::new(point[0].into(), point[1].into()),
                })
            })
            .collect::<Result<Vec<_>, anim_sim::SimError>>()?;
        // Legacy Note events retain their source-node position and fire on
        // the compiled occurrence tick, once even when a frame has many ticks.
        let events = &self.schedule.events;
        let begin = events.partition_point(|event| event.tick < tick);
        for event in events[begin..].iter().take_while(|event| event.tick == tick) {
            if event.kind == anim_project::EventKind::Note {
                if let Some(node) =
                    snapshot.nodes.iter().find(|node| node.id == event.source)
                {
                    let origin = state
                        .bodies
                        .binary_search_by_key(&node.id, |body| body.id)
                        .ok()
                        .map_or_else(
                            || {
                                glam::DVec2::new(
                                    node.world_transform[0][2],
                                    node.world_transform[1][2],
                                )
                            },
                            |index| {
                                let position = state.bodies[index].position;
                                glam::DVec2::new(position[0].into(), position[1].into())
                            },
                        );
                    impacts.push(anim_camera::movement::MovementImpact {
                        occurrence: event.occurrence_id,
                        origin,
                        intensity: 1.0,
                    });
                }
            }
        }
        self.view
            .camera
            .tick(
                tick,
                position,
                &snapshot,
                &self.inputs.scene,
                state,
                self.inputs.fps,
                ticks_per_frame,
                &active,
                &impacts,
            )
            .map_err(|error| anim_sim::SimError::MissingInput(error.to_string()))?;
        validate_match_cut(self.inputs, &self.view.camera, position, &snapshot, state)
            .map_err(|error| anim_sim::SimError::MissingInput(error.to_string()))?;
        if tick.0 % ticks_per_frame == 0 {
            self.solve_face(frame, position, &snapshot, state)
                .map_err(|error| anim_sim::SimError::MissingInput(error.to_string()))?;
        }
        self.view.last_observed_tick = Some(tick);
        Ok(())
    }
}

impl WarmObserver<'_> {
    fn solve_face(
        &mut self,
        frame: i64,
        position: FramePos,
        snapshot: &SceneSnapshot,
        state: &mut SimState,
    ) -> PlaybackResult<()> {
        let cached =
            self.view.snapshot_cache.as_ref().is_some_and(|(cached, _)| *cached == frame);
        if !cached {
            self.view.snapshot_cache = Some((frame, Arc::new(snapshot.clone())));
        }
        if self.view.last_face_position == Some(position) {
            return Ok(());
        }
        let active =
            resolve_views(self.inputs, &self.view.camera, position, snapshot, Some(state))?;
        let primary = primary_view(&active.views);
        let framing = active.views.get(primary).and_then(|view| view.framing);
        let nodes = face_nodes(self.inputs, snapshot)?;
        let Some(oracle) = self.view.face.as_mut() else {
            if self.inputs.config.face_strict
                && (self.inputs.face_owner.is_some()
                    || !self.inputs.project.face.is_empty())
            {
                return Err(PlaybackError::Invalid(
                    "strict playback requires a face solve oracle".into(),
                ));
            }
            return Ok(());
        };
        oracle.set_parts(nodes.parts.to_vec());
        let primary_id = active.views[primary].view;
        let previous_face = if self.inputs.scene.shot_board.is_empty() {
            // Legacy single-view camera cuts preserve the authored face stream
            // and its hysteresis as they did before shot boards existed.
            self.view.faces.values().next()
        } else {
            self.view.faces.get(&primary_id)
        };
        oracle.set_view_lod(previous_face.map(|face| face.verdict.lod));
        let out = oracle.solve_at(position, framing)?;
        state.face = Some(out.stream.clone());
        let mut faces = std::collections::BTreeMap::new();
        for (index, view) in active.views.iter().enumerate() {
            let output = if index == primary {
                out.clone()
            } else {
                let previous_lod =
                    self.view.faces.get(&view.view).map(|face| face.verdict.lod);
                oracle
                    .evaluate_shared(position, view.framing, previous_lod)
                    .transpose()?
                    .unwrap_or_else(|| out.clone())
            };
            faces.insert(view.view, output);
        }
        self.view.faces = faces;
        self.view.last_face_position = Some(position);
        Ok(())
    }
}

fn primary_view(views: &[ViewSpec]) -> usize {
    let mut primary = 0;
    let mut best = f64::NEG_INFINITY;
    for (index, view) in views.iter().enumerate() {
        let height =
            view.framing.map_or(f64::NEG_INFINITY, |framing| framing.screen_height);
        if height > best {
            best = height;
            primary = index;
        }
    }
    primary
}

/// Shot identity is separate from camera identity, including during a same-camera blend.
fn live_cameras(
    scene: &SceneData,
    position: FramePos,
    snapshot: &SceneSnapshot,
) -> Vec<ViewId> {
    let mut active: Vec<_> = scene
        .shot_board
        .shots
        .iter()
        .enumerate()
        .filter(|(_, shot)| shot_active(scene, shot, position))
        .map(|(index, shot)| ViewId { camera: shot.camera, shot: index as u64 + 1 })
        .collect();
    if active.is_empty() {
        active.extend(
            snapshot
                .cameras
                .iter()
                .find(|camera| camera.active)
                .map(|camera| ViewId::legacy(camera.id)),
        );
    }
    active
}

fn shot_active(scene: &SceneData, shot: &ShotV1, at: FramePos) -> bool {
    if at < shot.start || at > shot.end {
        return false;
    }
    // Authored shot boards use inclusive endpoints for transitions. The
    // planner's final boundary returns to the authored track immediately.
    !scene
        .authored_cameras
        .get(&shot.camera)
        .and_then(|camera| camera.plan.as_ref())
        .is_some_and(|plan| {
            at == plan.end && at == shot.end && plan.shots.contains(&shot.id)
        })
}

/// Check a match cut at the first fixed tick at or after the incoming boundary.
fn validate_match_cut(
    inputs: &PlaybackInputs,
    camera: &CameraSession,
    position: FramePos,
    snapshot: &SceneSnapshot,
    state: &SimState,
) -> PlaybackResult<()> {
    let previous = if state.tick.0 == 0 {
        None
    } else {
        let time = state.clock.time_of_tick(SimTick(state.tick.0 - 1))?;
        Some(
            state
                .clock
                .frame_rate
                .frame_containing(time)
                .map_err(|error| PlaybackError::Camera(error.to_string()))?,
        )
    };
    for (index, pair) in inputs.scene.shot_board.shots.windows(2).enumerate() {
        let [outgoing, incoming] = pair else { unreachable!() };
        if position < incoming.start
            || previous.is_some_and(|previous| previous >= incoming.start)
        {
            continue;
        }
        if let Some(ShotTransitionV1::MatchCut { tolerance }) = outgoing.transition_out {
            let a = view_for_shot(
                inputs,
                camera,
                index,
                outgoing,
                position,
                snapshot,
                Some(state),
            )?;
            let b = view_for_shot(
                inputs,
                camera,
                index + 1,
                incoming,
                position,
                snapshot,
                Some(state),
            )?;
            anim_camera::transitions::validate_match_cut(
                a.camera.expect("shot has a camera").view,
                b.camera.expect("shot has a camera").view,
                tolerance,
            )?;
        }
    }
    Ok(())
}

fn resolve_views(
    inputs: &PlaybackInputs,
    camera: &CameraSession,
    position: FramePos,
    snapshot: &SceneSnapshot,
    sim_state: Option<&anim_sim::state::SimState>,
) -> PlaybackResult<ActiveViews> {
    let board = &inputs.scene.shot_board;
    let active: Vec<(usize, &ShotV1)> = board
        .shots
        .iter()
        .enumerate()
        .filter(|(_, shot)| shot_active(&inputs.scene, shot, position))
        .collect();
    if active.len() > 2 {
        return Err(PlaybackError::Invalid(format!(
            "{} shots are active at {position:?}; the shot board allows two",
            active.len()
        )));
    }
    if active.is_empty() {
        return legacy_view(inputs, camera, position, snapshot, sim_state);
    }
    if active.len() == 1 {
        let (index, shot) = active[0];
        let view =
            view_for_shot(inputs, camera, index, shot, position, snapshot, sim_state)?;
        return Ok(ActiveViews { views: vec![view], transition: Transition::Cut });
    }
    let (out_index, outgoing) = active[0];
    let (in_index, incoming) = active[1];
    let transition = match &outgoing.transition_out {
        Some(ShotTransitionV1::HardCut) | Some(ShotTransitionV1::MatchCut { .. }) => {
            Transition::Cut
        }
        Some(ShotTransitionV1::CrossFade { duration }) => Transition::CrossFade {
            progress: transition_progress(position, incoming.start, *duration)?,
        },
        Some(ShotTransitionV1::Wipe { shape, duration }) => Transition::Wipe {
            shape: match shape {
                WipeShapeV1::Linear => WipeShape::Linear,
                WipeShapeV1::Radial => WipeShape::Radial,
                WipeShapeV1::Iris => WipeShape::Iris,
            },
            progress: transition_progress(position, incoming.start, *duration)?,
        },
        None => {
            return Err(PlaybackError::Invalid(
                "overlapping shots require an outgoing transition".into(),
            ))
        }
    };
    if transition.is_cut() {
        let view = view_for_shot(
            inputs, camera, in_index, incoming, position, snapshot, sim_state,
        )?;
        return Ok(ActiveViews { views: vec![view], transition });
    }
    let outgoing_view =
        view_for_shot(inputs, camera, out_index, outgoing, position, snapshot, sim_state)?;
    let incoming_view =
        view_for_shot(inputs, camera, in_index, incoming, position, snapshot, sim_state)?;
    Ok(ActiveViews { views: vec![outgoing_view, incoming_view], transition })
}

fn legacy_view(
    inputs: &PlaybackInputs,
    camera: &CameraSession,
    position: FramePos,
    snapshot: &SceneSnapshot,
    sim_state: Option<&anim_sim::state::SimState>,
) -> PlaybackResult<ActiveViews> {
    // If there's no active camera in the snapshot, fall back to the 2D path.
    // This matches the old `FrameSampling::camera` behaviour which returned
    // `None` when no camera was active, and `extract_project_frame` handled it.
    let active = snapshot.cameras.iter().find(|camera| camera.active);
    let camera_node = active.map(|camera| camera.id);
    let sampled = camera_node
        .and_then(|node| {
            inputs.scene.authored_cameras.get(&node).map(|authored| (node, authored))
        })
        .map(|(node, authored)| camera.sample(ViewId::legacy(node), authored, position))
        .transpose()?;
    let framing = if let Some(ref sampled) = sampled {
        face_framing(inputs, sampled, snapshot, sim_state)?
    } else {
        None
    };
    Ok(ActiveViews {
        views: vec![ViewSpec {
            view: ViewId::legacy(camera_node.unwrap_or_else(|| NodeId::from_u128(0))),
            camera_node,
            camera: sampled,
            framing,
        }],
        transition: Transition::Cut,
    })
}

fn view_for_shot(
    inputs: &PlaybackInputs,
    camera: &CameraSession,
    index: usize,
    shot: &ShotV1,
    position: FramePos,
    snapshot: &SceneSnapshot,
    sim_state: Option<&anim_sim::state::SimState>,
) -> PlaybackResult<ViewSpec> {
    let authored = inputs.scene.authored_cameras.get(&shot.camera).ok_or_else(|| {
        PlaybackError::Camera(format!("shot camera {} has no authored track", shot.camera))
    })?;
    let sampled = camera.sample(
        ViewId { camera: shot.camera, shot: index as u64 + 1 },
        authored,
        position,
    )?;
    let framing = face_framing(inputs, &sampled, snapshot, sim_state)?;
    Ok(ViewSpec {
        view: ViewId { camera: shot.camera, shot: index as u64 + 1 },
        camera_node: Some(shot.camera),
        camera: Some(sampled),
        framing,
    })
}

fn face_nodes<'a>(
    inputs: &'a PlaybackInputs,
    snapshot: &SceneSnapshot,
) -> PlaybackResult<FaceNodes<'a>> {
    use anim_scene::face_state::FaceCelTarget;
    let Some(owner) = inputs.face_owner else {
        return Ok(FaceNodes {
            target: FaceCelTarget { node: inputs.project.face.target_node, rig_cels: None },
            parts: &inputs.project.face.parts,
        });
    };
    let binding = if let Some(rig) = snapshot.character_rigs.get(&owner) {
        binding_for_rig(&inputs.scene, owner, uuid::Uuid::from_u128(*rig))
    } else {
        inputs.scene.characters.get(&owner)
    }
    .ok_or_else(|| PlaybackError::Invalid("active character face rig is missing".into()))?;
    let face = binding.face.as_ref().ok_or_else(|| {
        PlaybackError::Invalid("active character rig has no face binding".into())
    })?;
    Ok(FaceNodes {
        target: FaceCelTarget {
            node: face.target_node,
            rig_cels: (!face.cel_assets.is_empty())
                .then_some((binding.rig_id.as_u128(), &face.cel_assets)),
        },
        parts: &face.parts,
    })
}

fn face_framing(
    inputs: &PlaybackInputs,
    camera: &CameraView,
    snapshot: &SceneSnapshot,
    sim_state: Option<&anim_sim::state::SimState>,
) -> PlaybackResult<Option<FaceFraming>> {
    let Some(target) = face_nodes(inputs, snapshot)?.target.node else {
        return Ok(None);
    };
    let node = snapshot.nodes.iter().find(|node| node.id == target).ok_or_else(|| {
        PlaybackError::Camera(
            "camera-driven face LOD requires a face target in the scene".into(),
        )
    })?;
    // For physics bodies, use the simulation position with authored rotation/scale.
    // This matches the old export behavior where face framing used the simulated body position.
    // Use world-space transform (no camera view) since screen_height/face_side expect world space.
    let world = if let Some(state) = sim_state {
        if let Ok(index) = state.bodies.binary_search_by_key(&node.id, |body| body.id) {
            let pos = state.bodies[index].position;
            let authored = anim_render::draw_list::scene_node_transform(node, None); // world space
            let mut world = authored;
            world.w_axis = glam::Vec4::new(pos[0], pos[1], pos[2], 1.0);
            world
        } else {
            anim_render::draw_list::scene_node_transform(node, None) // world space
        }
    } else {
        anim_render::draw_list::scene_node_transform(node, None) // world space
    };
    if !world.is_finite() {
        return Err(PlaybackError::Camera("nonfinite face target transform".into()));
    }
    Ok(Some(FaceFraming {
        screen_height: if node.visible { camera.screen_height(world) } else { 0.0 },
        close_up: camera.close_up,
        side: camera.face_side(world),
    }))
}

/// A frame position as an exact rational frame count.
fn frame_position(position: FramePos) -> PlaybackResult<Rational> {
    Rational::new(i128::from(position.frame()), 1)
        .map_err(|error| PlaybackError::Invalid(error.to_string()))?
        .checked_add(*position.subframe())
        .map_err(|error| PlaybackError::Invalid(error.to_string()))
}

fn transition_progress(
    position: FramePos,
    start: FramePos,
    duration: Rational,
) -> PlaybackResult<Rational> {
    let one = Rational::new(1, 1).expect("one is representable");
    if duration <= Rational::zero() {
        return Ok(one);
    }
    let elapsed = frame_position(position)?
        .checked_sub(frame_position(start)?)
        .map_err(|error| PlaybackError::Invalid(error.to_string()))?;
    let progress = elapsed
        .checked_div(duration)
        .map_err(|error| PlaybackError::Invalid(error.to_string()))?;
    let zero = Rational::zero();
    Ok(if progress < zero {
        zero
    } else if progress > one {
        one
    } else {
        progress
    })
}

/// The shared authored-camera sampler. Export's legacy function pointer is
/// adapted by `CameraSession`; new callers use this directly.
pub fn shared_camera_sampler(
    camera: &anim_project::schema::camera::AuthoredCamera,
    at: FramePos,
    aspect: Rational,
) -> PlaybackResult<CameraView> {
    let sampled = sample_authored_camera(camera, at, aspect)
        .map_err(|error| PlaybackError::Camera(error.to_string()))?;
    Ok(CameraView {
        view_proj: sampled.view_proj,
        view: sampled.view,
        close_up: camera.close_up,
        perspective: sampled.params.projection
            == anim_camera::params::ProjectionMode::Perspective,
        optics: sampled.optics,
    })
}
