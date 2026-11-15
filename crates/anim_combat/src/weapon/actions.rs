//! Weapon action state machine (spec §27 Algorithms).
//!
//! Defines weapon action states, trigger timing and event emission.
//! State-machine evaluation is pure from authored start/end data; it does
//! not depend on real elapsed frames.

use crate::error::CombatResult;
use crate::types::{WeaponAction, WeaponTrack};
use anim_core::FramePos;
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
        "weapon event emission needs the owning scene node (weapon -> node mapping);          the previous single all-zero Note was fabricated"
            .into(),
    ))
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
