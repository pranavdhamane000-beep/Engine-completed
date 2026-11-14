//! Combat mechanics: anticipation, attack windup, strike, follow-through,
//! block (spec §42).

use crate::library::TemplateBuilder;
use crate::template::MechanicTemplate;
use crate::types::{
    ActionPhaseLeg, BlendMode, ClipRole, CorrectionKind, MechanicKind, ParamSpec,
};

/// The combat templates.
pub fn templates() -> Vec<MechanicTemplate> {
    vec![anticipation(), attack_windup(), attack_strike(), attack_follow_through(), block()]
}

/// The anticipation template.
pub fn anticipation() -> MechanicTemplate {
    TemplateBuilder::new(MechanicKind::Anticipation)
        .duration(18)
        .param(ParamSpec::float(
            crate::library::param_id("windup"),
            "windup",
            0.5,
            Some(0.0),
            Some(1.0),
            Some(0.05),
        ))
        .phase(ActionPhaseLeg::Anticipation, 3, 4)
        .phase(ActionPhaseLeg::Settle, 1, 4)
        .bone("root")
        .bone("spine")
        .bone("arm_r")
        .layer(0, ClipRole::Base, "anticipation_base", None, BlendMode::Replace, true)
        .layer(
            1,
            ClipRole::Weapon,
            "anticipation_arm",
            Some("windup"),
            BlendMode::Add,
            false,
        )
        .correction(CorrectionKind::Balance, &["spine"])
        .cap(0.1)
        .root(ActionPhaseLeg::Anticipation, 0.0, 0.0)
        .root(ActionPhaseLeg::Settle, 0.0, 0.0)
        .channel("spine.rotation")
        .channel("arm_r.rotation")
        .build()
}

/// The attack-windup template.
pub fn attack_windup() -> MechanicTemplate {
    TemplateBuilder::new(MechanicKind::AttackWindup)
        .duration(22)
        .param(ParamSpec::float(
            crate::library::param_id("windup"),
            "windup",
            0.75,
            Some(0.0),
            Some(1.0),
            Some(0.05),
        ))
        .param(ParamSpec::float(
            crate::library::param_id("reach"),
            "reach",
            0.18,
            Some(0.0),
            Some(0.8),
            None,
        ))
        .phase(ActionPhaseLeg::Anticipation, 1, 8)
        .phase(ActionPhaseLeg::Windup, 3, 8)
        .phase(ActionPhaseLeg::Settle, 1, 2)
        .bone("root")
        .bone("spine")
        .bone("arm_r")
        .layer(0, ClipRole::Base, "attack_windup_base", None, BlendMode::Replace, true)
        .layer(
            1,
            ClipRole::Weapon,
            "attack_windup_arm",
            Some("windup"),
            BlendMode::Add,
            false,
        )
        .correction(CorrectionKind::WeaponReach, &["arm_r"])
        .correction(CorrectionKind::Balance, &["spine"])
        .cap(0.15)
        .root(ActionPhaseLeg::Anticipation, 0.0, 0.0)
        .root(ActionPhaseLeg::Windup, -0.4, 0.0)
        .root(ActionPhaseLeg::Settle, 0.0, 0.0)
        .channel("arm_r.rotation")
        .channel("spine.rotation")
        .build()
}

/// The attack-strike template.
pub fn attack_strike() -> MechanicTemplate {
    TemplateBuilder::new(MechanicKind::AttackStrike)
        .duration(14)
        .param(ParamSpec::float(
            crate::library::param_id("reach"),
            "reach",
            0.45,
            Some(0.0),
            Some(1.2),
            None,
        ))
        .param(ParamSpec::float(
            crate::library::param_id("lean"),
            "lean",
            0.18,
            Some(0.0),
            Some(0.6),
            None,
        ))
        .phase(ActionPhaseLeg::Strike, 3, 4)
        .phase(ActionPhaseLeg::FollowThrough, 1, 4)
        .bone("root")
        .bone("spine")
        .bone("arm_r")
        .layer(0, ClipRole::Base, "attack_strike_base", None, BlendMode::Replace, true)
        .layer(
            1,
            ClipRole::Weapon,
            "attack_strike_arm",
            Some("reach"),
            BlendMode::Add,
            false,
        )
        .correction(CorrectionKind::WeaponReach, &["arm_r"])
        .correction(CorrectionKind::AccelerationLean, &["spine"])
        .cap(0.2)
        .root(ActionPhaseLeg::Strike, 1.8, 0.0)
        .root(ActionPhaseLeg::FollowThrough, 1.8, 0.0)
        .channel("arm_r.rotation")
        .channel("spine.rotation")
        .build()
}

/// The attack-follow-through template.
pub fn attack_follow_through() -> MechanicTemplate {
    TemplateBuilder::new(MechanicKind::AttackFollowThrough)
        .duration(20)
        .param(ParamSpec::float(
            crate::library::param_id("reach"),
            "reach",
            0.3,
            Some(0.0),
            Some(1.0),
            None,
        ))
        .phase(ActionPhaseLeg::FollowThrough, 3, 4)
        .phase(ActionPhaseLeg::Recovery, 1, 4)
        .bone("root")
        .bone("spine")
        .bone("arm_r")
        .layer(0, ClipRole::Base, "attack_follow_base", None, BlendMode::Replace, true)
        .layer(
            1,
            ClipRole::Weapon,
            "attack_follow_arm",
            Some("reach"),
            BlendMode::Add,
            false,
        )
        .correction(CorrectionKind::Balance, &["spine"])
        .cap(0.15)
        .root(ActionPhaseLeg::FollowThrough, 0.6, 0.0)
        .root(ActionPhaseLeg::Recovery, 0.0, 0.0)
        .channel("arm_r.rotation")
        .channel("spine.rotation")
        .build()
}

/// The block template.
pub fn block() -> MechanicTemplate {
    TemplateBuilder::new(MechanicKind::Block)
        .duration(16)
        .param(ParamSpec::float(
            crate::library::param_id("guard"),
            "guard",
            0.4,
            Some(0.0),
            Some(1.0),
            Some(0.05),
        ))
        .phase(ActionPhaseLeg::Anticipation, 1, 4)
        .phase(ActionPhaseLeg::Strike, 3, 8)
        .phase(ActionPhaseLeg::Settle, 3, 8)
        .bone("root")
        .bone("spine")
        .bone("arm_l")
        .bone("arm_r")
        .layer(0, ClipRole::Base, "block_base", None, BlendMode::Replace, true)
        .layer(1, ClipRole::Weapon, "block_arm", Some("guard"), BlendMode::Add, false)
        .correction(CorrectionKind::Balance, &["spine"])
        .correction(CorrectionKind::WeaponReach, &["arm_l"])
        .cap(0.12)
        .root(ActionPhaseLeg::Anticipation, 0.0, 0.0)
        .root(ActionPhaseLeg::Strike, 0.0, 0.0)
        .root(ActionPhaseLeg::Settle, 0.0, 0.0)
        .channel("spine.rotation")
        .channel("arm_l.rotation")
        .build()
}
