//! Action phase events (spec §42).
//!
//! The event TYPE lives in `anim_project::schema::actions` (it is saved
//! project data); this module owns the canonical ORDER and the lookup
//! helpers the simulation stage and the editor use.

use anim_project::schema::actions::{ActionPhaseEvent, ActionPhaseLeg, ActionTick};

/// The canonical order of the phase events.
///
/// The order is (instance, start, leg) — deterministic and independent of
/// the order the events were produced in.
pub fn canonical_order(events: &mut Vec<ActionPhaseEvent>) {
    events.sort_by(|a, b| {
        a.instance
            .0
            .cmp(&b.instance.0)
            .then(a.start.cmp(&b.start))
            .then(a.leg.cmp(&b.leg))
            .then(a.tick.cmp(&b.tick))
    });
}

/// The events published at a tick.
pub fn events_at(events: &[ActionPhaseEvent], tick: ActionTick) -> Vec<&ActionPhaseEvent> {
    events.iter().filter(|event| event.tick == tick).collect()
}

/// The leg active at a tick (the first event wins).
pub fn leg_at(events: &[ActionPhaseEvent], tick: ActionTick) -> Option<ActionPhaseLeg> {
    events.iter().find(|event| event.tick == tick).map(|event| event.leg)
}

/// The number of distinct instances publishing events.
pub fn instance_count(events: &[ActionPhaseEvent]) -> usize {
    let mut instances: Vec<_> = events.iter().map(|event| event.instance.0).collect();
    instances.sort_unstable();
    instances.dedup();
    instances.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_core::{FramePos, MechanicInstanceId, Rational};

    fn event(
        instance: u128,
        leg: ActionPhaseLeg,
        frame: i64,
        tick: i64,
    ) -> ActionPhaseEvent {
        ActionPhaseEvent {
            instance: MechanicInstanceId::from_u128(instance),
            leg,
            start: FramePos::new(frame, Rational::zero()).expect("valid frame"),
            end: FramePos::new(frame + 1, Rational::zero()).expect("valid frame"),
            tick: ActionTick(tick),
        }
    }

    #[test]
    fn the_canonical_order_is_independent_of_the_input_order() {
        let mut a = vec![
            event(2, ActionPhaseLeg::Strike, 10, 10),
            event(1, ActionPhaseLeg::Setup, 0, 0),
        ];
        let mut b = vec![
            event(1, ActionPhaseLeg::Setup, 0, 0),
            event(2, ActionPhaseLeg::Strike, 10, 10),
        ];
        canonical_order(&mut a);
        canonical_order(&mut b);
        assert_eq!(a, b);
        assert_eq!(a[0].instance.0.as_u128(), 1);
    }

    #[test]
    fn the_leg_at_a_tick_is_found() {
        let events = vec![event(1, ActionPhaseLeg::Contact, 4, 4)];
        assert_eq!(leg_at(&events, ActionTick(4)), Some(ActionPhaseLeg::Contact));
        assert_eq!(leg_at(&events, ActionTick(5)), None);
        assert_eq!(events_at(&events, ActionTick(4)).len(), 1);
        assert_eq!(instance_count(&events), 1);
    }
}
