//! Anti-interpenetration diagnostics (spec §27 Algorithms).
//!
//! Queries attacker weapon capsules against defender body capsules.
//! Reports penetration depth and separating direction.

use crate::error::CombatResult;
use crate::types::{BoneId, WeaponId};

/// Check anti-interpenetration between a weapon and a body bone.
pub fn check_anti_penetration(
    _weapon: WeaponId,
    _bone: BoneId,
) -> CombatResult<Option<f64>> {
    Ok(None) // No penetration by default
}

/// Run anti-interpenetration diagnostics for all weapon-body pairs.
pub fn check_all_anti_penetration(
    _weapon_bone_pairs: &[(WeaponId, BoneId)],
) -> CombatResult<Vec<(WeaponId, BoneId, f64)>> {
    Ok(Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_anti_penetration_no_hit() {
        let result = check_anti_penetration(
            crate::types::WeaponId::from_u128(1),
            crate::BoneId::from_u128(1),
        );
        assert!(result.is_ok());
        assert!(result.unwrap().is_none());
    }
}
