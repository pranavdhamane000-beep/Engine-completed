//! Vertical mechanics: jump, fall, light landing, heavy landing (spec §42).

use crate::library::TemplateBuilder;
use crate::template::MechanicTemplate;
use crate::types::{
    ActionPhaseLeg, BlendMode, ClipRole, CorrectionKind, MechanicKind, ParamSpec,
};

/// The vertical templates.
pub fn templates() -> Vec<MechanicTemplate> {
    vec![jump(), fall(), light_landing(), heavy_landing()]
}

/// The jump template.
pub fn jump() -> MechanicTemplate {
    TemplateBuilder::new(MechanicKind::Jump)
        .duration(28)
        .param(ParamSpec::float(
            crate::library::param_id("height"),
            "height",
            1.2,
            Some(0.1),
            Some(4.0),
            Some(0.05),
        ))
        .phase(ActionPhaseLeg::Setup, 1, 8)
        .phase(ActionPhaseLeg::Anticipation, 2, 8)
        .phase(ActionPhaseLeg::Strike, 2, 8)
        .phase(ActionPhaseLeg::Settle, 3, 8)
        .bone("root")
        .bone("pelvis")
        .bone("leg_l")
        .bone("leg_r")
        .layer(0, ClipRole::Base, "jump_base", None, BlendMode::Replace, true)
        .layer(1, ClipRole::LowerBody, "jump_legs", Some("height"), BlendMode::Add, false)
        .correction(CorrectionKind::PelvisHeight, &["pelvis"])
        .correction(CorrectionKind::FootPlant, &["foot_l", "foot_r"])
        .cap(0.3)
        .root(ActionPhaseLeg::Setup, 0.0, 0.0)
        .root(ActionPhaseLeg::Anticipation, 0.0, 0.0)
        .root(ActionPhaseLeg::Strike, 0.0, 0.0)
        .root(ActionPhaseLeg::Settle, 0.0, 0.0)
        .channel("pelvis.height")
        .channel("leg_l.rotation")
        .channel("leg_r.rotation")
        .build()
}

/// The fall template.
pub fn fall() -> MechanicTemplate {
    TemplateBuilder::new(MechanicKind::Fall)
        .duration(20)
        .param(ParamSpec::float(
            crate::library::param_id("fall_speed"),
            "fall_speed",
            2.0,
            Some(0.1),
            Some(12.0),
            Some(0.05),
        ))
        .phase(ActionPhaseLeg::Setup, 1, 4)
        .phase(ActionPhaseLeg::Strike, 1, 2)
        .phase(ActionPhaseLeg::Settle, 1, 4)
        .bone("root")
        .bone("spine")
        .layer(0, ClipRole::Base, "fall_base", None, BlendMode::Replace, true)
        .layer(
            1,
            ClipRole::UpperBody,
            "fall_arms",
            Some("fall_speed"),
            BlendMode::Add,
            false,
        )
        .correction(CorrectionKind::Balance, &["spine"])
        .cap(0.2)
        .root(ActionPhaseLeg::Setup, 0.0, -1.0)
        .root(ActionPhaseLeg::Strike, 0.0, -2.0)
        .root(ActionPhaseLeg::Settle, 0.0, 0.0)
        .channel("spine.rotation")
        .build()
}

/// The light-landing template.
pub fn light_landing() -> MechanicTemplate {
    TemplateBuilder::new(MechanicKind::LightLanding)
        .duration(14)
        .param(ParamSpec::float(
            crate::library::param_id("impact"),
            "impact",
            0.35,
            Some(0.0),
            Some(1.0),
            Some(0.05),
        ))
        .phase(ActionPhaseLeg::Setup, 1, 4)
        .phase(ActionPhaseLeg::Contact, 1, 2)
        .phase(ActionPhaseLeg::Settle, 1, 4)
        .bone("root")
        .bone("pelvis")
        .bone("foot_l")
        .bone("foot_r")
        .layer(0, ClipRole::Base, "land_light_base", None, BlendMode::Replace, true)
        .layer(
            1,
            ClipRole::LowerBody,
            "land_light_legs",
            Some("impact"),
            BlendMode::Add,
            false,
        )
        .correction(CorrectionKind::FootPlant, &["foot_l", "foot_r"])
        .correction(CorrectionKind::PelvisHeight, &["pelvis"])
        .cap(0.12)
        .root(ActionPhaseLeg::Setup, 0.0, 0.0)
        .root(ActionPhaseLeg::Contact, 0.0, 0.0)
        .root(ActionPhaseLeg::Settle, 0.0, 0.0)
        .channel("pelvis.height")
        .build()
}

/// The heavy-landing template.
pub fn heavy_landing() -> MechanicTemplate {
    TemplateBuilder::new(MechanicKind::HeavyLanding)
        .duration(26)
        .param(ParamSpec::float(
            crate::library::param_id("impact"),
            "impact",
            0.9,
            Some(0.0),
            Some(1.0),
            Some(0.05),
        ))
        .phase(ActionPhaseLeg::Setup, 1, 8)
        .phase(ActionPhaseLeg::Anticipation, 1, 8)
        .phase(ActionPhaseLeg::Contact, 3, 8)
        .phase(ActionPhaseLeg::Settle, 3, 8)
        .bone("root")
        .bone("pelvis")
        .bone("spine")
        .bone("foot_l")
        .bone("foot_r")
        .layer(0, ClipRole::Base, "land_heavy_base", None, BlendMode::Replace, true)
        .layer(
            1,
            ClipRole::LowerBody,
            "land_heavy_legs",
            Some("impact"),
            BlendMode::Add,
            false,
        )
        .correction(CorrectionKind::FootPlant, &["foot_l", "foot_r"])
        .correction(CorrectionKind::PelvisHeight, &["pelvis"])
        .cap(0.22)
        .root(ActionPhaseLeg::Setup, 0.0, 0.0)
        .root(ActionPhaseLeg::Anticipation, 0.0, 0.0)
        .root(ActionPhaseLeg::Contact, 0.0, 0.0)
        .root(ActionPhaseLeg::Settle, 0.0, 0.0)
        .channel("pelvis.height")
        .channel("spine.rotation")
        .build()
}
