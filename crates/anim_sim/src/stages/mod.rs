//! The simulation stages (spec §42).
//!
//! The action phase stage resolves which leg of an already baked action is
//! active at a tick. It never re-bakes.

pub mod action_phase;
pub use action_phase::ActionPhaseStage;

pub mod character;
pub mod combat;
