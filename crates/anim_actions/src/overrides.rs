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
            // A bone missing from the sampled positions has NO authored
            // placement to correct — fabricating [0, 0] and emitting a
            // full-strength override aimed at the world origin was a
            // silent corruption (ADR-0022 T2.a). Report and skip.
            let Some(&current) = positions.get(bone) else {
                plan.diagnostics.push(missing_bone(bone));
                continue;
            };
            let target = target_for(*kind, current, template, resolved);
            let correction = corrections::bounded(*kind, target, current, cap);
            if correction.clamped {
                plan.diagnostics.push(corrections::clamped_diagnostic(
                    *kind,
                    magnitude(correction.delta),
                    cap,
                ));
            }
            // FootPlant targets the CURRENT position BY DESIGN (a contact
            // may not be displaced). That makes the correction itself a
            // no-op at bake time — disclose it instead of pretending it
            // acts (ADR-0022 T2.a).
            if matches!(kind, CorrectionKind::FootPlant) {
                plan.diagnostics.push(MechanicDiagnostic::simple(
                    DiagnosticCode::UnderAuthored,
                    DiagnosticSeverity::Info,
                    "FootPlant resolves against the current pose at bake time \
                     (intended no-op); the pin takes effect only when contact \
                     positions are authored into the clip",
                ));
            }
            let applied =
                [current[0] + correction.applied[0], current[1] + correction.applied[1]];
            plan.ik_overrides.push(IkOverride {
                bone: bone.clone(),
                target: applied,
                // The documented triangular envelope, sampled at the phase
                // midpoint — the previously hardcoded 1.0 ignored
                // weight_at entirely (ADR-0022 T2.a).
                weight: weight_at(phase, phase.start.frame() + phase.frames() / 2),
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
        // A missing leg phase means there is no window to pin in; the
        // lock is skipped. (Previously bound as a bare `let phase` and
        // discarded via `let _ = phase;` — ADR-0022 T2.a.)
        if phases.iter().all(|p| p.leg != leg) {
            continue;
        }
        for bone in bones {
            // No authored position -> no contact to pin (same rule as the
            // corrections loop: never fabricate the origin).
            let Some(&position) = positions.get(bone) else {
                plan.diagnostics.push(missing_bone(bone));
                continue;
            };
            plan.contact_locks.push(ContactLock {
                bone: bone.clone(),
                position,
                weight: 1.0,
                leg,
            });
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
