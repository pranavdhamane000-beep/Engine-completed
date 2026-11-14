//! Expression preset library schema (spec §41,
//! `crates/anim_project/src/schema/expression_library.rs`).
//!
//! A preset is authored channel data for one emotional family. Weights are
//! normalized to [0,1]; out-of-range weights clamp and report.

use crate::schema::face_rig::FaceChannelId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Version of the expression library schema.
pub const EXPRESSION_LIBRARY_VERSION: u32 = 1;

/// Identifier of an expression preset.
///
/// Serializes as a STRING so it can be used as a JSON map key (the preset
/// library is a BTreeMap keyed by preset id).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ExpressionPresetId(pub u64);

impl ExpressionPresetId {
    pub const fn from_u64(v: u64) -> Self {
        Self(v)
    }
}

impl Serialize for ExpressionPresetId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0.to_string())
    }
}

impl<'de> Deserialize<'de> for ExpressionPresetId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse::<u64>().map(ExpressionPresetId).map_err(serde::de::Error::custom)
    }
}

/// Emotional family of an expression preset.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum EmotionFamily {
    Neutral,
    Joy,
    Anger,
    Sadness,
    Surprise,
    Disgust,
    Fear,
}

/// An authored expression preset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExpressionPreset {
    pub id: ExpressionPresetId,
    pub family: EmotionFamily,
    /// Channel weights, normalized to [0, 1].
    pub weights: Vec<(FaceChannelId, f64)>,
    /// Maximum asymmetry the preset permits.
    pub asymmetry_cap: f64,
}

impl ExpressionPreset {
    /// Clamp every weight into [0,1]; returns the ids that were clamped.
    ///
    /// Out-of-range expression weights clamp and report (spec §41 Error
    /// handling).
    pub fn clamped(&self) -> Vec<FaceChannelId> {
        let mut out = Vec::new();
        for (id, w) in &self.weights {
            if !w.is_finite() || *w < 0.0 || *w > 1.0 {
                out.push(*id);
            }
        }
        out
    }

    /// The clamped weight of a channel.
    pub fn weight(&self, id: FaceChannelId) -> f64 {
        self.weights
            .iter()
            .find(|(c, _)| *c == id)
            .map(|(_, w)| w.clamp(0.0, 1.0))
            .unwrap_or(0.0)
    }
}

/// Library of authored expression presets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExpressionLibrary {
    pub version: u32,
    pub presets: BTreeMap<ExpressionPresetId, ExpressionPreset>,
}

impl Default for ExpressionLibrary {
    /// A fresh library at the CURRENT schema version — a version-0 library
    /// would fail validation.
    fn default() -> Self {
        Self::new()
    }
}

impl ExpressionLibrary {
    /// An empty library at the current schema version.
    pub fn new() -> Self {
        Self { version: EXPRESSION_LIBRARY_VERSION, presets: BTreeMap::new() }
    }

    /// Insert a preset (replacing any preset with the same id).
    pub fn insert(&mut self, preset: ExpressionPreset) {
        self.presets.insert(preset.id, preset);
    }

    /// Resolve a preset.
    pub fn resolve(&self, id: ExpressionPresetId) -> Option<&ExpressionPreset> {
        self.presets.get(&id)
    }

    /// Remove a preset.
    pub fn remove(&mut self, id: ExpressionPresetId) -> Option<ExpressionPreset> {
        self.presets.remove(&id)
    }

    /// Number of authored presets.
    pub fn len(&self) -> usize {
        self.presets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.presets.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(weights: Vec<(u8, f64)>) -> ExpressionPreset {
        ExpressionPreset {
            id: ExpressionPresetId::from_u64(1),
            family: EmotionFamily::Joy,
            weights: weights
                .into_iter()
                .map(|(c, w)| (FaceChannelId::from_u8(c), w))
                .collect(),
            asymmetry_cap: 0.25,
        }
    }

    #[test]
    fn out_of_range_weights_are_reported_and_clamped() {
        let p = preset(vec![(0, 1.5), (1, -0.2), (2, 0.5)]);
        assert_eq!(p.clamped(), vec![FaceChannelId::from_u8(0), FaceChannelId::from_u8(1)]);
        assert_eq!(p.weight(FaceChannelId::from_u8(0)), 1.0);
        assert_eq!(p.weight(FaceChannelId::from_u8(1)), 0.0);
        assert_eq!(p.weight(FaceChannelId::from_u8(2)), 0.5);
    }

    #[test]
    fn missing_channel_weight_is_zero() {
        let p = preset(vec![(0, 0.5)]);
        assert_eq!(p.weight(FaceChannelId::from_u8(9)), 0.0);
    }

    #[test]
    fn library_resolves_and_removes() {
        let mut lib = ExpressionLibrary::new();
        lib.insert(preset(vec![(0, 0.5)]));
        assert!(lib.resolve(ExpressionPresetId::from_u64(1)).is_some());
        assert!(lib.remove(ExpressionPresetId::from_u64(1)).is_some());
        assert!(lib.is_empty());
    }
}
