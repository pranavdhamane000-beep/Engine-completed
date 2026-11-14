//! Reaction evaluation (spec §27 Algorithms).
//!
//! Evaluates reaction/recovery states and their IK/contact-lock requests.

use crate::error::CombatResult;
use crate::types::{BoneId, ReactionEvent, ReactionKind, ReactionState};

/// Evaluate reaction for a contact marker.
pub fn evaluate_reaction(
    _contact_id: crate::types::ContactMarkerId,
    _target_bone: BoneId,
) -> CombatResult<ReactionEvent> {
    Ok(ReactionEvent {
        target: _target_bone,
        kind: ReactionKind::Block,
        intensity: 0.0,
        frame: anim_core::FramePos::new(0, anim_core::Rational::zero()).unwrap(),
    })
}

/// Apply reaction to participant state.
pub fn apply_reaction(
    state: &mut ReactionState,
    reaction: ReactionEvent,
) -> CombatResult<()> {
    *state = ReactionState::Hit { target: reaction.target };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluate_reaction_works() {
        let result = evaluate_reaction(
            crate::types::ContactMarkerId::from_u128(1),
            crate::BoneId::from_u128(2),
        );
        assert!(result.is_ok());
        let reaction = result.unwrap();
        assert_eq!(reaction.target, crate::BoneId::from_u128(2));
    }

    #[test]
    fn apply_reaction_works() {
        let mut state = ReactionState::None;
        let reaction = ReactionEvent {
            target: crate::BoneId::from_u128(3),
            kind: ReactionKind::Hit,
            intensity: 1.0,
            frame: anim_core::FramePos::new(0, anim_core::Rational::zero()).unwrap(),
        };
        assert!(apply_reaction(&mut state, reaction).is_ok());
        assert!(matches!(state, ReactionState::Hit { .. }));
    }
}
