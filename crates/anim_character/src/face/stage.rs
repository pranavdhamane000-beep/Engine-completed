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

use super::{
    eval_face, BlinkState, FaceContext, FaceLod, FaceResult, FaceSolution, FaceSolverState,
};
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
            state: FaceSolverState {
                blink: BlinkState::seeded(data.blink_epoch, &data.blink_profile),
                ..Default::default()
            },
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

    /// Snapshot the stage's stream position into the sim-owned plain-data
    /// block (spec §41 line 2429: seed, epoch and consumed draws are what a
    /// checkpoint must carry). The signature is computed from the SAME key
    /// material being stored — not copied from a cache — so a restore
    /// verifies the epoch↔signature RELATIONSHIP, which is the only thing
    /// that can actually be corrupted.
    pub fn snapshot(&self) -> anim_sim::state::FaceStreamState {
        anim_sim::state::FaceStreamState {
            version: anim_sim::state::FaceStreamState::VERSION,
            character_id: self.context.character_id,
            epoch: self.state.blink.epoch,
            draws: self.state.blink.draws,
            active: self.state.blink.active.clone(),
            rate_multiplier: self.state.blink.rate_multiplier,
            next_start: self.state.blink.next_start,
            lod: self.state.lod as u8,
            stream_signature: anim_project::schema::face_blink::blink_stream_signature(
                self.context.character_id,
                self.state.blink.epoch,
            ),
        }
    }

    /// Seed the stage from a checkpointed stream. Both refusal paths return
    /// `StreamMismatch` — spec §41 line 2470's "mismatch forces checkpoint
    /// replay" resolves in the CALLER as a fresh forward solve (which the
    /// `solve_at` reset rule already performs); what must never happen is a
    /// silent resume from a stream position the checkpoint cannot vouch for.
    pub fn restore(&mut self, stream: &anim_sim::state::FaceStreamState) -> FaceResult<()> {
        use super::FaceError;
        use anim_project::schema::face_blink::blink_stream_signature;
        if stream.character_id != self.context.character_id {
            return Err(FaceError::StreamMismatch {
                reason:
                    "the snapshot belongs to a different character than this stage solves",
            });
        }
        let expected = blink_stream_signature(stream.character_id, stream.epoch);
        if expected != stream.stream_signature {
            return Err(FaceError::StreamMismatch {
                reason: "the stored signature disagrees with (character_id, epoch) - \
                         re-keyed or corrupted",
            });
        }
        self.state.blink.epoch = stream.epoch;
        self.state.blink.draws = stream.draws;
        self.state.blink.active = stream.active.clone();
        self.state.blink.rate_multiplier = stream.rate_multiplier;
        self.state.blink.next_start = stream.next_start;
        self.state.lod = match stream.lod {
            0 => FaceLod::L0,
            1 => FaceLod::L1,
            2 => FaceLod::L2,
            _ => FaceLod::L3,
        };
        // The next position opens a FORWARD run from the restored draws
        // count; `last` resets so the repeated/backward rule does not
        // discard the stream position we just installed.
        self.last = None;
        Ok(())
    }

    /// Solve with framing from the camera for this frame. The authored face
    /// context is restored so a later legacy shot uses its original defaults.
    pub fn solve_with_framing(
        &mut self,
        at: FramePos,
        screen_height: f64,
        close_up: bool,
        side: u8,
    ) -> FaceResult<FaceSolution> {
        let saved = (
            self.context.screen_height,
            self.context.shot_is_close_up,
            self.context.camera_side,
        );
        (
            self.context.screen_height,
            self.context.shot_is_close_up,
            self.context.camera_side,
        ) = (screen_height, close_up, side);
        let result = self.solve_at(at);
        (
            self.context.screen_height,
            self.context.shot_is_close_up,
            self.context.camera_side,
        ) = saved;
        result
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
