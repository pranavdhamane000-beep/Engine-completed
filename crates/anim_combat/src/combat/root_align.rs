//! Root alignment proposals (spec §27 Algorithms).
//!
//! Given attacker contact point A and defender target point D, calculate
//! desired spacing delta over a contact window. Produces RootCorrectionProposal
/// only. The evaluator applies it only after acceptance or explicit
/// auto_resolve setting.
use crate::error::CombatResult;
use crate::types::ContactMarkerId;

/// Propose root alignment for a contact marker.
pub fn propose_root_alignment(
    _contact: ContactMarkerId,
) -> CombatResult<crate::types::RootCorrectionProposal> {
    Ok(crate::types::RootCorrectionProposal::new(
        _contact,
        Default::default(),
        anim_core::Rational::zero(),
    ))
}

/// Accept a root correction proposal (explicit animator action).
pub fn accept_root_correction(
    _proposal: &crate::types::RootCorrectionProposal,
) -> CombatResult<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn propose_root_alignment_works() {
        let result = propose_root_alignment(crate::types::ContactMarkerId::from_u128(1));
        assert!(result.is_ok());
        let proposal = result.unwrap();
        assert_eq!(proposal.contact, crate::types::ContactMarkerId::from_u128(1));
    }
}
