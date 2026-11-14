//! Locomotion mechanics: walk, run, sprint start, sprint stop (spec §42).

use crate::library::TemplateBuilder;
use crate::template::MechanicTemplate;
use crate::types::{ActionPhaseLeg, BlendMode, ClipRole, CorrectionKind};

/// The locomotion templates.
pub fn templates() -> Vec<MechanicTemplate> {
    vec![walk(), run(), sprint_start(), sprint_stop()]
}

/// The walk template.
pub fn walk() -> MechanicTemplate {
    TemplateBuilder::new(crate::types::MechanicKind::Walk)
        .duration(32)
        .param(crate::types::ParamSpec::float(
            crate::library::param_id("speed"),
            "speed",
            1.2,
            Some(0.1),
            Some(4.0),
            Some(0.05),
        ))
        .param(crate::types::ParamSpec::float(
            crate::library::param_id("stride"),
            "stride",
            0.5,
            Some(0.1),
            Some(1.5),
            None,
        ))
        .param(crate::types::ParamSpec::float(
            crate::library::param_id("pelvis_height"),
            "pelvis_height",
            0.0,
            Some(-0.5),
            Some(0.5),
            None,
        ))
        .phase(ActionPhaseLeg::Setup, 1, 4)
        .phase(ActionPhaseLeg::Contact, 1, 4)
        .phase(ActionPhaseLeg::Settle, 1, 2)
        .bone("root")
        .bone("spine")
        .layer(0, ClipRole::Base, "walk_base", None, BlendMode::Replace, true)
        .layer(
            1,
            ClipRole::LowerBody,
            "walk_footsteps",
            Some("speed"),
            BlendMode::Add,
            false,
        )
        .correction(CorrectionKind::FootPlant, &["foot_l", "foot_r"])
        .correction(CorrectionKind::PelvisHeight, &["pelvis"])
        .cap(0.08)
        .root(ActionPhaseLeg::Setup, 0.0, 0.0)
        .root(ActionPhaseLeg::Contact, 1.2, 0.0)
        .root(ActionPhaseLeg::Settle, 1.2, 0.0)
        .channel("spine.rotation")
        .channel("pelvis.height")
        .build()
}

/// The run template.
pub fn run() -> MechanicTemplate {
    TemplateBuilder::new(crate::types::MechanicKind::Run)
        .duration(24)
        .param(crate::types::ParamSpec::float(
            crate::library::param_id("speed"),
            "speed",
            3.4,
            Some(0.1),
            Some(8.0),
            Some(0.05),
        ))
        .param(crate::types::ParamSpec::float(
            crate::library::param_id("lean"),
            "lean",
            0.12,
            Some(0.0),
            Some(0.6),
            None,
        ))
        .phase(ActionPhaseLeg::Setup, 1, 8)
        .phase(ActionPhaseLeg::Contact, 3, 8)
        .phase(ActionPhaseLeg::Settle, 1, 2)
        .bone("root")
        .bone("spine")
        .bone("leg_l")
        .bone("leg_r")
        .layer(0, ClipRole::Base, "run_base", None, BlendMode::Replace, true)
        .layer(
            1,
            ClipRole::LowerBody,
            "run_footsteps",
            Some("speed"),
            BlendMode::Add,
            false,
        )
        .correction(CorrectionKind::FootPlant, &["foot_l", "foot_r"])
        .correction(CorrectionKind::AccelerationLean, &["spine"])
        .cap(0.12)
        .root(ActionPhaseLeg::Setup, 0.0, 6.0)
        .root(ActionPhaseLeg::Contact, 3.4, 0.0)
        .root(ActionPhaseLeg::Settle, 3.4, 0.0)
        .channel("spine.rotation")
        .channel("leg_l.rotation")
        .channel("leg_r.rotation")
        .build()
}

/// The sprint-start template.
pub fn sprint_start() -> MechanicTemplate {
    TemplateBuilder::new(crate::types::MechanicKind::SprintStart)
        .duration(18)
        .param(crate::types::ParamSpec::float(
            crate::library::param_id("speed"),
            "speed",
            4.2,
            Some(0.1),
            Some(9.0),
            Some(0.05),
        ))
        .param(crate::types::ParamSpec::float(
            crate::library::param_id("lean"),
            "lean",
            0.2,
            Some(0.0),
            Some(0.6),
            None,
        ))
        .phase(ActionPhaseLeg::Setup, 1, 8)
        .phase(ActionPhaseLeg::Strike, 3, 8)
        .phase(ActionPhaseLeg::Settle, 1, 2)
        .bone("root")
        .bone("spine")
        .layer(0, ClipRole::Base, "sprint_start_base", None, BlendMode::Replace, true)
        .layer(
            1,
            ClipRole::LowerBody,
            "run_footsteps",
            Some("speed"),
            BlendMode::Add,
            false,
        )
        .correction(CorrectionKind::AccelerationLean, &["spine"])
        .correction(CorrectionKind::FootPlant, &["foot_l", "foot_r"])
        .cap(0.16)
        .root(ActionPhaseLeg::Setup, 0.0, 12.0)
        .root(ActionPhaseLeg::Strike, 4.2, 0.0)
        .root(ActionPhaseLeg::Settle, 4.2, 0.0)
        .channel("spine.rotation")
        .build()
}

/// The sprint-stop template.
pub fn sprint_stop() -> MechanicTemplate {
    TemplateBuilder::new(crate::types::MechanicKind::SprintStop)
        .duration(22)
        .param(crate::types::ParamSpec::float(
            crate::library::param_id("speed"),
            "speed",
            4.2,
            Some(0.1),
            Some(9.0),
            Some(0.05),
        ))
        .param(crate::types::ParamSpec::float(
            crate::library::param_id("lean"),
            "lean",
            0.18,
            Some(0.0),
            Some(0.6),
            None,
        ))
        .phase(ActionPhaseLeg::Setup, 1, 8)
        .phase(ActionPhaseLeg::Strike, 3, 8)
        .phase(ActionPhaseLeg::Recovery, 1, 2)
        .bone("root")
        .bone("spine")
        .layer(0, ClipRole::Base, "sprint_stop_base", None, BlendMode::Replace, true)
        .layer(
            1,
            ClipRole::LowerBody,
            "run_footsteps",
            Some("speed"),
            BlendMode::Add,
            false,
        )
        .correction(CorrectionKind::AccelerationLean, &["spine"])
        .correction(CorrectionKind::FootPlant, &["foot_l", "foot_r"])
        .cap(0.16)
        .root(ActionPhaseLeg::Setup, 4.2, 0.0)
        .root(ActionPhaseLeg::Strike, 2.4, -18.0)
        .root(ActionPhaseLeg::Recovery, 0.6, 0.0)
        .channel("spine.rotation")
        .build()
}
