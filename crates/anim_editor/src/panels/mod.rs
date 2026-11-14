//! The editor panels (spec §42).

pub mod mechanic_browser;
pub mod mechanic_inspector;

pub use mechanic_browser::{MechanicBrowser, MechanicBrowserEntry};
pub use mechanic_inspector::{MechanicInspector, ParameterRow};
