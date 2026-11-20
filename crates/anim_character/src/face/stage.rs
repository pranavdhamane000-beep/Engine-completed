//! The face-solve stage: the production loop's window onto the solver.
//!
//! The spec puts this file under `anim_sim/src/stages/` (its WP19 file list,
//! extract line 2395). That home is a measured hard cycle, not a style call:
//! `anim_character` already depends on `anim_sim`, so `anim_sim` importing
//! `eval_face` would close the loop. The `ActionPhaseStage` precedent only
//! works because its math sits BELOW `anim_sim` (`anim_actions`); the face
//! solver sits above it, so the stage lives here and the driver — `anim_headless`,
//! which depends on both — wires it to `anim_export::face_gate::FaceOracle`.
//! ADR-0030 records the deviation and its evidence.
//!
//! Output leaves this crate only as plain data plus the published
//! `FaceSolution`; nothing here touches `SimState`, so every §20.7 hash is
//! unmoved by construction (`checkpoint::encode_state` is a fixed field list).

use super::{eval_face, FaceContext, FaceResult, FaceSolution, FaceSolverState};
use anim_core::FramePos;
use anim_project::schema::face_data::FaceData;
use anim_project::schema::face_rig::FaceRig;
use anim_project::schema::face_timeline::FaceTimeline;

/// Stateful forward driver of `eval_face` over one character's face data.
#[derive(Debug)]
pub struct FaceSolveStage {
    rig: FaceRig,
    timeline: FaceTimeline,
    context: FaceContext,
    state: FaceSolverState,
    last: Option<FramePos>,
}

impl FaceSolveStage {
    /// Build the stage from the SAVED face data, or `None` when there is
    /// nothing to solve: an empty face has no records to gate, and a face
    /// without a rig cannot produce an L0 key at all — which is exactly why
    /// strict export treats a missing rig as a refusal upstream, not as a
    /// silent pass (a rig-less face can never demonstrate the resolved key).
    pub fn from_face_data(data: &FaceData) -> Option<Self> {
        if data.is_empty() {
            return None;
        }
        let rig = data.rig.clone()?;
        Some(Self {
            rig,
            timeline: data.timeline.clone(),
            context: FaceContext::from_face_data(data),
            state: FaceSolverState::default(),
            last: None,
        })
    }

    /// The rig this stage solves against. The deform plan needs the SAME
    /// channel declaration order the solution's weights follow (ADR-0031
    /// D3), so the rig travels with the stage that produced the solution -
    /// handing out a different rig here would mis-index every zone sum.
    pub fn rig(&self) -> &FaceRig {
        &self.rig
    }

    /// Solve one frame position, advancing the shared solver state.
    ///
    /// The export loop is monotonic (`execution.rs` steps frame indices
    /// ascending), which is the path this is built for. A backwards or
    /// repeated position resets the state and re-solves forward from that
    /// point — blink and LOD hysteresis are position-stream values, matching
    /// the pipeline tests' from-scratch evaluation semantics.
    pub fn solve_at(&mut self, at: FramePos) -> FaceResult<FaceSolution> {
        if let Some(last) = &self.last {
            if *last >= at {
                self.state = FaceSolverState::default();
            }
        }
        let solution =
            eval_face(at, &self.timeline, &self.rig, &self.context, &mut self.state)?;
        self.last = Some(at);
        Ok(solution)
    }
}
