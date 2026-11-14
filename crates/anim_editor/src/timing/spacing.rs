//! Spacing charts (spec §43 algorithms).
//!
//! Spacing is measured on the EXACT project timeline and reported RAW:
//! the chart keeps rational frame distances, never display-normalized
//! numbers. Normalization happens only in `curves` for rendering, and the
//! raw values stay in the report (§43: "Normalize by the maximum absolute
//! value only for display; reports retain raw measured spacing").
//!
//! Two keys are the minimum for a spacing measurement; one key returns
//! `InsufficientSamples` rather than an extrapolated chart.

use super::error::{TimingError, TimingResult};
use super::model::{KeyRowId, KeySlot};
use anim_core::{FrameRate, Rational};

/// The spacing between two consecutive keys of one row.
#[derive(Debug, Clone, PartialEq)]
pub struct SpacingGap {
    /// The earlier key.
    pub from: anim_core::FramePos,
    /// The later key.
    pub to: anim_core::FramePos,
    /// Exact frame distance (`to - from` on the timeline, in frames).
    pub frames: Rational,
    /// Whole-frame distance (floor) — what an animator counts on screen.
    pub whole_frames: i64,
    /// The earlier key's outgoing easing was Step, so the pose is HELD
    /// across this gap rather than interpolated.
    pub hold: bool,
}

/// What a spacing measurement could not determine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpacingDiagnostic {
    /// The row carries fewer than two keys — nothing can be measured.
    TooFewKeys { keys: usize },
    /// Two keys share the same frame position (spacing zero).
    CoincidentFrames { frame: i64 },
    /// The exact distance between two key times overflowed the rational
    /// representation; the gap is reported missing, never approximated.
    DistanceOverflow { from: i64, to: i64 },
}

/// A raw spacing measurement for one row.
#[derive(Debug, Clone, PartialEq)]
pub struct SpacingChart {
    pub row: KeyRowId,
    pub gaps: Vec<SpacingGap>,
    /// Tightest exact spacing (None when no gaps).
    pub min_frames: Option<Rational>,
    pub max_frames: Option<Rational>,
    /// Exact arithmetic mean of the gap lengths.
    pub mean_frames: Option<Rational>,
    /// Every gap is exactly equal — even spacing (a readable-motion signal,
    /// NOT a quality judgement).
    pub uniform: bool,
    pub diagnostics: Vec<SpacingDiagnostic>,
}

impl SpacingChart {
    /// True when the measurement is usable for display.
    pub fn has_samples(&self) -> bool {
        !self.gaps.is_empty()
    }
}

/// Measure key-to-key spacing on the exact grid (spec §43
/// `measure_spacing`).
///
/// `keys` are one row's canonical slots; the function sorts defensively so
/// a shuffled input yields the identical chart. The returned chart's `row`
/// is a placeholder — this entry point sees keys, not rows; use
/// [`measure_row_spacing`] to stamp the chart with its row identity.
pub fn measure_spacing(keys: &[KeySlot], rate: FrameRate) -> SpacingChart {
    let mut sorted: Vec<KeySlot> = keys.to_vec();
    sorted.sort_unstable_by(|a, b| a.time.cmp(&b.time).then_with(|| a.key.0.cmp(&b.key.0)));
    let mut chart = SpacingChart {
        row: KeyRowId(0),
        gaps: Vec::new(),
        min_frames: None,
        max_frames: None,
        mean_frames: None,
        uniform: false,
        diagnostics: Vec::new(),
    };
    if sorted.len() < 2 {
        chart.diagnostics.push(SpacingDiagnostic::TooFewKeys { keys: sorted.len() });
        return chart;
    }
    for pair in sorted.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        // Exact frame distance: (t_b - t_a) * fps on the same rational
        // clock the evaluator uses.
        match exact_frame_distance(&a.time, &b.time, &rate) {
            Ok(frames) => {
                // A floor that does not fit i64 is an overflow, NOT a
                // zero spacing: `unwrap_or(0)` used to publish
                // whole_frames = 0 and fabricate a CoincidentFrames
                // reading for times that are astronomically far apart.
                let whole = match frames.floor_to_i64() {
                    Ok(w) => w,
                    Err(_) => {
                        chart.diagnostics.push(SpacingDiagnostic::DistanceOverflow {
                            from: a.frame.frame(),
                            to: b.frame.frame(),
                        });
                        continue;
                    }
                };
                if whole == 0 {
                    chart.diagnostics.push(SpacingDiagnostic::CoincidentFrames {
                        frame: a.frame.frame(),
                    });
                }
                chart.gaps.push(SpacingGap {
                    from: a.frame,
                    to: b.frame,
                    frames,
                    whole_frames: whole,
                    hold: a.flags.contains(super::model::KeyFlags::STEPPED),
                });
            }
            Err(diagnostic) => chart.diagnostics.push(diagnostic),
        }
    }
    if chart.gaps.is_empty() {
        return chart;
    }
    let mut frames: Vec<Rational> = chart.gaps.iter().map(|g| g.frames).collect();
    frames.sort_unstable();
    chart.min_frames = frames.first().copied();
    chart.max_frames = frames.last().copied();
    chart.uniform = chart.min_frames == chart.max_frames;
    chart.mean_frames = mean_frames(&frames);
    chart
}

/// Exact arithmetic mean of the gap lengths; None when any step would
/// overflow (never a silently rounded average).
fn mean_frames(frames: &[Rational]) -> Option<Rational> {
    let count = Rational::new(frames.len() as i128, 1).ok()?;
    let mut sum = Rational::zero();
    for f in frames {
        sum = sum.checked_add(*f).ok()?;
    }
    sum.checked_div(count).ok()
}

/// Exact frame distance between two timeline times: `(b - a) * fps`.
fn exact_frame_distance(
    a: &Rational,
    b: &Rational,
    rate: &FrameRate,
) -> Result<Rational, SpacingDiagnostic> {
    let overflow = || SpacingDiagnostic::DistanceOverflow {
        from: a.to_f64() as i64,
        to: b.to_f64() as i64,
    };
    let delta = b.checked_sub(*a).map_err(|_| overflow())?;
    let fps = Rational::new(rate.num as i128, rate.den as i128).map_err(|_| overflow())?;
    delta.checked_mul(fps).map_err(|_| overflow())
}

/// Measure one row and stamp the chart with its identity.
pub fn measure_row_spacing(row: &super::model::KeyRow, rate: FrameRate) -> SpacingChart {
    let mut chart = measure_spacing(&row.keys, rate);
    chart.row = row.id;
    chart
}

/// The spec-shaped entry point (`measure_spacing(keys, rate)`) surfaced as
/// a Result so callers can stop on an unusable row instead of rendering an
/// empty chart.
pub fn try_measure_spacing(
    keys: &[KeySlot],
    rate: FrameRate,
) -> TimingResult<SpacingChart> {
    if keys.len() < 2 {
        return Err(TimingError::InsufficientSamples(keys.len(), 2));
    }
    let chart = measure_spacing(keys, rate);
    if chart.gaps.is_empty() {
        // The refusal must name what actually happened. Counting
        // overflow diagnostics and passing that number as "samples
        // available" claimed an empty row was merely short of samples.
        let overflows = chart
            .diagnostics
            .iter()
            .filter(|d| matches!(d, SpacingDiagnostic::DistanceOverflow { .. }))
            .count();
        if overflows > 0 {
            return Err(TimingError::Validation(format!(
                "spacing: {overflows} key distance(s) overflowed the frame representation; \
                 nothing measurable remained"
            )));
        }
        return Err(TimingError::InsufficientSamples(keys.len(), 2));
    }
    Ok(chart)
}
