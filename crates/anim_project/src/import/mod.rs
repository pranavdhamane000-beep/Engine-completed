//! Pure dialogue cue importers (spec §41,
//! `crates/anim_project/src/import/`).
//!
//! All importers are deterministic and human-editable. They never use an AI
//! system, never read files during evaluation, and produce identical ordered
//! cue lists from identical inputs. Their results become saved project data,
//! so the evaluation path never re-runs an importer.

pub mod animvis;
pub mod character_pack;
pub mod pcm_envelope;
pub mod phonetic_text;
pub mod viseme_csv;

pub use animvis::{
    cues_from_table, import_animvis, viseme_by_name, viseme_name, VISEME_SET,
};
pub use character_pack::{
    character_pack_project_id, character_pack_scene_id, import_character_pack,
    import_character_pack_rigs, CharacterPackBuild, CharacterPackImportOptions,
    CharacterPackRigInput,
};
pub use pcm_envelope::{envelope_from_pcm, is_flat_envelope, DEFAULT_ENVELOPE_FLOOR};
pub use phonetic_text::{
    phoneme_to_viseme, phonemes_to_visemes, visemes_from_phonetic_text,
};
pub use viseme_csv::visemes_from_csv;

use anim_core::{FramePos, FrameRate};

/// Error raised by a dialogue importer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportError {
    /// The input bytes are not valid UTF-8.
    NotUtf8,
    /// A line could not be parsed.
    MalformedLine { line: usize, detail: String },
    /// Cue times are out of order.
    TimecodeOrder { line: usize },
    /// A cue has a negative or zero duration.
    ZeroDuration { line: usize },
    /// The requested frame rate is not positive.
    InvalidRate,
    /// The PCM buffer is empty.
    EmptyPcm,
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImportError::NotUtf8 => write!(f, "input is not valid UTF-8"),
            ImportError::MalformedLine { line, detail } => {
                write!(f, "malformed line {line}: {detail}")
            }
            ImportError::TimecodeOrder { line } => {
                write!(f, "cue times are out of order on line {line}")
            }
            ImportError::ZeroDuration { line } => {
                write!(f, "cue has zero duration on line {line}")
            }
            ImportError::InvalidRate => write!(f, "frame rate must be positive"),
            ImportError::EmptyPcm => write!(f, "PCM buffer is empty"),
        }
    }
}

impl std::error::Error for ImportError {}

/// Convert a canonical frame position to a whole-frame index at the given
/// rate.
pub fn frame_index_at(frame: FramePos, rate: FrameRate) -> u64 {
    let per_second = rate.num as f64 / rate.den as f64;
    (frame.to_f64() * per_second).round().max(0.0) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_index_is_exact_at_whole_seconds() {
        let rate = FrameRate::new(24, 1).unwrap();
        assert_eq!(frame_index_at(FramePos::from_f64(0.0), rate), 0);
        assert_eq!(frame_index_at(FramePos::from_f64(1.0), rate), 24);
        assert_eq!(frame_index_at(FramePos::from_f64(2.5), rate), 60);
    }

    #[test]
    fn errors_render_readable_messages() {
        assert!(ImportError::NotUtf8.to_string().contains("UTF-8"));
        assert!(ImportError::MalformedLine { line: 3, detail: "bad".into() }
            .to_string()
            .contains("line 3"));
    }
}
