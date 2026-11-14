//! Spring-chain secondary motion (spec §27).
//!
//! Deterministic hair, cloth and accessory follow-through. Spring chains
//! consume resolved character bones and world poses, produce secondary
//! motion offsets without mutating project data.
//!
//! anim_sim/secondary must not depend on anim_vfx, anim_camera or anim_render.

pub mod collision;
pub mod follow;
pub mod integration;
pub mod params;
pub mod stage;
pub mod state;
pub mod topology;
pub mod warmup;

pub use collision::check_self_collision;
pub use follow::compute_follow_through;
pub use integration::integrate_spring_chain;
pub use params::SpringParams;
pub use stage::stage_secondary;
pub use state::SecondaryState;
pub use topology::build_chain_topology;
pub use warmup::warmup_chain;

use anim_core::NodeId;

/// Secondary motion chain identifier.
///
/// The id lives in `anim_core` so the scene component and the command layer
/// can reference a chain without depending on `anim_sim`.
pub use anim_core::ChainId;

/// A spring node in a secondary motion chain.
#[derive(Debug, Clone, PartialEq)]
pub struct SpringNode {
    pub bone: NodeId,
    pub offset: glam::DVec2,
    pub velocity: glam::DVec2,
    pub rest_offset: glam::DVec2,
    pub stiffness: f64,
    pub damping: f64,
    pub mass: f64,
}

impl SpringNode {
    pub fn new(bone: NodeId, stiffness: f64, damping: f64, mass: f64) -> Self {
        Self {
            bone,
            offset: Default::default(),
            velocity: Default::default(),
            rest_offset: Default::default(),
            stiffness,
            damping,
            mass,
        }
    }
}
