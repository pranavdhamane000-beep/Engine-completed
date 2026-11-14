//! The document-level face container (spec §41, spec §12.3).
//!
//! WP19's face data is SAVED PROJECT DATA: imported viseme cue lists, the
//! expression library, the face timeline and the cel library must survive a
//! save/load cycle exactly, so they live in the authoritative document.
//!
//! Every field defaults, so a document written before WP19 loads with an
//! empty face (the v1 → v2 migration adds exactly this).

use crate::schema::dialogue::DialogueScript;
use crate::schema::expression_library::{ExpressionLibrary, ExpressionPresetId};
use crate::schema::face_blink::{BlinkEvent, BlinkProfile};
use crate::schema::face_gaze::GazeFixation;
use crate::schema::face_override::FaceCelLibrary;
use crate::schema::face_rig::FaceRig;
use crate::schema::face_timeline::FaceTimeline;
use serde::{Deserialize, Serialize};

/// All face data of one project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FaceData {
    /// The authored face rig. `None` means the project has no face yet —
    /// a missing rig is only an error when the face is actually evaluated.
    #[serde(default)]
    pub rig: Option<FaceRig>,
    /// The authored expression presets.
    #[serde(default)]
    pub expressions: ExpressionLibrary,
    /// The authored face timeline (keys + acting lanes).
    #[serde(default)]
    pub timeline: FaceTimeline,
    /// The close-up cel replacement library.
    #[serde(default)]
    pub cels: FaceCelLibrary,
    /// The imported dialogue script and its viseme cues.
    #[serde(default)]
    pub dialogue: DialogueScript,
    /// The baseline expression applied before the acting lanes mix.
    #[serde(default)]
    pub baseline_preset: Option<ExpressionPresetId>,
    /// The intensity of the baseline expression, 0..1.
    #[serde(default)]
    pub baseline_intensity: f64,
    /// The global face amplitude, 0..1.
    #[serde(default)]
    pub amplitude: f64,
    /// The authored blink profile.
    #[serde(default)]
    pub blink_profile: BlinkProfile,
    /// The generated blink schedule (stored so a redo never re-runs the
    /// generator).
    #[serde(default)]
    pub blinks: Vec<BlinkEvent>,
    /// The authored gaze fixations.
    #[serde(default)]
    pub fixations: Vec<GazeFixation>,
}

impl Default for FaceData {
    /// An empty face with NEUTRAL defaults.
    ///
    /// The amplitude and the baseline intensity default to 1.0 — a derived
    /// `Default` would zero them and silently mute every face.
    fn default() -> Self {
        Self {
            rig: None,
            expressions: ExpressionLibrary::new(),
            timeline: FaceTimeline::new(),
            cels: FaceCelLibrary::new(),
            dialogue: DialogueScript::new(),
            baseline_preset: None,
            baseline_intensity: 1.0,
            amplitude: 1.0,
            blink_profile: BlinkProfile::default(),
            blinks: Vec::new(),
            fixations: Vec::new(),
        }
    }
}

impl FaceData {
    /// An empty face container.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the project carries any face data at all.
    pub fn is_empty(&self) -> bool {
        self.rig.is_none()
            && self.expressions.is_empty()
            && self.timeline.keys.is_empty()
            && self.timeline.lanes.is_empty()
            && self.cels.is_empty()
            && self.dialogue.lines.is_empty()
            && self.baseline_preset.is_none()
            && self.blinks.is_empty()
            && self.fixations.is_empty()
    }

    /// Validate the face data.
    ///
    /// A missing rig is allowed (the project may have no face); an INVALID
    /// rig aborts the load (spec §41 Error handling: a missing rig, an
    /// invalid channel index or a non-canonical row order aborts load).
    pub fn validate(&self) -> Result<(), String> {
        if let Some(rig) = &self.rig {
            rig.validate()?;
            // The rig's channel count bounds every channel id used by the
            // timeline and the presets.
            for key in &self.timeline.keys {
                if key.channel.index() >= rig.channels.len() {
                    return Err(format!(
                        "face key references channel {} which the rig does not define",
                        key.channel.0
                    ));
                }
            }
        }
        if self.expressions.version
            != crate::schema::expression_library::EXPRESSION_LIBRARY_VERSION
        {
            return Err(format!(
                "unsupported expression library version {} (supported {})",
                self.expressions.version,
                crate::schema::expression_library::EXPRESSION_LIBRARY_VERSION
            ));
        }
        // The timeline's keys must be in canonical (channel, tick) order and
        // its lanes in ascending priority order — serde bypasses the
        // insert helpers, so the invariant is re-checked here.
        for w in self.timeline.keys.windows(2) {
            let a = (w[0].channel.0, w[0].tick.to_f64());
            let b = (w[1].channel.0, w[1].tick.to_f64());
            if b < a {
                return Err(format!(
                    "face timeline keys are not in canonical order at channel {}",
                    w[1].channel.0
                ));
            }
        }
        for w in self.timeline.lanes.windows(2) {
            if w[1].priority < w[0].priority {
                return Err("face acting lanes are not in ascending priority order".into());
            }
        }
        // Every viseme cue must have a positive duration.
        for line in &self.dialogue.lines {
            for cue in &line.cues {
                if cue.end.to_f64() <= cue.start.to_f64() {
                    return Err(format!(
                        "viseme cue {:?} has a non-positive duration",
                        cue.id.0
                    ));
                }
            }
        }
        // The baseline preset must exist in the expression library.
        if let Some(preset) = self.baseline_preset {
            if self.expressions.resolve(preset).is_none() {
                return Err(format!("baseline expression preset {preset:?} not found"));
            }
        }
        // The baseline intensity and the global amplitude are normalized.
        if !self.baseline_intensity.is_finite()
            || !(0.0..=1.0).contains(&self.baseline_intensity)
        {
            return Err(format!(
                "baseline intensity {} is outside [0,1]",
                self.baseline_intensity
            ));
        }
        if !self.amplitude.is_finite() || !(0.0..=1.0).contains(&self.amplitude) {
            return Err(format!("face amplitude {} is outside [0,1]", self.amplitude));
        }
        // The generated blink schedule must be ordered and finite.
        for w in self.blinks.windows(2) {
            if w[1].start.to_f64() < w[0].start.to_f64() {
                return Err("the blink schedule is not in ascending order".into());
            }
        }
        for blink in &self.blinks {
            if !blink.amplitude.is_finite() {
                return Err("the blink schedule contains a non-finite amplitude".into());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::property::Easing;
    use crate::schema::dialogue::{CueSource, StableId, VisemeCue, VisemeId};
    use crate::schema::expression_library::{EmotionFamily, ExpressionPreset};
    use crate::schema::face_rig::{FaceChannel, FaceChannelId, FaceZone, FACE_RIG_VERSION};
    use crate::schema::face_timeline::{FaceKeyframe, FACE_TIMELINE_VERSION};
    use anim_core::FramePos;

    fn rig() -> FaceRig {
        FaceRig {
            id: crate::schema::face_rig::FaceRigId::from_u64(1),
            version: FACE_RIG_VERSION,
            channels: vec![FaceChannel {
                id: FaceChannelId::from_u8(0),
                name: "jaw_open".into(),
                zone: FaceZone::Jaw,
                mirror: None,
            }],
            zones: vec![FaceZone::Jaw],
            mirrors: Vec::new(),
        }
    }

    #[test]
    fn an_empty_face_validates() {
        assert!(FaceData::new().is_empty());
        assert!(FaceData::new().validate().is_ok());
    }

    #[test]
    fn a_broken_rig_is_rejected() {
        let mut data = FaceData::new();
        let mut r = rig();
        r.channels[0].id = FaceChannelId::from_u8(5);
        data.rig = Some(r);
        assert!(data.validate().is_err());
    }

    #[test]
    fn a_key_outside_the_rig_is_rejected() {
        let mut data = FaceData::new();
        data.rig = Some(rig());
        data.timeline.insert_key(FaceKeyframe {
            tick: FramePos::from_f64(0.0),
            channel: FaceChannelId::from_u8(9),
            value: 0.5,
            ease: Easing::Linear,
        });
        assert!(data.validate().is_err());
    }

    #[test]
    fn a_non_canonical_key_order_is_rejected() {
        let mut data = FaceData::new();
        data.timeline.keys.push(FaceKeyframe {
            tick: FramePos::from_f64(0.0),
            channel: FaceChannelId::from_u8(2),
            value: 0.5,
            ease: Easing::Linear,
        });
        data.timeline.keys.push(FaceKeyframe {
            tick: FramePos::from_f64(0.0),
            channel: FaceChannelId::from_u8(1),
            value: 0.5,
            ease: Easing::Linear,
        });
        assert!(data.validate().is_err());
    }

    #[test]
    fn a_zero_duration_cue_is_rejected() {
        let mut data = FaceData::new();
        data.dialogue.push(DialogueScript::new().lines.into_iter().next().unwrap_or(
            crate::schema::dialogue::DialogueLine {
                text: String::new(),
                phonetic: None,
                start: FramePos::from_f64(0.0),
                end: FramePos::from_f64(1.0),
                mood: None,
                cues: Vec::new(),
            },
        ));
        data.dialogue.lines[0].cues.push(VisemeCue {
            id: StableId::from_u64(0),
            viseme: VisemeId::from_u8(1),
            start: FramePos::from_f64(5.0),
            end: FramePos::from_f64(5.0),
            strength: 1.0,
            source: CueSource::Manual,
        });
        assert!(data.validate().is_err());
    }

    #[test]
    fn the_expression_library_version_is_checked() {
        let mut data = FaceData::new();
        data.expressions.insert(ExpressionPreset {
            id: crate::schema::expression_library::ExpressionPresetId::from_u64(1),
            family: EmotionFamily::Joy,
            weights: Vec::new(),
            asymmetry_cap: 0.2,
        });
        assert!(data.validate().is_ok());
        data.expressions.version = 99;
        assert!(data.validate().is_err());
    }

    #[test]
    fn the_timeline_version_is_preserved() {
        let data = FaceData::new();
        assert_eq!(data.timeline.version, FACE_TIMELINE_VERSION);
    }
}
