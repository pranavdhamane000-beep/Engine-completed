//! Pose ghosts (spec §43 algorithm "Onion/ghost" + data structure
//! `PoseGhost`).
//!
//! A ghost is a CAPTURED pose stored as project data (so it survives
//! save/load and is undoable through `Command::SetGhost`), displayed at
//! `current ± offset`. Capture reads the document's authored key values —
//! it never evaluates interpolation and never invents a pose, so every
//! ghost names a pose the animator actually keyed. Rendering is
//! editor-only; export ignores ghosts entirely.

use super::error::{TimingError, TimingResult};
use super::exposure::displayed_source;
use super::model::{ChannelOwner, DopeSheetModel, KeyRow};
use anim_core::{FramePos, NodeId, Rational, SceneId};
use anim_project::property::PropertyValue;
use anim_project::schema::timing::{GhostChannelSample, PoseGhostData, PoseGhostId};
use anim_project::ProjectDocument;

/// The parameters of one ghost capture (a struct so the call site names
/// every field — the id/offset/label triple is easy to transpose).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GhostCapture {
    pub scene: SceneId,
    /// The frame the pose is read on.
    pub at: FramePos,
    /// Stable identity for the persisted ghost (assigned once, by the
    /// placing command — never derived from the content).
    pub id: PoseGhostId,
    /// Display offset in frames (signed, exact).
    pub offset: Rational,
    pub mirror_x: bool,
    pub label: String,
}

/// Capture the row sources displayed at `capture.at` into a persistable
/// ghost.
///
/// Rows owned by the face timeline are skipped (the face solver owns that
/// data) rather than faked as node samples.
pub fn capture_ghost(
    document: &ProjectDocument,
    model: &DopeSheetModel,
    capture: &GhostCapture,
) -> TimingResult<PoseGhostData> {
    // Sibling view paths refuse a missing scene with MissingScene;
    // per-sample lookups silently continued before, so a bogus scene id
    // produced Ok with an EMPTY capture — a fabricated "pose" ready to be
    // persisted by SetGhost.
    if !document.scenes.contains_key(&capture.scene) {
        return Err(TimingError::MissingScene(capture.scene.to_string()));
    }
    let mut captured: Vec<GhostChannelSample> = Vec::new();
    for row in &model.rows {
        let node = match row.channel.owner {
            ChannelOwner::Node(node) => node,
            ChannelOwner::Face(_) => continue,
        };
        let Some(slot) = displayed_source(row, capture.at) else { continue };
        let track = document
            .scenes
            .get(&capture.scene)
            .and_then(|s| s.nodes.get(&node))
            .and_then(|n| n.properties.get(&row.name));
        let Some(key) = track.and_then(|t| t.key_at(&slot.time)) else {
            continue;
        };
        captured.push(GhostChannelSample {
            node,
            property: row.name.clone(),
            time: slot.time,
            value: key.value.clone(),
        });
    }
    // Canonical order is a persisted invariant (the schema validator
    // rejects anything else), so sort rather than trust row order.
    captured.sort_by(|a, b| {
        (&a.node, a.property.as_str(), &a.time).cmp(&(
            &b.node,
            b.property.as_str(),
            &b.time,
        ))
    });
    let ghost = PoseGhostData {
        id: capture.id,
        offset: capture.offset,
        mirror_x: capture.mirror_x,
        label: capture.label.clone(),
        captured,
    };
    ghost.validate().map_err(|e| TimingError::Validation(format!("capture_ghost: {e}")))?;
    Ok(ghost)
}

/// One row's contribution to a displayed ghost.
#[derive(Debug, Clone, PartialEq)]
pub struct GhostSampleView {
    pub node: NodeId,
    pub property: String,
    pub time: Rational,
    pub value: PropertyValue,
    /// True when the display frame IS the frame this pose was authored
    /// on (no interpolation, no offset landing between two keys).
    pub on_authored_frame: bool,
}

/// A ghost resolved for display at a specific frame.
#[derive(Debug, Clone, PartialEq)]
pub struct GhostView {
    pub id: PoseGhostId,
    pub label: String,
    pub mirror_x: bool,
    /// The frame the ghost is drawn on: `floor(current + offset)` on the
    /// exact frame axis (the offset is measured in frames).
    pub displayed_at: FramePos,
    /// True when the exact offset fell between whole frames and was
    /// floored for display.
    pub offset_floored: bool,
    pub samples: Vec<GhostSampleView>,
}

/// Display views for every persisted ghost, anchored on `current`.
pub fn ghost_views(
    document: &ProjectDocument,
    scene: SceneId,
    current: FramePos,
) -> TimingResult<Vec<GhostView>> {
    let rate = anim_core::FrameRate::new(document.frame_rate.num, document.frame_rate.den)
        .map_err(|e| TimingError::Validation(format!("frame rate: {e}")))?;
    let Some(store) = document.scenes.get(&scene) else {
        return Ok(Vec::new());
    };
    let mut views = Vec::new();
    for ghost in store.timing.ghosts.values() {
        // Exact frame arithmetic: current + offset, then floor.
        let exact = Rational::new(current.frame() as i128, 1)
            .and_then(|base| base.checked_add(ghost.offset))
            .map_err(|e| TimingError::Validation(format!("ghost offset: {e}")))?;
        let frame = exact
            .floor_to_i64()
            .map_err(|e| TimingError::Validation(format!("ghost offset floor: {e}")))?;
        let displayed_at = FramePos::new(frame, Rational::zero())
            .map_err(|e| TimingError::Validation(format!("ghost frame: {e}")))?;
        let mut samples = Vec::with_capacity(ghost.captured.len());
        for sample in &ghost.captured {
            let authored_frame =
                rate.frame_containing(sample.time).map(|f| f.frame()).unwrap_or(i64::MIN);
            samples.push(GhostSampleView {
                node: sample.node,
                property: sample.property.clone(),
                time: sample.time,
                value: sample.value.clone(),
                on_authored_frame: authored_frame == displayed_at.frame(),
            });
        }
        views.push(GhostView {
            id: ghost.id,
            label: ghost.label.clone(),
            mirror_x: ghost.mirror_x,
            displayed_at,
            offset_floored: exact
                != Rational::new(frame as i128, 1).unwrap_or_else(|_| Rational::zero()),
            samples,
        });
    }
    Ok(views)
}

/// The row a ghost sample refers to, when it still exists in the model (a
/// deleted channel leaves the sample honest-but-unresolvable).
pub fn resolve_sample<'a>(
    model: &'a DopeSheetModel,
    sample: &GhostChannelSample,
) -> Option<&'a KeyRow> {
    model.rows.iter().find(|row| {
        row.channel.owner == ChannelOwner::Node(sample.node) && row.name == sample.property
    })
}
