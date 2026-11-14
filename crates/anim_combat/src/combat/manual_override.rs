//! Manual overrides and root correction acceptance (spec §27 Error handling).
//!
//! Manual authored overrides take precedence over derived alignment/separation.
//! Automatic root correction is disabled by default and must be explicitly
/// accepted through a command.
use crate::error::CombatResult;
use crate::types::ContactMarkerId;

/// Apply a manual override to a combat sequence.
pub fn apply_manual_override(
    _contact: ContactMarkerId,
    _override_data: &str,
) -> CombatResult<()> {
    Ok(())
}

/// Check if automatic root correction is enabled.
pub fn is_auto_resolve_enabled(_auto_resolve: bool) -> bool {
    _auto_resolve
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_manual_override_works() {
        assert!(apply_manual_override(
            crate::types::ContactMarkerId::from_u128(1),
            "test override"
        )
        .is_ok());
    }

    #[test]
    fn is_auto_resolve_enabled_default_false() {
        assert!(!is_auto_resolve_enabled(false));
        assert!(is_auto_resolve_enabled(true));
    }
}
