//! Authored scene components (spec §29, WP14).
//!
//! The component TYPES are saved project data, so they live in
//! `anim_project::schema` (see `anim_project/src/schema/secondary.rs` and
//! `anim_project/src/schema/vfx.rs`). This module is the SCENE view of them:
//! the re-exports plus the scene-level resolution helpers the simulation
//! and the renderer use.

pub mod secondary;
pub mod vfx;

pub use secondary::{
    ChainParams, ColliderId, ColliderShape, FollowDriverComponent, SecondaryChainComponent,
    WarmupSpec,
};
pub use vfx::{
    EmitterId, EmitterSpec, PostEffectId, PostEffectKind, PostEffectRequest,
    StylizedEffectId, StylizedEffectKind, StylizedEffectRequest, MAX_ENABLED_POST_EFFECTS,
};
