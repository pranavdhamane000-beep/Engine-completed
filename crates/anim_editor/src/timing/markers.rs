//! Marker access for the timing views (spec §43 step 9: "Add phase markers
//! from WP20 and manual markers").
//!
//! The view-side merge of persisted markers, WP20 phase boundaries and
//! camera cuts happens in `dope_sheet::derive_dope_sheet`; this module is
//! the READING layer the panels use: nearest marker, marker ranges and
//! snap targets for key dragging. Snapping is a pure function of the model
//! — the committed position always comes back through a command.

use super::model::{DopeSheetModel, MarkerViewOrigin, PhaseMarkerView};
use anim_core::FramePos;

/// The nearest marker at or before `frame`, if any.
pub fn marker_before(model: &DopeSheetModel, frame: FramePos) -> Option<&PhaseMarkerView> {
    model.markers.iter().filter(|m| m.tick <= frame).max_by_key(|m| m.tick)
}

/// The nearest marker after `frame`, if any.
pub fn marker_after(model: &DopeSheetModel, frame: FramePos) -> Option<&PhaseMarkerView> {
    model.markers.iter().filter(|m| m.tick > frame).min_by_key(|m| m.tick)
}

/// The frame to snap a dragged key to: the nearest marker within `radius`
/// frames, else the dragged frame itself (snapping is advisory, never
/// mandatory).
pub fn snap_frame(model: &DopeSheetModel, frame: FramePos, radius: i64) -> FramePos {
    let mut best: Option<(i64, FramePos)> = None;
    for marker in &model.markers {
        let distance = (marker.tick.frame() - frame.frame()).abs();
        if distance > radius {
            continue;
        }
        let closer = match &best {
            None => true,
            Some((best_distance, _)) => distance < *best_distance,
        };
        if closer {
            best = Some((distance, marker.tick));
        }
    }
    best.map(|(_, tick)| tick).unwrap_or(frame)
}

/// The markers whose tick lies in `[start, end]`.
pub fn markers_in(
    model: &DopeSheetModel,
    start: FramePos,
    end: FramePos,
) -> Vec<&PhaseMarkerView> {
    model.markers.iter().filter(|m| m.tick >= start && m.tick <= end).collect()
}

/// Count of markers per origin, for the panel legend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MarkerTally {
    pub manual: usize,
    pub generated: usize,
    pub cuts: usize,
    pub phases: usize,
}

impl MarkerTally {
    pub fn tally(model: &DopeSheetModel) -> Self {
        let mut out = Self::default();
        for marker in &model.markers {
            match marker.origin {
                MarkerViewOrigin::Manual => out.manual += 1,
                MarkerViewOrigin::Generated => out.generated += 1,
                MarkerViewOrigin::Cut => out.cuts += 1,
                MarkerViewOrigin::Phase => out.phases += 1,
            }
        }
        out
    }

    pub fn total(&self) -> usize {
        self.manual + self.generated + self.cuts + self.phases
    }
}
