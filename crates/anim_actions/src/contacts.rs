//! Contact lock generation (spec §42).
//!
//! A contact lock pins a bone to the ground (or to a target) for the
//! duration of the contact phase. The lock NEVER exceeds the configured
//! correction magnitude — the cap is applied by the bounded correction.

use crate::types::{ActionPhase, ActionPhaseLeg, ContactLock, CorrectionKind};
use anim_core::FramePos;

/// The contact proposals of one action.
///
/// The contacts are derived from the current FK positions: a contact pins a
/// bone where it actually is, which is what makes the following pose
/// stable.
pub fn contact_locks(
    bones: &[String],
    positions: &std::collections::BTreeMap<String, [f64; 2]>,
    phases: &[ActionPhase],
    leg: ActionPhaseLeg,
    weight: f64,
) -> Vec<ContactLock> {
    let phase = match phases.iter().find(|p| p.leg == leg) {
        Some(p) => p,
        None => return Vec::new(),
    };
    let _ = phase;
    bones
        .iter()
        .map(|bone| {
            let position = positions.get(bone).copied().unwrap_or([0.0, 0.0]);
            ContactLock { bone: bone.clone(), position, weight, leg }
        })
        .collect()
}

/// The contact phase of a mechanic, if it has one.
pub fn contact_phase(phases: &[ActionPhase]) -> Option<&ActionPhase> {
    phases.iter().find(|p| p.leg == ActionPhaseLeg::Contact)
}

/// The bones a correction kind may move.
pub fn bones_for(
    bones: &std::collections::BTreeMap<CorrectionKind, Vec<String>>,
    kind: CorrectionKind,
) -> &[String] {
    bones.get(&kind).map(Vec::as_slice).unwrap_or(&[])
}

/// The frame a contact ends at.
pub fn contact_end(phase: &ActionPhase) -> FramePos {
    phase.end
}
