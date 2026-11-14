//! Multicam shot board re-export and helpers.
//!
//! Re-exports ShotBoard, ShotSpec, ActiveSet, resolve_active_cameras,
//! ContinuityResult, check_180_crossing from transitions module.

pub use crate::transitions::{
    check_180_crossing, resolve_active_cameras, ActiveSet, ContinuityResult, ShotBoard,
    ShotSpec, TransitionSpec,
};

/// Wipe shape re-export.
pub use crate::transitions::WipeShape;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multicam_reexports() {
        let board = ShotBoard::new();
        assert!(board.shots.is_empty());
    }
}
