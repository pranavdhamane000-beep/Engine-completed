//! Persisted timing-tool data (spec §43, WP21): manual + approved phase
//! markers, pose ghosts, exposure maps and timing preferences.
//!
//! Everything here is AUTHORING metadata for the timing/dope-sheet views.
//! None of it participates in scene evaluation, simulation or export —
//! the export pipeline ignores markers, ghosts, onions and preferences
//! (overlay isolation, §43 integration). Items explicitly marked
//! session-only are never persisted at all (they live editor-side).

use crate::property::PropertyValue;
use crate::{ProjectError, ProjectResult};
use anim_core::{FramePos, NodeId, Rational};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Container schema version for the timing section (face-style).
pub const TIMING_VERSION: u32 = 1;

/// Stable marker identity — u64 newtype, same convention as
/// `AnnotationId`/`StableId`; assigned once by the placing command.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    Default,
)]
pub struct MarkerId(pub u64);

impl MarkerId {
    pub const fn from_u64(v: u64) -> Self {
        Self(v)
    }
}

impl std::fmt::Display for MarkerId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "marker:{}", self.0)
    }
}

/// Stable pose-ghost identity.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    Default,
)]
pub struct PoseGhostId(pub u64);

impl PoseGhostId {
    pub const fn from_u64(v: u64) -> Self {
        Self(v)
    }
}

impl std::fmt::Display for PoseGhostId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ghost:{}", self.0)
    }
}

/// Identity of a drawable group for exposure maps. WP21 pins this to the
/// scene node — the group whose draw items the draw list already keys on
/// (`DrawItem.entity == NodeId`, anim_render draw_list). Particle groups
/// are not exposure targets in the MVP.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct DrawableGroupId(pub NodeId);

/// Where a persisted marker came from. The report must distinguish
/// authored/generated data (spec §43 action-review rule); INFERRED phase
/// data stays view-side and is never persisted as a marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum MarkerOrigin {
    /// Placed by an animator.
    Manual,
    /// A WP20 phase boundary made durable via an explicit PlaceMarker
    /// command (never automatic — §43 error-handling: no automatic
    /// insertion without an explicit command and provenance flag).
    Generated,
}

/// A named marker on the exact project grid (tick is a frame position).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhaseMarker {
    pub id: MarkerId,
    pub tick: FramePos,
    pub label: String,
    pub origin: MarkerOrigin,
    /// When origin is Generated, the mechanic instance it came from.
    #[serde(default)]
    pub instance: Option<anim_core::MechanicInstanceId>,
}

impl PhaseMarker {
    pub fn validate(&self) -> Result<(), String> {
        if self.label.is_empty() {
            return Err(format!("marker {}: empty label", self.id.0));
        }
        Ok(())
    }
}

/// One captured channel value inside a ghost pose (serializable stand-in
/// for the spec's `Arc<PoseSample>` — the document must round-trip).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GhostChannelSample {
    pub node: NodeId,
    pub property: String,
    pub time: Rational,
    pub value: PropertyValue,
}

/// A captured pose ghost (editor renders it; the capture is project data).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PoseGhostData {
    pub id: PoseGhostId,
    /// Tick the ghost is displayed relative to (signed offset, spec
    /// `offset: Rational`).
    pub offset: Rational,
    pub mirror_x: bool,
    pub label: String,
    /// The captured evaluation, canonically ordered by
    /// (node, property, time) — insertion order never persists.
    pub captured: Vec<GhostChannelSample>,
}

impl PoseGhostData {
    pub fn validate(&self) -> Result<(), String> {
        if self.label.is_empty() {
            return Err(format!("ghost {}: empty label", self.id.0));
        }
        let mut prev: Option<(&NodeId, &str, &Rational)> = None;
        for s in &self.captured {
            if let Some((pn, pp, pt)) = prev {
                let key = (&s.node, s.property.as_str(), &s.time);
                if (pn, pp, pt) >= key {
                    return Err(format!(
                        "ghost {}: captured samples not canonically ordered",
                        self.id.0
                    ));
                }
            }
            prev = Some((&s.node, &s.property, &s.time));
        }
        Ok(())
    }
}

/// Per-group exposure schedule (ones/twos/threes — spec §43 exposure map).
/// `source_ticks[i]` is the source tick shown at output tick
/// `base + i * displayed_per_output`; overrides pin individual outputs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExposureMapData {
    pub group: DrawableGroupId,
    /// First output frame of the schedule.
    pub base: FramePos,
    /// Frames shown per output tick: 1 = ones, 2 = twos, 3 = threes.
    pub displayed_per_output: u8,
    /// Canonically ordered, strictly increasing source ticks.
    pub source_ticks: Vec<FramePos>,
    /// (source tick index into `source_ticks`, replacement count) pins.
    pub overrides: Vec<(usize, u8)>,
}

impl ExposureMapData {
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=3).contains(&self.displayed_per_output) {
            return Err(format!(
                "exposure group {}: displayed_per_output must be 1..=3",
                self.group.0
            ));
        }
        if self.source_ticks.is_empty() {
            return Err(format!(
                "exposure group {}: at least one source tick is required",
                self.group.0
            ));
        }
        if self.base > self.source_ticks[0] {
            return Err(format!(
                "exposure group {}: base {} after first source tick {}",
                self.group.0,
                self.base.frame(),
                self.source_ticks[0].frame()
            ));
        }
        for w in self.source_ticks.windows(2) {
            if w[0] >= w[1] {
                return Err(format!(
                    "exposure group {}: source ticks not strictly increasing",
                    self.group.0
                ));
            }
        }
        let mut prev_idx: Option<usize> = None;
        for (idx, count) in &self.overrides {
            if *count == 0 || *count > 3 {
                return Err(format!(
                    "exposure group {}: override count must be 1..=3",
                    self.group.0
                ));
            }
            if idx >= &self.source_ticks.len() {
                return Err(format!(
                    "exposure group {}: override index {idx} out of range",
                    self.group.0
                ));
            }
            if let Some(p) = prev_idx {
                if p >= *idx {
                    return Err(format!(
                        "exposure group {}: override indices not strictly increasing",
                        self.group.0
                    ));
                }
            }
            prev_idx = Some(*idx);
        }
        Ok(())
    }
}

/// Persisted timing-tool preferences (dope-sheet display). Purely
/// presentational choices the animator wants to keep across sessions;
/// session-only state (selection, scroll, drag previews) is NEVER stored
/// here — it lives in the editor and is explicitly session-only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimingPreferences {
    /// Step between displayed output frames in the X-sheet (1 = ones).
    pub xsheet_step: u8,
    /// Onion-skin depth shown before/after the current frame.
    pub onion_before: u8,
    pub onion_after: u8,
    /// Show generated (baked) keys with a distinct flag.
    pub highlight_generated: bool,
}

impl Default for TimingPreferences {
    fn default() -> Self {
        Self { xsheet_step: 1, onion_before: 2, onion_after: 2, highlight_generated: true }
    }
}

impl TimingPreferences {
    /// Onion depth bound — MUST equal `anim_editor::timing::MAX_ONION_DEPTH`
    /// (the schema crate cannot depend on the editor, so agreement is
    /// enforced by a cross-check test, not by shared code).
    pub const MAX_ONION_DEPTH: u8 = 16;

    pub fn validate(&self) -> Result<(), String> {
        if self.xsheet_step == 0 || self.xsheet_step > 4 {
            return Err("preferences: xsheet_step must be 1..=4".into());
        }
        if self.onion_before > Self::MAX_ONION_DEPTH {
            return Err(format!(
                "preferences: onion_before {} exceeds the {}-frame bound",
                self.onion_before,
                Self::MAX_ONION_DEPTH
            ));
        }
        if self.onion_after > Self::MAX_ONION_DEPTH {
            return Err(format!(
                "preferences: onion_after {} exceeds the {}-frame bound",
                self.onion_after,
                Self::MAX_ONION_DEPTH
            ));
        }
        Ok(())
    }
}

/// The scene's persisted timing-section container.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimingData {
    pub version: u32,
    /// Markers placed/approved by explicit commands, ordered by id.
    pub markers: BTreeMap<MarkerId, PhaseMarker>,
    /// Captured pose ghosts, ordered by id.
    pub ghosts: BTreeMap<PoseGhostId, PoseGhostData>,
    /// Exposure schedules per drawable group, ordered by group.
    pub exposures: BTreeMap<DrawableGroupId, ExposureMapData>,
    /// Persisted display preferences.
    pub preferences: TimingPreferences,
}

impl Default for TimingData {
    /// `serde(default)` on `SceneData` routes old documents through this
    /// path — it must yield the CURRENT version (a derived Default would
    /// carry 0 and fail validation; WP19 lesson).
    fn default() -> Self {
        Self::new()
    }
}

impl TimingData {
    pub fn new() -> Self {
        Self {
            version: TIMING_VERSION,
            markers: BTreeMap::new(),
            ghosts: BTreeMap::new(),
            exposures: BTreeMap::new(),
            preferences: TimingPreferences::default(),
        }
    }

    /// True when nothing beyond defaults is persisted — the export-
    /// isolation fast path and the migration no-op check.
    pub fn is_empty(&self) -> bool {
        self.markers.is_empty()
            && self.ghosts.is_empty()
            && self.exposures.is_empty()
            && self.preferences == TimingPreferences::default()
    }

    pub fn validate(&self) -> ProjectResult<()> {
        if self.version != TIMING_VERSION {
            return Err(ProjectError::Validation(format!(
                "timing: unsupported version {} (expected {TIMING_VERSION})",
                self.version
            )));
        }
        for (id, m) in &self.markers {
            if id.0 == 0 {
                return Err(ProjectError::Validation(
                    "timing: marker id 0 is reserved".into(),
                ));
            }
            if m.id != *id {
                return Err(ProjectError::Validation(format!(
                    "timing: marker key {id} disagrees with marker id {}",
                    m.id
                )));
            }
            m.validate().map_err(|e| ProjectError::Validation(format!("timing: {e}")))?;
        }
        for (id, g) in &self.ghosts {
            if id.0 == 0 {
                return Err(ProjectError::Validation(
                    "timing: ghost id 0 is reserved".into(),
                ));
            }
            if g.id != *id {
                return Err(ProjectError::Validation(format!(
                    "timing: ghost key {id} disagrees with ghost id {}",
                    g.id
                )));
            }
            g.validate().map_err(|e| ProjectError::Validation(format!("timing: {e}")))?;
        }
        for (group, map) in &self.exposures {
            if map.group != *group {
                return Err(ProjectError::Validation(format!(
                    "timing: exposure map key {} disagrees with payload group {}",
                    group.0, map.group.0
                )));
            }
            map.validate().map_err(|e| ProjectError::Validation(format!("timing: {e}")))?;
        }
        self.preferences
            .validate()
            .map_err(|e| ProjectError::Validation(format!("timing: {e}")))?;
        Ok(())
    }
}

// ------------------------------------------------------------- clipboard

/// Clipboard version accepted by `ClipboardPaste` (spec §43: external
/// clipboard content is parsed by versioned schema; unknown fields and
/// version mismatches are rejected).
pub const TIMING_CLIPBOARD_VERSION: u32 = 1;

/// One copied key (canonical unit of the timing clipboard payload).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipboardKey {
    pub node: NodeId,
    pub property: String,
    pub time: Rational,
    pub value: PropertyValue,
    pub easing: crate::property::Easing,
}

impl ClipboardKey {
    /// Canonical identity ordering: (node byte order, property, time).
    fn identity(&self) -> (NodeId, &str, &Rational) {
        (self.node, self.property.as_str(), &self.time)
    }
}

/// Canonical copy payload (spec §43 clipboard: "Copy produces canonical
/// payload plus hash"). Entries are canonically ordered — two copies of
/// the same selection always hash identically.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipboardPayloadV1 {
    pub version: u32,
    pub entries: Vec<ClipboardKey>,
}

impl ClipboardPayloadV1 {
    pub fn new(entries: Vec<ClipboardKey>) -> Self {
        let mut payload = Self { version: TIMING_CLIPBOARD_VERSION, entries };
        payload.canonicalize();
        payload
    }

    /// Sort into canonical order (after any assembly-time shuffle).
    pub fn canonicalize(&mut self) {
        self.entries.sort_by(|a, b| a.identity().cmp(&b.identity()));
    }

    /// Domain-separated digest of the canonical payload bytes.
    pub fn digest(&self) -> Result<[u8; 32], String> {
        let bytes = self.canonical_bytes()?;
        Ok(anim_core::hash::domain_hash("anim_engine/timing_clipboard_v1", &bytes))
    }

    /// Serialized canonical bytes (sort first — never trust arrival order).
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, String> {
        let mut sorted = self.clone();
        sorted.canonicalize();
        serde_json::to_vec(&sorted).map_err(|e| format!("clipboard serialize: {e}"))
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version != TIMING_CLIPBOARD_VERSION {
            return Err(format!(
                "clipboard: unsupported version {} (expected {TIMING_CLIPBOARD_VERSION})",
                self.version
            ));
        }
        if self.entries.is_empty() {
            return Err("clipboard: empty payload".into());
        }
        for entry in &self.entries {
            if entry.property.is_empty() {
                return Err("clipboard: empty property name".into());
            }
            entry.value.validate().map_err(|e| format!("clipboard: {e}"))?;
        }
        for w in self.entries.windows(2) {
            if w[0].identity() >= w[1].identity() {
                return Err("clipboard: entries not canonically ordered".into());
            }
        }
        Ok(())
    }
}
