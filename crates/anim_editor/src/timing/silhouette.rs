//! Silhouette analysis (spec §43 algorithms — "Silhouette").
//!
//! "Project visible part quads and rasterize alpha coverage into a bounded
//! CPU analysis buffer. Metrics: coverage area, bounding-box fill,
//! foreground/background contrast, self-occlusion, pose readability.
//! GPU previews may accelerate display, but reported metrics must have a
//! deterministic CPU fallback."
//!
//! This module IS that deterministic CPU path: a scanline rasterizer over
//! an axis-aligned screen buffer, with no dependency on the GPU, the
//! render graph or wall-clock state. The same input snapshot always yields
//! the same numbers.
//!
//! MVP SCOPE (recorded in ADR-0020): the evaluated snapshot carries node
//! world transforms but NOT artwork pixel extents, so each visible node is
//! rasterized as a unit quad (1x1 world unit) transformed by its world
//! matrix. That measures the STAGED SILHOUETTE of the rig — enough for the
//! readability checks the spec names — and `unit_quads` is reported so a
//! reader cannot mistake it for per-pixel artwork coverage.

use super::error::{TimingError, TimingResult};
use anim_core::{FramePos, SceneId};
use anim_scene::hierarchy::mat_apply;
use anim_scene::{EvaluatedNode, SceneSnapshot};

/// Longest buffer edge the analyzer will allocate (bounded by spec).
pub const MAX_SILHOUETTE_RESOLUTION: u16 = 512;
/// Smallest useful buffer edge.
pub const MIN_SILHOUETTE_RESOLUTION: u16 = 16;

/// World-space extent of the analysis window. The 2D camera convention
/// pins a view height of 10 world units (anim_render::camera); the width
/// follows the buffer aspect.
pub const ANALYSIS_VIEW_HEIGHT: f64 = 10.0;

/// One rasterized frame's silhouette measurements.
#[derive(Debug, Clone, PartialEq)]
pub struct SilhouetteReport {
    pub scene: SceneId,
    pub at: FramePos,
    /// Buffer edge lengths actually used.
    pub width: u16,
    pub height: u16,
    /// Fraction of buffer pixels covered by any visible node (0..=1).
    pub coverage_area: f64,
    /// Covered pixels divided by the covered pixels' bounding box area.
    pub bounding_box_fill: f64,
    /// Separation between the top layer and everything below it (0..=1);
    /// 1.0 means no overlap at all.
    pub foreground_background_contrast: f64,
    /// Fraction of covered pixels where two or more quads overlap (0..=1).
    pub self_occlusion: f64,
    /// Composite readability index (coverage, fill and separation blended
    /// equally). A MEASUREMENT, not an aesthetic verdict.
    pub pose_readability: f64,
    /// Visible nodes rasterized into the buffer.
    pub parts: usize,
    /// True when the requested resolution was clamped.
    pub resolution_degraded: bool,
    /// The effective resolution after clamping, when degraded.
    pub used_resolution: u16,
    /// The unit-quad scope note above (always true in the MVP).
    pub unit_quads: bool,
}

/// Rasterize the snapshot's visible nodes at `at` and measure the
/// silhouette (spec §43 `measure_silhouette`).
pub fn measure_silhouette(
    snapshot: &SceneSnapshot,
    at: FramePos,
    resolution: u16,
) -> TimingResult<SilhouetteReport> {
    if resolution == 0 {
        return Err(TimingError::Validation(
            "measure_silhouette: resolution must be >= 1".into(),
        ));
    }
    let clamped = resolution.clamp(MIN_SILHOUETTE_RESOLUTION, MAX_SILHOUETTE_RESOLUTION);
    let degraded = clamped != resolution;
    let height = clamped;
    let width = clamped;
    let side = clamped as usize;

    // Analysis window: the pinned 2D camera height, aspect 1:1 for a
    // square buffer.
    let half_height = ANALYSIS_VIEW_HEIGHT / 2.0;
    let half_width = half_height;
    let scale_x = side as f64 / (2.0 * half_width);
    let scale_y = side as f64 / (2.0 * half_height);

    // Coverage counters per pixel: how many quads touch it, and whether
    // the TOPMOST (highest z) layer touches it.
    let mut count = vec![0u16; side * side];
    let mut top_layer = vec![false; count.len()];

    let visible: Vec<&EvaluatedNode> =
        snapshot.nodes.iter().filter(|node| node.visible && node.opacity > 0.0).collect();
    // Canonical paint order: z ascending (draw order), NodeId tie-break —
    // the same rule anim_scene's draw_order uses.
    let mut ordered: Vec<&EvaluatedNode> = visible.clone();
    ordered.sort_by(|a, b| {
        a.z.partial_cmp(&b.z)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.id.cmp(&b.id))
    });
    let topmost_id = ordered.last().map(|node| node.id);

    for node in &ordered {
        rasterize_unit_quad(
            node,
            side,
            scale_x,
            scale_y,
            half_width,
            half_height,
            &mut count,
        );
    }
    if let Some(top) = topmost_id {
        // Recompute the top layer's pixels on its own for the contrast
        // metric.
        if let Some(node) = ordered.iter().find(|n| n.id == top) {
            let mut solo = vec![0u16; count.len()];
            rasterize_unit_quad(
                node,
                side,
                scale_x,
                scale_y,
                half_width,
                half_height,
                &mut solo,
            );
            for (flag, hit) in top_layer.iter_mut().zip(solo.iter()) {
                *flag = *hit > 0;
            }
        }
    }

    // Metrics.
    let total = count.len() as f64;
    let mut covered = 0usize;
    let mut occluded = 0usize;
    let mut min_x = side as i64;
    let mut max_x = -1i64;
    let mut min_y = side as i64;
    let mut max_y = -1i64;
    for (index, hits) in count.iter().enumerate() {
        if *hits == 0 {
            continue;
        }
        covered += 1;
        if *hits > 1 {
            occluded += 1;
        }
        let x = (index % side) as i64;
        let y = (index / side) as i64;
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    let coverage_area = covered as f64 / total;
    let bounding_box_fill = if covered == 0 || max_x < min_x {
        0.0
    } else {
        let box_area = (max_x - min_x + 1) as f64 * (max_y - min_y + 1) as f64;
        covered as f64 / box_area
    };
    let self_occlusion = if covered == 0 { 0.0 } else { occluded as f64 / covered as f64 };
    // Pixels the topmost part covers that OTHER parts also cover: the top
    // layer shares that much of its silhouette with what is behind it.
    let top_pixels = top_layer.iter().filter(|flag| **flag).count() as f64;
    let overlap_with_rest = count
        .iter()
        .zip(top_layer.iter())
        .filter(|(hits, is_top)| **is_top && **hits > 1)
        .count() as f64;
    let foreground_background_contrast = if top_pixels == 0.0 || covered == 0 {
        // Nothing on top (empty frame): no separation to measure.
        0.0
    } else {
        1.0 - (overlap_with_rest / top_pixels).clamp(0.0, 1.0)
    };
    let pose_readability = (coverage_area.min(1.0)
        + bounding_box_fill.min(1.0)
        + foreground_background_contrast)
        / 3.0;

    Ok(SilhouetteReport {
        scene: snapshot.scene_id,
        at,
        width,
        height,
        coverage_area,
        bounding_box_fill,
        foreground_background_contrast,
        self_occlusion,
        pose_readability,
        parts: ordered.len(),
        resolution_degraded: degraded,
        used_resolution: clamped,
        unit_quads: true,
    })
}

/// Fill `buffer` with the pixel hits of one node's transformed unit quad.
///
/// The covered region is the AXIS-ALIGNED BOUNDING BOX of the four
/// transformed quad corners in buffer space. For the unrotated staging
/// this is exact; for rotated parts it over-covers by at most the quad's
/// own extent, which is recorded as a scope limit in ADR-0020 rather than
/// silently presented as a per-pixel accurate silhouette.
fn rasterize_unit_quad(
    node: &EvaluatedNode,
    side: usize,
    scale_x: f64,
    scale_y: f64,
    half_width: f64,
    half_height: f64,
    buffer: &mut [u16],
) {
    // Corners of the unit quad in world space, then through the world
    // transform (rotation + scale + translation), then into pixel space.
    let corners = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)];
    let mut min_px = f64::MAX;
    let mut max_px = f64::MIN;
    let mut min_py = f64::MAX;
    let mut max_py = f64::MIN;
    for (cx, cy) in corners {
        let (wx, wy) = mat_apply(&node.world_transform, cx, cy);
        if !wx.is_finite() || !wy.is_finite() {
            return; // invalid transform: the part contributes nothing
        }
        let px = (wx + half_width) * scale_x;
        let py = (wy + half_height) * scale_y;
        min_px = min_px.min(px);
        max_px = max_px.max(px);
        min_py = min_py.min(py);
        max_py = max_py.max(py);
    }
    let x0 = min_px.floor().max(0.0) as usize;
    let x1 = max_px.ceil().min(side as f64) as usize;
    let y0 = min_py.floor().max(0.0) as usize;
    let y1 = max_py.ceil().min(side as f64) as usize;
    for y in y0..y1 {
        for x in x0..x1 {
            let index = y * side + x;
            if let Some(cell) = buffer.get_mut(index) {
                *cell += 1;
            }
        }
    }
}

/// A human-readable one-line summary for the review panel (deterministic,
/// pointer-free — the metrics.rs convention).
pub fn summary_line(report: &SilhouetteReport) -> String {
    format!(
        "silhouette {}x{} parts={} coverage={:.4} bbox_fill={:.4} contrast={:.4} occlusion={:.4} readability={:.4}",
        report.width,
        report.height,
        report.parts,
        report.coverage_area,
        report.bounding_box_fill,
        report.foreground_background_contrast,
        report.self_occlusion,
        report.pose_readability
    )
}
