//! Weapon action state machine (spec §27 Algorithms).
//!
//! Defines weapon action states, trigger timing and event emission.
//! State-machine evaluation is pure from authored start/end data; it does
//! not depend on real elapsed frames.

use crate::combat::timeline::{ActionTrigger, TriggerKind};
use crate::error::{CombatError, CombatResult};
use crate::types::{WeaponAction, WeaponTrack};
use anim_core::{FramePos, NodeId};
use anim_scene::SceneEvent;

/// Valid weapon action transitions (explicit table from spec §27).
///
/// Each transition emits exactly one canonical event at the trigger.
/// State-machine evaluation is pure from authored start/end data.
pub fn valid_transition(from: &WeaponAction, to: &WeaponAction) -> bool {
    matches!(
        (from, to),
        // From Idle
        (WeaponAction::Idle, WeaponAction::Idle)
        | (WeaponAction::Idle, WeaponAction::Draw { .. })
        | (WeaponAction::Idle, WeaponAction::Ready)
        | (WeaponAction::Idle, WeaponAction::Drop)
        // From Draw
        | (WeaponAction::Draw { .. }, WeaponAction::Draw { .. })
        | (WeaponAction::Draw { .. }, WeaponAction::Ready)
        | (WeaponAction::Draw { .. }, WeaponAction::Sheathe { .. })
        | (WeaponAction::Draw { .. }, WeaponAction::Drop)
        // From Ready
        | (WeaponAction::Ready, WeaponAction::Ready)
        | (WeaponAction::Ready, WeaponAction::Swing { .. })
        | (WeaponAction::Ready, WeaponAction::Thrust { .. })
        | (WeaponAction::Ready, WeaponAction::Block)
        | (WeaponAction::Ready, WeaponAction::Sheathe { .. })
        | (WeaponAction::Ready, WeaponAction::Drop)
        // From Swing
        | (WeaponAction::Swing { .. }, WeaponAction::Swing { .. })
        | (WeaponAction::Swing { .. }, WeaponAction::Ready)
        | (WeaponAction::Swing { .. }, WeaponAction::Block)
        | (WeaponAction::Swing { .. }, WeaponAction::Sheathe { .. })
        | (WeaponAction::Swing { .. }, WeaponAction::Drop)
        // From Thrust
        | (WeaponAction::Thrust { .. }, WeaponAction::Thrust { .. })
        | (WeaponAction::Thrust { .. }, WeaponAction::Ready)
        | (WeaponAction::Thrust { .. }, WeaponAction::Block)
        | (WeaponAction::Thrust { .. }, WeaponAction::Sheathe { .. })
        | (WeaponAction::Thrust { .. }, WeaponAction::Drop)
        // From Block
        | (WeaponAction::Block, WeaponAction::Block)
        | (WeaponAction::Block, WeaponAction::Ready)
        | (WeaponAction::Block, WeaponAction::Sheathe { .. })
        | (WeaponAction::Block, WeaponAction::Drop)
        // From Clash
        | (WeaponAction::Clash { .. }, WeaponAction::Clash { .. })
        | (WeaponAction::Clash { .. }, WeaponAction::Ready)
        | (WeaponAction::Clash { .. }, WeaponAction::Sheathe { .. })
        | (WeaponAction::Clash { .. }, WeaponAction::Drop)
        // From Throw
        | (WeaponAction::Throw { .. }, WeaponAction::Drop)
        // From Drop
        | (WeaponAction::Drop, WeaponAction::Drop)
        | (WeaponAction::Drop, WeaponAction::Idle)
        | (WeaponAction::Drop, WeaponAction::Catch { .. })
        // From Catch
        | (WeaponAction::Catch { .. }, WeaponAction::Catch { .. })
        | (WeaponAction::Catch { .. }, WeaponAction::Idle)
        // From Sheathe
        | (WeaponAction::Sheathe { .. }, WeaponAction::Sheathe { .. })
        | (WeaponAction::Sheathe { .. }, WeaponAction::Idle)
        | (WeaponAction::Sheathe { .. }, WeaponAction::Drop)
    )
}

/// Step weapon state machine forward.
///
/// Typed `Err(Unsupported)` (ADR-0022 T2.e): a weapon event must name
/// the OWNING scene node as its source, and neither the track nor the
/// snapshot carries a weapon-to-node mapping — the pre-fix body
/// emitted exactly one fabricated `Note` per track with
/// occurrence_id/source_id/local_sequence ALL zero and marked it
/// emitted forever after. The state machine (`valid_transition`) is
/// real and stays; event emission refuses until ownership is plumbed.
pub fn step_weapon_state(
    _state: &mut WeaponTrack,
    _at: FramePos,
    _snapshot: &anim_scene::SceneSnapshot,
) -> CombatResult<Vec<SceneEvent>> {
    Err(crate::error::CombatError::Unsupported(
        "weapon event emission needs the owning scene node (weapon -> node mapping);          the previous single all-zero Note was fabricated; use step_weapon_state_recorded with WeaponStepState"
            .into(),
    ))
}

/// Record-aware weapon state carried across compiled triggers.
///
/// The legacy [`step_weapon_state`] signature cannot know the owning scene
/// node, the prior action or the emitted sequence, so it refuses. This state
/// supplies exactly those missing pieces: the current action (prior state),
/// the scene entity that owns the weapon event, and the next local sequence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeaponStepState {
    /// Action currently in effect for this weapon.
    pub action: WeaponAction,
    /// Scene node that owns the weapon event (`source_id`).
    pub entity: NodeId,
    /// Next `local_sequence` for this weapon's event stream.
    pub local_sequence: u32,
}

impl WeaponStepState {
    /// Start an idle weapon owned by `entity`.
    pub fn new(entity: NodeId) -> Self {
        Self { action: WeaponAction::Idle, entity, local_sequence: 0 }
    }
}

/// Apply one compiled trigger to a record-aware weapon state.
///
/// - `Entry` enforces the explicit [`valid_transition`] table against the
///   prior action, then emits exactly one canonical event at the authored
///   onset.
/// - `Release` emits the action's release event without changing the action
///   (the transition table has no universal return-to-idle edge).
/// - `Reaction` and `Contact` are owned by other subsystems and emit nothing
///   from the weapon state machine.
///
/// The event uses the trigger's own derived occurrence id, the owning scene
/// entity as `source_id` (never the participant UUID), and the next local
/// sequence. Invalid transitions refuse with
/// [`CombatError::InvalidWeaponActionTransition`].
pub fn step_weapon_state_recorded(
    state: &mut WeaponStepState,
    trigger: &ActionTrigger,
) -> CombatResult<Option<SceneEvent>> {
    match trigger.trigger {
        TriggerKind::Entry => {
            if !valid_transition(&state.action, &trigger.kind) {
                return Err(CombatError::InvalidWeaponActionTransition {
                    weapon: trigger.weapon,
                    from: format!("{:?}", state.action),
                    to: format!("{:?}", trigger.kind),
                });
            }
            state.action = trigger.kind.clone();
        }
        TriggerKind::Release => {}
        TriggerKind::Reaction | TriggerKind::Contact => return Ok(None),
    }
    let event = SceneEvent {
        occurrence_id: trigger.occurrence_id,
        time: trigger.at,
        priority: 0,
        source_id: state.entity,
        local_sequence: state.local_sequence,
        kind: if trigger.audio_cue.is_some() {
            anim_project::EventKind::Cue
        } else {
            anim_project::EventKind::Note
        },
    };
    state.local_sequence = state.local_sequence.saturating_add(1);
    Ok(Some(event))
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_core::Rational;

    #[test]
    fn valid_transition_idle_to_draw() {
        assert!(valid_transition(
            &WeaponAction::Idle,
            &WeaponAction::Draw { duration: Rational::zero() }
        ));
    }

    #[test]
    fn valid_transition_ready_to_swing() {
        assert!(valid_transition(
            &WeaponAction::Ready,
            &WeaponAction::Swing { arc: crate::types::ArcId::from_u128(1) }
        ));
    }

    #[test]
    fn valid_transition_invalid() {
        assert!(!valid_transition(
            &WeaponAction::Idle,
            &WeaponAction::Swing { arc: crate::types::ArcId::from_u128(1) }
        ));
    }
}
