//! Review annotations persisted as project data (spec §43, WP21).
//!
//! Annotations are authoring metadata: they are carried in the scene
//! document so they survive save/load/migration (spec §43 validation), but
//! they NEVER participate in evaluation, rendering or export (overlay
//! isolation, §43 integration). The `annotations` container itself is
//! ordered by id; nothing inside depends on insertion order.

use crate::{ProjectError, ProjectResult};
use anim_core::{NodeId, Rational};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Container schema version for the annotations section (face-style).
pub const ANNOTATIONS_VERSION: u32 = 1;

/// Stable annotation identity (dialogue `StableId` style: content-stable
/// u64 assigned once by the placing command, never re-derived).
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
pub struct AnnotationId(pub u64);

impl AnnotationId {
    pub const fn from_u64(v: u64) -> Self {
        Self(v)
    }
}

impl std::fmt::Display for AnnotationId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "annotation:{}", self.0)
    }
}

/// What kind of review mark this is. Geometry is interpreted per kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AnnotationKind {
    /// Free text attached to a tick (geometry empty).
    Note,
    /// Direction arrow; geometry = [x0, y0, x1, y1].
    Arrow,
    /// Circle emphasis; geometry = [cx, cy, radius].
    Circle,
    /// Flag marker (geometry empty) — used for "fix me" review notes.
    Flag,
    /// Spacing/interval measurement; geometry = [start_frame, end_frame].
    Measure,
}

/// What the annotation points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AnnotationSubject {
    /// Whole-frame note, no subject.
    Global,
    /// A scene node.
    Node(NodeId),
}

/// Review workflow state.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default,
)]
pub enum AnnotationState {
    #[default]
    Open,
    Resolved,
    Dismissed,
}

/// One review annotation at an exact tick (spec §43 data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Annotation {
    pub id: AnnotationId,
    pub tick: Rational,
    pub kind: AnnotationKind,
    pub subject: AnnotationSubject,
    /// Kind-specific coordinates. Validation enforces finiteness and the
    /// per-kind arity so canonical hashing is stable.
    pub geometry: Vec<f64>,
    pub text: String,
    pub state: AnnotationState,
}

impl Annotation {
    /// Expected geometry arity per kind.
    pub fn geometry_len(kind: AnnotationKind) -> usize {
        match kind {
            AnnotationKind::Note | AnnotationKind::Flag => 0,
            AnnotationKind::Arrow => 4,
            AnnotationKind::Circle => 3,
            AnnotationKind::Measure => 2,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.geometry.len() != Self::geometry_len(self.kind) {
            return Err(format!(
                "annotation {}: {:?} expects {} geometry values, found {}",
                self.id.0,
                self.kind,
                Self::geometry_len(self.kind),
                self.geometry.len()
            ));
        }
        for g in &self.geometry {
            if !g.is_finite() {
                return Err(format!("annotation {}: nonfinite geometry", self.id.0));
            }
        }
        if matches!(self.kind, AnnotationKind::Circle) && self.geometry[2] <= 0.0 {
            return Err(format!("annotation {}: circle radius must be > 0", self.id.0));
        }
        Ok(())
    }
}

/// Persisted annotation set for one scene, ordered by id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimingAnnotations {
    pub version: u32,
    pub items: BTreeMap<AnnotationId, Annotation>,
}

impl Default for TimingAnnotations {
    /// `serde(default)` route for pre-WP21 documents: CURRENT version
    /// (derived Default would carry 0 and fail validation; WP19 lesson).
    fn default() -> Self {
        Self::new()
    }
}

impl TimingAnnotations {
    pub fn new() -> Self {
        Self { version: ANNOTATIONS_VERSION, items: BTreeMap::new() }
    }

    /// True when nothing is persisted — the export-isolation fast path.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn validate(&self) -> ProjectResult<()> {
        if self.version != ANNOTATIONS_VERSION {
            return Err(ProjectError::Validation(format!(
                "annotations: unsupported version {} (expected {ANNOTATIONS_VERSION})",
                self.version
            )));
        }
        for (id, a) in &self.items {
            if id.0 == 0 {
                return Err(ProjectError::Validation(
                    "annotations: id 0 is reserved".into(),
                ));
            }
            if a.id != *id {
                return Err(ProjectError::Validation(format!(
                    "annotations: entry key {id} disagrees with annotation id {}",
                    a.id
                )));
            }
            a.validate()
                .map_err(|e| ProjectError::Validation(format!("annotations: {e}")))?;
        }
        Ok(())
    }
}
