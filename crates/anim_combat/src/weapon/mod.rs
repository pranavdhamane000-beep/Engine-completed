//! Weapon sub-modules (spec §27 Data structures).
//!
//! Weapon entities, anchors, grips, attachment state, action state machines
//! and deterministic trail generation.

pub mod actions;
pub mod anchor;
pub mod attachment;
pub mod grip;
pub mod trail;

pub use crate::types::{
    AttachState, Capsule2, GripDefinition, TrailDrawPacket, TrailPoint, TrailSpec, Weapon,
    WeaponAction, WeaponAnchor, WeaponTrack,
};
pub use actions::{step_weapon_state, step_weapon_state_recorded, WeaponStepState};
pub use anchor::validate_anchor;
pub use attachment::resolve_attachment;
pub use grip::{grip_blend_offset, validate_grip};
pub use trail::sample_trail;
