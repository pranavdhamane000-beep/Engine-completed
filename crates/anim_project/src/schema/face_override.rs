//! Face cel override schema (spec §41,
//! `crates/anim_project/src/schema/face_override.rs`).
//!
//! Close-up cel replacements are looked up by an ordered key. The library is
//! a BTreeMap so lookups are deterministic and ordered.

use crate::schema::dialogue::VisemeId;
use anim_core::FramePos;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

// FACE OVERRIDE SCHEMA VERSION (WP22 Tier 3, ADR-0023): a
// `FACE_OVERRIDE_VERSION = 1` constant used to live here. It was re-exported by
// `schema/mod.rs` and `anim_project::lib`, aliased again by
// `anim_character::face::FACE_SOLUTION_OVERRIDE_VERSION`, and read by NO code:
// no `FaceCelOverride` field carries it, no migration compares it, so nothing
// could tell a v1 override document from a future v2. Both the constant and its
// alias are removed; `tests/version_discipline.rs` now rejects a version field
// without a consumer. Adding real versioning means storing it IN the override
// record and checking it on load - a document-format change with digest
// consequences, so it is a versioned feature rather than a cleanup.

/// Identifier of a face cel override.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct OverrideId(pub u64);

impl OverrideId {
    pub const fn from_u64(v: u64) -> Self {
        Self(v)
    }
}

/// Reference to a cel asset.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CelRef(pub String);

/// Which deformed face parts an override culls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeformMask(pub u32);

impl DeformMask {
    /// The whole-face deform mask.
    pub const ALL: DeformMask = DeformMask(u32::MAX);

    /// Nothing is culled.
    pub const NONE: DeformMask = DeformMask(0);

    pub fn contains(self, bit: u32) -> bool {
        self.0 & (1 << bit) != 0
    }

    /// Whether any bit is set.
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// The face cel layer a replacement targets.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum FaceCelLayer {
    Brow,
    Eye,
    Mouth,
    Jaw,
    Full,
}

/// How a cel replacement blends with the deformed face.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FaceCelBlend {
    Replace,
    /// The duration of each ramp, measured in project frames. The entry and
    /// exit ramps stay inside the authored range and can overlap on short ranges.
    CrossFade {
        frames: anim_core::Rational,
    },
}

/// The lookup key of a face cel replacement.
///
/// The key includes the expression bucket, the intensity bucket, the viseme
/// state, the camera side, the lid bucket, the jaw bucket and optional
/// effect flags.
///
/// It serializes as a canonical STRING so it can be used as a JSON map key
/// (the cel library is a BTreeMap keyed by face key).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FaceKey {
    /// Expression bucket.
    pub expression: u8,
    /// Intensity bucket.
    pub intensity: u8,
    /// Viseme state.
    pub viseme: Option<VisemeId>,
    /// Camera side (0 = left, 1 = right).
    pub camera_side: u8,
    /// Lid bucket.
    pub lid: u8,
    /// Jaw bucket.
    pub jaw: u8,
    /// Optional effect flags.
    pub effects: u32,
}

impl FaceKey {
    /// A key with no viseme and no effects.
    pub fn simple(expression: u8, intensity: u8, camera_side: u8) -> Self {
        Self {
            expression,
            intensity,
            viseme: None,
            camera_side,
            lid: 0,
            jaw: 0,
            effects: 0,
        }
    }

    /// The canonical string form of the key (used as the JSON map key).
    ///
    /// The form is `expression:intensity:viseme:camera_side:lid:jaw:effects`
    /// with `255` standing for "no viseme".
    pub fn to_key_string(&self) -> String {
        let viseme = self.viseme.map(|v| v.0 as u16).unwrap_or(NO_VISEME);
        format!(
            "{}:{}:{}:{}:{}:{}:{}",
            self.expression,
            self.intensity,
            viseme,
            self.camera_side,
            self.lid,
            self.jaw,
            self.effects
        )
    }

    /// Parse the canonical key string.
    pub fn from_key_string(text: &str) -> Result<Self, String> {
        let parts: Vec<&str> = text.split(':').collect();
        if parts.len() != 7 {
            return Err(format!("face key '{text}' must have 7 fields"));
        }
        let parse = |s: &str, what: &str| -> Result<u64, String> {
            s.parse::<u64>()
                .map_err(|_| format!("face key field {what} is not a number: {s}"))
        };
        let viseme = parse(parts[2], "viseme")?;
        let viseme = if viseme == NO_VISEME as u64 {
            None
        } else if viseme <= u8::MAX as u64 {
            Some(VisemeId::from_u8(viseme as u8))
        } else {
            return Err(format!("face key viseme out of range: {viseme}"));
        };
        Ok(Self {
            expression: parse(parts[0], "expression")? as u8,
            intensity: parse(parts[1], "intensity")? as u8,
            viseme,
            camera_side: parse(parts[3], "camera_side")? as u8,
            lid: parse(parts[4], "lid")? as u8,
            jaw: parse(parts[5], "jaw")? as u8,
            effects: parse(parts[6], "effects")? as u32,
        })
    }
}

impl Serialize for FaceKey {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_key_string())
    }
}

impl<'de> Deserialize<'de> for FaceKey {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        FaceKey::from_key_string(&text).map_err(serde::de::Error::custom)
    }
}

/// The placeholder used for "no viseme" in the canonical key string.
const NO_VISEME: u16 = 255;

/// A face cel override record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FaceCelOverride {
    pub id: OverrideId,
    pub range: (FramePos, FramePos),
    pub key: FaceKey,
    pub cel: CelRef,
    pub layer: FaceCelLayer,
    pub blend: FaceCelBlend,
    pub cull_mask: DeformMask,
    pub priority: i16,
}

impl FaceCelOverride {
    /// Whether the override covers this exact position, including both ends.
    pub fn covers(&self, at: FramePos) -> bool {
        self.range.0 <= at && at <= self.range.1
    }

    /// Validate the saved range and any per-edge fade duration.
    pub fn validate_timing(&self) -> Result<(), &'static str> {
        let (start, end) = self.range;
        for at in [start, end] {
            let subframe = at.subframe();
            if subframe.num() < 0 || subframe.num() >= subframe.den() {
                return Err("range subframes must be in [0, 1)");
            }
        }
        if start > end {
            return Err("range start exceeds end");
        }
        if let FaceCelBlend::CrossFade { frames } = self.blend {
            if frames.num() <= 0 {
                return Err("cross-fade duration must be positive");
            }
            if start == end {
                return Err("cross-fade needs a positive-length range");
            }
        }
        Ok(())
    }
}

/// Library of face cel replacements, ordered by key.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct FaceCelLibrary {
    pub entries: BTreeMap<FaceKey, CelRef>,
}

impl FaceCelLibrary {
    /// An empty library.
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert (or replace) the cel for a key.
    pub fn insert(&mut self, key: FaceKey, cel: CelRef) {
        self.entries.insert(key, cel);
    }

    /// Look up the cel for a key.
    pub fn get(&self, key: &FaceKey) -> Option<&CelRef> {
        self.entries.get(key)
    }

    /// Number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_lookup_is_ordered_and_deterministic() {
        let mut lib = FaceCelLibrary::new();
        lib.insert(FaceKey::simple(1, 2, 0), CelRef("a".into()));
        lib.insert(FaceKey::simple(0, 2, 0), CelRef("b".into()));
        let keys: Vec<&FaceKey> = lib.entries.keys().collect();
        assert!(keys[0] < keys[1]);
        assert_eq!(lib.get(&FaceKey::simple(1, 2, 0)), Some(&CelRef("a".into())));
    }

    #[test]
    fn missing_key_is_absent() {
        let lib = FaceCelLibrary::new();
        assert!(lib.get(&FaceKey::simple(0, 0, 0)).is_none());
    }

    #[test]
    fn deform_mask_bits_are_testable() {
        let m = DeformMask(0b1010);
        assert!(m.contains(1));
        assert!(!m.contains(0));
        assert!(!m.is_empty());
        assert!(DeformMask::NONE.is_empty());
    }

    #[test]
    fn override_range_coverage_is_inclusive() {
        let o = FaceCelOverride {
            id: OverrideId::from_u64(1),
            range: (FramePos::from_f64(0.0), FramePos::from_f64(10.0)),
            key: FaceKey::simple(0, 0, 0),
            cel: CelRef("x".into()),
            layer: FaceCelLayer::Full,
            blend: FaceCelBlend::Replace,
            cull_mask: DeformMask::ALL,
            priority: 0,
        };
        assert!(o.covers(FramePos::from_f64(10.0)));
        assert!(!o.covers(FramePos::from_f64(10.5)));
    }
}
