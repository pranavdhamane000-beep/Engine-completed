//! Grip definition validation (spec §27 Data structures).
//!
//! Validates grip blend weights and socket references.

use crate::error::CombatResult;
use crate::types::{GripDefinition, Rational};
use anim_character::SocketId;

/// Compute f64 from Rational.
fn rational_to_f64(r: &Rational) -> f64 {
    r.num() as f64 / r.den() as f64
}

/// Validate a grip definition.
pub fn validate_grip(grip: &GripDefinition) -> CombatResult<()> {
    let blend = rational_to_f64(&grip.blend);
    if blend < 0.0 || blend > 1.0 {
        return Err(crate::error::CombatError::BlendWeightOutOfRange(blend));
    }
    if grip.anchor == SocketId::default() {
        return Err(crate::error::CombatError::InvalidGrip {
            grip: grip.id,
            reason: "anchor socket is default".into(),
        });
    }
    if grip.hand == SocketId::default() {
        return Err(crate::error::CombatError::InvalidGrip {
            grip: grip.id,
            reason: "hand socket is default".into(),
        });
    }
    Ok(())
}

/// Compute the blended offset between free pose and attached pose.
pub fn grip_blend_offset(
    grip: &GripDefinition,
    progress: Rational,
) -> CombatResult<anim_character::pose::LocalTransform> {
    let p = rational_to_f64(&progress);
    if p < 0.0 || p > 1.0 {
        return Err(crate::error::CombatError::BlendWeightOutOfRange(p));
    }
    let free = anim_character::pose::LocalTransform::identity();
    let attached = grip.offset;
    let blended = anim_character::pose::LocalTransform {
        translation: free.translation * (1.0 - p) + attached.translation * p,
        rotation: free.rotation * (1.0 - p) + attached.rotation * p,
        scale: free.scale * (1.0 - p) + attached.scale * p,
        depth: free.depth * (1.0 - p) + attached.depth * p,
    };
    Ok(blended)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{GripId, WeaponId};
    use anim_character::pose::LocalTransform;

    #[test]
    fn validate_grip_accepts_valid() {
        let grip = GripDefinition::new(
            GripId::from_u128(1),
            WeaponId::from_u128(1),
            SocketId::from_u128(42),
            SocketId::from_u128(43),
            LocalTransform::identity(),
            anim_core::Rational::zero(),
        );
        assert!(validate_grip(&grip).is_ok());
    }

    #[test]
    fn validate_grip_rejects_bad_blend() {
        // Rational::new(5, 4) = 1.25 > 1.0
        let blend = anim_core::Rational::new(5, 4).unwrap();
        let grip = GripDefinition::new(
            GripId::from_u128(1),
            WeaponId::from_u128(1),
            SocketId::from_u128(42),
            SocketId::from_u128(43),
            LocalTransform::identity(),
            blend,
        );
        assert!(validate_grip(&grip).is_err());
    }

    #[test]
    fn grip_blend_offset_works() {
        let grip = GripDefinition::new(
            GripId::from_u128(1),
            WeaponId::from_u128(1),
            SocketId::from_u128(42),
            SocketId::from_u128(43),
            anim_character::pose::LocalTransform::new(2.0, 3.0, 0.5, 1.0, 1.0, 0.0),
            anim_core::Rational::zero(),
        );
        let blended = grip_blend_offset(&grip, anim_core::Rational::zero()).unwrap();
        assert!((blended.translation.x - 0.0).abs() < 1e-10);
        assert!((blended.translation.y - 0.0).abs() < 1e-10);
    }
}
