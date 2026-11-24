//! Reaction evaluation (spec §27 Algorithms).
//!
//! Evaluates reaction/recovery states and their IK/contact-lock requests.

use crate::error::{CombatError, CombatResult};
use crate::types::{BoneId, ContactMarker, ReactionEvent, ReactionKind, ReactionState};

/// The reaction AUTHORED on a contact marker, if any.
///
/// The pre-fix function took a contact id and a bone and returned a
/// fabricated `ReactionKind::Block` with intensity 0.0 at frame 0 —
/// every argument ignored, every contact answered the same
/// (ADR-0022 T2.e). The authored reaction lives in
/// `ContactMarker::reaction`; reading it is the whole job.
pub fn evaluate_reaction(marker: &ContactMarker) -> CombatResult<Option<ReactionEvent>> {
    Ok(marker.reaction.clone())
}

/// Apply reaction to participant state.
///
/// Maps BY KIND. The pre-fix version collapsed every kind into
/// `ReactionState::Hit`, so a Block silently became a Hit. Kinds whose
/// authored data (direction, impulse) the `ReactionEvent` does not
/// carry refuse honestly instead of fabricating it (ADR-0022 T2.e).
pub fn apply_reaction(
    state: &mut ReactionState,
    reaction: ReactionEvent,
) -> CombatResult<()> {
    *state = match reaction.kind {
        ReactionKind::Hit => ReactionState::Hit { target: reaction.target },
        ReactionKind::Block => ReactionState::Block,
        kind => {
            return Err(CombatError::Unsupported(format!(
                "ReactionKind::{kind:?} requires authored direction/impulse data that \
                 ReactionEvent does not carry (intensity {} is not a direction)",
                reaction.intensity
            )));
        }
    };
    Ok(())
}

/// The reaction target bone (kept for the documented surface).
pub fn reaction_target(reaction: &ReactionEvent) -> BoneId {
    reaction.target
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authored_reaction_round_trips() {
        let mut marker = crate::types::ContactMarker::new(
            crate::types::ContactMarkerId::from_u128(1),
            anim_core::FramePos::new(4, anim_core::Rational::zero()).unwrap(),
            crate::types::AttackerPoint {
                weapon: crate::types::WeaponId::from_u128(1),
                bone: crate::BoneId::from_u128(1),
                position: glam::DVec2::ZERO,
            },
            crate::types::TargetPoint {
                participant: crate::types::ParticipantId::from_u128(2),
                bone: crate::BoneId::from_u128(2),
                position: glam::DVec2::ZERO,
            },
            anim_core::Rational::new(2, 1).unwrap(),
        );
        assert_eq!(
            evaluate_reaction(&marker).unwrap(),
            None,
            "no authored reaction must be None, not a fabricated Block"
        );
        marker.reaction = Some(ReactionEvent {
            target: crate::BoneId::from_u128(2),
            kind: ReactionKind::Block,
            intensity: 0.4,
            frame: marker.at,
            motion: None,
            recovery: None,
        });
        let event = evaluate_reaction(&marker).unwrap().expect("authored");
        assert_eq!(event.kind, ReactionKind::Block);
        assert_eq!(event.intensity, 0.4);
    }

    #[test]
    fn apply_reaction_maps_by_kind() {
        let mut state = ReactionState::None;
        apply_reaction(
            &mut state,
            ReactionEvent {
                target: crate::BoneId::from_u128(3),
                kind: ReactionKind::Hit,
                intensity: 1.0,
                frame: anim_core::FramePos::new(0, anim_core::Rational::zero()).unwrap(),
                motion: None,
                recovery: None,
            },
        )
        .unwrap();
        assert!(matches!(state, ReactionState::Hit { .. }));

        apply_reaction(
            &mut state,
            ReactionEvent {
                target: crate::BoneId::from_u128(3),
                kind: ReactionKind::Block,
                intensity: 1.0,
                frame: anim_core::FramePos::new(0, anim_core::Rational::zero()).unwrap(),
                motion: None,
                recovery: None,
            },
        )
        .unwrap();
        assert_eq!(
            state,
            ReactionState::Block,
            "Block must land in Block state (the pre-fix code made it Hit)"
        );

        let result = apply_reaction(
            &mut state,
            ReactionEvent {
                target: crate::BoneId::from_u128(3),
                kind: ReactionKind::Dodge,
                intensity: 1.0,
                frame: anim_core::FramePos::new(0, anim_core::Rational::zero()).unwrap(),
                motion: None,
                recovery: None,
            },
        );
        assert!(
            matches!(result, Err(CombatError::Unsupported(_))),
            "Dodge without authored direction must refuse, not fabricate"
        );
    }
}
