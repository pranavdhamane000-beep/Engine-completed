//! Facial acting, expressions and dialogue (spec §41, WP19).
//!
//! WP19 adds Level 3 facial mechanics: a deterministic face rig, expression
//! channels, emotional acting lanes, brows, eyelids, eyes, gaze, blink, jaw,
//! mouth, teeth, tongue, viseme tracks, imported dialogue timing, close-up
//! cel replacement and face LOD.
//!
//! The system provides ACTING MECHANICS and timing control — it does not
//! replace artistic expression design.
//!
//! No ML/AI runtime is permitted in WP19: every rule table below is
//! deterministic and human-editable.
//!
//! The module depends only on `anim_core` and the versioned pure import
//! helpers in `anim_project`. It never reads files during evaluation.

pub mod blink;
pub mod channels;
pub mod deform;
pub mod envelope;
pub mod error;
pub mod eval;
pub mod gaze;
pub mod phonemes;
pub mod presets;
pub mod rig;
pub mod stage;
pub mod visemes;

pub use blink::{
    advance_blink, blink_event, blink_key, blink_stream_signature, interval_frames,
    regenerate_blinks, BlinkEvent, BlinkKind, BlinkProfile, BlinkState,
    BLINK_STREAM_DOMAIN,
};
pub use channels::{
    channel_id, channel_name, channel_zone, mirror_channel, ChannelWeights,
    CANONICAL_CHANNELS, CHANNEL_COUNT,
};
pub use envelope::{duration_to_frames, envelope_value, frame_rational, lane_envelope};
pub use error::{FaceError, FaceResult};
pub use eval::{
    apply_blockers, apply_lanes, eval_face, evaluate_channel_keys, FaceContext,
    LaneMixReport, DEFAULT_ASYMMETRY_CAP, LANE_PRIORITY_BASELINE, LANE_PRIORITY_INTENT,
    LANE_PRIORITY_REACTIVE, LANE_PRIORITY_SHOT, REACTIVE_MAX_AMPLITUDE,
};
pub use gaze::{
    angle_between, convergence_mm, eval_gaze, eye_angles, lead_adjusted_target,
    saccade_duration_frames, GazeFixation, GazeState, GazeTarget, HeadLookRequest,
    DEFAULT_IPD_MM, MAX_EYE_PITCH, MAX_EYE_YAW,
};
pub use phonemes::{phoneme_to_viseme, phonemes_to_visemes, viseme_cues_from_phonetics};
pub use presets::{
    apply_preset, builtin_library, builtin_presets, preset_contribution, preset_from_names,
    resolve_preset,
};
pub use rig::{
    asymmetry, canonical_rig, clamp_asymmetry, mirror_of, validate_rig, zone_of,
};
pub use visemes::{
    is_known_viseme, viseme_channel_map, viseme_to_channels, COARTICULATION_NEXT_WEIGHT,
    COARTICULATION_PREV_WEIGHT,
};

use anim_core::FramePos;
use anim_project::schema::dialogue::VisemeId;
use anim_project::schema::face_override::{CelRef, FaceCelLibrary, FaceKey};
use serde::{Deserialize, Serialize};

/// The face detail tier (spec §41 Face LOD).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
#[repr(u8)]
pub enum FaceLod {
    /// Full acting and cels.
    #[default]
    L0 = 0,
    /// Primary mouth/eye channels.
    L1 = 1,
    /// Minimal lid/jaw/mouth.
    L2 = 2,
    /// Silhouette only.
    L3 = 3,
}

impl FaceLod {
    /// Whether the tier still applies cels.
    pub fn applies_cels(self) -> bool {
        matches!(self, FaceLod::L0)
    }

    /// Whether the tier still evaluates the face.
    pub fn evaluates(self) -> bool {
        !matches!(self, FaceLod::L3)
    }
}

/// Screen-space thresholds for each face tier.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FaceLodThresholds {
    /// At or above this screen height the tier is L0.
    pub l0_min_height: f64,
    /// At or above this screen height the tier is L1.
    pub l1_min_height: f64,
    /// At or above this screen height the tier is L2.
    pub l2_min_height: f64,
}

impl Default for FaceLodThresholds {
    fn default() -> Self {
        Self { l0_min_height: 0.20, l1_min_height: 0.08, l2_min_height: 0.02 }
    }
}

/// Hysteresis band used to prevent tier flapping.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FaceLodHysteresis {
    /// Fractional band the projected height must move before the tier changes.
    pub band: f64,
}

impl Default for FaceLodHysteresis {
    fn default() -> Self {
        Self { band: 0.08 }
    }
}

/// Select the face LOD for the current frame.
pub fn select_face_lod(
    screen_height: f64,
    thresholds: &FaceLodThresholds,
    hysteresis: &FaceLodHysteresis,
    previous: FaceLod,
) -> FaceLod {
    let h = screen_height.max(0.0);
    let band = hysteresis.band.max(0.0);
    let drop = |min: f64| h + band * min < min;

    match previous {
        FaceLod::L0 => {
            if drop(thresholds.l0_min_height) {
                if h >= thresholds.l1_min_height {
                    FaceLod::L1
                } else if h >= thresholds.l2_min_height {
                    FaceLod::L2
                } else {
                    FaceLod::L3
                }
            } else {
                FaceLod::L0
            }
        }
        FaceLod::L1 => {
            if h >= thresholds.l0_min_height {
                FaceLod::L0
            } else if drop(thresholds.l1_min_height) {
                if h >= thresholds.l2_min_height {
                    FaceLod::L2
                } else {
                    FaceLod::L3
                }
            } else {
                FaceLod::L1
            }
        }
        FaceLod::L2 => {
            if h >= thresholds.l1_min_height {
                FaceLod::L1
            } else if h >= thresholds.l0_min_height {
                FaceLod::L0
            } else if drop(thresholds.l2_min_height) {
                FaceLod::L3
            } else {
                FaceLod::L2
            }
        }
        FaceLod::L3 => {
            if h >= thresholds.l2_min_height {
                FaceLod::L2
            } else {
                FaceLod::L3
            }
        }
    }
}

/// The channels a tier keeps.
fn lod_keeps(lod: FaceLod, name: &str) -> bool {
    match lod {
        FaceLod::L0 => true,
        FaceLod::L1 => matches!(
            name,
            "jaw_open"
                | "mouth_close"
                | "mouth_open"
                | "mouth_wide"
                | "mouth_round"
                | "lip_upper"
                | "lip_lower"
                | "lip_corner_l"
                | "lip_corner_r"
                | "lip_press"
                | "eyelid_upper_l"
                | "eyelid_upper_r"
                | "eye_blink_l"
                | "eye_blink_r"
                | "eye_squint_l"
                | "eye_squint_r"
                | "eye_wide_l"
                | "eye_wide_r"
                | "gaze_x"
                | "gaze_y"
                | "convergence"
        ),
        FaceLod::L2 => matches!(
            name,
            "eyelid_upper_l"
                | "eyelid_upper_r"
                | "eye_blink_l"
                | "eye_blink_r"
                | "jaw_open"
                | "mouth_open"
                | "mouth_close"
        ),
        FaceLod::L3 => false,
    }
}

/// Apply a face LOD to a weight vector.
///
/// Channels outside the tier's set are zeroed — the published solution only
/// carries the channels the tier evaluates.
pub fn apply_face_lod(weights: &mut ChannelWeights, lod: FaceLod) {
    for (i, (name, _, _)) in CANONICAL_CHANNELS.iter().enumerate() {
        if !lod_keeps(lod, name) {
            let id = anim_project::schema::face_rig::FaceChannelId::from_u8(i as u8);
            weights.set(id, 0.0);
        }
    }
}

/// The result of a cel lookup.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CelSelection {
    /// The cel that was selected.
    pub cel: CelRef,
    /// The key that matched (the nearest key when a fallback was used).
    pub key: FaceKey,
    /// Whether the nearest-fallback path was used.
    pub fallback: bool,
}

/// Select the face cel for a key.
///
/// A missing key is an error — the strict export path is blocked until the
/// key exists. The nearest-fallback path must be explicitly allowed and is
/// reported through [`CelSelection::fallback`].
pub fn select_face_cel(
    key: &FaceKey,
    library: &FaceCelLibrary,
) -> FaceResult<CelSelection> {
    if let Some(cel) = library.get(key) {
        return Ok(CelSelection { cel: cel.clone(), key: *key, fallback: false });
    }
    Err(FaceError::MissingCelKey { key: *key })
}

/// Select the face cel, allowing an explicit nearest fallback.
pub fn select_face_cel_with_fallback(
    key: &FaceKey,
    library: &FaceCelLibrary,
    allow_fallback: bool,
) -> FaceResult<CelSelection> {
    match select_face_cel(key, library) {
        Ok(sel) => Ok(sel),
        Err(e) => {
            if !allow_fallback {
                return Err(e);
            }
            // The nearest key is the next one in the ordered library.
            let nearest = library
                .entries
                .range(key..)
                .next()
                .or_else(|| library.entries.iter().next_back());
            match nearest {
                Some((k, cel)) => {
                    Ok(CelSelection { cel: cel.clone(), key: *k, fallback: true })
                }
                None => Err(e),
            }
        }
    }
}

/// Build the cel key of a solved face.
pub fn build_cel_key(
    weights: &ChannelWeights,
    viseme: Option<VisemeId>,
    camera_side: u8,
    blink_amount: f64,
) -> FaceKey {
    // The expression bucket is the strongest expression channel.
    let mut expression = 0_u8;
    let mut expression_value = 0.0_f64;
    for (i, (name, _, _)) in CANONICAL_CHANNELS.iter().enumerate() {
        if !name.starts_with("expression_") {
            continue;
        }
        let value =
            weights.get(anim_project::schema::face_rig::FaceChannelId::from_u8(i as u8));
        if value > expression_value {
            expression_value = value;
            expression = i as u8 - 40; // the expression zone starts at 40
        }
    }
    let intensity =
        (weights.values.iter().copied().fold(0.0_f64, f64::max) * 4.0).round() as u8;
    let lid = (blink_amount * 4.0).round() as u8;
    let jaw = (weights.get(
        channel_id("jaw_open")
            .unwrap_or(anim_project::schema::face_rig::FaceChannelId::from_u8(0)),
    ) * 4.0)
        .round() as u8;
    FaceKey { expression, intensity, viseme, camera_side, lid, jaw, effects: 0 }
}

/// The diagnostics of a face solve (spec §41 Data structures).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FaceDiagnostics {
    /// The channels that were clamped or blocked.
    pub clamped_channels: Vec<anim_project::schema::face_rig::FaceChannelId>,
    /// The acting lanes that contributed.
    pub lanes_applied: Vec<anim_project::schema::face_timeline::ActingLaneId>,
    /// Whether a reactive lane was bounded.
    pub reactive_bounded: bool,
    /// The head-look request emitted for WP12.
    pub head_look: Option<HeadLookRequest>,
    /// Whether the nearest cel fallback was used.
    pub cel_fallback: bool,
    /// Human-readable warnings.
    pub warnings: Vec<String>,
}

/// The published face solution (spec §41 Data structures).
///
/// The solution is immutable: the renderer consumes it and never mutates it.
#[derive(Debug, Clone, PartialEq)]
pub struct FaceSolution {
    pub tick: FramePos,
    pub weights: ChannelWeights,
    pub blink: BlinkState,
    pub gaze: GazeState,
    pub viseme: Option<VisemeId>,
    pub lod: FaceLod,
    pub override_key: Option<FaceKey>,
    /// The cel key the solver BUILT from the solved weights, whether or not it
    /// resolved against the cel library. `override_key` reports the resolution;
    /// this reports the WANT. The strict-export gate (spec §41,
    /// `anim_export::face_gate`) refuses an unresolved L0 key, and that
    /// predicate is `solved_key` absent from the library — not reconstructible
    /// from `override_key: None` without recomputing the buckets.
    pub solved_key: FaceKey,
    pub diagnostics: FaceDiagnostics,
}

impl FaceSolution {
    /// Whether the solution carries only finite values.
    pub fn is_finite(&self) -> bool {
        self.weights.is_finite()
            && self.blink.active.as_ref().map(|b| b.amplitude.is_finite()).unwrap_or(true)
    }

    /// The value of a channel.
    pub fn channel(&self, id: anim_project::schema::face_rig::FaceChannelId) -> f64 {
        self.weights.get(id)
    }
}

/// The checkpointed face solver state.
///
/// The blink epoch and draw count are the only stream positions; the gaze
/// state is derived from absolute data and is republished every tick.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FaceSolverState {
    /// The checkpointed blink state.
    pub blink: BlinkState,
    /// The published gaze state.
    pub gaze: GazeState,
    /// The face LOD selected on the previous tick.
    pub lod: FaceLod,
}

// `FACE_SOLUTION_OVERRIDE_VERSION` used to alias the (equally unread)
// `FACE_OVERRIDE_VERSION` from anim_project: two names for a version no record
// carries and no code compares. Both removed in WP22 Tier 3 (ADR-0023) - the
// solver publishes the override set it resolved, and that set is the contract.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lod_selection_is_stable() {
        let t = FaceLodThresholds::default();
        let h = FaceLodHysteresis::default();
        for height in [0.001_f64, 0.03, 0.1, 0.3, 0.9] {
            let mut prev = FaceLod::L0;
            for _ in 0..50 {
                let a = select_face_lod(height, &t, &h, prev);
                let b = select_face_lod(height, &t, &h, prev);
                assert_eq!(a, b);
                prev = a;
            }
        }
    }

    #[test]
    fn a_large_face_is_l0_and_a_tiny_face_is_l3() {
        let t = FaceLodThresholds::default();
        let h = FaceLodHysteresis::default();
        assert_eq!(select_face_lod(0.9, &t, &h, FaceLod::L0), FaceLod::L0);
        assert_eq!(select_face_lod(0.001, &t, &h, FaceLod::L0), FaceLod::L3);
    }

    #[test]
    fn the_lod_culls_the_channels_it_does_not_evaluate() {
        let mut weights = ChannelWeights::canonical();
        for i in 0..CHANNEL_COUNT {
            weights
                .set(anim_project::schema::face_rig::FaceChannelId::from_u8(i as u8), 1.0);
        }
        apply_face_lod(&mut weights, FaceLod::L3);
        assert!(weights.values.iter().all(|v| v.abs() < 1e-12));

        let mut weights = ChannelWeights::canonical();
        for i in 0..CHANNEL_COUNT {
            weights
                .set(anim_project::schema::face_rig::FaceChannelId::from_u8(i as u8), 1.0);
        }
        apply_face_lod(&mut weights, FaceLod::L2);
        assert!(weights.get(channel_id("jaw_open").unwrap()) > 0.0);
        assert!(weights.get(channel_id("expression_smile").unwrap()).abs() < 1e-12);
    }

    #[test]
    fn a_missing_cel_key_is_an_error() {
        let library = FaceCelLibrary::new();
        assert!(select_face_cel(&FaceKey::simple(0, 0, 0), &library).is_err());
    }

    #[test]
    fn an_exact_cel_key_is_found() {
        let mut library = FaceCelLibrary::new();
        let key = FaceKey::simple(1, 2, 0);
        library.insert(key, CelRef("closeup_smile".into()));
        let sel = select_face_cel(&key, &library).unwrap();
        assert!(!sel.fallback);
        assert_eq!(sel.cel, CelRef("closeup_smile".into()));
    }

    #[test]
    fn the_fallback_must_be_explicitly_allowed() {
        let mut library = FaceCelLibrary::new();
        library.insert(FaceKey::simple(9, 9, 9), CelRef("fallback".into()));
        let key = FaceKey::simple(0, 0, 0);
        assert!(select_face_cel(&key, &library).is_err());
        let sel = select_face_cel_with_fallback(&key, &library, true).unwrap();
        assert!(sel.fallback);
        assert_eq!(sel.cel, CelRef("fallback".into()));
    }

    #[test]
    fn the_cel_key_buckets_follow_the_weights() {
        let mut weights = ChannelWeights::canonical();
        weights.set(channel_id("expression_smile").unwrap(), 0.8);
        weights.set(channel_id("jaw_open").unwrap(), 0.5);
        let key = build_cel_key(&weights, Some(VisemeId::from_u8(1)), 1, 0.25);
        assert_eq!(key.expression, 0);
        assert!(key.intensity <= 4);
        assert_eq!(key.camera_side, 1);
        assert_eq!(key.viseme, Some(VisemeId::from_u8(1)));
    }
}
