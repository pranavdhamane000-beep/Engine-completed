//! Phonetic-text importer (spec §41,
//! `crates/anim_project/src/import/phonetic_text.rs`).
//!
//! A deterministic, human-editable rule table converts phonetic tokens into
//! timed visemes. It is NOT an AI system — the table below is the whole
//! implementation and can be edited by an animator.

use crate::import::ImportError;
use crate::schema::dialogue::{CueSource, StableId, VisemeCue, VisemeId};
use anim_core::FramePos;

/// The viseme a phonetic token maps to.
///
/// The table is versioned by the module itself: editing an entry is a
/// deliberate authored change, and the resulting cue list is stored in the
/// project so evaluation never re-runs the rules.
pub fn phoneme_to_viseme(token: &str) -> Option<VisemeId> {
    match token.trim().to_ascii_uppercase().as_str() {
        "SIL" | "PAU" | "SP" => Some(VisemeId::from_u8(0)),
        "AH" | "AA" | "AH0" => Some(VisemeId::from_u8(1)),
        "EE" | "IY" | "IY0" => Some(VisemeId::from_u8(2)),
        "IH" | "IH0" => Some(VisemeId::from_u8(3)),
        "OH" | "AO" => Some(VisemeId::from_u8(4)),
        "OO" | "UW" => Some(VisemeId::from_u8(5)),
        "W" => Some(VisemeId::from_u8(6)),
        "F" | "V" => Some(VisemeId::from_u8(7)),
        "L" => Some(VisemeId::from_u8(8)),
        "R" => Some(VisemeId::from_u8(9)),
        "MM" | "M" => Some(VisemeId::from_u8(10)),
        "N" | "NG" => Some(VisemeId::from_u8(11)),
        "K" | "G" | "T" | "D" => Some(VisemeId::from_u8(12)),
        _ => None,
    }
}

/// Split a phonetic token into the canonical visemes it implies.
pub fn phonemes_to_visemes(token: &str) -> Vec<VisemeId> {
    let upper = token.trim().to_ascii_uppercase();
    let chars: Vec<char> = upper.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        // Prefer the longest matching token so "NG" wins over "N".
        let mut matched = None;
        let mut consumed = 0;
        for len in [3usize, 2, 1] {
            if i + len > chars.len() {
                continue;
            }
            let candidate: String = chars[i..i + len].iter().collect();
            if let Some(v) = phoneme_to_viseme(&candidate) {
                matched = Some(v);
                consumed = len;
                break;
            }
        }
        match matched {
            Some(v) => {
                out.push(v);
                i += consumed;
            }
            None => i += 1,
        }
    }
    out
}

/// Convert a phonetic token stream into timed viseme cues.
///
/// Tokens are separated by whitespace; each token occupies
/// `frames_per_token` frames. Tokens that map to no viseme consume their
/// time silently (they are non-speech sounds).
pub fn visemes_from_phonetic_text(
    text: &str,
    frames_per_token: u64,
) -> Result<Vec<VisemeCue>, ImportError> {
    if frames_per_token == 0 {
        return Err(ImportError::ZeroDuration { line: 0 });
    }
    let tokens: Vec<&str> = text.split_whitespace().collect();
    let mut cues: Vec<VisemeCue> = Vec::new();
    let mut frame = 0_u64;
    for token in tokens {
        let visemes = phonemes_to_visemes(token);
        if visemes.is_empty() {
            frame += frames_per_token;
            continue;
        }
        let per = (frames_per_token / visemes.len().max(1) as u64).max(1);
        let count = visemes.len();
        for v in visemes {
            cues.push(VisemeCue {
                id: StableId::from_u64(cues.len() as u64),
                viseme: v,
                start: FramePos::from_f64(frame as f64),
                end: FramePos::from_f64((frame + per) as f64),
                strength: 1.0,
                source: CueSource::Phonetic,
            });
            frame += per;
        }
        // Any remainder of the token's time is left silent.
        let consumed = per * count as u64;
        frame = frame - consumed + frames_per_token;
    }
    Ok(cues)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_are_deterministic() {
        assert_eq!(phonemes_to_visemes("AH"), vec![VisemeId::from_u8(1)]);
        assert_eq!(phonemes_to_visemes("MM"), vec![VisemeId::from_u8(10)]);
        assert_eq!(phonemes_to_visemes("NG"), vec![VisemeId::from_u8(11)]);
        assert_eq!(phonemes_to_visemes("XX"), Vec::new());
    }

    #[test]
    fn longest_token_wins() {
        assert_eq!(phoneme_to_viseme("NG"), Some(VisemeId::from_u8(11)));
        assert_eq!(phoneme_to_viseme("N"), Some(VisemeId::from_u8(11)));
    }

    #[test]
    fn text_import_produces_ordered_cues() {
        let cues = visemes_from_phonetic_text("AH EE MM", 6).unwrap();
        assert!(!cues.is_empty());
        for w in cues.windows(2) {
            assert!(w[0].end.to_f64() <= w[1].start.to_f64());
        }
    }

    #[test]
    fn text_import_is_deterministic() {
        let a = visemes_from_phonetic_text("AH EE MM", 6).unwrap();
        let b = visemes_from_phonetic_text("AH EE MM", 6).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn zero_token_length_is_rejected() {
        assert!(visemes_from_phonetic_text("AH", 0).is_err());
    }
}
