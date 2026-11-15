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
use uuid::Uuid;

/// Step combat forward for one tick.
///
/// There is no hidden combat state machine in this build: the tick's
/// observable output IS the frame's contact events, so step_combat is
/// the same pure evaluator as `build_frame_events` (documented
/// equivalence; previously it was `Ok(empty)` for every input —
/// ADR-0022 T2.e).
pub fn step_combat(
    sequence: &CombatSequence,
    participants: &std::collections::BTreeMap<ParticipantId, ResolvedCharacter>,
    at: FramePos,
) -> crate::error::CombatResult<Vec<anim_scene::SceneEvent>> {
    build_frame_events(sequence, participants, at)
}

/// Build frame events from combat sequence and resolved characters.
///
/// Every contact marker whose authored window contains `at` emits its
/// event. The event identity is DERIVED (domain hash over sequence,
/// marker and frame) so it is cursor-free and seek-reproducible; the
/// audio cue authored on the marker selects `EventKind::Cue`. A
/// contact whose target participant is not resolved refuses with the
/// spec's `ContactParticipantMissing` — the pre-fix version ignored
/// all three arguments and returned `Ok(empty)` (ADR-0022 T2.e).
pub fn build_frame_events(
    sequence: &CombatSequence,
    participants: &std::collections::BTreeMap<ParticipantId, ResolvedCharacter>,
    at: FramePos,
) -> crate::error::CombatResult<Vec<anim_scene::SceneEvent>> {
    use crate::error::CombatError;
    use anim_core::{EventOccurrenceId, NodeId};
    use anim_project::EventKind;

    let mut events = Vec::new();
    let at_f = at.to_f64();
    // BTreeMap iteration is the canonical (marker-id) order, so
    // local_sequence is deterministic.
    for (marker_id, marker) in &sequence.contacts {
        let start = marker.at.to_f64();
        let end = start + marker.duration.to_f64();
        if !(at_f >= start && at_f < end) {
            continue;
        }
        if !participants.contains_key(&marker.target.participant) {
            return Err(CombatError::ContactParticipantMissing {
                contact: *marker_id,
                participant: marker.target.participant,
            });
        }
        // Deterministic, cursor-free identity derived from the
        // authored data (engine convention: domain-separated BLAKE3
        // over canonical inputs; see ADR-0009/0005).
        let mut payload = Vec::with_capacity(48);
        payload.extend_from_slice(&sequence.id.0.as_u128().to_le_bytes());
        payload.extend_from_slice(&marker_id.0.as_u128().to_le_bytes());
        payload.extend_from_slice(&at_f.to_bits().to_le_bytes());
        let digest = anim_core::domain_hash("anim_engine/combat_contact_v1", &payload);
        let mut bytes = [0u8; 16];
        bytes.copy_from_slice(&digest[..16]);
        let occurrence = EventOccurrenceId(Uuid::from_u128(u128::from_le_bytes(bytes)));
        events.push(anim_scene::SceneEvent {
            occurrence_id: occurrence,
            time: marker.at,
            priority: 0,
            // The target participant addresses the scene node sharing
            // its 128-bit identity (engine participant convention).
            source_id: NodeId(marker.target.participant.0),
            local_sequence: events.len() as u32,
            kind: if marker.audio_cue.is_some() { EventKind::Cue } else { EventKind::Note },
        });
    }
    Ok(crate::combat::ordering::canonical_event_order(events))
}

/// Resolve attachment for all weapons in a sequence.
///
/// Typed `Err(Unsupported)` (ADR-0022 T2.e): honest resolution needs
/// the grip and socket registries, and this signature carries only a
/// sequence and a world pose. The real resolver —
/// `weapon::attachment::resolve_weapon_attachment` — takes the
/// registries explicitly and is what callers should use. The pre-fix
/// body returned `Ok(empty)` for every input, pretending a full
/// resolution pass had run.
pub fn resolve_attachment_sequence(
    _sequence: &CombatSequence,
    _world: &anim_character::WorldPose,
) -> crate::error::CombatResult<Vec<(crate::types::WeaponId, anim_character::WorldTransform)>>
{
    Err(crate::error::CombatError::Unsupported(
        "resolve_attachment_sequence needs the grip/socket registries; use \
         weapon::attachment::resolve_weapon_attachment(world, skeleton, track, grips, sockets)"
            .into(),
    ))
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
