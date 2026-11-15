//! Root alignment proposals (spec §27 Algorithms).
//!
//! Given attacker contact point A and defender target point D, calculate
//! desired spacing delta over a contact window. Produces
//! RootCorrectionProposal only. The evaluator applies it only after
//! acceptance or explicit auto_resolve setting.

use crate::error::{CombatError, CombatResult};
use crate::types::{ContactMarker, RootCorrectionProposal};

/// Propose root alignment for a contact marker.
///
/// The delta is the REAL A - D separation vector from the marker's
/// authored points and the window is the marker's authored duration.
/// The pre-fix function took only a contact id and returned a zero
/// delta with a zero window, ignoring everything (ADR-0022 T2.e).
pub fn propose_root_alignment(
    marker: &ContactMarker,
) -> CombatResult<RootCorrectionProposal> {
    let delta = marker.attacker.position - marker.target.position;
    if !delta.x.is_finite() || !delta.y.is_finite() {
        return Err(CombatError::NonFinite {
            context: format!("root alignment delta for contact {}", marker.id),
            value: if delta.x.is_finite() { delta.y } else { delta.x },
        });
    }
    Ok(RootCorrectionProposal::new(marker.id, delta, marker.duration))
}

/// Accept a root correction proposal (explicit animator action).
///
/// Acceptance is a VALIDATION gate here — the state it authorizes
/// belongs to the evaluator loop, which does not exist in this build
/// (documented, ADR-0022 T2.e). A non-finite delta must never be
/// accepted; the pre-fix body was an unconditional Ok(()).
pub fn accept_root_correction(proposal: &RootCorrectionProposal) -> CombatResult<()> {
    if !proposal.delta.x.is_finite()
        || !proposal.delta.y.is_finite()
        || !proposal.window.to_f64().is_finite()
    {
        return Err(CombatError::NonFinite {
            context: format!("root correction for contact {}", proposal.contact),
            value: f64::NAN,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::BoneId;
    use crate::types::{AttackerPoint, ContactMarkerId, TargetPoint, WeaponId};
    use anim_core::{FramePos, Rational};

    fn marker() -> ContactMarker {
        ContactMarker::new(
            ContactMarkerId::from_u128(7),
            FramePos::new(3, Rational::zero()).unwrap(),
            AttackerPoint {
                weapon: WeaponId::from_u128(1),
                bone: BoneId::from_u128(2),
                position: glam::DVec2::new(1.0, 2.0),
            },
            TargetPoint {
                participant: crate::types::ParticipantId::from_u128(3),
                bone: BoneId::from_u128(4),
                position: glam::DVec2::new(4.0, 2.0),
            },
            Rational::new(5, 1).unwrap(),
        )
    }

    #[test]
    fn proposal_uses_the_authored_points() {
        let proposal = propose_root_alignment(&marker()).unwrap();
        assert_eq!(proposal.delta, glam::DVec2::new(-3.0, 0.0));
        assert_eq!(proposal.window, Rational::new(5, 1).unwrap());
        assert_eq!(proposal.contact, ContactMarkerId::from_u128(7));
    }

    #[test]
    fn acceptance_validates_finiteness() {
        let good = propose_root_alignment(&marker()).unwrap();
        accept_root_correction(&good).expect("finite delta is acceptable");
        let bad = RootCorrectionProposal::new(
            ContactMarkerId::from_u128(8),
            glam::DVec2::new(f64::NAN, 0.0),
            Rational::zero(),
        );
        assert!(
            matches!(accept_root_correction(&bad), Err(CombatError::NonFinite { .. })),
            "a NaN delta must never be accepted (the pre-fix gate was unconditional Ok)"
        );
    }
}
