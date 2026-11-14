//! View layout / painting data for the dope sheet and X-sheet
//! (spec §43 file list: `timing/painter.rs`).
//!
//! The editor draws the timing panels; this module computes WHERE things
//! are so the UI code carries no arithmetic of its own. Pure data: egui
//! never appears here, the model is never mutated, and the same
//! (model, request) pair always yields the same geometry.
//!
//! Units are abstract "layout units"; the panel applies its own pixel
//! scale. Marker and annotation strips are positioned from explicit input
//! — nothing is invented when a caller has not supplied it.

use super::model::DopeSheetModel;
use super::model::KeyRowId;
use super::x_sheet::XSheetView;
use anim_core::FramePos;

/// Layout request for one grid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutRequest {
    /// Width of one frame column.
    pub column_width: f32,
    /// Height of one row.
    pub row_height: f32,
    /// Width reserved for row labels.
    pub gutter: f32,
    /// Height reserved for the frame-number header.
    pub header: f32,
    /// First frame of the painted window.
    pub start: FramePos,
    /// Last frame of the painted window (inclusive).
    pub end: FramePos,
}

impl LayoutRequest {
    /// The panel's default metrics.
    pub fn new(start: FramePos, end: FramePos) -> Self {
        Self {
            column_width: 14.0,
            row_height: 18.0,
            gutter: 180.0,
            header: 22.0,
            start,
            end,
        }
    }
}

/// A painted row: geometry plus the identity it stands for.
#[derive(Debug, Clone, PartialEq)]
pub struct PaintedRow {
    pub row: KeyRowId,
    pub label: String,
    pub y: f32,
    pub height: f32,
    /// Key dots in frame order: (x, is_exactly_on_a_frame).
    pub keys: Vec<(f32, bool)>,
    /// Interval blocks: (x, width, is_hold).
    pub blocks: Vec<(f32, f32, bool)>,
}

/// The full geometry for one panel pass.
#[derive(Debug, Clone, PartialEq)]
pub struct GridPaint {
    pub request: LayoutRequest,
    pub width: f32,
    pub height: f32,
    /// Column x positions, one per frame in the window.
    pub columns: Vec<f32>,
    pub rows: Vec<PaintedRow>,
    /// Marker strip: (x, origin code) — only markers inside the window.
    pub markers: Vec<(f32, u8)>,
    /// Annotation strip x positions, exactly as supplied by the caller.
    pub annotations: Vec<f32>,
    /// True when there are no rows to draw.
    pub empty: bool,
}

impl GridPaint {
    /// Lay out the dope sheet.
    ///
    /// `annotation_frames` are the frames the caller resolved for the
    /// scene's annotations (out-of-window entries are dropped); pass an
    /// empty slice to draw none.
    pub fn dope_sheet(
        model: &DopeSheetModel,
        request: LayoutRequest,
        annotation_frames: &[FramePos],
    ) -> Self {
        Self::build(model, request, annotation_frames)
    }

    /// Lay out the X-sheet. The exposure schedule comes from `sheet`, but
    /// row and key identity still come from `model`, so the two panels
    /// cannot disagree about what exists.
    pub fn x_sheet(
        model: &DopeSheetModel,
        sheet: &XSheetView,
        request: LayoutRequest,
        annotation_frames: &[FramePos],
    ) -> Self {
        let mut paint = Self::build(model, request, annotation_frames);
        // The X-sheet draws one cell per exposed source; the row geometry
        // is identical, only the key dots change to the sheet's sources.
        let column_width = paint.request.column_width;
        let gutter = paint.request.gutter;
        let start_frame = paint.request.start.frame();
        let frame_x = move |frame: FramePos| -> f32 {
            gutter + (frame.frame() - start_frame) as f32 * column_width
        };
        for row in &mut paint.rows {
            let mut cells = Vec::new();
            for frame in &sheet.frames {
                if frame.sources.iter().any(|source| source.row == row.row) {
                    cells.push((frame_x(frame.frame), frame.frame.subframe().is_zero()));
                }
            }
            row.keys = cells;
        }
        paint
    }

    /// The x position of one frame under this request.
    pub fn frame_x(&self, frame: FramePos) -> f32 {
        let offset = frame.frame() - self.request.start.frame();
        self.request.gutter + offset as f32 * self.request.column_width
    }

    fn build(
        model: &DopeSheetModel,
        request: LayoutRequest,
        annotation_frames: &[FramePos],
    ) -> Self {
        let frames = (request.end.frame() - request.start.frame() + 1).max(0) as usize;
        let frame_x = |frame: FramePos| -> f32 {
            let offset = frame.frame() - request.start.frame();
            request.gutter + offset as f32 * request.column_width
        };
        let columns: Vec<f32> = (0..frames)
            .map(|index| request.gutter + index as f32 * request.column_width)
            .collect();

        let mut rows = Vec::with_capacity(model.rows.len());
        for (index, row) in model.rows.iter().enumerate() {
            let y = request.header + index as f32 * request.row_height;
            let keys = row
                .keys
                .iter()
                .filter(|slot| slot.frame >= request.start && slot.frame <= request.end)
                .map(|slot| {
                    (
                        frame_x(slot.frame) + request.column_width * 0.5,
                        slot.frame.subframe().is_zero(),
                    )
                })
                .collect();
            let blocks = model
                .blocks
                .iter()
                .filter(|block| block.row == row.id && !block.tail)
                .filter_map(|block| {
                    if block.end < request.start || block.start > request.end {
                        return None;
                    }
                    let x = frame_x(block.start.max(request.start));
                    let right = frame_x(block.end.max(request.start));
                    Some((x, (right - x).max(0.0), block.hold))
                })
                .collect();
            rows.push(PaintedRow {
                row: row.id,
                label: row.name.clone(),
                y,
                height: request.row_height,
                keys,
                blocks,
            });
        }

        let markers = model
            .markers
            .iter()
            .filter(|marker| marker.tick >= request.start && marker.tick <= request.end)
            .map(|marker| (frame_x(marker.tick), marker.origin.code()))
            .collect();
        let annotations = annotation_frames
            .iter()
            .filter(|frame| **frame >= request.start && **frame <= request.end)
            .map(|frame| frame_x(*frame))
            .collect();

        let width = request.gutter + frames as f32 * request.column_width;
        let height = request.header + rows.len() as f32 * request.row_height;
        Self {
            request,
            width,
            height,
            columns,
            rows,
            markers,
            annotations,
            empty: model.rows.is_empty(),
        }
    }
}
