//! Movement history invalidation (spec §32 Motion vectors).
//!
//! Final current and previous camera matrices feed WP06 velocity. Any
//! reset, cut, seek, collision displacement discontinuity or lens change
//! invalidates history, forcing zero camera motion vectors for static
//! content on the following frame.

use serde::{Deserialize, Serialize};

/// Reason a movement history was invalidated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HistoryResetReason {
    /// Camera cut between segments.
    CameraCut,
    /// Discontinuous seek.
    Seek,
    /// Teleport of the camera or the subject.
    Teleport,
    /// Output target resized.
    TargetResize,
    /// Lens parameters changed discontinuously.
    LensChange,
    /// Collision correction displaced the camera.
    CollisionDiscontinuity,
    /// Explicit controller reset.
    Reset,
}

impl HistoryResetReason {
    /// Whether the reason invalidates motion history.
    pub fn invalidates_history(self) -> bool {
        true
    }
}

/// Movement history state (spec §32).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MovementHistory {
    /// Epoch counter — bumped on every invalidation.
    pub epoch: u64,
    /// Whether the previous camera matrix may be used for velocity.
    pub valid: bool,
    /// Reason of the most recent invalidation.
    pub last_reason: Option<HistoryResetReason>,
}

impl MovementHistory {
    pub fn fresh() -> Self {
        Self { epoch: 0, valid: false, last_reason: None }
    }

    /// Invalidate the history and bump the epoch.
    pub fn invalidate(&mut self, reason: HistoryResetReason) {
        self.valid = false;
        self.last_reason = Some(reason);
        self.epoch = self.epoch.wrapping_add(1);
    }

    /// Record a successful submission — history becomes usable again.
    pub fn record_submission(&mut self) {
        self.valid = true;
    }
}

/// Whether a camera position jump is a teleport rather than motion.
///
/// The threshold is expressed in world units.
pub fn is_teleport(previous: glam::DVec3, current: glam::DVec3, threshold: f64) -> bool {
    (current - previous).length() > threshold
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec3;

    #[test]
    fn fresh_history_is_invalid() {
        let h = MovementHistory::fresh();
        assert!(!h.valid);
        assert_eq!(h.epoch, 0);
    }

    #[test]
    fn invalidation_bumps_epoch() {
        let mut h = MovementHistory::fresh();
        h.record_submission();
        assert!(h.valid);
        h.invalidate(HistoryResetReason::CameraCut);
        assert!(!h.valid);
        assert_eq!(h.epoch, 1);
        assert_eq!(h.last_reason, Some(HistoryResetReason::CameraCut));
    }

    #[test]
    fn every_reason_invalidates() {
        for reason in [
            HistoryResetReason::CameraCut,
            HistoryResetReason::Seek,
            HistoryResetReason::Teleport,
            HistoryResetReason::TargetResize,
        ] {
            assert!(reason.invalidates_history());
        }
    }

    #[test]
    fn teleport_detection_uses_threshold() {
        assert!(is_teleport(DVec3::ZERO, DVec3::new(100.0, 0.0, 0.0), 10.0));
        assert!(!is_teleport(DVec3::ZERO, DVec3::new(1.0, 0.0, 0.0), 10.0));
    }
}
