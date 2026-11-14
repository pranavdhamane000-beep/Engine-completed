//! Rational phase-duration allocation (spec §42).
//!
//! "Allocate leg widths using rational ratios, floor the integer part, then
//! distribute remaining ticks in canonical leg order. Sum of widths must
//! equal total duration exactly."
//!
//! The allocation is EXACT: the widths always sum to the requested total,
//! and the leftover ticks go to the earliest legs in the canonical leg
//! order, so the result is deterministic for identical inputs.

use crate::error::{ActionError, ActionResult};
use crate::types::{ActionPhase, ActionPhaseLeg};
use anim_core::{FramePos, Rational};

/// Allocate the leg widths of one action.
///
/// The ratios must sum to EXACTLY 1; the widths are `floor(ratio * total)`
/// and the leftover ticks are distributed to the earliest legs in the
/// canonical leg order.
pub fn allocate(
    specs: &[ActionPhase],
    total_frames: i64,
) -> ActionResult<Vec<ActionPhase>> {
    if specs.is_empty() {
        return Err(ActionError::InvalidTemplate("the template declares no phases".into()));
    }
    if total_frames < 0 {
        return Err(ActionError::InvalidTemplate(format!(
            "the total duration must not be negative: {total_frames}"
        )));
    }

    // The ratios must sum to exactly 1.
    let mut sum = Rational::zero();
    for spec in specs {
        sum = sum
            .checked_add(spec.ratio)
            .map_err(|e| ActionError::InvalidTemplate(format!("phase ratio: {e:?}")))?;
    }
    let one =
        Rational::new(1, 1).map_err(|e| ActionError::InvalidTemplate(e.to_string()))?;
    if sum != one {
        return Err(ActionError::PhaseRatioMismatch { sum: sum.to_string() });
    }

    // The floored widths.
    let mut widths: Vec<i64> = Vec::with_capacity(specs.len());
    let mut allocated: i64 = 0;
    for spec in specs {
        let scaled = spec
            .ratio
            .checked_mul(
                Rational::new(total_frames as i128, 1)
                    .map_err(|e| ActionError::InvalidTemplate(format!("duration: {e}")))?,
            )
            .map_err(|e| ActionError::InvalidTemplate(format!("phase width: {e:?}")))?;
        let width = scaled
            .floor_to_i64()
            .map_err(|e| ActionError::InvalidTemplate(format!("phase width: {e}")))?;
        widths.push(width);
        allocated += width;
    }

    // The leftover ticks go to the earliest legs in the canonical order.
    let mut leftover = total_frames - allocated;
    if leftover > 0 {
        let mut order: Vec<usize> = (0..specs.len()).collect();
        order.sort_by_key(|i| (specs[*i].leg.canonical_index(), *i));
        for index in order {
            if leftover == 0 {
                break;
            }
            widths[index] += 1;
            leftover -= 1;
        }
    }

    // The bounds follow the widths.
    let mut out = Vec::with_capacity(specs.len());
    let mut cursor: i64 = 0;
    for (spec, width) in specs.iter().zip(widths.iter()) {
        let start = FramePos::new(cursor, Rational::zero())
            .map_err(|e| ActionError::InvalidTemplate(format!("phase start: {e}")))?;
        let end = FramePos::new(cursor + width, Rational::zero())
            .map_err(|e| ActionError::InvalidTemplate(format!("phase end: {e}")))?;
        out.push(ActionPhase { leg: spec.leg, start, end, ratio: spec.ratio });
        cursor += width;
    }

    // The invariant: the widths sum to the total exactly.
    let sum: i64 = out.iter().map(|p| p.frames()).sum();
    debug_assert_eq!(sum, total_frames, "the phase widths must sum to the total");
    Ok(out)
}

/// The leg active at a frame (the phases are contiguous and ordered).
pub fn leg_at(phases: &[ActionPhase], frame: i64) -> Option<ActionPhaseLeg> {
    phases.iter().find(|p| frame >= p.start.frame() && frame < p.end.frame()).map(|p| p.leg)
}

/// The phase active at a frame.
pub fn phase_at(phases: &[ActionPhase], frame: i64) -> Option<&ActionPhase> {
    phases.iter().find(|p| frame >= p.start.frame() && frame < p.end.frame())
}
