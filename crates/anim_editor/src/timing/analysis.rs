//! Batch analysis and report caching (spec §43 steps 15 and 2).
//!
//! "Batch analysis is read-only and produces artifacts beside the project.
//! A report is part of review, not automatically part of the exported
//! animation."
//!
//! The cache key is (document digest, revision, request digest) — the same
//! content-addressing rule the view cache uses, so a report can never be
//! stale with respect to its inputs, and repeated analysis across threads
//! or cache states yields identical report digests (§43 validation).

use super::arcs::{
    measure_arc_of, ArcReport, ArcThresholds, PlaneTransform, ProjectSample,
};
use super::dope_sheet::validate_window;
use super::error::{TimingError, TimingResult};
use super::review::{
    infer_phases, measure_phases, review_action, LegMeasure, ReviewRules, TimingReport,
};
use super::silhouette::measure_silhouette;
use anim_core::{hash::Canonical, FramePos, NodeId, Rational, SceneId};
use anim_project::property::PropertyValue;
use anim_project::ProjectDocument;
use anim_scene::SceneEvaluator;
use std::collections::BTreeMap;
use std::sync::Arc;

/// A node whose staged path is measured for arc quality.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArcSubject {
    pub node: NodeId,
    /// Property pair supplying the 2D position (defaults are honored by
    /// the evaluator, so a partially keyed channel still measures).
    pub x_property: String,
    pub y_property: String,
}

impl ArcSubject {
    pub fn translation(node: NodeId) -> Self {
        Self {
            node,
            x_property: anim_scene::hierarchy::PROPERTY_TRANSLATION_X.to_string(),
            y_property: anim_scene::hierarchy::PROPERTY_TRANSLATION_Y.to_string(),
        }
    }
}

/// One batch request: what to measure, over which window.
#[derive(Debug, Clone, PartialEq)]
pub struct AnalysisRequest {
    pub scene: SceneId,
    pub start: FramePos,
    pub end: FramePos,
    pub rules: ReviewRules,
    /// Silhouette rasterization edge (0 skips silhouette analysis).
    pub silhouette_resolution: u16,
    /// Frames at which silhouettes are sampled (evenly spread across the
    /// window when empty and `silhouette_resolution > 0`).
    pub silhouette_frames: Vec<FramePos>,
    /// Paths to measure for arc quality (empty skips arcs).
    pub arcs: Vec<ArcSubject>,
    pub arc_thresholds: ArcThresholds,
    /// Project the measured world paths into screen space using this
    /// viewport transform (identity measures world space).
    pub screen: PlaneTransform,
    /// Allow inferred phases to satisfy required legs.
    pub accept_inferred: bool,
    /// Authored channels to infer phases from when no WP20 instance exists.
    pub infer_from: Vec<(NodeId, String)>,
}

impl AnalysisRequest {
    /// A timing-only pass over `[start, end]` with the Level 3 defaults:
    /// no rasterization, no arcs.
    pub fn phases_only(scene: SceneId, start: FramePos, end: FramePos) -> Self {
        Self {
            scene,
            start,
            end,
            rules: ReviewRules::default(),
            silhouette_resolution: 0,
            silhouette_frames: Vec::new(),
            arcs: Vec::new(),
            arc_thresholds: ArcThresholds::default(),
            screen: PlaneTransform::IDENTITY,
            accept_inferred: false,
            infer_from: Vec::new(),
        }
    }

    pub fn validate(&self) -> TimingResult<()> {
        if self.end < self.start {
            return Err(TimingError::Validation(format!(
                "analysis request: end {} before start {}",
                self.end.frame(),
                self.start.frame()
            )));
        }
        self.rules.validate()?;
        self.arc_thresholds.validate()?;
        if !self.screen.is_finite() {
            return Err(TimingError::Validation(
                "analysis request: the screen transform carries nonfinite values".into(),
            ));
        }
        for frame in &self.silhouette_frames {
            if *frame < self.start || *frame > self.end {
                return Err(TimingError::Validation(format!(
                    "analysis request: silhouette frame {} lies outside the window",
                    frame.frame()
                )));
            }
        }
        Ok(())
    }

    /// Canonical digest of the request (rules + window + all options).
    pub fn digest(&self) -> [u8; 32] {
        let mut payload = Vec::new();
        self.scene.append_canonical(&mut payload);
        self.start.append_canonical(&mut payload);
        self.end.append_canonical(&mut payload);
        payload.push(self.silhouette_resolution as u8);
        payload.push((self.silhouette_resolution >> 8) as u8);
        for frame in &self.silhouette_frames {
            frame.append_canonical(&mut payload);
        }
        for subject in &self.arcs {
            subject.node.append_canonical(&mut payload);
            subject.x_property.append_canonical(&mut payload);
            subject.y_property.append_canonical(&mut payload);
        }
        for value in [
            self.arc_thresholds.min_radius,
            self.arc_thresholds.max_turn_radians,
            self.arc_thresholds.collinear_epsilon,
        ] {
            payload.extend_from_slice(&value.to_bits().to_le_bytes());
        }
        for value in [
            self.screen.scale_x,
            self.screen.scale_y,
            self.screen.offset_x,
            self.screen.offset_y,
        ] {
            payload.extend_from_slice(&value.to_bits().to_le_bytes());
        }
        payload.push(u8::from(self.accept_inferred));
        for (node, property) in &self.infer_from {
            node.append_canonical(&mut payload);
            property.append_canonical(&mut payload);
        }
        for (leg, min, max) in &self.rules.windows {
            leg.append_canonical(&mut payload);
            payload.extend_from_slice(&min.to_le_bytes());
            payload.extend_from_slice(&max.to_le_bytes());
        }
        for required in &self.rules.required {
            required.append_canonical(&mut payload);
        }
        payload.push(u8::from(self.rules.accept_inferred));
        anim_core::hash::domain_hash("anim_engine/analysis_request_v1", &payload)
    }
}

/// A cached batch result.
#[derive(Debug, Clone)]
pub struct CachedReport {
    pub report: Arc<TimingReport>,
    pub key: AnalysisKey,
}

/// Cache key: (document digest, revision, request digest).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct AnalysisKey {
    pub document_digest: [u8; 32],
    pub revision: u64,
    pub request_digest: [u8; 32],
}

/// Bounded, deterministic batch-analysis cache.
#[derive(Debug, Default)]
pub struct AnalysisCache {
    entries: BTreeMap<AnalysisKey, Arc<TimingReport>>,
    capacity: usize,
    hits: u64,
    misses: u64,
}

/// Default report bound.
pub const DEFAULT_ANALYSIS_CACHE_CAPACITY: usize = 16;

impl AnalysisCache {
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_ANALYSIS_CACHE_CAPACITY)
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self { entries: BTreeMap::new(), capacity: capacity.max(1), hits: 0, misses: 0 }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn counters(&self) -> (u64, u64) {
        (self.hits, self.misses)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Analyze through the cache. A hit returns the identical `Arc`.
    pub fn analyze(
        &mut self,
        document: &ProjectDocument,
        request: &AnalysisRequest,
    ) -> TimingResult<CachedReport> {
        let key = analysis_key(document, request)?;
        if let Some(report) = self.entries.get(&key) {
            self.hits += 1;
            return Ok(CachedReport { report: Arc::clone(report), key });
        }
        self.misses += 1;
        let report = Arc::new(analyze(document, request)?);
        self.entries.insert(key.clone(), Arc::clone(&report));
        while self.entries.len() > self.capacity {
            let oldest = self
                .entries
                .keys()
                .next()
                .cloned()
                .expect("capacity >= 1 and map nonempty");
            self.entries.remove(&oldest);
        }
        Ok(CachedReport { report, key })
    }
}

/// Compute the cache key for a (document, request) pair.
pub fn analysis_key(
    document: &ProjectDocument,
    request: &AnalysisRequest,
) -> TimingResult<AnalysisKey> {
    request.validate()?;
    let digest = anim_project::schema::document_hash(document)
        .map_err(|e| TimingError::Validation(format!("document hash: {e}")))?;
    Ok(AnalysisKey {
        document_digest: digest.0,
        revision: document.revision.0,
        request_digest: request.digest(),
    })
}

/// Run one batch analysis (read-only; the document is never touched).
pub fn analyze(
    document: &ProjectDocument,
    request: &AnalysisRequest,
) -> TimingResult<TimingReport> {
    request.validate()?;
    let digest = anim_project::schema::document_hash(document)
        .map_err(|e| TimingError::Validation(format!("document hash: {e}")))?;

    // ── Phases: WP20 generated data first, authored inference as support.
    let mut phases: Vec<LegMeasure> =
        measure_phases(document, request.scene, request.start, request.end)?;
    let mut extra_warnings: Vec<super::review::Diagnostic> = Vec::new();
    let rules =
        ReviewRules { accept_inferred: request.accept_inferred, ..request.rules.clone() };
    if phases.is_empty() || request.accept_inferred {
        for (node, property) in &request.infer_from {
            match infer_phases(document, request.scene, *node, property) {
                Ok(inferred) => phases.extend(inferred),
                Err(reason) => extra_warnings.push(super::review::Diagnostic {
                    code: "inference_unavailable".into(),
                    message: format!(
                        "could not infer phases from ({node}, {property}): {reason}"
                    ),
                    at: None,
                }),
            }
        }
    }
    let mut report = review_action(request.scene, digest, &phases, &rules)?;
    report.warnings.append(&mut extra_warnings);

    // ── Silhouettes (CPU, deterministic).
    if request.silhouette_resolution > 0 {
        let frames = if request.silhouette_frames.is_empty() {
            // Sample the window edges and middle.
            let middle =
                request.start.frame() + (request.end.frame() - request.start.frame()) / 2;
            let mut out = vec![request.start];
            for candidate in [middle, request.end.frame()] {
                let frame = FramePos::new(candidate, Rational::zero())
                    .map_err(|e| TimingError::Validation(format!("frame: {e}")))?;
                if !out.contains(&frame) {
                    out.push(frame);
                }
            }
            out
        } else {
            request.silhouette_frames.clone()
        };
        let mut silhouettes = Vec::new();
        for frame in frames {
            let snapshot = SceneEvaluator::evaluate(document, request.scene, frame)
                .map_err(|e| TimingError::Validation(format!("evaluate: {e}")))?;
            silhouettes.push(measure_silhouette(
                &snapshot,
                frame,
                request.silhouette_resolution,
            )?);
        }
        report = super::review::with_silhouettes(report, silhouettes);
    }

    // ── Arcs over the staged node paths.
    if !request.arcs.is_empty() {
        let mut arcs: Vec<ArcReport> = Vec::new();
        for subject in &request.arcs {
            let (samples, skipped) =
                staged_path(document, request.scene, subject, request.start, request.end)?;
            let projected: Vec<ProjectSample> =
                super::arcs::project_samples(&samples, request.screen)?;
            if projected.len() < 3 {
                arcs.push(ArcReport {
                    subject: None,
                    samples: projected.len(),
                    segments: Vec::new(),
                    issues: skipped.clone(),
                    degenerate_frames: Vec::new(),
                    mean_turn_radians: None,
                    min_radius: None,
                    clean: false,
                });
                continue;
            }
            let mut arc = measure_arc_of(
                &projected,
                request.arc_thresholds,
                Some(anim_project::StableId::from_u64(subject.node.0.as_u128() as u64)),
            )?;
            for issue in skipped {
                arc.issues.push(issue);
            }
            arcs.push(arc);
        }
        report = super::review::with_arcs(report, arcs);
    }
    Ok(report)
}

/// The staged world path of one node over the window, sampled on the exact
/// frame grid. Non-numeric or non-evaluable frames are skipped and reported
/// as invalid-sample issues (gaps preserved, never bridged).
fn staged_path(
    document: &ProjectDocument,
    scene: SceneId,
    subject: &ArcSubject,
    start: FramePos,
    end: FramePos,
) -> TimingResult<(Vec<ProjectSample>, Vec<super::arcs::ArcIssue>)> {
    validate_window(start, end, "staged_path")?;
    let rate = anim_core::FrameRate::new(document.frame_rate.num, document.frame_rate.den)
        .map_err(|e| TimingError::Validation(format!("frame rate: {e}")))?;
    // The subject node must exist; an empty track would otherwise be
    // indistinguishable from a node that was deleted.
    {
        let scene_data = document
            .scenes
            .get(&scene)
            .ok_or_else(|| TimingError::MissingScene(scene.to_string()))?;
        if !scene_data.nodes.contains_key(&subject.node) {
            return Err(TimingError::UnknownChannel(format!(
                "arc subject node {} is not in scene {scene}",
                subject.node
            )));
        }
    }
    let x_track = document
        .scenes
        .get(&scene)
        .and_then(|s| s.nodes.get(&subject.node))
        .and_then(|n| n.properties.get(&subject.x_property))
        .cloned()
        .unwrap_or_default();
    let y_track = document
        .scenes
        .get(&scene)
        .and_then(|s| s.nodes.get(&subject.node))
        .and_then(|n| n.properties.get(&subject.y_property))
        .cloned()
        .unwrap_or_default();
    let mut samples = Vec::new();
    let mut issues = Vec::new();
    let mut frame = start;
    loop {
        let time = rate
            .time_of(frame)
            .map_err(|e| TimingError::Validation(format!("time_of: {e}")))?;
        let x =
            anim_scene::properties::evaluate_property(&x_track, &time, &subject.x_property)
                .ok()
                .and_then(number);
        let y =
            anim_scene::properties::evaluate_property(&y_track, &time, &subject.y_property)
                .ok()
                .and_then(number);
        match (x, y) {
            (Some(x), Some(y)) if x.is_finite() && y.is_finite() => {
                samples.push(ProjectSample::new(frame, x, y));
            }
            _ => issues.push(super::arcs::ArcIssue::InvalidSample { at: frame }),
        }
        if frame >= end {
            break;
        }
        frame = FramePos::new(frame.frame() + 1, Rational::zero())
            .map_err(|e| TimingError::Validation(format!("frame step: {e}")))?;
    }
    Ok((samples, issues))
}

fn number(value: PropertyValue) -> Option<f64> {
    match value {
        PropertyValue::Float(v) => Some(v),
        PropertyValue::Int(v) => Some(v as f64),
        _ => None,
    }
}

/// Lowercase hex for a 32-byte digest (no extra crate dependency in the
/// editor; `anim_assets::ContentHash::to_hex` covers document digests).
fn hex32(bytes: &[u8; 32]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    out
}

/// Render a report as the artifact text written beside the project
/// (deterministic: same report bytes, same text).
pub fn render_report(report: &TimingReport) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "WP21 timing report — scene {}\ndocument {}\ndigest {}\n\n",
        report.shot,
        report.document_digest.to_hex(),
        hex32(&report.digest())
    ));
    out.push_str("phases:\n");
    if report.phases.is_empty() {
        out.push_str("  (none measured)\n");
    }
    for phase in &report.phases {
        out.push_str(&format!(
            "  {:<14} {:>4}..{:<4} {:>3} frame(s)  [{}]\n",
            phase.leg,
            phase.start.frame(),
            phase.end.frame(),
            phase.frames,
            phase.source.label()
        ));
    }
    out.push_str("\nrows:\n");
    if report.rows.is_empty() {
        out.push_str("  (no rule matched any measured phase)\n");
    }
    for row in &report.rows {
        out.push_str(&format!(
            "  {:<14} {:<7} measured={:<6} window={}..{}  source={}\n",
            row.leg,
            format!("{:?}", row.verdict),
            row.measured_frames.map(|f| f.to_string()).unwrap_or_else(|| "-".into()),
            row.minimum_frames,
            row.maximum_frames,
            row.source.label()
        ));
    }
    out.push_str("\nsilhouettes:\n");
    for silhouette in &report.silhouettes {
        out.push_str(&format!("  {}\n", super::silhouette::summary_line(silhouette)));
    }
    out.push_str("\narcs:\n");
    for arc in &report.arcs {
        out.push_str(&format!(
            "  samples={:<4} clean={:<5} mean_turn={:?} min_radius={:?}\n",
            arc.samples, arc.clean, arc.mean_turn_radians, arc.min_radius
        ));
    }
    out.push_str("\nwarnings:\n");
    if report.warnings.is_empty() {
        out.push_str("  (none)\n");
    }
    for warning in &report.warnings {
        out.push_str(&format!(
            "  [{}] {}{}\n",
            warning.code,
            warning.message,
            warning.at.map(|f| format!(" (frame {f})")).unwrap_or_default()
        ));
    }
    out
}
