//! The strict-export face gate (spec §41: "Missing L0 cel key blocks strict
//! export.").
//!
//! Task 24 moved the neutral contracts (`FaceOracle`, `FaceFraming`,
//! `FaceSolveOutput`, `FaceVerdict`) down into `anim_playback`, which sits above
//! the solver and below export. This module re-exports them so existing callers
//! keep their `anim_export::FaceOracle` imports and maps the strict gate refusal to `ExportError`.
//!
//! The gate is opt-in (`ExportJob::face_strict`, CLI `--strict`) for the
//! REFUSAL; the deform packet it also carries is applied whenever the driver
//! supplies an oracle (ADR-0031 R4). What remains invariant is the claim #29-a
//! made and the tests still pin: a document with NO face data exports
//! byte-identical with or without the flag.

use crate::error::{ExportError, ExportResult};

pub use anim_playback::{FaceFraming, FaceOracle, FaceSolveOutput, FaceVerdict};

/// The ONE place the blocking sentence becomes an export refusal. The predicate
/// itself lives in `anim_playback`; this wrapper only maps the typed error.
pub fn check_strict(verdict: &FaceVerdict, record: u64, frame: i64) -> ExportResult<()> {
    anim_playback::check_strict(verdict, record, frame).map_err(ExportError::from)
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
