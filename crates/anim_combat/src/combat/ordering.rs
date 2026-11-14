//! Event ordering (spec §27 Algorithms).
//!
//! Sort events by: (time, participant_id, source_action_id, local_sequence).
//! Tie break by stable IDs. Shuffled input data must produce identical
//! canonical event stream after canonicalization.

use anim_core::FramePos;
use anim_scene::SceneEvent;

/// Sort events into canonical order.
pub fn canonical_event_order(mut events: Vec<SceneEvent>) -> Vec<SceneEvent> {
    events.sort_by(|a, b| {
        a.time
            .cmp(&b.time)
            .then_with(|| a.source_id.cmp(&b.source_id))
            .then_with(|| a.local_sequence.cmp(&b.local_sequence))
    });
    events
}

/// Compute canonical sort key for an event.
pub fn event_sort_key(event: &SceneEvent) -> (FramePos, anim_core::NodeId, u32) {
    (event.time, event.source_id, event.local_sequence)
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_core::NodeId;
    use anim_project::EventKind;
    use anim_scene::EventOccurrenceId;

    #[test]
    fn canonical_event_order_sorts_by_time() {
        let e1 = SceneEvent {
            occurrence_id: EventOccurrenceId::from_u128(1),
            time: anim_core::FramePos::new(10, anim_core::Rational::zero()).unwrap(),
            priority: 0,
            source_id: NodeId::from_u128(1),
            local_sequence: 0,
            kind: EventKind::Note,
        };
        let e2 = SceneEvent {
            occurrence_id: EventOccurrenceId::from_u128(2),
            time: anim_core::FramePos::new(5, anim_core::Rational::zero()).unwrap(),
            priority: 0,
            source_id: NodeId::from_u128(2),
            local_sequence: 0,
            kind: EventKind::Note,
        };
        let events = vec![e1, e2];
        let ordered = canonical_event_order(events);
        assert!(ordered[0].time.frame() < ordered[1].time.frame());
    }
}
