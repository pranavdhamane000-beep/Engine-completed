//! Phonetic rules for the face solver (spec §41,
//! `crates/anim_character/src/face/phonemes.rs`).
//!
//! The rules live in `anim_project::import` because their results become
//! saved project data. This module is the face solver's view of them: a
//! deterministic, human-editable table that is NOT an AI system.

use crate::face::error::FaceResult;
use anim_project::schema::dialogue::VisemeCue;

/// The viseme a phonetic token maps to.
pub fn phoneme_to_viseme(token: &str) -> Option<anim_project::schema::dialogue::VisemeId> {
    anim_project::import::phoneme_to_viseme(token)
}

/// The visemes a phonetic token implies.
pub fn phonemes_to_visemes(token: &str) -> Vec<anim_project::schema::dialogue::VisemeId> {
    anim_project::import::phonemes_to_visemes(token)
}

/// Convert a phonetic token stream into timed viseme cues.
///
/// The importer is a versioned pure helper — the resulting cue list is
/// stored in the project, so evaluation never re-runs the rules.
pub fn viseme_cues_from_phonetics(
    text: &str,
    frames_per_token: u64,
) -> FaceResult<Vec<VisemeCue>> {
    anim_project::import::visemes_from_phonetic_text(text, frames_per_token)
        .map_err(|e| crate::face::error::FaceError::Import { detail: e.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rules_are_deterministic() {
        assert_eq!(
            phonemes_to_visemes("AH"),
            vec![anim_project::schema::dialogue::VisemeId::from_u8(1)]
        );
        assert_eq!(
            phonemes_to_visemes("NG"),
            vec![anim_project::schema::dialogue::VisemeId::from_u8(11)]
        );
        assert!(phonemes_to_visemes("ZZZ").is_empty());
    }

    #[test]
    fn phonetic_import_produces_ordered_cues() {
        let cues = viseme_cues_from_phonetics("AH EE MM", 6).unwrap();
        assert!(!cues.is_empty());
        for w in cues.windows(2) {
            assert!(w[0].end.to_f64() <= w[1].start.to_f64());
        }
    }

    #[test]
    fn a_zero_token_length_is_rejected() {
        assert!(viseme_cues_from_phonetics("AH", 0).is_err());
    }
}
