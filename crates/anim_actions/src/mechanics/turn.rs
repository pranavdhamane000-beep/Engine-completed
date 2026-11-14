//! The turn mechanic (spec §42).

use crate::library::TemplateBuilder;
use crate::template::MechanicTemplate;
use crate::types::{
    ActionPhaseLeg, BlendMode, ClipRole, CorrectionKind, MechanicKind, ParamSpec,
};

/// The turn templates.
pub fn templates() -> Vec<MechanicTemplate> {
    vec![turn()]
}

/// The turn template.
pub fn turn() -> MechanicTemplate {
    TemplateBuilder::new(MechanicKind::Turn)
        .duration(20)
        .param(ParamSpec::float(
            crate::library::param_id("angle"),
            "angle",
            0.6,
            Some(-1.0),
            Some(1.0),
            Some(0.01),
        ))
        .param(ParamSpec::float(
            crate::library::param_id("lean"),
            "lean",
            0.08,
            Some(0.0),
            Some(0.4),
            None,
        ))
        .phase(ActionPhaseLeg::Setup, 1, 4)
        .phase(ActionPhaseLeg::Strike, 3, 8)
        .phase(ActionPhaseLeg::Settle, 3, 8)
        .bone("root")
        .bone("pelvis")
        .layer(0, ClipRole::Base, "turn_base", None, BlendMode::Replace, true)
        .layer(1, ClipRole::LowerBody, "turn_legs", Some("angle"), BlendMode::Add, false)
        .correction(CorrectionKind::Balance, &["pelvis"])
        .correction(CorrectionKind::FootPlant, &["foot_l", "foot_r"])
        .cap(0.1)
        .root(ActionPhaseLeg::Setup, 0.0, 0.0)
        .root(ActionPhaseLeg::Strike, 0.0, 0.0)
        .root(ActionPhaseLeg::Settle, 0.0, 0.0)
        .channel("pelvis.height")
        .channel("root.rotation")
        .build()
}
