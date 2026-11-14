//! Secondary-hand occupancy planning (spec §40 Algorithms).
//!
//! The primary hand is solved first and occupies a region of the handle
//! axis. The remaining free interval is calculated for the second hand.
//! A conflict is a validation error and never produces a silent overlap.

use crate::hand::error::{HandError, HandResult};
use crate::hand::grips::SecondaryHandPlan;
use serde::{Deserialize, Serialize};

/// The region of a handle occupied by one hand.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HandleOccupancy {
    /// Normalized start of the occupied interval along the handle.
    pub start: f64,
    /// Normalized end of the occupied interval along the handle.
    pub end: f64,
}

impl HandleOccupancy {
    pub fn new(start: f64, end: f64) -> Self {
        Self { start, end }
    }

    /// Length of the occupied interval.
    pub fn length(&self) -> f64 {
        (self.end - self.start).max(0.0)
    }

    /// Whether the occupancy overlaps another.
    pub fn overlaps(&self, other: &HandleOccupancy) -> bool {
        self.start < other.end && other.start < self.end
    }
}

/// A free interval on the handle.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FreeInterval {
    pub start: f64,
    pub end: f64,
}

impl FreeInterval {
    pub fn length(&self) -> f64 {
        (self.end - self.start).max(0.0)
    }
}

/// Calculate the free interval remaining after the primary hand's occupancy.
///
/// The secondary hand is centred on the free interval.
pub fn remaining_free_interval(
    primary: HandleOccupancy,
    secondary_plan: &SecondaryHandPlan,
) -> HandResult<FreeInterval> {
    // The primary occupies [start, end]; the free space is on either side.
    let handle_start = 0.0_f64;
    let handle_end = 1.0_f64;

    let mut candidates = Vec::new();
    if primary.start > handle_start {
        candidates.push(FreeInterval { start: handle_start, end: primary.start });
    }
    if primary.end < handle_end {
        candidates.push(FreeInterval { start: primary.end, end: handle_end });
    }

    // Choose the interval that best fits the planned offset.
    let target = secondary_plan.handle_offset.clamp(0.0, 1.0);
    let mut best: Option<FreeInterval> = None;
    let mut best_error = f64::INFINITY;
    for c in candidates {
        if c.length() <= 0.0 {
            continue;
        }
        let center = (c.start + c.end) * 0.5;
        let error = (center - target).abs();
        if error < best_error {
            best_error = error;
            best = Some(c);
        }
    }

    best.ok_or(HandError::SecondaryConflict { grip: 0 })
}

/// Validate that a secondary hand plan does not overlap the primary.
///
/// A conflict is rejected — never silently overlapped.
pub fn validate_no_overlap(
    grip: u64,
    primary: HandleOccupancy,
    secondary: HandleOccupancy,
) -> HandResult<()> {
    if primary.overlaps(&secondary) {
        return Err(HandError::SecondaryConflict { grip });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlap_is_detected() {
        let a = HandleOccupancy::new(0.0, 0.4);
        let b = HandleOccupancy::new(0.3, 0.7);
        assert!(a.overlaps(&b));
        assert!(!a.overlaps(&HandleOccupancy::new(0.5, 0.9)));
    }

    #[test]
    fn free_interval_is_calculated() {
        let primary = HandleOccupancy::new(0.0, 0.3);
        let plan = SecondaryHandPlan { handle_offset: 0.8, mirrored: false };
        let free = remaining_free_interval(primary, &plan).unwrap();
        assert!(free.start >= 0.3);
        assert!(free.length() > 0.0);
    }

    #[test]
    fn full_occupancy_is_a_conflict() {
        let primary = HandleOccupancy::new(0.0, 1.0);
        let plan = SecondaryHandPlan { handle_offset: 0.5, mirrored: false };
        assert!(remaining_free_interval(primary, &plan).is_err());
    }

    #[test]
    fn overlap_is_rejected_deterministically() {
        let primary = HandleOccupancy::new(0.0, 0.5);
        let secondary = HandleOccupancy::new(0.4, 0.9);
        assert!(validate_no_overlap(7, primary, secondary).is_err());
        assert!(validate_no_overlap(7, primary, HandleOccupancy::new(0.6, 0.9)).is_ok());
    }
}
