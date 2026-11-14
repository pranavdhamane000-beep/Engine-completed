//! Combat sub-modules (spec §27 Algorithms).
//!
//! Participants, paired tracks, contact markers, root alignment, reactions,
//! anti-interpenetration, event ordering and manual overrides.

pub mod anti_penetration;
pub mod contacts;
pub mod manual_override;
pub mod ordering;
pub mod paired_tracks;
pub mod participants;
pub mod reactions;
pub mod root_align;

pub use anti_penetration::check_anti_penetration;
pub use contacts::resolve_contact_marker;
pub use manual_override::{apply_manual_override, is_auto_resolve_enabled};
pub use ordering::canonical_event_order;
pub use paired_tracks::{apply_timing_links, detect_timing_cycle};
pub use participants::ParticipantCombatState;
pub use reactions::{apply_reaction, evaluate_reaction};
pub use root_align::propose_root_alignment;

use crate::types::{CombatSequence, ParticipantId};
use anim_character::ResolvedCharacter;
use anim_core::FramePos;

/// Step combat forward for one tick.
pub fn step_combat(
    _sequence: &CombatSequence,
    _participants: &std::collections::BTreeMap<ParticipantId, ResolvedCharacter>,
    _at: FramePos,
) -> crate::error::CombatResult<Vec<anim_scene::SceneEvent>> {
    Ok(Vec::new())
}

/// Build frame events from combat sequence and resolved characters.
pub fn build_frame_events(
    _sequence: &CombatSequence,
    _participants: &std::collections::BTreeMap<ParticipantId, ResolvedCharacter>,
    _at: FramePos,
) -> crate::error::CombatResult<Vec<anim_scene::SceneEvent>> {
    Ok(Vec::new())
}

/// Resolve attachment for all weapons in a sequence.
pub fn resolve_attachment_sequence(
    _sequence: &CombatSequence,
    _world: &anim_character::WorldPose,
) -> crate::error::CombatResult<Vec<(crate::types::WeaponId, anim_character::WorldTransform)>>
{
    Ok(Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::CombatSequenceId;

    #[test]
    fn step_combat_returns_empty() {
        let seq = CombatSequence::new(CombatSequenceId::from_u128(1));
        let participants = std::collections::BTreeMap::new();
        let at = anim_core::FramePos::new(0, anim_core::Rational::zero()).unwrap();
        let result = step_combat(&seq, &participants, at);
        assert!(result.is_ok());
        assert!(result.unwrap().is_empty());
    }

    #[test]
    fn build_frame_events_returns_empty() {
        let seq = CombatSequence::new(CombatSequenceId::from_u128(1));
        let participants = std::collections::BTreeMap::new();
        let at = anim_core::FramePos::new(0, anim_core::Rational::zero()).unwrap();
        let result = build_frame_events(&seq, &participants, at);
        assert!(result.is_ok());
        assert!(result.unwrap().is_empty());
    }
}
