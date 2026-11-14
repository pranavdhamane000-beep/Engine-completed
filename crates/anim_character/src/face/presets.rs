//! Expression presets and intensity scaling (spec §41,
//! `crates/anim_character/src/face/presets.rs`).
//!
//! A preset is authored channel data for one emotional family. Intensity
//! scales the whole preset; out-of-range authored weights clamp and report.

use crate::face::channels::{channel_id, ChannelWeights};
use crate::face::error::{FaceError, FaceResult};
use anim_project::schema::expression_library::{
    EmotionFamily, ExpressionLibrary, ExpressionPreset, ExpressionPresetId,
};

/// Resolve a preset from the library.
pub fn resolve_preset(
    library: &ExpressionLibrary,
    id: ExpressionPresetId,
) -> FaceResult<&ExpressionPreset> {
    library.resolve(id).ok_or(FaceError::MissingPreset(id))
}

/// The clamped, intensity-scaled contribution of a preset.
///
/// The contribution is a dense list of `(channel, value)` pairs in canonical
/// channel order. Authored weights outside [0,1] are clamped.
pub fn preset_contribution(
    preset: &ExpressionPreset,
    intensity: f64,
) -> Vec<(anim_project::schema::face_rig::FaceChannelId, f64)> {
    let scale = if intensity.is_finite() { intensity.clamp(0.0, 1.0) } else { 0.0 };
    let mut out: Vec<(anim_project::schema::face_rig::FaceChannelId, f64)> =
        preset.weights.iter().map(|(c, w)| (*c, w.clamp(0.0, 1.0) * scale)).collect();
    out.sort_by_key(|(c, _)| c.0);
    out
}

/// Apply a preset to a weight vector.
///
/// The contribution is ADDED to the vector (expression layers stack). The
/// returned list contains the channels whose authored weight had to be
/// clamped.
pub fn apply_preset(
    preset: &ExpressionPreset,
    intensity: f64,
    weights: &mut ChannelWeights,
) -> Vec<anim_project::schema::face_rig::FaceChannelId> {
    let clamped = preset.clamped();
    for (channel, value) in preset_contribution(preset, intensity) {
        weights.add(channel, value);
    }
    clamped
}

/// Build a preset from canonical channel names.
///
/// Unknown names are ignored — the preset simply does not drive them.
pub fn preset_from_names(
    id: ExpressionPresetId,
    family: EmotionFamily,
    names: &[(&str, f64)],
    asymmetry_cap: f64,
) -> ExpressionPreset {
    let weights =
        names.iter().filter_map(|(n, w)| channel_id(n).map(|c| (c, *w))).collect();
    ExpressionPreset { id, family, weights, asymmetry_cap }
}

/// The built-in expression presets (one per emotional family).
pub fn builtin_presets() -> Vec<ExpressionPreset> {
    vec![
        preset_from_names(
            ExpressionPresetId::from_u64(1),
            EmotionFamily::Neutral,
            &[("expression_neutral", 0.0)],
            0.0,
        ),
        preset_from_names(
            ExpressionPresetId::from_u64(2),
            EmotionFamily::Joy,
            &[
                ("mouth_wide", 0.35),
                ("lip_corner_l", 0.60),
                ("lip_corner_r", 0.60),
                ("cheek_squint_l", 0.40),
                ("cheek_squint_r", 0.40),
                ("eye_squint_l", 0.30),
                ("eye_squint_r", 0.30),
                ("expression_smile", 0.70),
            ],
            0.15,
        ),
        preset_from_names(
            ExpressionPresetId::from_u64(3),
            EmotionFamily::Anger,
            &[
                ("brow_inner_l", 0.70),
                ("brow_inner_r", 0.70),
                ("brow_outer_l", 0.25),
                ("brow_outer_r", 0.25),
                ("nostril_flare", 0.40),
                ("lip_press", 0.60),
                ("expression_anger", 0.80),
            ],
            0.15,
        ),
        preset_from_names(
            ExpressionPresetId::from_u64(4),
            EmotionFamily::Sadness,
            &[
                ("brow_inner_l", 0.40),
                ("brow_inner_r", 0.40),
                ("mouth_close", 0.20),
                ("chin_raise", 0.25),
                ("expression_frown", 0.70),
            ],
            0.15,
        ),
        preset_from_names(
            ExpressionPresetId::from_u64(5),
            EmotionFamily::Surprise,
            &[
                ("brow_raise", 0.80),
                ("eye_wide_l", 0.70),
                ("eye_wide_r", 0.70),
                ("jaw_open", 0.45),
                ("mouth_open", 0.40),
                ("expression_surprise", 0.80),
            ],
            0.15,
        ),
        preset_from_names(
            ExpressionPresetId::from_u64(6),
            EmotionFamily::Disgust,
            &[
                ("nostril_flare", 0.40),
                ("lip_upper", 0.45),
                ("cheek_squint_l", 0.25),
                ("cheek_squint_r", 0.25),
                ("expression_disgust", 0.80),
            ],
            0.15,
        ),
        preset_from_names(
            ExpressionPresetId::from_u64(7),
            EmotionFamily::Fear,
            &[
                ("brow_raise", 0.60),
                ("brow_inner_l", 0.30),
                ("brow_inner_r", 0.30),
                ("eye_wide_l", 0.50),
                ("eye_wide_r", 0.50),
                ("jaw_open", 0.20),
                ("expression_fear", 0.80),
            ],
            0.15,
        ),
    ]
}

/// A library populated with the built-in presets.
pub fn builtin_library() -> ExpressionLibrary {
    let mut library = ExpressionLibrary::new();
    for preset in builtin_presets() {
        library.insert(preset);
    }
    library
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_project::schema::face_rig::FaceChannelId;

    #[test]
    fn every_built_in_family_has_a_preset() {
        let presets = builtin_presets();
        assert_eq!(presets.len(), 7);
        let families: std::collections::BTreeSet<EmotionFamily> =
            presets.iter().map(|p| p.family).collect();
        assert!(families.contains(&EmotionFamily::Joy));
        assert!(families.contains(&EmotionFamily::Fear));
        assert!(families.contains(&EmotionFamily::Neutral));
    }

    #[test]
    fn intensity_scales_the_whole_preset() {
        let preset = &builtin_presets()[1];
        let full = preset_contribution(preset, 1.0);
        let half = preset_contribution(preset, 0.5);
        assert_eq!(full.len(), half.len());
        for ((_, a), (_, b)) in full.iter().zip(half.iter()) {
            assert!((a - b * 2.0).abs() < 1e-12);
        }
    }

    #[test]
    fn out_of_range_weights_clamp_and_report() {
        let preset = preset_from_names(
            ExpressionPresetId::from_u64(99),
            EmotionFamily::Joy,
            &[("jaw_open", 1.4)],
            0.0,
        );
        let mut weights = ChannelWeights::canonical();
        let clamped = apply_preset(&preset, 1.0, &mut weights);
        assert_eq!(clamped, vec![FaceChannelId::from_u8(0)]);
        assert!((weights.get(FaceChannelId::from_u8(0)) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn unknown_preset_is_reported() {
        let library = builtin_library();
        assert!(resolve_preset(&library, ExpressionPresetId::from_u64(999)).is_err());
        assert!(resolve_preset(&library, ExpressionPresetId::from_u64(2)).is_ok());
    }

    #[test]
    fn unknown_channel_names_are_ignored() {
        let preset = preset_from_names(
            ExpressionPresetId::from_u64(98),
            EmotionFamily::Joy,
            &[("not_a_channel", 1.0)],
            0.0,
        );
        assert!(preset.weights.is_empty());
    }
}
