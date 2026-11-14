//! Face rig construction and zone/mirror mapping (spec §41,
//! `crates/anim_character/src/face/rig.rs`).
//!
//! The rig maps the dense canonical channel list onto authored data. Zone
//! membership and mirror pairs are explicit project data — the solver never
//! guesses them.

use crate::face::channels::{channel_id, channel_zone, CANONICAL_CHANNELS, CHANNEL_COUNT};
use crate::face::error::{FaceError, FaceResult};
use anim_project::schema::face_rig::{
    FaceChannel, FaceChannelId, FaceRig, FaceRigId, FaceZone, FACE_RIG_VERSION,
};

/// Build the canonical face rig from the dense channel list.
///
/// The rig is dense and canonically ordered: the id of the channel at index
/// `i` is `i`.
pub fn canonical_rig() -> FaceRig {
    let mut channels: Vec<FaceChannel> = Vec::with_capacity(CHANNEL_COUNT);
    for (i, (name, zone, mirror)) in CANONICAL_CHANNELS.iter().enumerate() {
        channels.push(FaceChannel {
            id: FaceChannelId::from_u8(i as u8),
            name: (*name).to_string(),
            zone: *zone,
            mirror: mirror.and_then(channel_id),
        });
    }

    let mut mirrors: Vec<(FaceChannelId, FaceChannelId)> = Vec::new();
    for channel in &channels {
        if let Some(m) = channel.mirror {
            if channel.id.0 < m.0 {
                mirrors.push((channel.id, m));
            }
        }
    }

    // The zone list is the deduplicated, canonically ordered zone set.
    let mut zones: Vec<FaceZone> = Vec::new();
    for (_, zone, _) in CANONICAL_CHANNELS.iter() {
        if !zones.contains(zone) {
            zones.push(*zone);
        }
    }

    FaceRig {
        id: FaceRigId::from_u64(1),
        version: FACE_RIG_VERSION,
        channels,
        zones,
        mirrors,
    }
}

/// Validate a rig for the solver.
///
/// A missing rig, an invalid channel index or a non-canonical row order
/// aborts the load (spec §41 Error handling).
pub fn validate_rig(rig: &FaceRig) -> FaceResult<()> {
    if rig.version != FACE_RIG_VERSION {
        return Err(FaceError::UnsupportedVersion {
            found: rig.version,
            supported: FACE_RIG_VERSION,
        });
    }
    for (i, channel) in rig.channels.iter().enumerate() {
        if channel.id.index() != i {
            return Err(FaceError::NonCanonicalOrder { index: i });
        }
    }
    Ok(())
}

/// The zone a channel belongs to.
pub fn zone_of(rig: &FaceRig, id: FaceChannelId) -> Option<FaceZone> {
    rig.channel(id).map(|c| c.zone)
}

/// The mirror partner of a channel.
pub fn mirror_of(rig: &FaceRig, id: FaceChannelId) -> Option<FaceChannelId> {
    rig.channel(id).and_then(|c| c.mirror)
}

/// The asymmetry of a weight vector: the largest absolute difference across
/// any mirrored pair.
pub fn asymmetry(rig: &FaceRig, weights: &crate::face::channels::ChannelWeights) -> f64 {
    rig.mirrors
        .iter()
        .map(|(a, b)| (weights.get(*a) - weights.get(*b)).abs())
        .fold(0.0_f64, f64::max)
}

/// The asymmetry of one mirrored pair.
pub fn pair_asymmetry(
    rig: &FaceRig,
    weights: &crate::face::channels::ChannelWeights,
    channel: FaceChannelId,
) -> Option<f64> {
    let mirror = mirror_of(rig, channel)?;
    Some((weights.get(channel) - weights.get(mirror)).abs())
}

/// Clamp the asymmetry of every mirrored pair to a cap.
///
/// When a pair exceeds the cap the channel with the larger absolute value
/// is pulled back toward its partner, so the pair converges on the mean.
pub fn clamp_asymmetry(
    rig: &FaceRig,
    weights: &mut crate::face::channels::ChannelWeights,
    cap: f64,
) -> Vec<FaceChannelId> {
    let cap = cap.clamp(0.0, 1.0);
    let mut adjusted = Vec::new();
    for (a, b) in rig.mirrors.clone() {
        let va = weights.get(a);
        let vb = weights.get(b);
        let diff = va - vb;
        if diff.abs() <= cap {
            continue;
        }
        let mean = (va + vb) * 0.5;
        let sign = if diff > 0.0 { 1.0 } else { -1.0 };
        let (na, nb) = (mean + sign * cap * 0.5, mean - sign * cap * 0.5);
        weights.set(a, na);
        weights.set(b, nb);
        adjusted.push(a);
        adjusted.push(b);
    }
    adjusted
}

/// The zone of a canonical channel (helper for authored presets).
pub fn canonical_zone(id: FaceChannelId) -> Option<FaceZone> {
    channel_zone(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::face::channels::ChannelWeights;

    #[test]
    fn the_canonical_rig_is_dense_and_valid() {
        let rig = canonical_rig();
        assert!(validate_rig(&rig).is_ok());
        assert_eq!(rig.channels.len(), CHANNEL_COUNT);
        for (i, channel) in rig.channels.iter().enumerate() {
            assert_eq!(channel.id.index(), i);
        }
    }

    #[test]
    fn the_canonical_rig_declares_its_mirror_pairs() {
        let rig = canonical_rig();
        assert!(!rig.mirrors.is_empty());
        for (a, b) in &rig.mirrors {
            assert!(rig.channel(*a).is_some());
            assert!(rig.channel(*b).is_some());
            assert!(a.0 < b.0, "mirror pairs are stored once, in order");
        }
    }

    #[test]
    fn a_hole_in_the_channel_list_is_rejected() {
        // Removing a row without renumbering breaks canonical order.
        let mut broken = canonical_rig();
        broken.channels.remove(3);
        assert!(matches!(
            validate_rig(&broken),
            Err(FaceError::NonCanonicalOrder { index: 3 })
        ));
    }

    #[test]
    fn asymmetry_clamps_toward_the_mean() {
        let rig = canonical_rig();
        let mut w = ChannelWeights::canonical();
        let l = channel_id("lip_corner_l").unwrap();
        let r = channel_id("lip_corner_r").unwrap();
        w.set(l, 1.0);
        w.set(r, 0.0);
        assert!((asymmetry(&rig, &w) - 1.0).abs() < 1e-12);
        let adjusted = clamp_asymmetry(&rig, &mut w, 0.2);
        assert!(!adjusted.is_empty());
        assert!(asymmetry(&rig, &w) <= 0.2 + 1e-12);
    }

    #[test]
    fn asymmetry_within_cap_is_untouched() {
        let rig = canonical_rig();
        let mut w = ChannelWeights::canonical();
        let l = channel_id("lip_corner_l").unwrap();
        let r = channel_id("lip_corner_r").unwrap();
        w.set(l, 0.6);
        w.set(r, 0.5);
        assert!(clamp_asymmetry(&rig, &mut w, 0.2).is_empty());
        assert_eq!(w.get(l), 0.6);
    }
}
