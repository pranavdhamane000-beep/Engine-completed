//! Viseme channel mapping and coarticulation (spec §41,
//! `crates/anim_character/src/face/visemes.rs`).
//!
//! Each viseme maps to mouth, jaw, lip, tongue and cheek channel deltas.
//! Coarticulation uses the neighbouring cue values with fixed weights, so a
//! viseme's neighbours bleed into it smoothly and deterministically.

use crate::face::channels::{channel_id, ChannelWeights};
use crate::face::error::{FaceError, FaceResult};
use anim_core::FramePos;
use anim_project::schema::dialogue::{VisemeCue, VisemeId};

/// The weight of the preceding cue in the coarticulation blend.
pub const COARTICULATION_PREV_WEIGHT: f64 = 0.25;

/// The weight of the following cue in the coarticulation blend.
pub const COARTICULATION_NEXT_WEIGHT: f64 = 0.15;

/// The viseme id of a canonical viseme name.
pub fn viseme_id(name: &str) -> Option<VisemeId> {
    anim_project::import::viseme_by_name(name)
}

/// The channel deltas of a viseme.
///
/// The returned list is in canonical channel order. An unknown viseme has an
/// empty map.
pub fn viseme_channel_map(
    viseme: VisemeId,
) -> Vec<(anim_project::schema::face_rig::FaceChannelId, f64)> {
    let names: &[(&str, f64)] = match viseme.0 {
        0 => &[], // SIL
        1 => &[
            // AH
            ("jaw_open", 0.60),
            ("mouth_open", 0.50),
            ("lip_upper", 0.10),
            ("tongue_up", 0.05),
        ],
        2 => &[
            // EE
            ("jaw_open", 0.15),
            ("mouth_wide", 0.70),
            ("lip_corner_l", 0.45),
            ("lip_corner_r", 0.45),
            ("cheek_squint_l", 0.20),
            ("cheek_squint_r", 0.20),
            ("lip_upper", 0.10),
        ],
        3 => &[
            // IH
            ("jaw_open", 0.25),
            ("mouth_wide", 0.30),
            ("lip_corner_l", 0.20),
            ("lip_corner_r", 0.20),
            ("tongue_up", 0.05),
        ],
        4 => &[
            // OH
            ("jaw_open", 0.45),
            ("mouth_round", 0.65),
            ("lip_upper", 0.15),
            ("lip_press", 0.10),
        ],
        5 => &[
            // OO
            ("jaw_open", 0.12),
            ("mouth_round", 0.85),
            ("lip_upper", 0.30),
            ("lip_press", 0.15),
        ],
        6 => &[
            // W
            ("jaw_open", 0.08),
            ("mouth_round", 0.55),
            ("lip_press", 0.35),
        ],
        7 => &[
            // F
            ("jaw_open", 0.12),
            ("lip_lower", 0.30),
            ("lip_press", 0.20),
            ("mouth_close", 0.10),
        ],
        8 => &[
            // L
            ("jaw_open", 0.30),
            ("tongue_up", 0.70),
            ("tongue_forward", 0.30),
            ("mouth_wide", 0.15),
        ],
        9 => &[
            // R
            ("jaw_open", 0.25),
            ("mouth_round", 0.30),
            ("tongue_forward", 0.40),
            ("tongue_side", 0.15),
        ],
        10 => &[
            // MM
            ("jaw_open", 0.04),
            ("lip_press", 0.45),
            ("mouth_close", 0.15),
        ],
        11 => &[
            // N
            ("jaw_open", 0.10),
            ("tongue_up", 0.30),
            ("mouth_close", 0.05),
        ],
        12 => &[
            // K
            ("jaw_open", 0.35),
            ("tongue_side", 0.30),
            ("mouth_close", 0.10),
        ],
        _ => &[],
    };
    names.iter().filter_map(|(n, v)| channel_id(n).map(|c| (c, *v))).collect()
}

/// Whether a viseme id is inside the canonical viseme set.
pub fn is_known_viseme(viseme: VisemeId) -> bool {
    viseme.0 <= 12
}

/// Apply the viseme contribution of the cues to a weight vector.
///
/// The coarticulation blend uses the cue that covers the tick plus its
/// neighbours with the fixed weights. The dominant viseme is returned.
pub fn viseme_to_channels(
    cues: &[VisemeCue],
    at: FramePos,
    weights: &mut ChannelWeights,
) -> FaceResult<Option<VisemeId>> {
    let t = at.to_f64();
    let active = cues.iter().position(|c| c.start.to_f64() <= t && t < c.end.to_f64());
    let Some(active_index) = active else {
        return Ok(None);
    };
    let current = &cues[active_index];
    if !is_known_viseme(current.viseme) {
        return Err(FaceError::UnknownViseme(current.viseme));
    }

    let mut blend: Vec<(anim_project::schema::face_rig::FaceChannelId, f64)> = Vec::new();
    let mut push =
        |channel: anim_project::schema::face_rig::FaceChannelId, value: f64| match blend
            .iter_mut()
            .find(|(c, _)| *c == channel)
        {
            Some(slot) => slot.1 += value,
            None => blend.push((channel, value)),
        };

    for (channel, value) in viseme_channel_map(current.viseme) {
        push(channel, value * current.strength.clamp(0.0, 1.0));
    }
    if let Some(prev) = active_index.checked_sub(1).and_then(|i| cues.get(i)) {
        for (channel, value) in viseme_channel_map(prev.viseme) {
            push(
                channel,
                value * prev.strength.clamp(0.0, 1.0) * COARTICULATION_PREV_WEIGHT,
            );
        }
    }
    if let Some(next) = cues.get(active_index + 1) {
        for (channel, value) in viseme_channel_map(next.viseme) {
            push(
                channel,
                value * next.strength.clamp(0.0, 1.0) * COARTICULATION_NEXT_WEIGHT,
            );
        }
    }

    blend.sort_by_key(|(c, _)| c.0);
    for (channel, value) in blend {
        weights.add(channel, value);
    }
    Ok(Some(current.viseme))
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_project::schema::dialogue::{CueSource, StableId};

    fn cue(viseme: u8, start: f64, end: f64) -> VisemeCue {
        VisemeCue {
            id: StableId::from_u64(start as u64),
            viseme: VisemeId::from_u8(viseme),
            start: FramePos::from_f64(start),
            end: FramePos::from_f64(end),
            strength: 1.0,
            source: CueSource::Manual,
        }
    }

    #[test]
    fn every_canonical_viseme_has_a_channel_map() {
        for v in 0..=12u8 {
            let map = viseme_channel_map(VisemeId::from_u8(v));
            if v == 0 {
                assert!(map.is_empty(), "SIL has no deltas");
            } else {
                assert!(!map.is_empty(), "viseme {v} has no deltas");
            }
            for (c, value) in map {
                assert!((0.0..=1.0).contains(&value));
                assert!(c.index() < crate::face::channels::CHANNEL_COUNT);
            }
        }
    }

    #[test]
    fn an_unknown_viseme_is_rejected() {
        let cues = vec![cue(99, 0.0, 10.0)];
        let mut weights = ChannelWeights::canonical();
        assert!(viseme_to_channels(&cues, FramePos::from_f64(1.0), &mut weights).is_err());
    }

    #[test]
    fn no_active_cue_leaves_the_weights_untouched() {
        let cues = vec![cue(1, 10.0, 20.0)];
        let mut weights = ChannelWeights::canonical();
        let out = viseme_to_channels(&cues, FramePos::from_f64(0.0), &mut weights).unwrap();
        assert!(out.is_none());
        assert!(weights.values.iter().all(|v| v.abs() < 1e-12));
    }

    #[test]
    fn the_active_viseme_is_reported_and_applied() {
        let cues = vec![cue(1, 0.0, 10.0)];
        let mut weights = ChannelWeights::canonical();
        let out = viseme_to_channels(&cues, FramePos::from_f64(5.0), &mut weights).unwrap();
        assert_eq!(out, Some(VisemeId::from_u8(1)));
        let jaw = channel_id("jaw_open").unwrap();
        assert!(weights.get(jaw) > 0.0);
    }

    #[test]
    fn coarticulation_blends_the_neighbours() {
        // A lone AH cue has no neighbours.
        let solo = vec![cue(1, 0.0, 10.0)];
        let mut a = ChannelWeights::canonical();
        viseme_to_channels(&solo, FramePos::from_f64(5.0), &mut a).unwrap();
        // The same cue surrounded by neighbours picks up their bleed.
        let blended = vec![cue(2, 0.0, 4.0), cue(1, 4.0, 8.0), cue(5, 8.0, 12.0)];
        let mut b = ChannelWeights::canonical();
        viseme_to_channels(&blended, FramePos::from_f64(6.0), &mut b).unwrap();
        let jaw = channel_id("jaw_open").unwrap();
        assert!(b.get(jaw) > a.get(jaw));
    }

    #[test]
    fn cue_strength_scales_the_contribution() {
        let mut strong = cue(1, 0.0, 10.0);
        strong.strength = 1.0;
        let mut weak = cue(1, 0.0, 10.0);
        weak.strength = 0.25;
        let mut w1 = ChannelWeights::canonical();
        let mut w2 = ChannelWeights::canonical();
        viseme_to_channels(&[strong], FramePos::from_f64(5.0), &mut w1).unwrap();
        viseme_to_channels(&[weak], FramePos::from_f64(5.0), &mut w2).unwrap();
        let jaw = channel_id("jaw_open").unwrap();
        assert!((w1.get(jaw) - w2.get(jaw) * 4.0).abs() < 1e-12);
    }
}
