//! The editor panels (spec §42).

pub mod character;
pub mod mechanic_browser;
pub mod mechanic_inspector;

pub use character::{
    active_rig, deformation_command, rig_choices, rig_key_command, weighted_art_choices,
    RigChoice, WeightedArtChoice,
};
pub use mechanic_browser::{MechanicBrowser, MechanicBrowserEntry};
pub use mechanic_inspector::{MechanicInspector, ParameterRow};
