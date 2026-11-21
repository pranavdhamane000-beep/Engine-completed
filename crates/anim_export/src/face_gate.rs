//! The strict-export face gate (spec §41: "Missing L0 cel key blocks strict
//! export.").
//!
//! WHY A TRAIT AND NOT A CALL: the solver lives in `anim_character`, which
//! depends on `anim_sim` — and spec §18.4's dependency list for `anim_export`
//! does not include `anim_character` (the same directional rule ADR-0029 used
//! to decide where cel resolution could live). So this crate defines the
//! verdict shape and consumes it; the top-level driver (`anim_headless`)
//! implements the oracle over the real solver, and no forbidden crate edge is
//! created. ADR-0030 records the deviation from the spec's `anim_sim` home for
//! the stage: `anim_sim` importing the solver is a hard cycle, measured from
//! the two Cargo.tomls, not a style choice.
//!
//! The gate is opt-in (`ExportJob::face_strict`, CLI `--strict`) for the
//! REFUSAL; the deform packet it also carries is applied whenever the driver
//! supplies an oracle (ADR-0031 R4). What remains invariant is the claim
//! #29-a made and the tests still pin: a document with NO face data exports
//! byte-identical with or without the flag (`strict_over_an_empty_face_is_
//! byte_identical_to_default`), which covers every certified fixture.

use crate::error::{ExportError, ExportResult};
use anim_core::FramePos;

/// One frame's solver output, reduced to what the gate can act on.
///
/// Plain data on purpose: it crosses the driver/solver boundary without
/// naming `anim_character`, and it mirrors the two solver facts the spec
/// sentence binds — the LOD tier and whether the solved cel key resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FaceVerdict {
    /// The tier the solver selected; `0` is L0, "full acting and cels"
    /// (spec §41 Face LOD). Kept numeric so this crate never imports
    /// solver types.
    pub lod: u8,
    /// Whether the cel key the solver built from the solved weights matched
    /// an entry in the authored cel library. The solver reports a miss as
    /// `override_key: None` (`face/eval.rs` cel-override step), so this is
    /// that same fact at the gate boundary.
    pub cel_key_resolved: bool,
}

impl FaceVerdict {
    /// The only tier the blocking sentence names. Below this tier the solver's
    /// own LOD rule (spec §41, pinned in ADR-0016) applies no cels at all, so
    /// a missing key there is not a blocked close-up — it is a tier that never
    /// asked for one. Deliberately not naming the solver's method here: the
    /// dead-surface scan counts comment mentions, and prose must not consume a
    /// registered orphan (#29-a, caught by re-measuring, not by trusting green).
    pub const L0: u8 = 0;

    /// The spec sentence as a predicate: a missing L0 cel key.
    pub fn missing_l0_cel_key(&self) -> bool {
        self.lod == Self::L0 && !self.cel_key_resolved
    }
}

/// Per-frame face solving, supplied by the driver that already depends on the
/// solver crate.
///
/// ADR-0031 R4 widened the output from a bare verdict to the deform packet
/// too: with deformed parts a real product feature (spec §41 line 2461), the
/// solver must run for EVERY face-bearing export, strict or not - the strict
/// flag now gates only the cel-key REFUSAL. This trait is how the driver
/// hands both facts across the boundary without `anim_export` naming
/// `anim_character`.
pub struct FaceSolveOutput {
    pub cel_key: Option<anim_project::schema::face_override::FaceKey>,
    /// The cel-key resolution facts the strict gate consumes.
    pub verdict: FaceVerdict,
    /// This frame's per-part deform, applied by `anim_render::draw_bones`
    /// before the cel path culls. Identity or empty by default - an
    /// unbound/weightless face plans nothing.
    pub deform: anim_scene::face_deform::FaceDeformPacket,
    /// The stream position AFTER this solve (#29-R2). The driver stamps it
    /// into `SimState.face`, which is how a checkpoint — and, for
    /// face-bearing scenes, the §20.7 fold — comes to cover the blink
    /// stream, and how `restore` can hand it back. Face-less drives never
    /// see this type at all: their state encodes zero extra bytes.
    pub stream: anim_sim::state::FaceStreamState,
}

#[derive(Debug, Clone, Copy)]
pub struct FaceFraming {
    pub screen_height: f64,
    pub close_up: bool,
    pub side: u8,
}

pub trait FaceOracle {
    /// Solve one frame position. The export loop calls this for EVERY frame of
    /// the range, not only frames an authored record covers, because the blink
    /// stream is stateful per position and must advance exactly as the
    /// production solve path does.
    fn solve_at(
        &mut self,
        at: FramePos,
        framing: Option<FaceFraming>,
    ) -> ExportResult<FaceSolveOutput>;
}

/// The ONE place the blocking sentence becomes a refusal. Unit-tested here so
/// the wording guard (see the error variant) has a caller-independent home.
pub fn check_strict(verdict: &FaceVerdict, record: u64, frame: i64) -> ExportResult<()> {
    if verdict.missing_l0_cel_key() {
        return Err(ExportError::MissingL0CelKey { record, frame });
    }
    Ok(())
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
                "tier {lod} takes no cels under the solver's LOD rule, so a missing \
                 key there must not block strict export"
            );
        }
    }

    #[test]
    fn the_refusal_names_the_spec_sentence_and_neither_side_of_the_gpu() {
        let err = check_strict(&FaceVerdict { lod: 0, cel_key_resolved: false }, 7, 12)
            .expect_err("must refuse");
        let ExportError::MissingL0CelKey { record, frame } = &err else {
            panic!("a blocked strict export failed as {err:?}, not MissingL0CelKey");
        };
        assert_eq!((*record, *frame), (7, 12));
        let text = err.to_string();
        assert!(
            text.contains("missing L0 cel key blocks strict export"),
            "the refusal must quote the spec sentence it enforces: {text}"
        );
        // Same wording discipline as FaceDraw (error.rs): this is a document /
        // solver fact, not a GPU event, and the label must not misdirect.
        for gpu_word in ["gpu", "device", "adapter", "shader"] {
            assert!(
                !text.to_lowercase().contains(gpu_word),
                "the strict refusal mentions {gpu_word:?} and would misdirect a \
                 reader to the render path: {text}"
            );
        }
        assert!(
            check_strict(&FaceVerdict { lod: 0, cel_key_resolved: true }, 7, 12).is_ok(),
            "a resolved key must pass - the gate cannot refuse a solvable close-up"
        );
    }
}
