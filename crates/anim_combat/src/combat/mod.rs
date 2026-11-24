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
pub mod timeline;

pub use anti_penetration::check_anti_penetration;
pub use contacts::resolve_contact_marker;
pub use manual_override::{apply_manual_override, is_auto_resolve_enabled};
pub use ordering::canonical_event_order;
pub use paired_tracks::{apply_timing_links, detect_timing_cycle};
pub use participants::ParticipantCombatState;
pub use reactions::{apply_reaction, evaluate_reaction};
pub use root_align::propose_root_alignment;
pub use timeline::{
    ActionInterval, ActionTrigger, CompiledTimeline, TriggerKind,
    TIMELINE_COMPILATION_VERSION,
};

use crate::error::{CombatError, CombatResult};
use crate::types::{CombatSequence, CombatSequenceId, ContactMarkerId, ParticipantId};
use anim_character::ResolvedCharacter;
use anim_core::{EventOccurrenceId, FramePos, NodeId};
use std::collections::BTreeMap;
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
    participants: &BTreeMap<ParticipantId, ResolvedCharacter>,
    entities: &BTreeMap<ParticipantId, NodeId>,
    at: FramePos,
) -> CombatResult<Vec<anim_scene::SceneEvent>> {
    build_frame_events(sequence, participants, entities, at)
}

/// Derive the authored identity of a contact event.
///
/// The digest covers only fixed-size authored bytes plus the canonical
/// numerator/denominator of the marker's authored onset. It never hashes the
/// query frame, so the same contact produces the same identity on every tick
/// of its window (the pre-fix code hashed `at.to_bits()` and therefore minted a
/// new identity per query). Version 2 marks the lossy-float repair.
fn contact_occurrence_id(
    sequence: CombatSequenceId,
    participant: ParticipantId,
    marker: ContactMarkerId,
    onset: FramePos,
) -> EventOccurrenceId {
    let mut payload = Vec::with_capacity(2 + 16 * 3 + 8 + 16 + 16);
    payload.push(2u8);
    payload.extend_from_slice(&sequence.0.as_u128().to_le_bytes());
    payload.extend_from_slice(&participant.0.as_u128().to_le_bytes());
    payload.extend_from_slice(&marker.0.as_u128().to_le_bytes());
    payload.extend_from_slice(&onset.frame().to_le_bytes());
    payload.extend_from_slice(&onset.subframe().num().to_le_bytes());
    payload.extend_from_slice(&onset.subframe().den().to_le_bytes());
    let digest = anim_core::domain_hash("anim_engine/combat_contact_v2", &payload);
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    EventOccurrenceId(Uuid::from_u128(u128::from_le_bytes(bytes)))
}

/// Build frame events from combat sequence and resolved characters.
///
/// Every contact marker whose authored half-open window `[at, at + duration)`
/// contains the query position emits its event. Membership is exact rational
/// **frame units**; no `f64` participates. The event identity is derived from
/// the authored marker/onset, not the query frame, so it is cursor-free and
/// seek-reproducible; the audio cue authored on the marker selects
/// `EventKind::Cue`. `source_id` is the scene entity bound to the target
/// participant (never the participant's own UUID). A contact whose target
/// participant is not resolved refuses with the spec's
/// `ContactParticipantMissing`.
pub fn build_frame_events(
    sequence: &CombatSequence,
    participants: &BTreeMap<ParticipantId, ResolvedCharacter>,
    entities: &BTreeMap<ParticipantId, NodeId>,
    at: FramePos,
) -> CombatResult<Vec<anim_scene::SceneEvent>> {
    use anim_project::EventKind;

    let at_units = crate::combat::timeline::frame_units(at)?;
    let mut events = Vec::new();
    // BTreeMap iteration is the canonical (marker-id) order, so
    // local_sequence is deterministic.
    for (marker_id, marker) in &sequence.contacts {
        let start_units = crate::combat::timeline::frame_units(marker.at)?;
        let end_units = start_units
            .checked_add(marker.duration)
            .map_err(|error| CombatError::InvalidCombatSequence(error.to_string()))?;
        if !(start_units <= at_units && at_units < end_units) {
            continue;
        }
        if !participants.contains_key(&marker.target.participant) {
            return Err(CombatError::ContactParticipantMissing {
                contact: *marker_id,
                participant: marker.target.participant,
            });
        }
        let entity = *entities.get(&marker.target.participant).ok_or(
            CombatError::ContactParticipantMissing {
                contact: *marker_id,
                participant: marker.target.participant,
            },
        )?;
        let occurrence = contact_occurrence_id(
            sequence.id,
            marker.target.participant,
            *marker_id,
            marker.at,
        );
        events.push(anim_scene::SceneEvent {
            occurrence_id: occurrence,
            time: marker.at,
            priority: 0,
            source_id: entity,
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
        let participants = BTreeMap::new();
        let entities = BTreeMap::new();
        let at = anim_core::FramePos::new(0, anim_core::Rational::zero()).unwrap();
        let result = step_combat(&seq, &participants, &entities, at);
        assert!(result.is_ok());
        assert!(result.unwrap().is_empty());
    }

    #[test]
    fn build_frame_events_returns_empty() {
        let seq = CombatSequence::new(CombatSequenceId::from_u128(1));
        let participants = BTreeMap::new();
        let entities = BTreeMap::new();
        let at = anim_core::FramePos::new(0, anim_core::Rational::zero()).unwrap();
        let result = build_frame_events(&seq, &participants, &entities, at);
        assert!(result.is_ok());
        assert!(result.unwrap().is_empty());
    }
}
