//! The built-in mechanic catalogue (spec §42).
//!
//! The catalogue is split by module the way the spec's file list is:
//! locomotion, vertical, lateral, turn, combat and reactive. Every kind
//! gets a template with phases, parameters, required bones and layers, a
//! correction mask and a root-motion profile.

pub mod combat;
pub mod lateral;
pub mod locomotion;
pub mod reactive;
pub mod turn;
pub mod vertical;

use crate::template::MechanicTemplate;
use crate::types::MechanicKind;

/// Every built-in template, in catalogue order.
pub fn all_templates() -> Vec<MechanicTemplate> {
    let mut templates = Vec::new();
    templates.extend(locomotion::templates());
    templates.extend(vertical::templates());
    templates.extend(lateral::templates());
    templates.extend(turn::templates());
    templates.extend(combat::templates());
    templates.extend(reactive::templates());
    debug_assert_eq!(
        templates.len(),
        MechanicKind::ALL.len(),
        "every mechanic kind needs exactly one built-in template"
    );
    templates
}
