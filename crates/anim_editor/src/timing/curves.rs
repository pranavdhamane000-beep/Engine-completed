//! Curve-editor view model over measured derivative series (spec §43
//! step 5: "Implement curve editor views").
//!
//! The view carries BOTH the raw measurement and a display-normalized
//! copy. Normalization by the maximum absolute value exists only so the
//! panel can draw the curve in a unit box; every reported number stays
//! raw (§43 algorithms).

use super::derivatives::{max_abs, DerivativeKind, DerivativeSeries};
use anim_core::FramePos;

/// One plotted point. `raw` is the measurement; `normalized` is
/// `raw / scale` for display.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CurvePoint {
    pub frame: FramePos,
    pub raw: Option<f64>,
    pub normalized: Option<f64>,
}

/// A drawable curve for one row and one quantity.
#[derive(Debug, Clone, PartialEq)]
pub struct CurveView {
    pub row: super::model::KeyRowId,
    pub property: String,
    pub kind: DerivativeKind,
    pub points: Vec<CurvePoint>,
    /// The divisor used for `normalized` (None when nothing was drawable).
    pub scale: Option<f64>,
    /// Raw extremes, so the panel can label its axis with real numbers.
    pub raw_min: Option<f64>,
    pub raw_max: Option<f64>,
    /// Indices into `points` that are gaps (never connected by the painter).
    pub gaps: Vec<usize>,
}

impl CurveView {
    /// Build the display view from a measured series. A flat series (all
    /// zeros) normalizes to zeros rather than dividing by zero.
    pub fn from_series(series: &DerivativeSeries) -> Self {
        let scale = max_abs(&series.values).filter(|m| *m > 0.0);
        let points: Vec<CurvePoint> = series
            .samples
            .iter()
            .zip(series.values.iter())
            .map(|(sample, value)| CurvePoint {
                frame: sample.frame,
                raw: *value,
                normalized: match (*value, scale) {
                    (Some(v), Some(s)) => Some(v / s),
                    (Some(v), None) => Some(if v == 0.0 { 0.0 } else { v.signum() }),
                    (None, _) => None,
                },
            })
            .collect();
        let mut finite: Vec<f64> = series.values.iter().filter_map(|v| *v).collect();
        finite.sort_by(|a, b| a.total_cmp(b));
        Self {
            row: series.row,
            property: series.property.clone(),
            kind: series.kind,
            points,
            scale,
            raw_min: finite.first().copied(),
            raw_max: finite.last().copied(),
            gaps: series.gaps(),
        }
    }

    /// True when there is nothing to draw.
    pub fn is_empty(&self) -> bool {
        self.points.is_empty() || self.gaps.len() == self.points.len()
    }

    /// Consecutive drawable spans (start, end) index ranges — the painter
    /// strokes one polyline per span so gaps stay visibly broken.
    pub fn spans(&self) -> Vec<(usize, usize)> {
        let mut spans = Vec::new();
        let mut start: Option<usize> = None;
        for (index, point) in self.points.iter().enumerate() {
            if point.raw.is_some() {
                if start.is_none() {
                    start = Some(index);
                }
            } else if let Some(begin) = start.take() {
                spans.push((begin, index - 1));
            }
        }
        if let Some(begin) = start {
            spans.push((begin, self.points.len().saturating_sub(1)));
        }
        spans
    }
}

/// Build curve views for every drawable (numeric, non-empty) row.
pub fn curve_views(
    document: &anim_project::ProjectDocument,
    scene: anim_core::SceneId,
    model: &super::model::DopeSheetModel,
    start: FramePos,
    end: FramePos,
    kind: DerivativeKind,
) -> Vec<(CurveView, Vec<String>)> {
    let mut views = Vec::new();
    for row in &model.rows {
        if row.keys.is_empty() {
            continue;
        }
        match super::derivatives::measure_derivatives(
            document, scene, row, start, end, kind,
        ) {
            Ok(series) => views.push((CurveView::from_series(&series), Vec::new())),
            Err(reason) => {
                // Insufficient samples / non-evaluable rows are reported,
                // never drawn as a flat line.
                views.push((
                    CurveView {
                        row: row.id,
                        property: row.name.clone(),
                        kind,
                        points: Vec::new(),
                        scale: None,
                        raw_min: None,
                        raw_max: None,
                        gaps: Vec::new(),
                    },
                    vec![reason.to_string()],
                ));
            }
        }
    }
    views
}
