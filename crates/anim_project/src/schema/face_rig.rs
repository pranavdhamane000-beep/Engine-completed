//! Face rig schema (spec §41, `crates/anim_project/src/schema/face_rig.rs`).
//!
//! The rig is saved project data: the dense channel list, the zone each
//! channel belongs to and the explicit left/right mirror pairs.

use serde::{Deserialize, Serialize};

/// Version of the face rig schema.
pub const FACE_RIG_VERSION: u32 = 1;

/// Identifier of a face rig.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct FaceRigId(pub u64);

impl FaceRigId {
    pub const fn from_u64(v: u64) -> Self {
        Self(v)
    }
}

/// Identifier of a face channel.
///
/// Channels are DENSE: the id is the index into the rig's channel vector, so
/// a rig with a missing channel index is invalid.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct FaceChannelId(pub u8);

impl FaceChannelId {
    pub const fn from_u8(v: u8) -> Self {
        Self(v)
    }

    /// The index into a dense channel vector.
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// Facial zone a channel belongs to.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    Serialize,
    Deserialize,
)]
pub enum FaceZone {
    /// The default only because a zone-less binding must resolve to SOME
    /// entry of the versioned deform table (ADR-0031); Jaw is the anchor the
    /// original part bindings were authored against.
    #[default]
    Jaw,
    Mouth,
    Lips,
    Cheeks,
    Tongue,
    Brows,
    Eyelids,
    Eyes,
    Gaze,
    Nostrils,
    Nasolabial,
    Chin,
    Expression,
}

/// A face channel definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaceChannel {
    pub id: FaceChannelId,
    pub name: String,
    pub zone: FaceZone,
    /// Mirrored channel id, if the channel has a left/right pair.
    pub mirror: Option<FaceChannelId>,
}

/// A face rig: channels, zones and mirror pairs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FaceRig {
    pub id: FaceRigId,
    pub version: u32,
    pub channels: Vec<FaceChannel>,
    pub zones: Vec<FaceZone>,
    /// Explicit mirror pairs.
    pub mirrors: Vec<(FaceChannelId, FaceChannelId)>,
}

impl FaceRig {
    /// Validate the rig.
    ///
    /// Channels must be DENSE and in canonical order (the id of the channel
    /// at index `i` must be `i`). A missing rig, an invalid channel index or a
    /// non-canonical row order aborts load (spec §41 Error handling).
    pub fn validate(&self) -> Result<(), String> {
        if self.version != FACE_RIG_VERSION {
            return Err(format!(
                "unsupported face rig version {} (supported {FACE_RIG_VERSION})",
                self.version
            ));
        }
        for (i, channel) in self.channels.iter().enumerate() {
            if channel.id.0 as usize != i {
                return Err(format!(
                    "face channel {} is not in canonical order at index {i}",
                    channel.id.0
                ));
            }
        }
        for (a, b) in &self.mirrors {
            if self.channel(*a).is_none() {
                return Err(format!("mirror pair references missing channel {a:?}"));
            }
            if self.channel(*b).is_none() {
                return Err(format!("mirror pair references missing channel {b:?}"));
            }
        }
        for channel in &self.channels {
            if let Some(m) = channel.mirror {
                if self.channel(m).is_none() {
                    return Err(format!(
                        "channel {} mirrors missing channel {m:?}",
                        channel.id.0
                    ));
                }
            }
        }
        Ok(())
    }

    /// Look up a channel by id.
    pub fn channel(&self, id: FaceChannelId) -> Option<&FaceChannel> {
        self.channels.get(id.index())
    }

    /// Number of channels in the rig.
    pub fn len(&self) -> usize {
        self.channels.len()
    }

    pub fn is_empty(&self) -> bool {
        self.channels.is_empty()
    }

    /// The mirror partner of a channel, if any.
    pub fn mirror_of(&self, id: FaceChannelId) -> Option<FaceChannelId> {
        self.channel(id).and_then(|c| c.mirror)
    }

    /// The channel id of a named channel.
    pub fn channel_by_name(&self, name: &str) -> Option<FaceChannelId> {
        self.channels.iter().find(|c| c.name == name).map(|c| c.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channel(id: u8, name: &str, zone: FaceZone, mirror: Option<u8>) -> FaceChannel {
        FaceChannel {
            id: FaceChannelId::from_u8(id),
            name: name.into(),
            zone,
            mirror: mirror.map(FaceChannelId::from_u8),
        }
    }

    fn rig() -> FaceRig {
        FaceRig {
            id: FaceRigId::from_u64(1),
            version: FACE_RIG_VERSION,
            channels: vec![
                channel(0, "jaw_open", FaceZone::Jaw, None),
                channel(1, "lip_upper", FaceZone::Lips, None),
            ],
            zones: vec![FaceZone::Jaw, FaceZone::Lips],
            mirrors: Vec::new(),
        }
    }

    #[test]
    fn canonical_rig_validates() {
        assert!(rig().validate().is_ok());
    }

    #[test]
    fn non_canonical_channel_order_is_rejected() {
        let mut r = rig();
        r.channels[1].id = FaceChannelId::from_u8(2);
        assert!(r.validate().is_err());
    }

    #[test]
    fn unsupported_version_is_rejected() {
        let mut r = rig();
        r.version = 99;
        assert!(r.validate().is_err());
    }

    #[test]
    fn mirror_partner_is_resolvable() {
        let mut r = rig();
        r.channels[0].mirror = Some(FaceChannelId::from_u8(1));
        r.mirrors.push((FaceChannelId::from_u8(0), FaceChannelId::from_u8(1)));
        assert!(r.validate().is_ok());
        assert_eq!(r.mirror_of(FaceChannelId::from_u8(0)), Some(FaceChannelId::from_u8(1)));
    }

    #[test]
    fn dangling_mirror_is_rejected() {
        let mut r = rig();
        r.channels[0].mirror = Some(FaceChannelId::from_u8(7));
        assert!(r.validate().is_err());
    }
}
