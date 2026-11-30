//! The neutral face contracts shared by export, preview and playback.
//!
//! The solver lives in `anim_character`; the renderer consumes plain data in
//! `anim_scene`. This module is the thin seam between them. `anim_export`
//! re-exports every type here, so existing callers keep their imports while the
//! ownership moves above the export crate.

use crate::error::{PlaybackError, PlaybackResult};
use anim_character::face::stage::FaceSolveStage;
use anim_core::{FramePos, SceneId};
use anim_project::schema::character_variant::character_face_owner;
use anim_project::schema::face_data::{FaceData, FacePartBinding};
use anim_project::schema::face_override::FaceKey;
use anim_project::ProjectDocument;
use anim_scene::face_state::{
    publish_face_cel_to, publish_keyed_face_cel_to, CelAssetIndex, FaceCelTarget,
    PublishedCelOverride,
};

/// One frame's solver output, reduced to what the gate can act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FaceVerdict {
    /// The tier the solver selected; `0` is L0, "full acting and cels".
    pub lod: u8,
    /// Whether the cel key the solver built resolved against the cel library.
    pub cel_key_resolved: bool,
}

impl FaceVerdict {
    pub const L0: u8 = 0;

    /// The spec sentence as a predicate: a missing L0 cel key.
    pub fn missing_l0_cel_key(&self) -> bool {
        self.lod == Self::L0 && !self.cel_key_resolved
    }
}

/// Per-frame face solving, supplied by the driver that already depends on the
/// solver crate. Cloned only so two views of a transition can share one solved
/// stream position (the second view re-evaluates its LOD, not the blink state).
#[derive(Debug, Clone)]
pub struct FaceSolveOutput {
    pub cel_key: Option<FaceKey>,
    pub verdict: FaceVerdict,
    /// This frame's per-part deform, applied by `anim_render::draw_bones`
    /// before the cel path culls.
    pub deform: anim_scene::face_deform::FaceDeformPacket,
    /// The stream position AFTER this solve. The driver stamps it into
    /// `SimState.face`, which is how a checkpoint covers the blink stream.
    pub stream: anim_project::schema::face_blink::FaceStreamState,
}

#[derive(Debug, Clone, Copy)]
pub struct FaceFraming {
    pub screen_height: f64,
    pub close_up: bool,
    pub side: u8,
}

pub trait FaceOracle {
    fn set_view_lod(&mut self, _lod: Option<u8>) {}
    fn set_parts(&mut self, _parts: Vec<FacePartBinding>) {}
    /// Solve one frame position. The playback loop calls this for EVERY frame
    /// of the range, not only frames an authored record covers, because the
    /// blink stream is stateful per position.
    fn solve_at(
        &mut self,
        at: FramePos,
        framing: Option<FaceFraming>,
    ) -> PlaybackResult<FaceSolveOutput>;

    /// Re-evaluate the SAME stream position for a second view without
    /// advancing the stochastic blink state.
    ///
    /// The default keeps the historical single-view behaviour: a driver that
    /// cannot separate the stream from the per-view LOD returns `None` and the
    /// caller reuses the solved output for both views. The production solver
    /// implements this, which is what lets two views share one blink draw while
    /// still selecting different LOD tiers.
    fn evaluate_shared(
        &self,
        _at: FramePos,
        _framing: Option<FaceFraming>,
        _previous_lod: Option<u8>,
    ) -> Option<PlaybackResult<FaceSolveOutput>> {
        None
    }
}

/// The production driver: the one place the solver and the neutral contracts
/// meet. `anim_headless` constructs this; it no longer carries a private copy.
pub struct SolverFaceOracle {
    stage: FaceSolveStage,
    parts: Vec<FacePartBinding>,
}

impl SolverFaceOracle {
    /// Build from saved face data, or `None` when there is nothing to solve.
    pub fn from_face_data(data: &FaceData) -> PlaybackResult<Option<Self>> {
        if data.is_empty() {
            return Ok(None);
        }
        let stage = FaceSolveStage::from_face_data(data).ok_or_else(|| {
            PlaybackError::Invalid(
                "the project carries face data but declares no face rig".into(),
            )
        })?;
        Ok(Some(Self { stage, parts: data.parts.clone() }))
    }

    pub fn from_document(
        document: &ProjectDocument,
        scene_id: SceneId,
    ) -> PlaybackResult<Option<Self>> {
        let scene = document
            .scenes
            .get(&scene_id)
            .ok_or_else(|| PlaybackError::Invalid("playback scene is missing".into()))?;
        let face_owner = character_face_owner(scene)
            .map_err(|error| PlaybackError::Invalid(error.to_string()))?;
        if document.face.is_empty() && face_owner.is_none() {
            return Ok(None);
        }
        let stage = FaceSolveStage::from_face_data(&document.face).ok_or_else(|| {
            PlaybackError::Invalid(
                "the project carries face data but declares no face rig".into(),
            )
        })?;
        let parts = face_owner
            .and_then(|owner| scene.characters.get(&owner))
            .and_then(|binding| binding.face.as_ref())
            .map(|face| face.parts.clone())
            .unwrap_or_else(|| document.face.parts.clone());
        Ok(Some(Self { stage, parts }))
    }

    pub fn parts(&self) -> &[FacePartBinding] {
        &self.parts
    }

    pub fn rig(&self) -> &anim_project::schema::face_rig::FaceRig {
        self.stage.rig()
    }

    fn output(&self, solution: anim_character::face::FaceSolution) -> FaceSolveOutput {
        let deform = anim_character::face::deform::face_deform_plan(
            &solution,
            self.stage.rig(),
            &self.parts,
        );
        FaceSolveOutput {
            cel_key: solution.override_key,
            verdict: FaceVerdict {
                lod: solution.lod as u8,
                cel_key_resolved: solution.override_key.is_some(),
            },
            deform,
            stream: self.stage.snapshot(),
        }
    }
}

impl FaceOracle for SolverFaceOracle {
    fn set_view_lod(&mut self, lod: Option<u8>) {
        self.stage.set_view_lod(lod);
    }
    fn set_parts(&mut self, parts: Vec<FacePartBinding>) {
        self.parts = parts;
    }
    fn solve_at(
        &mut self,
        at: FramePos,
        framing: Option<FaceFraming>,
    ) -> PlaybackResult<FaceSolveOutput> {
        let solution = match framing {
            Some(framing) => self.stage.solve_with_framing(
                at,
                framing.screen_height,
                framing.close_up,
                framing.side,
            ),
            None => self.stage.solve_at(at),
        }
        .map_err(|error| PlaybackError::FaceSolve(error.to_string()))?;
        Ok(self.output(solution))
    }

    fn evaluate_shared(
        &self,
        at: FramePos,
        framing: Option<FaceFraming>,
        previous_lod: Option<u8>,
    ) -> Option<PlaybackResult<FaceSolveOutput>> {
        let framing = framing.map(|f| (f.screen_height, f.close_up, f.side));
        let solution = self.stage.evaluate_shared(at, framing, previous_lod);
        Some(
            solution
                .map(|solution| self.output(solution))
                .map_err(|error| PlaybackError::FaceSolve(error.to_string())),
        )
    }
}

/// The ONE place the blocking sentence becomes a refusal.
pub fn check_strict(verdict: &FaceVerdict, record: u64, frame: i64) -> PlaybackResult<()> {
    if verdict.missing_l0_cel_key() {
        return Err(PlaybackError::MissingL0CelKey { record, frame });
    }
    Ok(())
}

/// Select and validate a cel before its weight can affect drawing. An endpoint
/// with zero weight is still inside the authored record for strict selection.
pub fn resolve_face_cel(
    face: &FaceData,
    index: &CelAssetIndex,
    at: FramePos,
    framed: bool,
    solved: Option<&FaceSolveOutput>,
    strict: bool,
) -> PlaybackResult<Option<PublishedCelOverride>> {
    resolve_face_cel_to(
        face,
        index,
        FaceCelTarget { node: face.target_node, rig_cels: None },
        at,
        framed,
        solved,
        strict,
    )
}

pub(crate) fn resolve_face_cel_to(
    face: &FaceData,
    index: &CelAssetIndex,
    target: FaceCelTarget<'_>,
    at: FramePos,
    framed: bool,
    solved: Option<&FaceSolveOutput>,
    strict: bool,
) -> PlaybackResult<Option<PublishedCelOverride>> {
    if let (true, Some(out)) = (framed, solved) {
        if out.verdict.lod == FaceVerdict::L0 {
            // Solver selected L0: try the keyed override path first.
            let picked = match out.cel_key {
                Some(key) => publish_keyed_face_cel_to(face, index, target, at, key)
                    .map_err(|error| PlaybackError::FaceDraw(error.to_string()))?,
                None => None,
            };
            // In strict mode, a missing key at L0 is an error if an override covers this frame.
            // In non-strict mode, if the solver didn't select a key, fall through to check
            // for any authored covering override (which may have a different key or no key).
            if strict && picked.is_none() {
                if let Some(record) = face.overrides.iter().find(|record| record.covers(at))
                {
                    return Err(PlaybackError::MissingL0CelKey {
                        record: record.id.0,
                        frame: at.frame(),
                    });
                }
            }
            if picked.is_some() {
                return Ok(picked);
            }
            // No key selected by solver, or non-strict with missing key: fall through to covering override check.
        } else {
            // Solver selected LOD > 0: in strict mode this is a no-cel frame per solver's LOD rule.
            // In non-strict mode, fall through to check for authored covering overrides.
            if strict {
                return Ok(None);
            }
        }
    }

    // Non-framed path, or framed with LOD > 0 in non-strict mode, or framed L0 with no key in non-strict:
    // check for any authored override covering this frame.
    let picked = publish_face_cel_to(face, index, target, at)
        .map_err(|error| PlaybackError::FaceDraw(error.to_string()))?;
    if strict {
        if let (Some(cel), Some(out)) = (&picked, solved) {
            check_strict(&out.verdict, cel.record.0, at.frame())?;
        }
    }
    Ok(picked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_l0_blocks_and_only_an_unresolved_key() {
        assert!(FaceVerdict { lod: 0, cel_key_resolved: false }.missing_l0_cel_key());
        assert!(!FaceVerdict { lod: 0, cel_key_resolved: true }.missing_l0_cel_key());
        for lod in [1u8, 2, 3] {
            assert!(
                !FaceVerdict { lod, cel_key_resolved: false }.missing_l0_cel_key(),
                "tier {lod} takes no cels under the solver's LOD rule"
            );
        }
    }

    #[test]
    fn the_refusal_names_the_spec_sentence_and_neither_side_of_the_gpu() {
        let err = check_strict(&FaceVerdict { lod: 0, cel_key_resolved: false }, 7, 12)
            .expect_err("must refuse");
        let PlaybackError::MissingL0CelKey { record, frame } = &err else {
            panic!("a blocked strict export failed as {err:?}, not MissingL0CelKey");
        };
        assert_eq!((*record, *frame), (7, 12));
        let text = err.to_string();
        assert!(text.contains("missing L0 cel key blocks strict export"));
        for gpu_word in ["gpu", "device", "adapter", "shader"] {
            assert!(!text.to_lowercase().contains(gpu_word));
        }
    }
}
