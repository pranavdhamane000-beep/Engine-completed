//! anim_playback — the shared frame recipe for export and desktop preview.
//!
//! This crate sits ABOVE simulation, scene evaluation, rendering, camera and
//! character solving, and BELOW `anim_export` / the desktop application. It may
//! not depend on export, FFmpeg, winit or the editor: one display call has to
//! produce the same deterministic recipe no matter which caller asks.
//!
//! What lives here:
//! - `PlaybackSession`: owns the simulation context/state/schedule, the camera
//!   session (per-view history and movement controllers) and the face stream.
//! - `FrameRecipe`: one display frame, either a single view or two views with a
//!   transition, plus each view's optional face A/B blend.
//! - the neutral face oracle contracts (`FaceOracle`, `FaceFraming`,
//!   `FaceSolveOutput`, `FaceVerdict`) and the production `SolverFaceOracle`.
//! - transition math shared with the renderer's wipe shader.

#![deny(clippy::all)]
#![allow(clippy::multiple_crate_versions)]

pub mod camera;
pub mod composite;
pub mod error;
pub mod face;
pub mod frame;

pub use camera::{camera_plan_input, CameraSampler, CameraSession, LegacySampler, ViewId};
pub use composite::{wipe_mask, Transition, WipeShape};
pub use error::{PlaybackError, PlaybackResult};
pub use face::{
    check_strict, resolve_face_cel, FaceFraming, FaceOracle, FaceSolveOutput, FaceVerdict,
    SolverFaceOracle,
};
pub use frame::{
    shared_camera_sampler, FaceBlend, FrameRecipe, HistoryPolicy, PlaybackConfig,
    PlaybackSession, ViewRecipe,
};
