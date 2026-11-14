//! Participant combat state (spec §27 Data structures).
//!
//! Tracks per-participant combat state during evaluation.

use crate::types::{ParticipantId, ReactionState};

/// Per-participant combat state.
#[derive(Debug, Clone, PartialEq)]
pub struct ParticipantCombatState {
    pub id: ParticipantId,
    pub reaction: ReactionState,
    pub active_contacts: Vec<crate::types::ContactMarkerId>,
    pub root_override_applied: bool,
}

impl ParticipantCombatState {
    pub fn new(id: ParticipantId) -> Self {
        Self {
            id,
            reaction: ReactionState::None,
            active_contacts: Vec::new(),
            root_override_applied: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn participant_state_new() {
        let state = ParticipantCombatState::new(crate::ParticipantId::from_u128(1));
        assert_eq!(state.id, crate::ParticipantId::from_u128(1));
        assert!(matches!(state.reaction, ReactionState::None));
        assert!(state.active_contacts.is_empty());
    }
}
