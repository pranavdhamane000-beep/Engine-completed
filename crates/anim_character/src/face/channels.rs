//! Dense canonical face-channel list and channel weights (spec §41,
//! `crates/anim_character/src/face/channels.rs`).
//!
//! The channel list is DENSE: the id of a channel IS its index in the rig's
//! channel vector. A rig with a hole in the list is invalid and aborts the
//! load (spec §41 Error handling).
//!
//! Every channel value is normalized to [0,1].

use anim_project::schema::face_rig::{FaceChannelId, FaceZone};

/// The canonical dense channel list (spec §41 Implementation sequence).
///
/// Each entry is `(name, zone, mirror partner name)`. The mirror partner is
/// resolved by name when the rig is built, so the list stays readable and
/// the ids stay dense.
pub const CANONICAL_CHANNELS: [(&str, FaceZone, Option<&str>); 47] = [
    // Jaw
    ("jaw_open", FaceZone::Jaw, None),
    ("jaw_forward", FaceZone::Jaw, None),
    // Mouth
    ("mouth_close", FaceZone::Mouth, None),
    ("mouth_open", FaceZone::Mouth, None),
    ("mouth_wide", FaceZone::Mouth, None),
    ("mouth_round", FaceZone::Mouth, None),
    // Lips
    ("lip_upper", FaceZone::Lips, None),
    ("lip_lower", FaceZone::Lips, None),
    ("lip_corner_l", FaceZone::Lips, Some("lip_corner_r")),
    ("lip_corner_r", FaceZone::Lips, Some("lip_corner_l")),
    ("lip_press", FaceZone::Lips, None),
    // Cheeks
    ("cheek_blow_l", FaceZone::Cheeks, Some("cheek_blow_r")),
    ("cheek_blow_r", FaceZone::Cheeks, Some("cheek_blow_l")),
    ("cheek_squint_l", FaceZone::Cheeks, Some("cheek_squint_r")),
    ("cheek_squint_r", FaceZone::Cheeks, Some("cheek_squint_l")),
    // Tongue
    ("tongue_up", FaceZone::Tongue, None),
    ("tongue_forward", FaceZone::Tongue, None),
    ("tongue_side", FaceZone::Tongue, None),
    // Brows
    ("brow_inner_l", FaceZone::Brows, Some("brow_inner_r")),
    ("brow_inner_r", FaceZone::Brows, Some("brow_inner_l")),
    ("brow_outer_l", FaceZone::Brows, Some("brow_outer_r")),
    ("brow_outer_r", FaceZone::Brows, Some("brow_outer_l")),
    ("brow_raise", FaceZone::Brows, None),
    // Eyelids
    ("eyelid_upper_l", FaceZone::Eyelids, Some("eyelid_upper_r")),
    ("eyelid_upper_r", FaceZone::Eyelids, Some("eyelid_upper_l")),
    ("eyelid_lower_l", FaceZone::Eyelids, Some("eyelid_lower_r")),
    ("eyelid_lower_r", FaceZone::Eyelids, Some("eyelid_lower_l")),
    // Eyes
    ("eye_blink_l", FaceZone::Eyes, Some("eye_blink_r")),
    ("eye_blink_r", FaceZone::Eyes, Some("eye_blink_l")),
    ("eye_squint_l", FaceZone::Eyes, Some("eye_squint_r")),
    ("eye_squint_r", FaceZone::Eyes, Some("eye_squint_l")),
    ("eye_wide_l", FaceZone::Eyes, Some("eye_wide_r")),
    ("eye_wide_r", FaceZone::Eyes, Some("eye_wide_l")),
    // Gaze
    ("gaze_x", FaceZone::Gaze, None),
    ("gaze_y", FaceZone::Gaze, None),
    ("convergence", FaceZone::Gaze, None),
    // Nostrils
    ("nostril_flare", FaceZone::Nostrils, None),
    // Nasolabial
    ("nasolabial_l", FaceZone::Nasolabial, Some("nasolabial_r")),
    ("nasolabial_r", FaceZone::Nasolabial, Some("nasolabial_l")),
    // Chin
    ("chin_raise", FaceZone::Chin, None),
    // Expression
    ("expression_smile", FaceZone::Expression, None),
    ("expression_frown", FaceZone::Expression, None),
    ("expression_surprise", FaceZone::Expression, None),
    ("expression_disgust", FaceZone::Expression, None),
    ("expression_fear", FaceZone::Expression, None),
    ("expression_anger", FaceZone::Expression, None),
    ("expression_neutral", FaceZone::Expression, None),
];

/// Number of channels in the canonical list.
pub const CHANNEL_COUNT: usize = CANONICAL_CHANNELS.len();

/// The channel id of a canonical channel name.
pub fn channel_id(name: &str) -> Option<FaceChannelId> {
    CANONICAL_CHANNELS
        .iter()
        .position(|(n, _, _)| *n == name)
        .map(|i| FaceChannelId::from_u8(i as u8))
}

/// The canonical name of a channel id.
pub fn channel_name(id: FaceChannelId) -> Option<&'static str> {
    CANONICAL_CHANNELS.get(id.index()).map(|(n, _, _)| *n)
}

/// The zone of a canonical channel.
pub fn channel_zone(id: FaceChannelId) -> Option<FaceZone> {
    CANONICAL_CHANNELS.get(id.index()).map(|(_, z, _)| *z)
}

/// The mirror partner of a canonical channel.
pub fn mirror_channel(id: FaceChannelId) -> Option<FaceChannelId> {
    let (_, _, mirror) = CANONICAL_CHANNELS.get(id.index())?;
    let name = (*mirror)?;
    channel_id(name)
}

/// The dense weight vector of a face (spec §41 Data structures).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChannelWeights {
    pub values: Vec<f64>,
}

impl ChannelWeights {
    /// A zeroed weight vector for a rig with `count` channels.
    pub fn new(count: usize) -> Self {
        Self { values: vec![0.0; count] }
    }

    /// A zeroed weight vector for the canonical rig.
    pub fn canonical() -> Self {
        Self::new(CHANNEL_COUNT)
    }

    /// Number of channels.
    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// The value of a channel (0.0 when the channel is out of range).
    pub fn get(&self, id: FaceChannelId) -> f64 {
        self.values.get(id.index()).copied().unwrap_or(0.0)
    }

    /// Set the value of a channel.
    pub fn set(&mut self, id: FaceChannelId, value: f64) {
        if let Some(slot) = self.values.get_mut(id.index()) {
            *slot = value;
        }
    }

    /// Add to the value of a channel.
    pub fn add(&mut self, id: FaceChannelId, delta: f64) {
        if let Some(slot) = self.values.get_mut(id.index()) {
            *slot += delta;
        }
    }

    /// Clamp every channel into [0,1]; returns the ids that were clamped.
    pub fn clamp_all(&mut self) -> Vec<FaceChannelId> {
        let mut clamped = Vec::new();
        for (i, v) in self.values.iter_mut().enumerate() {
            let c = v.clamp(0.0, 1.0);
            if c != *v {
                clamped.push(FaceChannelId::from_u8(i as u8));
            }
            *v = c;
        }
        clamped
    }

    /// Whether every value is inside [0,1].
    pub fn is_normalized(&self) -> bool {
        self.values.iter().all(|v| v.is_finite() && (0.0..=1.0).contains(v))
    }

    /// Whether every value is finite.
    pub fn is_finite(&self) -> bool {
        self.values.iter().all(|v| v.is_finite())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_canonical_list_is_dense_and_unique() {
        let mut names = std::collections::BTreeSet::new();
        for (i, (name, _, _)) in CANONICAL_CHANNELS.iter().enumerate() {
            assert!(names.insert(*name), "duplicate channel {name}");
            assert_eq!(channel_id(name), Some(FaceChannelId::from_u8(i as u8)));
        }
        assert_eq!(names.len(), CHANNEL_COUNT);
    }

    #[test]
    fn every_mirror_pair_is_symmetric() {
        for (i, (_, _, mirror)) in CANONICAL_CHANNELS.iter().enumerate() {
            let Some(name) = mirror else { continue };
            let a = FaceChannelId::from_u8(i as u8);
            let b = channel_id(name).expect("mirror target exists");
            assert_eq!(mirror_channel(a), Some(b));
            assert_eq!(mirror_channel(b), Some(a));
        }
    }

    #[test]
    fn zones_are_resolvable() {
        assert_eq!(channel_zone(FaceChannelId::from_u8(0)), Some(FaceZone::Jaw));
        assert_eq!(channel_zone(FaceChannelId::from_u8(18)), Some(FaceZone::Brows));
    }

    #[test]
    fn weights_clamp_and_report() {
        let mut w = ChannelWeights::canonical();
        w.set(FaceChannelId::from_u8(0), 1.5);
        w.set(FaceChannelId::from_u8(1), -0.5);
        let clamped = w.clamp_all();
        assert_eq!(clamped.len(), 2);
        assert!(w.is_normalized());
    }

    #[test]
    fn weights_report_non_finite_values() {
        let mut w = ChannelWeights::canonical();
        w.set(FaceChannelId::from_u8(0), f64::NAN);
        assert!(!w.is_finite());
        assert!(!w.is_normalized());
    }
}
