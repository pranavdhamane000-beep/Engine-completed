//! IK and contact override generation (spec §42).
//!
//! "Each mechanic declares which body parts may receive overrides. Create
//! targets with authored weight curves and validity ranges. Contact locks
//! must not exceed configured correction magnitude."

use crate::corrections::{self, BoundedCorrection};
use crate::template::MechanicTemplate;
use crate::types::{
    ActionPhase, ContactLock, CorrectionKind, DiagnosticCode, DiagnosticSeverity,
    IkOverride, MechanicDiagnostic, ResolvedParams,
};
use anim_core::FramePos;
use std::collections::BTreeMap;

/// The override plan of one bake.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OverridePlan {
    /// The IK override proposals.
    pub ik_overrides: Vec<IkOverride>,
    /// The contact lock proposals.
    pub contact_locks: Vec<ContactLock>,
    /// The bounded corrections that were applied.
    pub corrections: Vec<BoundedCorrection>,
    /// The diagnostics (clamped corrections).
    pub diagnostics: Vec<MechanicDiagnostic>,
}

/// Generate the overrides, contacts and bounded corrections.
///
/// The correction cap is the SMALLER of the template's cap and the context's
/// global cap. Every over-cap request is clamped AND reported.
pub fn generate(
    template: &MechanicTemplate,
    resolved: &ResolvedParams,
    phases: &[ActionPhase],
    positions: &BTreeMap<String, [f64; 2]>,
    global_cap: f64,
) -> OverridePlan {
    let mut plan = OverridePlan::default();
    let cap = template.corrections.cap.min(global_cap);

    for kind in &template.corrections.kinds {
        let bones = template.corrections.bones_for(*kind);
        if bones.is_empty() {
            continue;
        }
        // The phase the correction applies to: the leg the kind belongs to.
        let phase = match phase_for_kind(*kind, phases) {
            Some(p) => p,
            None => continue,
        };
        for bone in bones {
            let current = positions.get(bone).copied().unwrap_or([0.0, 0.0]);
            let target = target_for(*kind, current, template, resolved);
            let correction = corrections::bounded(*kind, target, current, cap);
            if correction.clamped {
                plan.diagnostics.push(corrections::clamped_diagnostic(
                    *kind,
                    magnitude(correction.delta),
                    cap,
                ));
            }
            let applied =
                [current[0] + correction.applied[0], current[1] + correction.applied[1]];
            plan.ik_overrides.push(IkOverride {
                bone: bone.clone(),
                target: applied,
                weight: 1.0,
                valid_from: phase.start,
                valid_to: phase.end,
            });
            plan.corrections.push(correction);
        }
    }

    // The contact locks: the feet of a contact phase are pinned where they
    // are — the lock may not exceed the correction magnitude, so the lock
    // position is the CURRENT position, never a displaced one.
    for kind in [CorrectionKind::FootPlant, CorrectionKind::Balance] {
        if !template.corrections.allows(kind) {
            continue;
        }
        let bones = template.corrections.bones_for(kind);
        if bones.is_empty() {
            continue;
        }
        let leg = if kind == CorrectionKind::FootPlant {
            crate::types::ActionPhaseLeg::Contact
        } else {
            crate::types::ActionPhaseLeg::Recovery
        };
        let phase = match phases.iter().find(|p| p.leg == leg) {
            Some(p) => p,
            None => continue,
        };
        for bone in bones {
            let position = positions.get(bone).copied().unwrap_or([0.0, 0.0]);
            plan.contact_locks.push(ContactLock {
                bone: bone.clone(),
                position,
                weight: 1.0,
                leg,
            });
            let _ = phase;
        }
    }

    plan
}

/// The phase a correction kind applies to.
fn phase_for_kind(kind: CorrectionKind, phases: &[ActionPhase]) -> Option<&ActionPhase> {
    let leg = match kind {
        CorrectionKind::FootPlant => crate::types::ActionPhaseLeg::Contact,
        CorrectionKind::PelvisHeight => crate::types::ActionPhaseLeg::Settle,
        CorrectionKind::AccelerationLean => crate::types::ActionPhaseLeg::Strike,
        CorrectionKind::WeaponReach => crate::types::ActionPhaseLeg::Strike,
        CorrectionKind::Balance => crate::types::ActionPhaseLeg::Recovery,
    };
    phases.iter().find(|p| p.leg == leg)
}

/// The target of a correction kind.
fn target_for(
    kind: CorrectionKind,
    current: [f64; 2],
    template: &MechanicTemplate,
    resolved: &ResolvedParams,
) -> [f64; 2] {
    match kind {
        CorrectionKind::FootPlant => current,
        CorrectionKind::PelvisHeight => {
            let height = param_value(template, resolved, "pelvis_height");
            [current[0], current[1] + height]
        }
        CorrectionKind::AccelerationLean => {
            let lean = param_value(template, resolved, "lean");
            [current[0] + lean, current[1]]
        }
        CorrectionKind::WeaponReach => {
            let reach = param_value(template, resolved, "reach");
            [current[0] + reach, current[1]]
        }
        CorrectionKind::Balance => {
            let balance = param_value(template, resolved, "balance");
            [current[0] + balance, current[1]]
        }
    }
}

/// A named parameter's resolved value (0 when the template has no such
/// parameter).
fn param_value(template: &MechanicTemplate, resolved: &ResolvedParams, name: &str) -> f64 {
    template.param_by_name(name).and_then(|spec| resolved.float(spec.id)).unwrap_or(0.0)
}

/// The magnitude of a vector.
fn magnitude(value: [f64; 2]) -> f64 {
    (value[0] * value[0] + value[1] * value[1]).sqrt()
}

/// The weight of an override at a frame (a triangular envelope over the
/// phase: 0 at the edges, 1 at the midpoint).
pub fn weight_at(phase: &ActionPhase, frame: i64) -> f64 {
    let frames = phase.frames();
    if frames <= 0 {
        return 0.0;
    }
    let midpoint = phase.start.frame() + frames / 2;
    let distance = (frame - midpoint).abs() as f64;
    let half = (frames as f64) / 2.0;
    if half <= 0.0 {
        return 1.0;
    }
    (1.0 - distance / half).clamp(0.0, 1.0)
}

/// A diagnostic for a missing bone.
pub fn missing_bone(bone: &str) -> MechanicDiagnostic {
    MechanicDiagnostic::simple(
        DiagnosticCode::MissingBone,
        DiagnosticSeverity::Error,
        format!("missing bone: {bone}"),
    )
}

/// The frame of a phase boundary.
pub fn boundary(phase: &ActionPhase) -> FramePos {
    phase.start
}
