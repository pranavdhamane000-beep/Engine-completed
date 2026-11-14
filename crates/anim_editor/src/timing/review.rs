//! Level 3 action review (spec §43 algorithms — "Action review").
//!
//! "Measure anticipation, action and recovery durations from WP20 phases
//! where present. If only authored keys exist, infer phases as suggestions
//! with lower confidence. The report must distinguish authored, generated
//! and inferred data."
//!
//! The tools MEASURE and ORGANIZE motion. A row's verdict is a comparison
//! against the caller's rules — it is never a claim that the animation is
//! good, and §43's acceptance wording is explicit that no automatic
//! aesthetic judgement is made here.

use super::arcs::ArcReport;
use super::dope_sheet::validate_window;
use super::error::{TimingError, TimingResult};
use super::silhouette::SilhouetteReport;
use anim_core::{FramePos, FrameRate, MechanicInstanceId, Rational, SceneId};
use anim_project::ProjectDocument;
use anim_scene::SceneSnapshot;
use serde::{Deserialize, Serialize};

/// Where a measured piece of timing data came from (§43: the report must
/// distinguish these three).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PhaseSource {
    /// Animator-keyed data.
    Authored,
    /// WP20 mechanic bake output (provenance-backed).
    Generated,
    /// Inferred by this analysis from key distribution — a SUGGESTION with
    /// the lowest confidence, never editable data.
    Inferred,
}

impl PhaseSource {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Authored => "authored",
            Self::Generated => "generated",
            Self::Inferred => "inferred",
        }
    }

    /// Higher is more trustworthy. Inferred rows are always flagged so a
    /// reviewer knows the tool guessed.
    pub const fn confidence(self) -> u8 {
        match self {
            Self::Authored => 3,
            Self::Generated => 2,
            Self::Inferred => 1,
        }
    }
}

/// A measured phase of one action.
#[derive(Debug, Clone, PartialEq)]
pub struct LegMeasure {
    pub instance: Option<MechanicInstanceId>,
    /// The leg name (WP20 `ActionPhaseLeg` label, or the inferred bucket).
    pub leg: String,
    pub source: PhaseSource,
    pub start: FramePos,
    pub end: FramePos,
    /// Inclusive frame span.
    pub frames: i64,
}

/// One rule verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Verdict {
    /// Within the declared window.
    Pass,
    /// Shorter than the minimum.
    Short,
    /// Longer than the maximum.
    Long,
    /// The rule names a phase that no data supports.
    Missing,
}

/// A review row: one measured phase against one rule.
#[derive(Debug, Clone, PartialEq)]
pub struct ReviewRow {
    pub subject: String,
    pub leg: String,
    pub verdict: Verdict,
    pub measured_frames: Option<i64>,
    pub minimum_frames: i64,
    pub maximum_frames: i64,
    pub source: PhaseSource,
}

/// A diagnostic line for the report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub code: String,
    pub message: String,
    #[serde(default)]
    pub at: Option<i64>,
}

/// The Level 3 review rules (spec §39.5 reading order: anticipation →
/// contact → follow-through → recovery).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewRules {
    /// Leg name → (minimum frames, maximum frames). A leg absent from this
    /// map is not checked.
    pub windows: Vec<(String, i64, i64)>,
    /// Legs whose presence is required for the scene to read at all.
    pub required: Vec<String>,
    /// When true, inferred phases may satisfy a required leg (still
    /// reported with `PhaseSource::Inferred`).
    pub accept_inferred: bool,
}

impl Default for ReviewRules {
    /// The bundled Level 3 defaults (`assets/timing/checklists/
    /// level3_action.json`). A test pins these two representations
    /// together, so the shipped checklist and the compiled default can
    /// never drift apart silently.
    fn default() -> Self {
        let leg = |name: &str, min: i64, max: i64| (name.to_string(), min, max);
        Self {
            windows: vec![
                leg("Anticipation", 2, 12),
                leg("Windup", 1, 10),
                leg("Strike", 1, 8),
                leg("Contact", 1, 6),
                leg("FollowThrough", 2, 16),
                leg("Settle", 1, 12),
                leg("Recovery", 2, 24),
            ],
            required: vec![
                "Anticipation".into(),
                "Contact".into(),
                "FollowThrough".into(),
                "Recovery".into(),
            ],
            accept_inferred: false,
        }
    }
}

/// The bundled Level 3 action checklist (spec §43 file list).
pub const LEVEL3_CHECKLIST_JSON: &str =
    include_str!("../../../../assets/timing/checklists/level3_action.json");

/// Supported checklist file schema version.
pub const CHECKLIST_VERSION: u32 = 1;

/// One non-blocking review line of the shipped checklist.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChecklistItem {
    pub id: String,
    pub text: String,
    pub source: String,
    #[serde(default)]
    pub blocking: bool,
}

/// The checklist document shape.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChecklistFile {
    pub version: u32,
    pub name: String,
    pub rules: ReviewRulesFile,
    #[serde(default)]
    pub checks: Vec<ChecklistItem>,
}

/// The `rules` block, written for humans: `{ leg, min_frames, max_frames }`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewRulesFile {
    pub windows: Vec<WindowFile>,
    pub required: Vec<String>,
    #[serde(default)]
    pub accept_inferred: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowFile {
    pub leg: String,
    pub min_frames: i64,
    pub max_frames: i64,
}

impl ReviewRulesFile {
    pub fn to_rules(&self) -> ReviewRules {
        ReviewRules {
            windows: self
                .windows
                .iter()
                .map(|w| (w.leg.clone(), w.min_frames, w.max_frames))
                .collect(),
            required: self.required.clone(),
            accept_inferred: self.accept_inferred,
        }
    }
}

/// Parse a checklist document into review rules. An unsupported version or
/// a malformed shape is a typed error — the review never falls back to
/// silent defaults.
pub fn load_checklist(json: &str) -> TimingResult<(ReviewRules, Vec<ChecklistItem>)> {
    let file: ChecklistFile = serde_json::from_str(json)
        .map_err(|e| TimingError::Validation(format!("checklist: {e}")))?;
    if file.version != CHECKLIST_VERSION {
        return Err(TimingError::Validation(format!(
            "checklist '{}': unsupported version {} (expected {CHECKLIST_VERSION})",
            file.name, file.version
        )));
    }
    let rules = file.rules.to_rules();
    rules.validate()?;
    Ok((rules, file.checks))
}

/// The shipped Level 3 rules (parsed from the bundled JSON at compile
/// time, so the asset is verified by every build).
pub fn level3_rules() -> (ReviewRules, Vec<ChecklistItem>) {
    load_checklist(LEVEL3_CHECKLIST_JSON)
        .expect("the bundled level3_action.json is part of the build")
}

impl ReviewRules {
    pub fn validate(&self) -> TimingResult<()> {
        for (leg, min, max) in &self.windows {
            if leg.is_empty() {
                return Err(TimingError::Validation("review rules: empty leg name".into()));
            }
            if *min < 0 || *max < *min {
                return Err(TimingError::Validation(format!(
                    "review rules: window for '{leg}' is invalid ({min}..={max})"
                )));
            }
        }
        for required in &self.required {
            if !self.windows.iter().any(|(leg, _, _)| leg == required) {
                return Err(TimingError::Validation(format!(
                    "review rules: required leg '{required}' has no window"
                )));
            }
        }
        Ok(())
    }
}

/// The full timing report for one scene (spec §43 `TimingReport`).
#[derive(Debug, Clone, PartialEq)]
pub struct TimingReport {
    pub shot: SceneId,
    pub document_digest: anim_assets::ContentHash,
    pub rows: Vec<ReviewRow>,
    pub arcs: Vec<ArcReport>,
    pub silhouettes: Vec<SilhouetteReport>,
    pub phases: Vec<LegMeasure>,
    pub warnings: Vec<Diagnostic>,
}

impl TimingReport {
    /// Deterministic digest of the report's own canonical bytes, so a
    /// batch cache can prove a re-analysis produced the identical result
    /// across threads and cache states (§43 validation).
    pub fn digest(&self) -> [u8; 32] {
        // Variable-length fields are LENGTH-FRAMED (u64 LE + bytes): raw
        // concatenation collided ("ab","c") with ("a","bc") — different
        // rows, same digest, a silently empty comparator.
        fn framed(out: &mut Vec<u8>, s: &str) {
            out.extend_from_slice(&(s.len() as u64).to_le_bytes());
            out.extend_from_slice(s.as_bytes());
        }
        let mut payload = Vec::new();
        payload.extend_from_slice(&self.document_digest.0);
        self.shot.append_canonical(&mut payload);
        for row in &self.rows {
            framed(&mut payload, &row.subject);
            framed(&mut payload, &row.leg);
            payload.extend_from_slice(&[row.verdict_code()]);
            for value in
                [row.measured_frames, Some(row.minimum_frames), Some(row.maximum_frames)]
            {
                payload.extend_from_slice(&value.unwrap_or(i64::MIN).to_le_bytes());
            }
            payload.push(row.source.confidence());
        }
        for phase in &self.phases {
            framed(&mut payload, &phase.leg);
            payload.extend_from_slice(&phase.start.frame().to_le_bytes());
            payload.extend_from_slice(&phase.frames.to_le_bytes());
            payload.push(phase.source.confidence());
        }
        for warning in &self.warnings {
            framed(&mut payload, &warning.code);
            framed(&mut payload, &warning.message);
            // `at` is part of the diagnostic identity: the same text at
            // a different frame is a different finding.
            payload.extend_from_slice(&warning.at.unwrap_or(i64::MIN).to_le_bytes());
        }
        // Silhouettes and arcs contribute their summary lines, which are
        // themselves deterministic functions of their inputs.
        for report in &self.silhouettes {
            payload.extend_from_slice(super::silhouette::summary_line(report).as_bytes());
        }
        for arc in &self.arcs {
            payload.extend_from_slice(&arc.samples.to_le_bytes());
            payload.push(u8::from(arc.clean));
            for value in arc.mean_turn_radians.iter().chain(arc.min_radius.iter()) {
                payload.extend_from_slice(&value.to_bits().to_le_bytes());
            }
        }
        anim_core::hash::domain_hash("anim_engine/timing_report_v1", &payload)
    }
}

impl ReviewRow {
    fn verdict_code(&self) -> u8 {
        match self.verdict {
            Verdict::Pass => 0,
            Verdict::Short => 1,
            Verdict::Long => 2,
            Verdict::Missing => 3,
        }
    }
}

use anim_core::hash::Canonical;

/// Measure the WP20 phases of every enabled mechanic instance over
/// `[start, end]`, resolved through the SAME function the simulation stage
/// uses (the editor never re-bakes).
pub fn measure_phases(
    document: &ProjectDocument,
    scene: SceneId,
    start: FramePos,
    end: FramePos,
) -> TimingResult<Vec<LegMeasure>> {
    validate_window(start, end, "measure_phases")?;
    let scene_data = document
        .scenes
        .get(&scene)
        .ok_or_else(|| TimingError::MissingScene(scene.to_string()))?;
    let library = anim_actions::MechanicLibrary::builtin();
    let instances: Vec<_> = scene_data.mechanic_instances.values().cloned().collect();
    let mut out = Vec::new();
    for instance in &instances {
        if !instance.enabled {
            continue;
        }
        let mut previous: Option<(String, FramePos)> = None;
        let mut frame = start;
        while frame <= end {
            let events = anim_actions::resolve_action_phase(
                anim_actions::ActionTick(frame.frame()),
                &instances,
                &library,
            );
            let leg = events
                .iter()
                .find(|event| event.instance == instance.id)
                .map(|event| event.leg.canonical_index());
            match leg {
                Some(index) => {
                    let name = leg_name(index);
                    match &previous {
                        Some((name0, start0)) if *name0 != name => {
                            out.push(LegMeasure {
                                instance: Some(instance.id),
                                leg: name0.clone(),
                                source: PhaseSource::Generated,
                                start: *start0,
                                end: frame,
                                frames: frame.frame() - start0.frame(),
                            });
                            previous = Some((name, frame));
                        }
                        Some(_) => {}
                        None => previous = Some((name, frame)),
                    }
                }
                None => {
                    if let Some((name0, start0)) = previous.take() {
                        out.push(LegMeasure {
                            instance: Some(instance.id),
                            leg: name0,
                            source: PhaseSource::Generated,
                            start: start0,
                            end: frame,
                            frames: frame.frame() - start0.frame(),
                        });
                    }
                }
            }
            let next = FramePos::new(frame.frame() + 1, Rational::zero());
            match next {
                Ok(f) => frame = f,
                Err(_) => break,
            }
        }
        if let Some((name0, start0)) = previous.take() {
            out.push(LegMeasure {
                instance: Some(instance.id),
                leg: name0,
                source: PhaseSource::Generated,
                start: start0,
                end,
                frames: end.frame() - start0.frame(),
            });
        }
    }
    out.sort_by(|a, b| {
        (a.instance.map(|i| i.to_string()).unwrap_or_default(), &a.start, &a.leg).cmp(&(
            b.instance.map(|i| i.to_string()).unwrap_or_default(),
            &b.start,
            &b.leg,
        ))
    });
    Ok(out)
}

/// The canonical leg label for a `canonical_index()` value.
fn leg_name(index: usize) -> String {
    anim_project::schema::ActionPhaseLeg::CANONICAL_ORDER
        .get(index)
        .map(|leg| format!("{leg:?}"))
        .unwrap_or_else(|| format!("Leg{index}"))
}

/// Infer rough phase buckets from an authored key distribution: the first
/// cluster of keys before the largest value jump is "Anticipation", the
/// jump frame is "Contact", the keys after it are "FollowThrough" and the
/// final settle is "Recovery".
///
/// These are SUGGESTIONS (`PhaseSource::Inferred`). Nothing is written to
/// the document; an animator decides.
pub fn infer_phases(
    document: &ProjectDocument,
    scene: SceneId,
    node: anim_core::NodeId,
    property: &str,
) -> TimingResult<Vec<LegMeasure>> {
    let rate = FrameRate::new(document.frame_rate.num, document.frame_rate.den)
        .map_err(|e| TimingError::Validation(format!("frame rate: {e}")))?;
    let track = document
        .scenes
        .get(&scene)
        .and_then(|s| s.nodes.get(&node))
        .and_then(|n| n.properties.get(property))
        .ok_or_else(|| {
            TimingError::UnknownChannel(format!(
                "({node}, {property}) is not a property track"
            ))
        })?;
    let floats: Vec<(FramePos, f64)> = track
        .keys
        .iter()
        .filter_map(|key| match key.value {
            anim_project::property::PropertyValue::Float(v) => {
                rate.frame_containing(key.time).ok().map(|f| (f, v))
            }
            _ => None,
        })
        .collect();
    if floats.len() < 3 {
        return Err(TimingError::InsufficientSamples(floats.len(), 3));
    }
    // Largest single-frame value change wins as the contact moment.
    let mut best_index = 1usize;
    let mut best_delta = 0.0f64;
    for index in 1..floats.len() {
        let delta = (floats[index].1 - floats[index - 1].1).abs();
        if delta > best_delta {
            best_delta = delta;
            best_index = index;
        }
    }
    let contact = floats[best_index].0;
    let first = floats[0].0;
    let last = floats[floats.len() - 1].0;
    let bucket = |leg: &str, start: FramePos, end: FramePos| LegMeasure {
        instance: None,
        leg: leg.into(),
        source: PhaseSource::Inferred,
        start,
        end,
        frames: end.frame() - start.frame(),
    };
    let mut out = Vec::new();
    if contact.frame() > first.frame() {
        out.push(bucket("Anticipation", first, contact));
    }
    out.push(bucket("Contact", contact, contact));
    if last.frame() > contact.frame() {
        let middle = FramePos::new(
            contact.frame() + (last.frame() - contact.frame()) / 2,
            Rational::zero(),
        )
        .unwrap_or(contact);
        out.push(bucket("FollowThrough", contact, middle));
        out.push(bucket("Recovery", middle, last));
    }
    Ok(out)
}

/// Run the review rules against measured phases (spec §43 `review_action`).
///
/// `phases` normally comes from [`measure_phases`] (WP20 data) optionally
/// extended by [`infer_phases`] for scenes with no mechanic applied.
pub fn review_action(
    shot: SceneId,
    document_digest: anim_assets::ContentHash,
    phases: &[LegMeasure],
    rules: &ReviewRules,
) -> TimingResult<TimingReport> {
    rules.validate()?;
    let mut rows = Vec::new();
    let mut warnings = Vec::new();
    for (leg, min, max) in &rules.windows {
        // Best (highest confidence) measure for this leg wins; ties go to
        // the longest span so a truncated read is still reported.
        let candidates: Vec<&LegMeasure> = phases
            .iter()
            .filter(|phase| &phase.leg == leg)
            .filter(|phase| rules.accept_inferred || phase.source != PhaseSource::Inferred)
            .collect();
        let chosen = candidates
            .iter()
            .copied()
            .max_by_key(|phase| (phase.source.confidence(), phase.frames));
        match chosen {
            None => {
                let verdict = if rules.required.contains(leg) {
                    Verdict::Missing
                } else {
                    continue; // optional leg with no data: not a row
                };
                rows.push(ReviewRow {
                    subject: "scene".into(),
                    leg: leg.clone(),
                    verdict,
                    measured_frames: None,
                    minimum_frames: *min,
                    maximum_frames: *max,
                    source: PhaseSource::Inferred,
                });
                if rules.required.contains(leg) {
                    warnings.push(Diagnostic {
                        code: "missing_phase".into(),
                        message: format!(
                            "no {} data supports the required leg '{leg}'",
                            if rules.accept_inferred {
                                "usable"
                            } else {
                                "authored or generated"
                            }
                        ),
                        at: None,
                    });
                }
            }
            Some(phase) => {
                let verdict = if phase.frames < *min {
                    Verdict::Short
                } else if phase.frames > *max {
                    Verdict::Long
                } else {
                    Verdict::Pass
                };
                if verdict != Verdict::Pass {
                    warnings.push(Diagnostic {
                        code: match verdict {
                            Verdict::Short => "phase_short",
                            Verdict::Long => "phase_long",
                            _ => "unreachable",
                        }
                        .into(),
                        message: format!(
                            "'{leg}' measured {} frame(s), rule window {min}..={max} ({})",
                            phase.frames,
                            phase.source.label()
                        ),
                        at: Some(phase.start.frame()),
                    });
                }
                rows.push(ReviewRow {
                    subject: phase
                        .instance
                        .map(|id| id.to_string())
                        .unwrap_or_else(|| "authored keys".into()),
                    leg: leg.clone(),
                    verdict,
                    measured_frames: Some(phase.frames),
                    minimum_frames: *min,
                    maximum_frames: *max,
                    source: phase.source,
                });
            }
        }
    }
    Ok(TimingReport {
        shot,
        document_digest,
        rows,
        arcs: Vec::new(),
        silhouettes: Vec::new(),
        // Canonical order: the report must not depend on the order the
        // caller supplied its measurements in (identical inputs →
        // identical digest, across threads and cache states).
        phases: {
            let mut canonical = phases.to_vec();
            canonical.sort_by(|a, b| {
                (a.instance.map(|id| id.to_string()).unwrap_or_default(), &a.leg, a.start)
                    .cmp(&(
                        b.instance.map(|id| id.to_string()).unwrap_or_default(),
                        &b.leg,
                        b.start,
                    ))
            });
            canonical
        },
        warnings,
    })
}

/// Attach silhouette measurements to a report (batch analysis does this;
/// the pieces stay separate so a caller can review timing without paying
/// for rasterization).
pub fn with_silhouettes(
    mut report: TimingReport,
    silhouettes: Vec<SilhouetteReport>,
) -> TimingReport {
    report.silhouettes = silhouettes;
    report
}

/// Attach arc measurements to a report.
pub fn with_arcs(mut report: TimingReport, arcs: Vec<ArcReport>) -> TimingReport {
    report.arcs = arcs;
    report
}

/// The snapshot's frame, for callers that only have a snapshot.
pub fn snapshot_frame(snapshot: &SceneSnapshot) -> FramePos {
    snapshot.position
}
