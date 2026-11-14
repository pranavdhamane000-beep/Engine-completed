//! Reactive mechanics: hit, knockback, recovery, balance correction
//! (spec §42).

use crate::library::TemplateBuilder;
use crate::template::MechanicTemplate;
use crate::types::{
    ActionPhaseLeg, BlendMode, ClipRole, CorrectionKind, MechanicKind, ParamSpec,
};

/// The reactive templates.
pub fn templates() -> Vec<MechanicTemplate> {
    vec![hit(), knockback(), recovery(), balance_correction()]
}

/// The hit template.
pub fn hit() -> MechanicTemplate {
    TemplateBuilder::new(MechanicKind::Hit)
        .duration(14)
        .param(ParamSpec::float(
            crate::library::param_id("impact"),
            "impact",
            0.55,
            Some(0.0),
            Some(1.0),
            Some(0.05),
        ))
        .phase(ActionPhaseLeg::Strike, 1, 4)
        .phase(ActionPhaseLeg::FollowThrough, 1, 4)
        .phase(ActionPhaseLeg::Recovery, 1, 2)
        .bone("root")
        .bone("spine")
        .bone("head")
        .layer(0, ClipRole::Base, "hit_base", None, BlendMode::Replace, true)
        .layer(1, ClipRole::UpperBody, "hit_upper", Some("impact"), BlendMode::Add, false)
        .correction(CorrectionKind::Balance, &["spine"])
        .cap(0.18)
        .root(ActionPhaseLeg::Strike, -0.8, 0.0)
        .root(ActionPhaseLeg::FollowThrough, -0.8, 0.0)
        .root(ActionPhaseLeg::Recovery, 0.0, 0.0)
        .channel("spine.rotation")
        .channel("head.rotation")
        .build()
}

/// The knockback template.
pub fn knockback() -> MechanicTemplate {
    TemplateBuilder::new(MechanicKind::Knockback)
        .duration(26)
        .param(ParamSpec::float(
            crate::library::param_id("impulse"),
            "impulse",
            1.2,
            Some(0.0),
            Some(4.0),
            Some(0.05),
        ))
        .phase(ActionPhaseLeg::Strike, 1, 4)
        .phase(ActionPhaseLeg::FollowThrough, 1, 4)
        .phase(ActionPhaseLeg::Recovery, 1, 2)
        .bone("root")
        .bone("pelvis")
        .bone("spine")
        .layer(0, ClipRole::Base, "knockback_base", None, BlendMode::Replace, true)
        .layer(
            1,
            ClipRole::LowerBody,
            "knockback_legs",
            Some("impulse"),
            BlendMode::Add,
            false,
        )
        .correction(CorrectionKind::Balance, &["pelvis"])
        .correction(CorrectionKind::FootPlant, &["foot_l", "foot_r"])
        .cap(0.3)
        .root(ActionPhaseLeg::Strike, -3.2, 0.0)
        .root(ActionPhaseLeg::FollowThrough, -1.2, 0.0)
        .root(ActionPhaseLeg::Recovery, 0.0, 0.0)
        .channel("pelvis.height")
        .channel("spine.rotation")
        .build()
}

/// The recovery template.
pub fn recovery() -> MechanicTemplate {
    TemplateBuilder::new(MechanicKind::Recovery)
        .duration(24)
        .param(ParamSpec::float(
            crate::library::param_id("settle"),
            "settle",
            0.4,
            Some(0.0),
            Some(1.0),
            Some(0.05),
        ))
        .phase(ActionPhaseLeg::Recovery, 3, 4)
        .phase(ActionPhaseLeg::Settle, 1, 4)
        .bone("root")
        .bone("spine")
        .bone("pelvis")
        .layer(0, ClipRole::Base, "recovery_base", None, BlendMode::Replace, true)
        .layer(
            1,
            ClipRole::UpperBody,
            "recovery_upper",
            Some("settle"),
            BlendMode::Add,
            false,
        )
        .correction(CorrectionKind::Balance, &["spine"])
        .correction(CorrectionKind::PelvisHeight, &["pelvis"])
        .cap(0.14)
        .root(ActionPhaseLeg::Recovery, 0.0, 0.0)
        .root(ActionPhaseLeg::Settle, 0.0, 0.0)
        .channel("spine.rotation")
        .channel("pelvis.height")
        .build()
}

/// The balance-correction template.
pub fn balance_correction() -> MechanicTemplate {
    TemplateBuilder::new(MechanicKind::BalanceCorrection)
        .duration(12)
        .param(ParamSpec::float(
            crate::library::param_id("balance"),
            "balance",
            0.25,
            Some(-1.0),
            Some(1.0),
            Some(0.01),
        ))
        .phase(ActionPhaseLeg::Settle, 3, 4)
        .phase(ActionPhaseLeg::Recovery, 1, 4)
        .bone("root")
        .bone("pelvis")
        .layer(0, ClipRole::Base, "balance_base", None, BlendMode::Replace, true)
        .layer(
            1,
            ClipRole::LowerBody,
            "balance_legs",
            Some("balance"),
            BlendMode::Add,
            false,
        )
        .correction(CorrectionKind::Balance, &["pelvis"])
        .correction(CorrectionKind::FootPlant, &["foot_l", "foot_r"])
        .cap(0.1)
        .root(ActionPhaseLeg::Settle, 0.0, 0.0)
        .root(ActionPhaseLeg::Recovery, 0.0, 0.0)
        .channel("pelvis.height")
        .build()
}
