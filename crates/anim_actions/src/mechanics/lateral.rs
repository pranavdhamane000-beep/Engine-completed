//! Lateral mechanics: dodge, dash (spec §42).

use crate::library::TemplateBuilder;
use crate::template::MechanicTemplate;
use crate::types::{
    ActionPhaseLeg, BlendMode, ClipRole, CorrectionKind, MechanicKind, ParamSpec,
};

/// The lateral templates.
pub fn templates() -> Vec<MechanicTemplate> {
    vec![dodge(), dash()]
}

/// The dodge template.
pub fn dodge() -> MechanicTemplate {
    TemplateBuilder::new(MechanicKind::Dodge)
        .duration(24)
        .param(ParamSpec::float(
            crate::library::param_id("distance"),
            "distance",
            1.4,
            Some(0.1),
            Some(4.0),
            Some(0.05),
        ))
        .param(ParamSpec::float(
            crate::library::param_id("lean"),
            "lean",
            0.15,
            Some(0.0),
            Some(0.6),
            None,
        ))
        .phase(ActionPhaseLeg::Setup, 1, 8)
        .phase(ActionPhaseLeg::Anticipation, 1, 8)
        .phase(ActionPhaseLeg::Strike, 3, 8)
        .phase(ActionPhaseLeg::Recovery, 3, 8)
        .bone("root")
        .bone("pelvis")
        .bone("spine")
        .layer(0, ClipRole::Base, "dodge_base", None, BlendMode::Replace, true)
        .layer(1, ClipRole::UpperBody, "dodge_arms", Some("lean"), BlendMode::Add, false)
        .correction(CorrectionKind::Balance, &["pelvis"])
        .correction(CorrectionKind::AccelerationLean, &["spine"])
        .cap(0.2)
        .root(ActionPhaseLeg::Setup, 0.0, 0.0)
        .root(ActionPhaseLeg::Anticipation, 0.0, 0.0)
        .root(ActionPhaseLeg::Strike, 0.0, 0.0)
        .root(ActionPhaseLeg::Recovery, 0.0, 0.0)
        .channel("spine.rotation")
        .channel("pelvis.height")
        .build()
}

/// The dash template.
pub fn dash() -> MechanicTemplate {
    TemplateBuilder::new(MechanicKind::Dash)
        .duration(16)
        .param(ParamSpec::float(
            crate::library::param_id("distance"),
            "distance",
            2.6,
            Some(0.1),
            Some(6.0),
            Some(0.05),
        ))
        .param(ParamSpec::float(
            crate::library::param_id("lean"),
            "lean",
            0.22,
            Some(0.0),
            Some(0.6),
            None,
        ))
        .phase(ActionPhaseLeg::Setup, 1, 4)
        .phase(ActionPhaseLeg::Strike, 3, 8)
        .phase(ActionPhaseLeg::Recovery, 3, 8)
        .bone("root")
        .bone("spine")
        .layer(0, ClipRole::Base, "dash_base", None, BlendMode::Replace, true)
        .layer(1, ClipRole::UpperBody, "dash_arms", Some("lean"), BlendMode::Add, false)
        .correction(CorrectionKind::AccelerationLean, &["spine"])
        .cap(0.24)
        .root(ActionPhaseLeg::Setup, 0.0, 0.0)
        .root(ActionPhaseLeg::Strike, 5.2, 0.0)
        .root(ActionPhaseLeg::Recovery, 1.0, -12.0)
        .channel("spine.rotation")
        .build()
}
