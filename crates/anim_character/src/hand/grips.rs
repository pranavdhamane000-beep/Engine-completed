//! Grip presets and object envelopes (spec §40).
//!
//! Prop grasp proxies are cylinder, sphere, box or plate. A grip preset
//! binds a hand pose, a wrist alignment and an object-fit specification.
//! Fist, pinch, hook, spear, trigger, sword-hilt and two-handed staff
//! presets define curl and occupancy targets.

use crate::hand::error::{HandError, HandResult};
use crate::hand::pose_library::HandPoseId;
use serde::{Deserialize, Serialize};

/// Identifier of a grip preset.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct GripPresetId(pub u64);

impl GripPresetId {
    pub fn from_u64(v: u64) -> Self {
        Self(v)
    }
}

/// Kind of grip (spec §40 Algorithms).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum GripKind {
    Fist,
    Pinch,
    Hook,
    Spear,
    Trigger,
    SwordHilt,
    TwoHandedStaff,
}

/// Shape of a prop grasp proxy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum EnvelopeShape {
    Cylinder = 0,
    Sphere = 1,
    Box = 2,
    Plate = 3,
}

/// The grasp envelope of a prop (the volume the hand wraps around).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GripEnvelope {
    pub shape: EnvelopeShape,
    /// Half-extents of the grasp volume in the handle's local frame.
    pub half_extents: glam::DVec3,
    /// Along-handle extent the contact band may occupy.
    pub band_extent: f64,
    /// Handle radius used for cylindrical and spherical proxies.
    pub handle_radius: f64,
}

impl GripEnvelope {
    pub fn new(
        shape: EnvelopeShape,
        half_extents: glam::DVec3,
        band_extent: f64,
        handle_radius: f64,
    ) -> Self {
        Self { shape, half_extents, band_extent, handle_radius }
    }

    /// A cylindrical handle envelope.
    pub fn cylinder(radius: f64, length: f64) -> Self {
        Self::new(
            EnvelopeShape::Cylinder,
            glam::DVec3::new(radius, radius, length * 0.5),
            length,
            radius,
        )
    }

    /// A spherical grasp envelope.
    pub fn sphere(radius: f64) -> Self {
        Self::new(EnvelopeShape::Sphere, glam::DVec3::splat(radius), radius * 2.0, radius)
    }
}

/// Object-fit specification — how the digits conform to the envelope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ObjectFitSpec {
    /// Which digits participate in the grip.
    pub digits: Vec<crate::hand::limits::Digit>,
    /// Normalized position of the contact band along the handle.
    pub band_center: f64,
    /// Normalized half-width of the contact band.
    pub band_half_width: f64,
    /// Curl applied to participating digits.
    pub curl: f64,
    /// How far the thumb opposes the fingers.
    pub thumb_opposition: f64,
}

impl Default for ObjectFitSpec {
    fn default() -> Self {
        Self {
            digits: vec![
                crate::hand::limits::Digit::Index,
                crate::hand::limits::Digit::Middle,
                crate::hand::limits::Digit::Ring,
                crate::hand::limits::Digit::Pinky,
            ],
            band_center: 0.0,
            band_half_width: 0.35,
            curl: 1.0,
            thumb_opposition: 0.8,
        }
    }
}

/// Plan for the secondary hand on a two-handed grip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SecondaryHandPlan {
    /// Normalized offset of the secondary hand along the handle.
    pub handle_offset: f64,
    /// Whether the secondary hand mirrors the primary.
    pub mirrored: bool,
}

/// A grip preset (spec §40 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GripPreset {
    pub id: GripPresetId,
    pub kind: GripKind,
    pub pose: HandPoseId,
    /// Wrist alignment applied when this grip is active.
    pub wrist_align: glam::DQuat,
    pub object_fit: ObjectFitSpec,
    pub secondary: Option<SecondaryHandPlan>,
}

/// Library of authored grip presets.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct GripLibrary {
    pub presets: std::collections::BTreeMap<GripPresetId, GripPreset>,
}

impl GripLibrary {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, preset: GripPreset) {
        self.presets.insert(preset.id, preset);
    }

    pub fn remove(&mut self, id: GripPresetId) -> Option<GripPreset> {
        self.presets.remove(&id)
    }

    /// Resolve a preset.
    pub fn resolve(&self, id: GripPresetId) -> HandResult<&GripPreset> {
        self.presets.get(&id).ok_or(HandError::GripNotFound(id.0))
    }

    pub fn len(&self) -> usize {
        self.presets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.presets.is_empty()
    }
}

/// The built-in grip presets (spec §40 Algorithms).
pub fn builtin_presets() -> Vec<GripPreset> {
    let mk = |id: u64, kind: GripKind, pose: u64, secondary: Option<SecondaryHandPlan>| {
        GripPreset {
            id: GripPresetId::from_u64(id),
            kind,
            pose: HandPoseId::from_u64(pose),
            wrist_align: glam::DQuat::IDENTITY,
            object_fit: ObjectFitSpec::default(),
            secondary,
        }
    };

    vec![
        mk(1, GripKind::Fist, 2, None),
        mk(2, GripKind::Pinch, 2, None),
        mk(3, GripKind::Hook, 2, None),
        mk(4, GripKind::Spear, 2, None),
        mk(5, GripKind::Trigger, 2, None),
        mk(6, GripKind::SwordHilt, 2, None),
        mk(
            7,
            GripKind::TwoHandedStaff,
            2,
            Some(SecondaryHandPlan { handle_offset: 0.35, mirrored: false }),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_presets_cover_the_spec_kinds() {
        let presets = builtin_presets();
        let kinds: std::collections::BTreeSet<GripKind> =
            presets.iter().map(|p| p.kind).collect();
        assert!(kinds.contains(&GripKind::Fist));
        assert!(kinds.contains(&GripKind::Pinch));
        assert!(kinds.contains(&GripKind::Hook));
        assert!(kinds.contains(&GripKind::Spear));
        assert!(kinds.contains(&GripKind::Trigger));
        assert!(kinds.contains(&GripKind::SwordHilt));
        assert!(kinds.contains(&GripKind::TwoHandedStaff));
    }

    #[test]
    fn staff_grip_declares_a_secondary_hand() {
        let presets = builtin_presets();
        let staff = presets.iter().find(|p| p.kind == GripKind::TwoHandedStaff).unwrap();
        assert!(staff.secondary.is_some());
        assert!(presets
            .iter()
            .filter(|p| p.kind != GripKind::TwoHandedStaff)
            .all(|p| p.secondary.is_none()));
    }

    #[test]
    fn library_resolves_and_rejects_unknown() {
        let mut lib = GripLibrary::new();
        for p in builtin_presets() {
            lib.insert(p);
        }
        assert_eq!(lib.len(), 7);
        assert!(lib.resolve(GripPresetId::from_u64(1)).is_ok());
        assert!(lib.resolve(GripPresetId::from_u64(99)).is_err());
    }

    #[test]
    fn envelope_shapes_are_distinct() {
        let cyl = GripEnvelope::cylinder(0.02, 0.3);
        let sph = GripEnvelope::sphere(0.05);
        assert_eq!(cyl.shape, EnvelopeShape::Cylinder);
        assert_eq!(sph.shape, EnvelopeShape::Sphere);
        assert!(cyl.band_extent > 0.0);
    }
}
