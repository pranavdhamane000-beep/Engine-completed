//! Onion skinning (spec §43 algorithm "Onion/ghost").
//!
//! "Evaluate existing held exposure schedule at tick ± offset." This module
//! does NOT re-evaluate animation: it reads the X-sheet built from the
//! dope-sheet model, so onion layers show exactly the poses the schedule
//! exposes — and the X-sheet and the onion can never disagree.
//!
//! Requested offsets outside the view window fall back to the NEAREST
//! available frame and say so on the label (§43 error handling: "Missing
//! snapshots show the nearest available tick but label it explicitly").
//! Rendering onion layers is editor-only; nothing here is persisted or
//! exported.

use super::error::{TimingError, TimingResult};
use super::x_sheet::{XSheetSource, XSheetView};
use anim_core::FramePos;

/// Where an onion layer sits relative to the current frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum OnionSide {
    Before,
    Current,
    After,
}

/// One onion layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnionLayer {
    pub side: OnionSide,
    /// Signed offset actually requested (in frames).
    pub requested_offset: i64,
    /// The frame the layer shows.
    pub displayed: FramePos,
    /// True when `displayed` is a nearest-frame substitute for a frame
    /// outside the window — the UI must label the layer accordingly.
    pub nearest_substitute: bool,
    /// Per-row exposed sources at `displayed`.
    pub sources: Vec<XSheetSource>,
}

/// Upper bound for onion-skin depth on either side. The schema's
/// `TimingPreferences::validate` enforces the SAME number at persistence
/// time (cross-checked in WP21 repair tests) — stored preferences must
/// never outlive the view that reads them.
pub const MAX_ONION_DEPTH: u8 = 16;

/// The onion skin around `current`, reading the held exposure schedule from
/// an existing X-sheet view.
pub fn onion_skin(
    sheet: &XSheetView,
    current: FramePos,
    before: u8,
    after: u8,
) -> TimingResult<Vec<OnionLayer>> {
    if before > MAX_ONION_DEPTH || after > MAX_ONION_DEPTH {
        return Err(TimingError::Validation(format!(
            "onion depth is bounded at {MAX_ONION_DEPTH} frames (asked before={before}, after={after})"
        )));
    }
    let mut layers = Vec::new();
    if let Some(frame) = sheet_frame(sheet, current) {
        layers.push(OnionLayer {
            side: OnionSide::Current,
            requested_offset: 0,
            displayed: current,
            nearest_substitute: frame.frame != current,
            sources: frame.sources.clone(),
        });
    }
    for step in 1..=before as i64 {
        let requested = current.frame() - step;
        if let Some((frame, substitute)) = nearest_frame(sheet, requested) {
            layers.push(OnionLayer {
                side: OnionSide::Before,
                requested_offset: -step,
                displayed: frame,
                nearest_substitute: substitute,
                sources: sheet
                    .frames
                    .iter()
                    .find(|f| f.frame == frame)
                    .map(|f| f.sources.clone())
                    .unwrap_or_default(),
            });
        }
    }
    for step in 1..=after as i64 {
        let requested = current.frame() + step;
        if let Some((frame, substitute)) = nearest_frame(sheet, requested) {
            layers.push(OnionLayer {
                side: OnionSide::After,
                requested_offset: step,
                displayed: frame,
                nearest_substitute: substitute,
                sources: sheet
                    .frames
                    .iter()
                    .find(|f| f.frame == frame)
                    .map(|f| f.sources.clone())
                    .unwrap_or_default(),
            });
        }
    }
    // Canonical order: side, then |offset| ascending.
    layers.sort_by_key(|layer| (layer.side, layer.requested_offset.abs()));
    Ok(layers)
}

fn sheet_frame(
    sheet: &XSheetView,
    frame: FramePos,
) -> Option<&super::x_sheet::XSheetFrame> {
    sheet.frames.iter().find(|f| f.frame == frame)
}

/// The sheet frame to show for a requested frame index: the exact frame
/// when present, else the nearest in-window frame (ties → earlier).
fn nearest_frame(sheet: &XSheetView, requested: i64) -> Option<(FramePos, bool)> {
    let exact = sheet.frames.iter().find(|f| f.frame.frame() == requested);
    if let Some(frame) = exact {
        return Some((frame.frame, false));
    }
    let mut best: Option<(i64, FramePos)> = None;
    for frame in &sheet.frames {
        let distance = (frame.frame.frame() - requested).abs();
        let better = match &best {
            None => true,
            Some((best_distance, _)) => distance < *best_distance,
        };
        if better {
            best = Some((distance, frame.frame));
        }
    }
    best.map(|(_, frame)| (frame, true))
}
