//! Dialogue and viseme cue schema (spec §41,
//! `crates/anim_project/src/schema/dialogue.rs`).
//!
//! Imported cue lists are saved project data, so evaluation never decodes
//! audio again. Cue timing is expressed in canonical project frames.

use crate::schema::expression_library::ExpressionPresetId;
use anim_core::FramePos;
use serde::{Deserialize, Serialize};

/// Version of the dialogue schema.
pub const DIALOGUE_VERSION: u32 = 1;

/// Identifier of a viseme.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct VisemeId(pub u8);

impl VisemeId {
    pub const fn from_u8(v: u8) -> Self {
        Self(v)
    }
}

/// Stable identifier used by imported cue lists.
///
/// A stable id survives re-import so that cue references (and downstream
/// overrides) keep pointing at the same cue.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct StableId(pub u64);

impl StableId {
    pub const fn from_u64(v: u64) -> Self {
        Self(v)
    }
}

/// Where a viseme cue came from.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum CueSource {
    /// Authored by hand.
    Manual,
    /// Imported from a table.
    Table,
    /// Imported through phonetic rules.
    Phonetic,
    /// Imported from a PCM envelope.
    PcmEnvelope,
}

/// A timed viseme cue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VisemeCue {
    pub id: StableId,
    pub viseme: VisemeId,
    pub start: FramePos,
    pub end: FramePos,
    pub strength: f64,
    pub source: CueSource,
}

impl VisemeCue {
    /// Whether the cue covers a frame (half-open `[start, end)`).
    pub fn covers(&self, at: FramePos) -> bool {
        let t = at.to_f64();
        t >= self.start.to_f64() && t < self.end.to_f64()
    }

    /// The cue's duration in frames.
    pub fn duration(&self) -> f64 {
        (self.end.to_f64() - self.start.to_f64()).max(0.0)
    }
}

/// A dialogue line with its viseme cues.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DialogueLine {
    pub text: String,
    pub phonetic: Option<String>,
    pub start: FramePos,
    pub end: FramePos,
    pub mood: Option<ExpressionPresetId>,
    pub cues: Vec<VisemeCue>,
}

impl DialogueLine {
    /// The cues active at a frame.
    pub fn cues_at(&self, at: FramePos) -> Vec<&VisemeCue> {
        let t = at.to_f64();
        self.cues
            .iter()
            .filter(|c| {
                let s = c.start.to_f64();
                let e = c.end.to_f64();
                t >= s && t < e
            })
            .collect()
    }
}

/// A dialogue script: an ordered list of lines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DialogueScript {
    pub version: u32,
    pub lines: Vec<DialogueLine>,
}

impl Default for DialogueScript {
    /// A fresh script at the CURRENT schema version.
    fn default() -> Self {
        Self::new()
    }
}

impl DialogueScript {
    pub fn new() -> Self {
        Self { version: DIALOGUE_VERSION, lines: Vec::new() }
    }

    /// Append a line.
    pub fn push(&mut self, line: DialogueLine) {
        self.lines.push(line);
    }

    /// The line active at a frame.
    pub fn line_at(&self, at: FramePos) -> Option<&DialogueLine> {
        let t = at.to_f64();
        self.lines.iter().find(|l| t >= l.start.to_f64() && t < l.end.to_f64())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(start: f64, end: f64) -> VisemeCue {
        VisemeCue {
            id: StableId::from_u64(0),
            viseme: VisemeId::from_u8(1),
            start: FramePos::from_f64(start),
            end: FramePos::from_f64(end),
            strength: 1.0,
            source: CueSource::Manual,
        }
    }

    #[test]
    fn cue_coverage_is_half_open() {
        let c = cue(0.0, 6.0);
        assert!(c.covers(FramePos::from_f64(0.0)));
        assert!(c.covers(FramePos::from_f64(5.9)));
        assert!(!c.covers(FramePos::from_f64(6.0)));
        assert_eq!(c.duration(), 6.0);
    }

    #[test]
    fn script_finds_the_active_line() {
        let mut s = DialogueScript::new();
        s.push(DialogueLine {
            text: "Hello".into(),
            phonetic: None,
            start: FramePos::from_f64(0.0),
            end: FramePos::from_f64(24.0),
            mood: None,
            cues: vec![cue(0.0, 6.0)],
        });
        assert!(s.line_at(FramePos::from_f64(5.0)).is_some());
        assert!(s.line_at(FramePos::from_f64(30.0)).is_none());
    }

    #[test]
    fn dialogue_line_round_trips_through_json() {
        let line = DialogueLine {
            text: "Hello".into(),
            phonetic: Some("HH AH L OW".into()),
            start: FramePos::from_f64(0.0),
            end: FramePos::from_f64(24.0),
            mood: Some(ExpressionPresetId::from_u64(3)),
            cues: vec![cue(0.0, 6.0)],
        };
        let json = serde_json::to_string(&line).unwrap();
        let back: DialogueLine = serde_json::from_str(&json).unwrap();
        assert_eq!(line, back);
    }
}
