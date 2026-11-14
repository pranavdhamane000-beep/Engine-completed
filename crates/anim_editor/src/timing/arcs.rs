//! Arc analysis (spec §43 algorithms — "Arc check").
//!
//! "For a joint, project world positions to screen space across a frame
//! range. Calculate curvature from consecutive triples and compare
//! radius/turn changes against thresholds. Collinear triples are reported
//! as degenerate samples, not errors."
//!
//! Measurement happens in whatever 2D space the caller supplies. The
//! editor passes the viewport's camera transform so the arc is checked in
//! SCREEN space (that is what the audience sees); the same code measures
//! world space when given the identity transform. Nothing here reads the
//! render crate — the transform is data, constructed from the camera the
//! evaluator published.

use super::error::{TimingError, TimingResult};
use anim_core::FramePos;
use anim_project::StableId;

/// One measured position of a moving point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProjectSample {
    pub frame: FramePos,
    /// Position in the measurement space (screen or world).
    pub x: f64,
    pub y: f64,
}

impl ProjectSample {
    pub fn new(frame: FramePos, x: f64, y: f64) -> Self {
        Self { frame, x, y }
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

/// An affine 2D transform applied before measurement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaneTransform {
    pub scale_x: f64,
    pub scale_y: f64,
    pub offset_x: f64,
    pub offset_y: f64,
}

impl PlaneTransform {
    /// No projection: measure in the input space directly.
    pub const IDENTITY: Self =
        Self { scale_x: 1.0, scale_y: 1.0, offset_x: 0.0, offset_y: 0.0 };

    pub const fn new(scale_x: f64, scale_y: f64, offset_x: f64, offset_y: f64) -> Self {
        Self { scale_x, scale_y, offset_x, offset_y }
    }

    pub fn apply(self, sample: ProjectSample) -> ProjectSample {
        ProjectSample {
            frame: sample.frame,
            x: sample.x * self.scale_x + self.offset_x,
            y: sample.y * self.scale_y + self.offset_y,
        }
    }

    pub fn is_finite(self) -> bool {
        [self.scale_x, self.scale_y, self.offset_x, self.offset_y]
            .iter()
            .all(|value| value.is_finite())
    }
}

/// Thresholds a measured arc is compared against (§43: radius and turn
/// change). All comparisons are `<=` against the measured deviation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArcThresholds {
    /// Minimum acceptable path radius, in measurement-space units. A
    /// tighter curve than this reads as a corner.
    pub min_radius: f64,
    /// Maximum acceptable turn per sample, in radians.
    pub max_turn_radians: f64,
    /// Cross-product magnitude below which three samples are treated as
    /// COLLINEAR (a degenerate sample, not an error).
    pub collinear_epsilon: f64,
}

impl Default for ArcThresholds {
    fn default() -> Self {
        Self {
            min_radius: 1.0e-3,
            max_turn_radians: std::f64::consts::FRAC_PI_6,
            collinear_epsilon: 1.0e-9,
        }
    }
}

impl ArcThresholds {
    pub fn validate(&self) -> TimingResult<()> {
        if !self.min_radius.is_finite() || self.min_radius < 0.0 {
            return Err(TimingError::Validation(format!(
                "arc thresholds: min_radius must be finite and >= 0, got {}",
                self.min_radius
            )));
        }
        if !self.max_turn_radians.is_finite() || self.max_turn_radians <= 0.0 {
            return Err(TimingError::Validation(format!(
                "arc thresholds: max_turn_radians must be finite and > 0, got {}",
                self.max_turn_radians
            )));
        }
        if !self.collinear_epsilon.is_finite() || self.collinear_epsilon < 0.0 {
            return Err(TimingError::Validation(
                "arc thresholds: collinear_epsilon must be finite and >= 0".into(),
            ));
        }
        Ok(())
    }
}

/// Why one triple could not produce a curvature measurement.
#[derive(Debug, Clone, PartialEq)]
pub enum ArcIssue {
    /// Three collinear (or coincident) samples: no unique circle exists.
    DegenerateCollinear { at: FramePos },
    /// The measured radius is tighter than the threshold.
    TooTight { at: FramePos, radius: f64, limit: f64 },
    /// The turn between segments exceeds the threshold.
    SharpTurn { at: FramePos, turn: f64, limit: f64 },
    /// A nonfinite sample; the gap is preserved, never bridged.
    InvalidSample { at: FramePos },
}

/// One measured triple.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArcSegment {
    pub at: FramePos,
    /// Circumradius of the through-circle; None when degenerate.
    pub radius: Option<f64>,
    /// Turn angle between the incoming and outgoing segment, radians.
    pub turn_radians: f64,
    pub degenerate: bool,
}

/// The arc measurement for one tracked point.
#[derive(Debug, Clone, PartialEq)]
pub struct ArcReport {
    /// Identifies what was measured (the caller's label; e.g. a bone id).
    pub subject: Option<StableId>,
    pub samples: usize,
    pub segments: Vec<ArcSegment>,
    pub issues: Vec<ArcIssue>,
    /// Frames excluded as degenerate (spec: reported, never an error).
    pub degenerate_frames: Vec<FramePos>,
    /// Mean absolute turn over the measurable segments (raw, radians).
    pub mean_turn_radians: Option<f64>,
    /// Minimum measured radius over the non-degenerate segments.
    pub min_radius: Option<f64>,
    /// True when no issue was raised.
    pub clean: bool,
}

/// Circumradius of the circle through three points; None when the points
/// are collinear or coincident (the cross-product denominator vanishes).
fn circumradius(a: ProjectSample, b: ProjectSample, c: ProjectSample) -> Option<f64> {
    let ab = ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt();
    let bc = ((c.x - b.x).powi(2) + (c.y - b.y).powi(2)).sqrt();
    let ca = ((a.x - c.x).powi(2) + (a.y - c.y).powi(2)).sqrt();
    if !(ab.is_finite() && bc.is_finite() && ca.is_finite()) {
        return None;
    }
    // Twice the triangle area, from the cross product.
    let cross = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    if cross.abs() < 1.0e-12 || ab == 0.0 || bc == 0.0 || ca == 0.0 {
        return None;
    }
    let area = cross.abs() / 2.0;
    Some((ab * bc * ca) / (4.0 * area))
}

/// Unsigned turn angle between the two segments meeting at `b`.
fn turn_angle(a: ProjectSample, b: ProjectSample, c: ProjectSample) -> Option<f64> {
    let v1 = (b.x - a.x, b.y - a.y);
    let v2 = (c.x - b.x, c.y - b.y);
    let len_in = v1.0.hypot(v1.1);
    let len_out = v2.0.hypot(v2.1);
    if len_in == 0.0 || len_out == 0.0 || !len_in.is_finite() || !len_out.is_finite() {
        return None;
    }
    let dot = (v1.0 * v2.0 + v1.1 * v2.1) / (len_in * len_out);
    Some(dot.clamp(-1.0, 1.0).acos())
}

/// Measure the arc of a tracked point (spec §43 `measure_arc`).
///
/// Fewer than three samples cannot describe curvature: the result is an
/// `InsufficientSamples` error, never an extrapolated report.
pub fn measure_arc(
    path: &[ProjectSample],
    thresholds: ArcThresholds,
) -> TimingResult<ArcReport> {
    measure_arc_of(path, thresholds, None)
}

/// [`measure_arc`] with a subject label (the bone/socket being tracked).
pub fn measure_arc_of(
    path: &[ProjectSample],
    thresholds: ArcThresholds,
    subject: Option<StableId>,
) -> TimingResult<ArcReport> {
    thresholds.validate()?;
    if path.len() < 3 {
        return Err(TimingError::InsufficientSamples(path.len(), 3));
    }
    let mut segments = Vec::with_capacity(path.len() - 2);
    let mut issues = Vec::new();
    let mut degenerate_frames = Vec::new();
    let mut turns = Vec::new();
    let mut radii = Vec::new();

    // Report every nonfinite sample ONCE, then exclude any triple that
    // touches one: the gap stays a gap and is never bridged.
    let mut invalid = vec![false; path.len()];
    for (index, point) in path.iter().enumerate() {
        if !point.is_finite() {
            invalid[index] = true;
            issues.push(ArcIssue::InvalidSample { at: point.frame });
        }
    }

    for (offset, triple) in path.windows(3).enumerate() {
        if invalid[offset] || invalid[offset + 1] || invalid[offset + 2] {
            continue;
        }
        let (a, b, c) = (triple[0], triple[1], triple[2]);
        let radius = circumradius(a, b, c);
        let turn = turn_angle(a, b, c);
        // A measurable turn counts toward the statistic even when the
        // through-circle does not exist (a straight run still has a
        // direction), but its radius stays unreported.
        if let Some(turn) = turn {
            turns.push(turn);
        }
        let Some(radius) = radius else {
            // Collinear / coincident: a DEGENERATE sample, not an error.
            segments.push(ArcSegment {
                at: b.frame,
                radius: None,
                turn_radians: turn.unwrap_or(0.0),
                degenerate: true,
            });
            degenerate_frames.push(b.frame);
            issues.push(ArcIssue::DegenerateCollinear { at: b.frame });
            continue;
        };
        segments.push(ArcSegment {
            at: b.frame,
            radius: Some(radius),
            turn_radians: turn.unwrap_or(0.0),
            degenerate: false,
        });
        radii.push(radius);
        if radius < thresholds.min_radius {
            issues.push(ArcIssue::TooTight {
                at: b.frame,
                radius,
                limit: thresholds.min_radius,
            });
        }
        // A turn of PI means the path reverses; a straight-through sample
        // turns by ~0. Only excess beyond the limit is reported.
        if turn.is_some_and(|turn| turn > thresholds.max_turn_radians) {
            issues.push(ArcIssue::SharpTurn {
                at: b.frame,
                turn: turn.unwrap_or(0.0),
                limit: thresholds.max_turn_radians,
            });
        }
    }

    // Degenerate (collinear) samples alone do NOT make an arc unclean:
    // §43 requires them to be reported, not treated as errors.
    let blocking =
        issues.iter().any(|issue| !matches!(issue, ArcIssue::DegenerateCollinear { .. }));
    Ok(ArcReport {
        subject,
        samples: path.len(),
        mean_turn_radians: if turns.is_empty() {
            None
        } else {
            Some(turns.iter().sum::<f64>() / turns.len() as f64)
        },
        min_radius: radii
            .iter()
            .copied()
            .fold(None::<f64>, |acc, r| Some(acc.map_or(r, |a| a.min(r)))),
        segments,
        degenerate_frames,
        issues,
        clean: !blocking,
    })
}

/// Screen-space samples for a world-space track, projected by the viewport
/// transform the caller derived from the active camera.
pub fn project_samples(
    path: &[ProjectSample],
    transform: PlaneTransform,
) -> TimingResult<Vec<ProjectSample>> {
    if !transform.is_finite() {
        return Err(TimingError::Validation(
            "project_samples: the camera transform carries nonfinite values".into(),
        ));
    }
    Ok(path.iter().map(|s| transform.apply(*s)).collect())
}
