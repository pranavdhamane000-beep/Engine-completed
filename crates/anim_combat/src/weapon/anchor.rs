//! Weapon anchor validation (spec §27 Data structures).
//!
//! Validates that weapon anchor socket IDs reference valid WP12 sockets
//! before accepting a grip.

use crate::error::CombatResult;
use crate::types::{GripId, WeaponAnchor, WeaponId};
use anim_character::SocketId;

/// Validate that a weapon anchor references a valid socket.
pub fn validate_anchor(weapon: WeaponId, anchor: &WeaponAnchor) -> CombatResult<()> {
    if anchor.socket == SocketId::default() {
        return Err(crate::error::CombatError::InvalidGrip {
            grip: GripId::default(),
            reason: format!("weapon {weapon} anchor references default socket"),
        });
    }
    Ok(())
}

/// Validate all anchors on a weapon.
pub fn validate_weapon_anchors(
    weapon: WeaponId,
    anchors: &[WeaponAnchor],
) -> CombatResult<()> {
    for anchor in anchors {
        validate_anchor(weapon, anchor)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{WeaponAnchor, WeaponId};
    use anim_character::{pose::LocalTransform, SocketId};

    #[test]
    fn validate_anchor_accepts_valid_socket() {
        let weapon = WeaponId::from_u128(1);
        let socket = SocketId::from_u128(42);
        let anchor = WeaponAnchor { socket, offset: LocalTransform::identity() };
        assert!(validate_anchor(weapon, &anchor).is_ok());
    }

    #[test]
    fn validate_anchor_rejects_default_socket() {
        let weapon = WeaponId::from_u128(1);
        let anchor = WeaponAnchor {
            socket: SocketId::default(),
            offset: LocalTransform::identity(),
        };
        assert!(validate_anchor(weapon, &anchor).is_err());
    }
}
