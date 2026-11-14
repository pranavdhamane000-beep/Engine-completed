//! Velocity / acceleration measurement on the exact animation grid
//! (spec §43 algorithms — "Derivative measurement").
//!
//! The spec pins the algorithm: sample channel values on the exact tick
//! grid, then
//!
//! ```text
//! velocity[i]      = value[i+1] - value[i]
//! acceleration[i]  = velocity[i+1] - velocity[i]
//! ```
//!
//! Sampling reuses `anim_scene::properties::evaluate_property`, i.e. the
//! SAME versioned EASING_V1 the evaluator and the renderer use — the
//! editor never carries a second interpolation implementation.
//!
//! Nonfinite or non-numeric samples are marked invalid and their gaps are
//! PRESERVED: a missing sample never poisons normalization and is never
//! bridged by extrapolation (§43 error handling).

use super::error::{TimingError, TimingResult};
use super::model::{ChannelOwner, KeyRow};
use anim_core::{FramePos, FrameRate, Rational, SceneId};
use anim_project::ProjectDocument;
use anim_scene::properties::evaluate_property;

/// Which measured quantity a curve/derivative request refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DerivativeKind {
    /// The sampled value itself.
    Position,
    /// First difference of adjacent samples.
    Velocity,
    /// First difference of adjacent velocities.
    Acceleration,
}

impl DerivativeKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Position => "value",
            Self::Velocity => "velocity",
            Self::Acceleration => "acceleration",
        }
    }

    /// Samples required before this quantity can be measured at all.
    pub const fn min_samples(self) -> usize {
        match self {
            Self::Position => 1,
            Self::Velocity => 2,
            Self::Acceleration => 3,
        }
    }
}

/// One sampled grid point. `value` is None when the channel was not a
/// finite number there; the slot is still reported so callers can show the
/// gap.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridSample {
    pub frame: FramePos,
    pub value: Option<f64>,
}

/// Why a sample could not carry a number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SampleDiagnostic {
    /// The channel's authored value is Bool/Text — not a measurable
    /// quantity. The row is reported once, not per sample.
    NonNumericChannel { property: String },
    /// Evaluation failed (empty track without default, or a malformed
    /// key list) — the frame stays a gap.
    EvaluationFailed { frame: i64, reason: String },
    /// A finite authored value became nonfinite through interpolation.
    NonfiniteValue { frame: i64 },
}

/// A measured derivative series for one row over one window.
#[derive(Debug, Clone, PartialEq)]
pub struct DerivativeSeries {
    pub row: super::model::KeyRowId,
    pub property: String,
    pub kind: DerivativeKind,
    /// Sampled positions (canonical frame order, window-inclusive).
    pub samples: Vec<GridSample>,
    /// The measured quantity, aligned to `samples` for `Position` and
    /// short by one (velocity) or two (acceleration) entries otherwise.
    pub values: Vec<Option<f64>>,
    pub diagnostics: Vec<SampleDiagnostic>,
}

impl DerivativeSeries {
    /// Indices of the gaps (invalid samples) for the UI to hatch.
    pub fn gaps(&self) -> Vec<usize> {
        self.samples
            .iter()
            .enumerate()
            .filter(|(_, s)| s.value.is_none())
            .map(|(i, _)| i)
            .collect()
    }

    /// True when the series is usable for display.
    pub fn has_samples(&self) -> bool {
        self.values.iter().any(|v| v.is_some())
    }
}

/// A finite number for the measurable value kinds; None for Bool/Text,
/// which are not quantities (a step channel of flags is a legitimate
/// animation, it just cannot be differentiated).
fn numeric(value: &anim_project::property::PropertyValue) -> Option<f64> {
    match value {
        anim_project::property::PropertyValue::Float(f) => Some(*f),
        anim_project::property::PropertyValue::Int(i) => Some(*i as f64),
        anim_project::property::PropertyValue::Bool(_)
        | anim_project::property::PropertyValue::Text(_) => None,
    }
}

/// Sample one row on the exact grid `[start, end]` (both inclusive).
///
/// The grid is the project's own frame clock: frame `n` is sampled at
/// `rate.time_of(n)`, exactly as the evaluator does.
pub fn sample_row(
    document: &ProjectDocument,
    scene: SceneId,
    row: &KeyRow,
    start: FramePos,
    end: FramePos,
) -> TimingResult<DerivativeSeries> {
    if end < start {
        return Err(TimingError::Validation(format!(
            "sample_row: end {} before start {}",
            end.frame(),
            start.frame()
        )));
    }
    let rate = FrameRate::new(document.frame_rate.num, document.frame_rate.den)
        .map_err(|e| TimingError::Validation(format!("frame rate: {e}")))?;
    let mut samples = Vec::new();
    let mut diagnostics = Vec::new();
    let mut non_numeric_reported = false;

    // Face rows have no node property track; their values live on the
    // scene-level face timeline and are reported as gaps here (the face
    // solver owns that evaluation — spec §41).
    let track = match row.channel.owner {
        ChannelOwner::Node(node) => document
            .scenes
            .get(&scene)
            .and_then(|s| s.nodes.get(&node))
            .and_then(|n| n.properties.get(&row.name))
            .cloned(),
        ChannelOwner::Face(_) => None,
    };
    let Some(track) = track else {
        return Ok(DerivativeSeries {
            row: row.id,
            property: row.name.clone(),
            kind: DerivativeKind::Position,
            samples: Vec::new(),
            values: Vec::new(),
            diagnostics: vec![SampleDiagnostic::EvaluationFailed {
                frame: start.frame(),
                reason: format!(
                    "'{}' is not a node property track (face channels are evaluated by the face solver)",
                    row.name
                ),
            }],
        });
    };

    let mut frame = start;
    loop {
        let time = rate
            .time_of(frame)
            .map_err(|e| TimingError::Validation(format!("time_of: {e}")))?;
        match evaluate_property(&track, &time, &row.name) {
            Ok(property_value) => match numeric(&property_value) {
                Some(value) if value.is_finite() => {
                    samples.push(GridSample { frame, value: Some(value) });
                }
                Some(_) => {
                    samples.push(GridSample { frame, value: None });
                    diagnostics
                        .push(SampleDiagnostic::NonfiniteValue { frame: frame.frame() });
                }
                None => {
                    samples.push(GridSample { frame, value: None });
                    if !non_numeric_reported {
                        non_numeric_reported = true;
                        diagnostics.push(SampleDiagnostic::NonNumericChannel {
                            property: row.name.clone(),
                        });
                    }
                }
            },
            Err(reason) => {
                samples.push(GridSample { frame, value: None });
                diagnostics.push(SampleDiagnostic::EvaluationFailed {
                    frame: frame.frame(),
                    reason: reason.to_string(),
                });
            }
        }
        if frame >= end {
            break;
        }
        frame = FramePos::new(frame.frame() + 1, Rational::zero())
            .map_err(|e| TimingError::Validation(format!("frame step: {e}")))?;
    }

    let values: Vec<Option<f64>> = samples.iter().map(|s| s.value).collect();
    Ok(DerivativeSeries {
        row: row.id,
        property: row.name.clone(),
        kind: DerivativeKind::Position,
        samples,
        values,
        diagnostics,
    })
}

/// First difference: `out[i] = v[i+1] - v[i]`. A pair with any missing
/// side produces a missing entry (no bridging).
pub fn first_difference(values: &[Option<f64>]) -> Vec<Option<f64>> {
    values
        .windows(2)
        .map(|w| match (w[0], w[1]) {
            (Some(a), Some(b)) => Some(b - a),
            _ => None,
        })
        .collect()
}

/// Second difference measured FROM adjacent velocity values, as §43
/// specifies (a difference of differences, not a re-derivation from
/// positions).
pub fn second_difference(values: &[Option<f64>]) -> Vec<Option<f64>> {
    first_difference(&first_difference(values))
}

/// Re-express a Position series as velocity or acceleration.
///
/// Returns `InsufficientSamples` (never a partial or extrapolated series)
/// when the window holds too few VALID samples for the requested quantity.
pub fn differentiate(
    position: &DerivativeSeries,
    kind: DerivativeKind,
) -> TimingResult<DerivativeSeries> {
    if position.samples.len() < kind.min_samples() {
        return Err(TimingError::InsufficientSamples(
            position.samples.len(),
            kind.min_samples(),
        ));
    }
    let values = match kind {
        DerivativeKind::Position => position.values.clone(),
        DerivativeKind::Velocity => first_difference(&position.values),
        DerivativeKind::Acceleration => second_difference(&position.values),
    };
    let valid = values.iter().filter(|v| v.is_some()).count();
    if valid == 0 {
        return Err(TimingError::InsufficientSamples(0, 1));
    }
    Ok(DerivativeSeries {
        row: position.row,
        property: position.property.clone(),
        kind,
        // The derived quantity is aligned to the LATER end of each pair
        // (velocity[i] describes the interval ENDING at samples[i+1]).
        samples: position
            .samples
            .iter()
            .skip(position.samples.len() - values.len())
            .copied()
            .collect(),
        values,
        diagnostics: position.diagnostics.clone(),
    })
}

/// Maximum absolute value of a series — the DISPLAY scale factor only.
/// Raw values stay in the series; normalization never mutates them.
pub fn max_abs(values: &[Option<f64>]) -> Option<f64> {
    values.iter().filter_map(|v| *v).fold(None::<f64>, |acc, v| {
        let magnitude = v.abs();
        Some(acc.map_or(magnitude, |a: f64| a.max(magnitude)))
    })
}

/// Sample AND differentiate in one call (the common view path).
pub fn measure_derivatives(
    document: &ProjectDocument,
    scene: SceneId,
    row: &KeyRow,
    start: FramePos,
    end: FramePos,
    kind: DerivativeKind,
) -> TimingResult<DerivativeSeries> {
    let position = sample_row(document, scene, row, start, end)?;
    if kind == DerivativeKind::Position {
        return Ok(position);
    }
    differentiate(&position, kind)
}
