//! Event ordering (spec §27 Algorithms).
//!
//! Sort events by: (time, priority, source_id, local_sequence), with the
//! stable occurrence id as the final tie-break. Two events that share every
//! earlier field still order deterministically, so shuffled input data
//! canonicalizes to an identical stream.

use anim_core::{EventOccurrenceId, FramePos, NodeId};
use anim_scene::SceneEvent;

/// Sort events into canonical order.
pub fn canonical_event_order(mut events: Vec<SceneEvent>) -> Vec<SceneEvent> {
    events.sort_by(|a, b| {
        a.time
            .cmp(&b.time)
            .then_with(|| a.priority.cmp(&b.priority))
            .then_with(|| a.source_id.cmp(&b.source_id))
            .then_with(|| a.local_sequence.cmp(&b.local_sequence))
            .then_with(|| a.occurrence_id.cmp(&b.occurrence_id))
    });
    events
}

/// Compute canonical sort key for an event.
pub fn event_sort_key(
    event: &SceneEvent,
) -> (FramePos, i32, NodeId, u32, EventOccurrenceId) {
    (event.time, event.priority, event.source_id, event.local_sequence, event.occurrence_id)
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
