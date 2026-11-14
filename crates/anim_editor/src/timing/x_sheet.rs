//! X-sheet (exposure sheet) view — spec §43 step 4.
//!
//! Built from the SAME `DopeSheetModel` as the dope sheet: for each
//! output frame it reports, per row, which key is displayed and whether
//! that display is a hold of an earlier key. Views cannot disagree
//! because there is no second data source.

use super::dope_sheet::{validate_window, ViewConfig, XSheetFilter};
use super::error::TimingResult;
use super::model::{DopeSheetModel, KeyOrigin, KeyRowId};
use anim_core::{FramePos, Rational};
use anim_project::StableId;

/// One row's contribution to one X-sheet output frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XSheetSource {
    pub row: KeyRowId,
    pub key: StableId,
    /// True when this output frame is the key's FIRST displayed frame
    /// (exposure change — the letter in the X-sheet cell).
    pub change: bool,
    /// True when the key is still displayed but started earlier (hold).
    pub hold: bool,
    pub origin: KeyOrigin,
    /// True when a Step-hold block covers this frame (dope-sheet hold
    /// flag — exposure of an authored hold, not interpolation).
    pub stepped: bool,
}

/// One output frame of the X-sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XSheetFrame {
    pub frame: FramePos,
    /// Canonically ordered (row, key) sources present at this frame.
    pub sources: Vec<XSheetSource>,
}

/// The X-sheet view over a model for a config window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XSheetView {
    pub frames: Vec<XSheetFrame>,
}

impl XSheetView {
    /// Derive the X-sheet from an existing model (never re-reads the
    /// document — the model is the single source).
    pub fn from_model(model: &DopeSheetModel, config: &ViewConfig) -> TimingResult<Self> {
        // Honest contract (WP21 repair): this is a windowed view, so it
        // enforces the shared window bound itself — never silently trust
        // that the caller validated the config.
        validate_window(config.start, config.end, "X-sheet view")?;
        let mut frames = Vec::new();
        let mut frame = config.start;
        loop {
            frames.push(self_frame(model, frame));
            if frame >= config.end {
                break;
            }
            frame = FramePos::new(frame.frame() + 1, Rational::zero()).map_err(|e| {
                super::error::TimingError::Validation(format!("frame: {e}"))
            })?;
        }
        match config.xsheet_filter {
            XSheetFilter::All => {}
            XSheetFilter::KeyChangesOnly => {
                frames.retain(|f| f.sources.iter().any(|s| s.change));
            }
            XSheetFilter::AuthoredOnly => {
                frames.retain(|f| {
                    f.sources.iter().any(|s| s.change && s.origin == KeyOrigin::Authored)
                });
            }
        }
        Ok(Self { frames })
    }

    /// Count of cells where a key is held past its change frame.
    pub fn held_cells(&self) -> usize {
        self.frames.iter().flat_map(|f| f.sources.iter()).filter(|s| s.hold).count()
    }

    /// Count of exposure changes (new-key cells).
    pub fn change_cells(&self) -> usize {
        self.frames.iter().flat_map(|f| f.sources.iter()).filter(|s| s.change).count()
    }
}

/// The single-frame row: sources active at `frame` under the display rule
/// "latest key at or before the frame wins" (WP04 hold semantics).
fn self_frame(model: &DopeSheetModel, frame: FramePos) -> XSheetFrame {
    let mut sources = Vec::new();
    for row in &model.rows {
        // KeySlot's derived Ord is time-major (field declaration order,
        // model.rs D3) — the display pick is still made EXPLICITLY by max
        // exact time, so the "latest key wins" semantics (WP04) never
        // depend on a derived ordering staying put.
        let displayed = row
            .keys
            .iter()
            .filter(|slot| slot.frame <= frame)
            .max_by(|a, b| a.time.cmp(&b.time));
        if let Some(slot) = displayed {
            // A key first displays on the first whole output frame at or
            // after its exact position (floor when on-frame, floor+1 for
            // a subframe offset); every later frame is a hold.
            let change_frame = if slot.frame.subframe().is_zero() {
                slot.frame.frame()
            } else {
                slot.frame.frame() + 1
            };
            let is_change = frame.frame() == change_frame;
            let stepped = slot.flags.contains(super::model::KeyFlags::STEPPED);
            sources.push(XSheetSource {
                row: row.id,
                key: slot.key,
                change: is_change,
                hold: !is_change,
                origin: slot.origin,
                stepped,
            });
        }
    }
    XSheetFrame { frame, sources }
}
