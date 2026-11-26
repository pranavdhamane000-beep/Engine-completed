//! The face-solve stage: the production loop's window onto the solver.
//!
//! The spec puts this file under `anim_sim/src/stages/` (its WP19 file list,
//! extract line 2395), but the stage drives `eval_face`, which lives in this
//! crate, so the stage stays here. The checkpoint block it snapshots
//! (`FaceStreamState`) is authored data in `anim_project`, so naming it costs
//! no `anim_sim` edge; the driver — `anim_headless`, which depends on both —
//! wires the stage to `anim_export::face_gate::FaceOracle`. ADR-0030 records
//! the stage-placement deviation.
//!
//! Output leaves this crate only as plain data plus the published
//! `FaceSolution`; nothing here touches `SimState`, so every §20.7 hash is
//! unmoved by construction (`checkpoint::encode_state` is a fixed field list).

use super::eval::{evaluate_performance, FacePerformance};
use super::{BlinkState, FaceContext, FaceLod, FaceResult, FaceSolution, FaceSolverState};
use anim_core::FramePos;
use anim_project::schema::face_blink::{blink_stream_signature, FaceStreamState};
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
    performance: Option<FacePerformance>,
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
            performance: None,
        })
    }

    /// The rig this stage solves against. The deform plan needs the SAME
    /// channel declaration order the solution's weights follow (ADR-0031
    /// D3), so the rig travels with the stage that produced the solution -
    /// handing out a different rig here would mis-index every zone sum.
    pub fn rig(&self) -> &FaceRig {
        &self.rig
    }

    /// Snapshot the stage's stream position into the project-owned plain-data
    /// block (spec §41 line 2429: seed, epoch and consumed draws are what a
    /// checkpoint must carry). The signature is computed from the SAME key
    /// material being stored — not copied from a cache — so a restore
    /// verifies the epoch↔signature RELATIONSHIP, which is the only thing
    /// that can actually be corrupted.
    pub fn snapshot(&self) -> FaceStreamState {
        FaceStreamState {
            version: FaceStreamState::VERSION,
            character_id: self.context.character_id,
            epoch: self.state.blink.epoch,
            draws: self.state.blink.draws,
            active: self.state.blink.active.clone(),
            rate_multiplier: self.state.blink.rate_multiplier,
            next_start: self.state.blink.next_start,
            lod: self.state.lod as u8,
            stream_signature: blink_stream_signature(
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
    pub fn restore(&mut self, stream: &FaceStreamState) -> FaceResult<()> {
        use super::FaceError;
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
        self.performance = None;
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

    /// Select this view's previous LOD before advancing the shared stream.
    pub fn set_view_lod(&mut self, lod: Option<u8>) {
        self.state.lod = view_lod(lod);
    }

    /// Solve another view from the already-advanced blink stream and its own
    /// LOD history, without drawing from the stochastic stream again.
    pub fn evaluate_shared(
        &self,
        at: FramePos,
        framing: Option<(f64, bool, u8)>,
        previous_lod: Option<u8>,
    ) -> FaceResult<FaceSolution> {
        let performance = self
            .performance
            .as_ref()
            .filter(|_| self.last == Some(at))
            .ok_or_else(|| super::FaceError::StreamMismatch {
                reason: "shared face performance must be solved at the requested position"
                    .into(),
            })?;
        let (height, _, side) = framing.unwrap_or((
            self.context.screen_height,
            self.context.shot_is_close_up,
            self.context.camera_side,
        ));
        Ok(performance.for_view(&self.context, height, side, view_lod(previous_lod)))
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
        let performance = evaluate_performance(
            at,
            &self.timeline,
            &self.rig,
            &self.context,
            &self.state.blink,
        )?;
        let solution = performance.publish(&self.context, &mut self.state);
        self.performance = Some(performance);
        self.last = Some(at);
        Ok(solution)
    }
}

fn view_lod(lod: Option<u8>) -> FaceLod {
    match lod {
        Some(0) => FaceLod::L0,
        Some(1) => FaceLod::L1,
        Some(2) => FaceLod::L2,
        Some(3) => FaceLod::L3,
        _ => FaceLod::default(),
    }
}
