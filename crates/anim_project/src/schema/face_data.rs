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
use crate::schema::face_override::{CelRef, FaceCelLibrary, FaceCelOverride};
use crate::schema::face_rig::FaceRig;
use crate::schema::face_timeline::FaceTimeline;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

/// A drawable face part, the bit that identifies it in an override cull mask,
/// and the rig zone whose solved channels deform it.
///
/// `zone` is what lets the deform plan answer "which channels move THIS part"
/// without the renderer importing the solver (spec §47: render consumes
/// packets, never solves). `serde(default)` + the parts list's own
/// `skip_serializing_if = "Vec::is_empty"` means documents that carry no parts
/// keep byte-identical saved form, so the pinned digests are unmoved by
/// adding it (ADR-0031, the same discipline as ADR-0029 D4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FacePartBinding {
    pub node: anim_core::NodeId,
    pub mask_bit: u8,
    #[serde(default)]
    pub zone: crate::schema::face_rig::FaceZone,
}

pub const CHARACTER_FACE_BINDING_VERSION: u32 = 1;

/// Artwork binding for one concrete character rig. Face performance remains
/// document-level; the target, deform/cull parts and cel assets follow the rig.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterFaceBindingV1 {
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_node: Option<anim_core::NodeId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<FacePartBinding>,
    /// Logical close-up cel to image asset. Empty uses the legacy manifest name lookup.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub cel_assets: BTreeMap<CelRef, anim_core::AssetId>,
}

impl CharacterFaceBindingV1 {
    pub fn validate(&self) -> Result<(), String> {
        if self.version != CHARACTER_FACE_BINDING_VERSION {
            return Err(format!(
                "unsupported character face binding version {}",
                self.version
            ));
        }
        validate_face_parts(&self.parts)?;
        if !self.cel_assets.is_empty() && self.target_node.is_none() {
            return Err("character face cel assets require a target node".into());
        }
        if self.cel_assets.keys().any(|cel| cel.0.trim().is_empty()) {
            return Err("character face cel references must not be blank".into());
        }
        Ok(())
    }
}

fn validate_face_parts(parts: &[FacePartBinding]) -> Result<(), String> {
    let mut nodes = std::collections::BTreeSet::new();
    let mut bits = std::collections::BTreeSet::new();
    for part in parts {
        if part.mask_bit >= 32 {
            return Err(format!("face part mask bit {} is outside 0..32", part.mask_bit));
        }
        if !nodes.insert(part.node) || !bits.insert(part.mask_bit) {
            return Err("face part nodes and mask bits must be unique".into());
        }
    }
    Ok(())
}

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
    /// The authored close-up override RECORDS, in ascending `id` order.
    ///
    /// `cels` is what the solver indexes by key (`FaceKey -> CelRef`), so it can
    /// only ever carry the NAME. The record the author actually submitted also
    /// carries `range`, `layer`, `blend`, `cull_mask` and `priority`, and spec
    /// WP19 makes two of those load-bearing: "Close-up cel overrides publish cull
    /// masks so the renderer knows exactly which deformed face parts to omit.
    /// Export reproduces those masks", with ambiguity resolved "by priority and
    /// stable ID, then reports". Before this field existed those five were dropped
    /// by the command that claimed to store them, and no test could see it because
    /// the only assertion was that the name was reachable.
    ///
    /// Sorted by `id` so the document's bytes do not depend on command order.
    ///
    /// `skip_serializing_if` is not a size optimisation: writing an empty list
    /// would change the serialized bytes of every document written before this
    /// field existed, and those bytes are what the frozen acceptance digests and
    /// the determinism runner hash. An unused field is therefore invisible on
    /// disk, which is also why no schema-version bump accompanies it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overrides: Vec<FaceCelOverride>,
    /// Which scene node the close-up cels are artwork FOR.
    ///
    /// `FaceData` is project-level — one face per document — while a cel has to
    /// land on one drawable node, and nothing in the model connected the two:
    /// `EvaluatedNode` carries a transform, an opacity and an asset, and a
    /// `FaceCelOverride` carries a `layer` (Brow/Mouth/…) that names a face part,
    /// not a node. Without this link a resolved cel has nowhere to draw, so the
    /// export could only ever guess. `None` means the project has no close-up
    /// target and an authored override is then a refusal rather than a no-op.
    ///
    /// Same byte-neutrality rule as `overrides`: absent when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_node: Option<anim_core::NodeId>,
    /// Authored mapping from mask bits to drawable scene nodes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<FacePartBinding>,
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
    /// The blink epoch (re-keys the blink stream; 0 = default).
    ///
    /// Stored so a redo never silently re-generates the schedule from a
    /// different epoch. `skip_serializing_if` keeps byte-neutrality: epoch 0
    /// is the default and is not written, so pre-epoch documents are
    /// byte-identical with their saved form.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub blink_epoch: u32,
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
            overrides: Vec::new(),
            target_node: None,
            parts: Vec::new(),
            dialogue: DialogueScript::new(),
            baseline_preset: None,
            baseline_intensity: 1.0,
            amplitude: 1.0,
            blink_profile: BlinkProfile::default(),
            blinks: Vec::new(),
            fixations: Vec::new(),
            blink_epoch: 0,
        }
    }
}

impl FaceData {
    /// An empty face container.
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert (or replace, by id) one override record, keeping ascending id order.
    ///
    /// The order is the storage contract `validate` re-checks: two command
    /// histories that author the same set of records must produce the same bytes.
    pub fn insert_override(&mut self, record: FaceCelOverride) {
        match self.overrides.binary_search_by_key(&record.id, |o| o.id) {
            Ok(at) => self.overrides[at] = record,
            Err(at) => self.overrides.insert(at, record),
        }
    }

    /// Drop every record authored for `key`, returning how many went.
    pub fn remove_overrides_for_key(
        &mut self,
        key: &crate::schema::face_override::FaceKey,
    ) -> usize {
        let before = self.overrides.len();
        self.overrides.retain(|o| &o.key != key);
        before - self.overrides.len()
    }

    /// Whether the project carries any face data at all.
    pub fn is_empty(&self) -> bool {
        self.rig.is_none()
            && self.expressions.is_empty()
            && self.timeline.keys.is_empty()
            && self.timeline.lanes.is_empty()
            && self.cels.is_empty()
            && self.overrides.is_empty()
            && self.target_node.is_none()
            && self.parts.is_empty()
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
        validate_face_parts(&self.parts)?;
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
        // Cel override RECORDS are stored in ascending id order so the document's
        // bytes do not depend on the order commands arrived in, and a duplicate id
        // is refused rather than resolved: two records answering to one id make the
        // spec's own tie-break ("resolves by priority and stable ID, then reports")
        // undefined, and serde bypasses the insert helper just like it does for the
        // lanes and the keys above.
        for w in self.overrides.windows(2) {
            if w[1].id < w[0].id {
                return Err(format!(
                    "face cel overrides are not in ascending id order at {:?}",
                    w[1].id
                ));
            }
            if w[1].id == w[0].id {
                return Err(format!("duplicate face cel override id {:?}", w[1].id));
            }
        }
        // Each record must agree with the library the solver actually indexes. A
        // record whose key is absent (or names a different cel) would be selected
        // by one path and drawn from another, which is the split this field exists
        // to close.
        for record in &self.overrides {
            record
                .validate_timing()
                .map_err(|error| format!("face cel override {:?}: {error}", record.id))?;
            match self.cels.get(&record.key) {
                Some(cel) if *cel == record.cel => {}
                other => {
                    return Err(format!(
                    "face cel override {:?} names {:?} for key {:?} but the cel library \
                     holds {other:?}",
                    record.id, record.cel, record.key
                ))
                }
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
    fn face_parts_round_trip_and_reject_ambiguous_bindings() {
        let mut face = FaceData::new();
        face.parts.push(FacePartBinding {
            node: anim_core::NodeId::from_u128(1),
            mask_bit: 3,
            zone: Default::default(),
        });
        let bytes = serde_json::to_vec(&face).expect("serialize");
        let restored: FaceData = serde_json::from_slice(&bytes).expect("deserialize");
        assert_eq!(restored.parts, face.parts);
        assert_eq!(restored.validate(), Ok(()));
        face.parts.push(FacePartBinding {
            node: anim_core::NodeId::from_u128(2),
            mask_bit: 3,
            zone: Default::default(),
        });
        assert!(face.validate().expect_err("duplicate bit").contains("unique"));
        face.parts[1].mask_bit = 32;
        assert!(face.validate().expect_err("invalid bit").contains("outside"));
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

    fn override_record(id: u64) -> crate::schema::face_override::FaceCelOverride {
        use crate::schema::face_override::{
            CelRef, DeformMask, FaceCelBlend, FaceCelLayer, FaceCelOverride, FaceKey,
            OverrideId,
        };
        let record = FaceCelOverride {
            id: OverrideId::from_u64(id),
            range: (FramePos::from_f64(0.0), FramePos::from_f64(12.0)),
            key: FaceKey::simple(id as u8, 0, 0),
            cel: CelRef(format!("closeup_{id}")),
            layer: FaceCelLayer::Mouth,
            blend: FaceCelBlend::Replace,
            cull_mask: DeformMask::ALL,
            priority: id as i16,
        };
        record
    }

    /// A face carrying the given override ids, with the cel library kept in
    /// agreement the way `add_face_cel_override` keeps it.
    fn face_with_overrides(ids: &[u64]) -> FaceData {
        let mut data = FaceData::new();
        for id in ids {
            let record = override_record(*id);
            data.cels.insert(record.key, record.cel.clone());
            data.insert_override(record);
        }
        data
    }

    #[test]
    fn overrides_are_stored_by_id_and_not_by_arrival_order() {
        // Two command histories producing the same SET must produce the same
        // document, because the saved bytes are what the acceptance digests cover.
        let ascending = face_with_overrides(&[2, 5, 9]);
        let mut shuffled = FaceData::new();
        for id in [9u64, 5, 2] {
            let record = override_record(id);
            shuffled.cels.insert(record.key, record.cel.clone());
            shuffled.insert_override(record);
        }
        let ids: Vec<u64> = ascending.overrides.iter().map(|o| o.id.0).collect();
        assert_eq!(ids, vec![2, 5, 9], "the stored list is not in ascending id order");
        assert_eq!(
            serde_json::to_string(&shuffled).expect("serialize shuffled"),
            serde_json::to_string(&ascending).expect("serialize ascending"),
            "the same override set written in a different order produced different bytes"
        );
        assert_eq!(ascending.validate(), Ok(()), "a well-formed override list was refused");
    }

    #[test]
    fn an_unused_override_field_costs_no_serialized_byte() {
        // The frozen acceptance documents and the determinism runner hash SAVED
        // bytes, so emitting `"overrides":[]` for every face would move digests
        // for a field nothing uses yet. Unused must mean absent on disk...
        let empty =
            serde_json::to_string(&FaceData::new()).expect("serialize an empty face");
        assert!(
            !empty.contains("overrides"),
            "an empty override list was written into the document bytes: {empty}"
        );
        // ...and used must mean a record that survives the round trip WITH its
        // mask, which is the whole reason the field exists.
        let used = face_with_overrides(&[3]);
        let json = serde_json::to_string(&used).expect("serialize a face with an override");
        assert!(json.contains("\"overrides\""), "the stored override vanished: {json}");
        let back: FaceData = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, used, "the override did not survive a save/load cycle");
        assert_eq!(
            back.overrides[0].cull_mask,
            crate::schema::face_override::DeformMask::ALL,
            "the cull mask did not survive the round trip"
        );
    }

    #[test]
    fn validate_refuses_a_record_the_library_cannot_back() {
        let mut data = face_with_overrides(&[4]);
        data.cels.entries.clear();
        let message = data
            .validate()
            .expect_err("a record whose cel the library does not hold must be refused");
        assert!(
            message.contains("but the cel library holds"),
            "refused for the wrong reason: {message}"
        );
        assert!(
            message.contains("closeup_4"),
            "the refusal does not name the cel: {message}"
        );
    }

    #[test]
    fn validate_refuses_invalid_fade_timing_but_accepts_a_single_sample_replace() {
        use crate::schema::face_override::FaceCelBlend;
        use anim_core::Rational;

        let mut face = face_with_overrides(&[4]);
        for frames in [Rational::zero(), Rational::new(-1, 2).unwrap()] {
            face.overrides[0].blend = FaceCelBlend::CrossFade { frames };
            let error = face.validate().unwrap_err();
            assert!(
                error.contains("OverrideId(4)")
                    && error.contains("duration must be positive"),
                "{error}"
            );
        }
        let at = FramePos::new(12, Rational::new(3, 4).unwrap()).unwrap();
        face.overrides[0].range = (at, at);
        face.overrides[0].blend =
            FaceCelBlend::CrossFade { frames: Rational::new(1, 2).unwrap() };
        assert!(face.validate().unwrap_err().contains("positive-length range"));
        face.overrides[0].blend = FaceCelBlend::Replace;
        assert_eq!(face.validate(), Ok(()));
        face.overrides[0].range.1 = FramePos::zero();
        assert!(face.validate().unwrap_err().contains("range start exceeds end"));
    }

    #[test]
    fn validate_refuses_a_repeated_id_and_an_out_of_order_list() {
        // Both arrive by serde, which bypasses `insert_override`.
        let mut duplicate = face_with_overrides(&[6]);
        let again = duplicate.overrides[0].clone();
        duplicate.overrides.push(again);
        let message = duplicate.validate().expect_err(
            "two records answering to one id make the priority tie-break undefined",
        );
        assert!(message.contains("duplicate face cel override id"), "got: {message}");

        let mut out_of_order = face_with_overrides(&[7, 8]);
        out_of_order.overrides.swap(0, 1);
        let message = out_of_order
            .validate()
            .expect_err("non-canonical override order must abort the load");
        assert!(message.contains("ascending id order"), "got: {message}");
    }
}
