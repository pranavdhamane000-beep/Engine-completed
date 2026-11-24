//! Overlay isolation for export (spec §43 integration).
//!
//! "WP06/export ignores all annotations, ghosts, onions and review
//! overlays. Enabling or disabling editor overlays MUST NOT change the
//! final media hash."
//!
//! The property is verified, not assumed: this module computes the
//! MEDIA INPUTS of a document (the evaluated snapshot digest, the
//! canonical event digest and the renderer's own sorted draw list per
//! frame) for the document as authored and for the same document with
//! every WP21 overlay field stripped. They must be identical, while the
//! PROJECT digest must differ whenever overlays were present — a review
//! note has to survive saving without ever reaching the picture.
//!
//! The draw list is the strongest CPU-side evidence available: it is the
//! exact structure the GPU pass consumes, so two identical draw lists
//! cannot render differently.

use crate::{ExportError, ExportResult};
use anim_core::{hash::Canonical, FramePos, SceneId};
use anim_project::ProjectDocument;
use anim_render::draw_list::{extract_frame, PreviousFrameState};
use anim_render::RenderQuality;
use anim_scene::{snapshot_hash, SceneEvaluator};
use anim_sim::state::SimulationFrame;
use anim_sim::SimTick;

/// Per-frame media inputs, in canonical frame order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaInputs {
    /// Digest of the whole project document as authored.
    pub project_digest: anim_assets::ContentHash,
    /// `anim_scene::snapshot_hash` per frame.
    pub snapshots: Vec<anim_assets::ContentHash>,
    /// `anim_scene::events_hash` per frame.
    pub events: Vec<anim_assets::ContentHash>,
    /// Draw-list digest per frame: the renderer's actual input.
    pub draws: Vec<[u8; 32]>,
}

/// The outcome of an isolation check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IsolationReport {
    pub scene: SceneId,
    pub frames: usize,
    /// True when the media inputs matched with and without overlays.
    pub media_identical: bool,
    /// True when the PROJECT digest differed (overlays were present and
    /// therefore are persisted).
    pub overlays_persisted: bool,
    /// Human-readable per-field comparison of anything that differed.
    pub mismatches: Vec<String>,
}

impl IsolationReport {
    /// The §43 gate: overlays must never change the media.
    pub fn is_isolated(&self) -> bool {
        self.media_identical && self.mismatches.is_empty()
    }
}

/// Does the document carry any WP21 overlay data?
pub fn has_overlays(document: &ProjectDocument) -> bool {
    document
        .scenes
        .values()
        .any(|scene| !scene.timing.is_empty() || !scene.annotations.is_empty())
}

/// A copy of the document with every WP21 overlay field removed
/// (markers, ghosts, exposure schedules, preferences, annotations).
///
/// Nothing else is touched: this is the "authoring minus review layers"
/// projection the export pipeline would see if overlays did not exist.
pub fn strip_overlays(document: &ProjectDocument) -> ProjectDocument {
    let mut stripped = document.clone();
    for scene in stripped.scenes.values_mut() {
        scene.timing = anim_project::schema::timing::TimingData::new();
        scene.annotations = anim_project::schema::annotations::TimingAnnotations::new();
    }
    stripped
}

/// Compute the media inputs of `document` for `frames`.
///
/// Simulation extraction is intentionally EMPTY here: overlays have no
/// simulation side at all, and the sim inputs (emitters, springs, chains,
/// VFX) are untouched by stripping, so an empty frame keeps the comparison
/// focused on what overlays could have leaked into.
pub fn media_inputs(
    document: &ProjectDocument,
    scene: SceneId,
    frames: &[FramePos],
) -> ExportResult<MediaInputs> {
    let project_digest = anim_project::schema::document_hash(document)
        .map_err(|e| ExportError::VerificationFailed(format!("document hash: {e}")))?;
    let mut snapshots = Vec::with_capacity(frames.len());
    let mut events = Vec::with_capacity(frames.len());
    let mut draws = Vec::with_capacity(frames.len());
    let sim = SimulationFrame {
        tick: SimTick(0),
        particles: Vec::new(),
        bodies: Vec::new(),
        characters: Vec::new(),
        combat: None,
        prop_trails: Default::default(),
    };
    for frame in frames {
        let snapshot = SceneEvaluator::evaluate(document, scene, *frame)
            .map_err(|e| ExportError::VerificationFailed(format!("evaluate: {e}")))?;
        snapshots.push(
            snapshot_hash(&snapshot).map_err(|e| {
                ExportError::VerificationFailed(format!("snapshot hash: {e}"))
            })?,
        );
        events.push(
            anim_scene::events_hash(&snapshot.events).map_err(|e| {
                ExportError::VerificationFailed(format!("events hash: {e}"))
            })?,
        );
        let previous = PreviousFrameState::fresh();
        let render_frame = extract_frame(&snapshot, &sim, &previous, RenderQuality::Export)
            .map_err(|e| ExportError::VerificationFailed(format!("draw list: {e}")))?;
        draws.push(draw_list_digest(&render_frame));
    }
    Ok(MediaInputs { project_digest, snapshots, events, draws })
}

/// A deterministic digest over the renderer's input: item identity, sort
/// keys and EVERY numeric field that reaches the vertex or fragment stage.
///
/// The per-item transform, alpha mode, opacity and tint are included on
/// purpose: identity-and-order alone would score two different poses as a
/// match, which would make this whole check vacuous.
fn draw_list_digest(frame: &anim_render::draw_list::RenderFrame) -> [u8; 32] {
    let mut payload = Vec::new();
    frame.revision.append_canonical(&mut payload);
    payload.extend_from_slice(&frame.items.len().to_le_bytes());
    for item in &frame.items {
        // Identity and paint order.
        payload.extend_from_slice(item.entity.0.as_bytes());
        payload.extend_from_slice(&item.draw_index.to_le_bytes());
        payload.extend_from_slice(&item.layer_order.to_le_bytes());
        payload.extend_from_slice(&item.material_pass.to_le_bytes());
        payload.extend_from_slice(&item.view_depth.to_bits().to_le_bytes());
        // Geometry that reaches the vertex stage.
        for matrix in [item.current_transform, item.previous_transform] {
            for value in matrix.to_cols_array_2d().iter().flatten() {
                payload.extend_from_slice(&value.to_bits().to_le_bytes());
            }
        }
        // Blending state that reaches the fragment stage.
        payload.extend_from_slice(format!("{:?}", item.alpha_mode).as_bytes());
        payload.extend_from_slice(&item.opacity.to_bits().to_le_bytes());
        for value in item.tint {
            payload.extend_from_slice(&value.to_bits().to_le_bytes());
        }
        payload.push(u8::from(item.velocity_valid));
    }
    // The camera pair changes every pixel mapping, so it is part of the
    // media identity too (current AND previous: velocity depends on both).
    for matrix in [frame.camera.current_view_proj, frame.camera.previous_view_proj] {
        for value in matrix.to_cols_array_2d().iter().flatten() {
            payload.extend_from_slice(&value.to_bits().to_le_bytes());
        }
    }
    if let Some(id) = frame.camera_id {
        payload.extend_from_slice(id.0.as_bytes());
    }
    payload.push(u8::from(frame.cut));
    payload.extend_from_slice(format!("{:?}", frame.quality).as_bytes());
    anim_core::hash::domain_hash("anim_export/media_draw_list_v1", &payload)
}

/// Verify §43 overlay isolation for one document.
///
/// `frames` should cover the export range; the check is cheap enough to
/// run on a sample when the range is large.
pub fn verify_overlay_isolation(
    document: &ProjectDocument,
    scene: SceneId,
    frames: &[FramePos],
) -> ExportResult<IsolationReport> {
    if frames.is_empty() {
        return Err(ExportError::InvalidSettings(
            "overlay isolation: no frames supplied to verify".into(),
        ));
    }
    if !document.scenes.contains_key(&scene) {
        return Err(ExportError::InvalidSettings(format!(
            "overlay isolation: scene {scene} missing from document"
        )));
    }
    let authored = media_inputs(document, scene, frames)?;
    let stripped_document = strip_overlays(document);
    let stripped = media_inputs(&stripped_document, scene, frames)?;

    let mut mismatches = Vec::new();
    if authored.snapshots != stripped.snapshots {
        for (index, (a, s)) in
            authored.snapshots.iter().zip(stripped.snapshots.iter()).enumerate()
        {
            if a != s {
                mismatches.push(format!(
                    "snapshot digest differs at frame {} ({frames:?})",
                    frames[index].frame(),
                ));
            }
        }
    }
    if authored.events != stripped.events {
        for (index, (a, s)) in
            authored.events.iter().zip(stripped.events.iter()).enumerate()
        {
            if a != s {
                mismatches.push(format!(
                    "event digest differs at frame {}",
                    frames[index].frame()
                ));
            }
        }
    }
    if authored.draws != stripped.draws {
        for (index, (a, s)) in authored.draws.iter().zip(stripped.draws.iter()).enumerate()
        {
            if a != s {
                mismatches.push(format!(
                    "draw list differs at frame {} (renderer input leaked overlay data)",
                    frames[index].frame()
                ));
            }
        }
    }
    Ok(IsolationReport {
        scene,
        frames: frames.len(),
        media_identical: mismatches.is_empty(),
        overlays_persisted: authored.project_digest != stripped.project_digest,
        mismatches,
    })
}
