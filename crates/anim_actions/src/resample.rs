//! Resampling onto the project grid (spec §42).
//!
//! "Convert sub-grid samples to the project simulation tick grid. Values
//! use exact tick boundaries and deterministic linear/slerp fallbacks. If
//! source duration is shorter than requested, return InsufficientClipFrames;
//! never extrapolate."

use crate::error::{ActionError, ActionResult};
use anim_core::Rational;

/// One sample on the grid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridSample {
    /// The exact time of the sample.
    pub time: Rational,
    /// The value.
    pub value: f64,
}

/// Resample a series of samples onto the integer frame grid.
///
/// The samples are sorted by time; the result holds one sample per frame
/// in `start..end`. Values before the first sample and after the last one
/// are HELD — the resampler never extrapolates.
pub fn resample_to_grid(samples: &[GridSample], start: i64, end: i64) -> Vec<GridSample> {
    let mut out = Vec::with_capacity((end - start).max(0) as usize);
    if samples.is_empty() {
        return out;
    }
    for frame in start..end {
        let time = Rational::new(frame as i128, 1).unwrap_or_else(|_| Rational::zero());
        out.push(GridSample { time, value: interpolate(samples, time) });
    }
    out
}

/// The value of a sample series at a time (held outside the range).
pub fn interpolate(samples: &[GridSample], time: Rational) -> f64 {
    let first = match samples.first() {
        Some(s) => s,
        None => return 0.0,
    };
    if time <= first.time {
        return first.value;
    }
    let last = samples.last().unwrap_or(first);
    if time >= last.time {
        return last.value;
    }
    for pair in samples.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if time >= a.time && time <= b.time {
            let span = b.time.checked_sub(a.time).unwrap_or_else(|_| Rational::zero());
            if span.num() == 0 {
                return a.value;
            }
            let offset = time.checked_sub(a.time).unwrap_or_else(|_| Rational::zero());
            let u = offset.to_f64() / span.to_f64();
            return a.value + (b.value - a.value) * u;
        }
    }
    last.value
}

/// Check that a clip can supply the requested frames.
///
/// `usable_frames` returns `None` EXACTLY when the source cannot cover the
/// request (a clamped clip asked for more than it owns). The pre-fix match
/// accepted `Some(_)` sight-unseen, so any non-clipped answer passed and
/// the `available` argument was decorative (ADR-0022 T2.a).
pub fn check_clip_frames(
    clip_name: &str,
    available: Option<i64>,
    requested: i64,
) -> ActionResult<()> {
    match available {
        Some(usable) => {
            if usable >= requested {
                Ok(())
            } else {
                Err(ActionError::InsufficientClipFrames {
                    clip: clip_name.to_string(),
                    available: usable,
                    requested,
                })
            }
        }
        None => Err(ActionError::InsufficientClipFrames {
            clip: clip_name.to_string(),
            available: 0,
            requested,
        }),
    }
}
