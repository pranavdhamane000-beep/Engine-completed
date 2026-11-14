//! WP21 — Timing, spacing and dope-sheet production tools (spec §43).
//!
//! The tools MEASURE and ORGANIZE animation; they never "improve" it and
//! never mutate the document except through WP03 commands. Hard rules
//! enforced across this module:
//!   - every view is a pure function of (document digest, revision,
//!     view-config digest) — see [`cache`];
//!   - the dope sheet and the X-sheet share one row/key model
//!     ([`model::DopeSheetModel`]) so views cannot disagree;
//!   - annotations, ghosts, markers, onion data and preferences are
//!     project data (`anim_project::schema::{timing, annotations}`) or
//!     explicitly session-only — and export ignores ALL of them
//!     (`anim_export::timing_isolation`, spec §43 integration).

pub mod analysis;
pub mod arcs;
pub mod cache;
pub mod clipboard;
pub mod curves;
pub mod derivatives;
pub mod dope_sheet;
pub mod error;
pub mod exposure;
pub mod ghosts;
pub mod markers;
pub mod model;
pub mod onion;
pub mod painter;
pub mod review;
pub mod selection;
pub mod silhouette;
pub mod spacing;
pub mod x_sheet;

pub use analysis::{
    analysis_key, analyze, render_report, AnalysisCache, AnalysisKey, AnalysisRequest,
    ArcSubject, CachedReport, DEFAULT_ANALYSIS_CACHE_CAPACITY,
};
pub use arcs::{
    measure_arc, measure_arc_of, project_samples, ArcIssue, ArcReport, ArcSegment,
    ArcThresholds, PlaneTransform, ProjectSample,
};
pub use cache::{cache_key, CacheKey, TimingViewCache, DEFAULT_VIEW_CACHE_CAPACITY};
pub use clipboard::{
    copy, parse_external, paste_command, referenced_nodes, to_json, CopiedSelection,
};
pub use curves::{curve_views, CurvePoint, CurveView};
pub use derivatives::{
    differentiate, first_difference, max_abs, measure_derivatives, sample_row,
    second_difference, DerivativeKind, DerivativeSeries, GridSample, SampleDiagnostic,
};
pub use dope_sheet::{
    derive_dope_sheet, ViewConfig, XSheetFilter, CAMERA_PROPERTY_NAMES, MAX_WINDOW_FRAMES,
};
pub use error::{TimingError, TimingResult};
pub use exposure::{
    back_to_ones, detect_holds, detect_redundant_holds, displayed_source, to_cadence,
    Cadence, ConversionReport, HoldRun, RedundantKey,
};
pub use ghosts::{
    capture_ghost, ghost_views, resolve_sample, GhostCapture, GhostSampleView, GhostView,
};
pub use markers::{marker_after, marker_before, markers_in, snap_frame, MarkerTally};
pub use model::{
    resolve_selection, ChannelOwner, ChannelRef, ChannelRole, DopeSheetModel,
    IntervalBlock, KeyFlags, KeyHandle, KeyOrigin, KeyRow, KeyRowId, KeySlot,
    MarkerViewOrigin, PhaseMarkerView, SelectionResolution,
};
pub use onion::{onion_skin, OnionLayer, OnionSide, MAX_ONION_DEPTH};
pub use painter::{GridPaint, LayoutRequest, PaintedRow};
pub use review::{
    infer_phases, level3_rules, load_checklist, measure_phases, review_action,
    snapshot_frame, with_arcs, with_silhouettes, ChecklistFile, ChecklistItem, Diagnostic,
    LegMeasure, PhaseSource, ReviewRow, ReviewRules, ReviewRulesFile, TimingReport,
    Verdict, LEVEL3_CHECKLIST_JSON,
};
pub use selection::KeySelection;
pub use silhouette::{
    measure_silhouette, summary_line, SilhouetteReport, ANALYSIS_VIEW_HEIGHT,
    MAX_SILHOUETTE_RESOLUTION, MIN_SILHOUETTE_RESOLUTION,
};
pub use spacing::{
    measure_row_spacing, measure_spacing, try_measure_spacing, SpacingChart,
    SpacingDiagnostic, SpacingGap,
};
pub use x_sheet::{XSheetFrame, XSheetSource, XSheetView};
