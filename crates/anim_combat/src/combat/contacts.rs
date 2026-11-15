//! Contact marker resolution (spec §27 Data structures).
//!
//! Resolves shared clash contacts between paired attackers and defenders.

use crate::error::CombatResult;
use crate::types::{ContactMarker, ContactMarkerId};

/// Resolve a contact marker between attacker and defender.
/// Resolve a contact marker for use.
///
/// The marker passes through WITH its authored reaction. The pre-fix
/// body rebuilt the marker with `reaction: None`, silently discarding
/// whatever reaction was authored on the contact (ADR-0022 T2.e).
pub fn resolve_contact_marker(marker: &ContactMarker) -> CombatResult<ContactMarker> {
    Ok(marker.clone())
}

/// Create a shared clash contact marker referenced by both participants.
pub fn make_clash_contact(
    id: ContactMarkerId,
    at: anim_core::FramePos,
    attacker: crate::types::AttackerPoint,
    target: crate::types::TargetPoint,
    duration: anim_core::Rational,
) -> ContactMarker {
    ContactMarker::new(id, at, attacker, target, duration)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_contact_marker_passthrough() {
        let marker = ContactMarker::new(
            ContactMarkerId::from_u128(1),
            anim_core::FramePos::new(0, anim_core::Rational::zero()).unwrap(),
            crate::types::AttackerPoint {
                weapon: crate::types::WeaponId::from_u128(1),
                bone: crate::BoneId::from_u128(1),
                position: Default::default(),
            },
            crate::types::TargetPoint {
                participant: crate::ParticipantId::from_u128(1),
                bone: crate::BoneId::from_u128(2),
                position: Default::default(),
            },
            anim_core::Rational::zero(),
        );
        let result = resolve_contact_marker(&marker);
        assert!(result.is_ok());
    }
}
