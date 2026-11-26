//! Typed playback errors.
//!
//! `anim_playback` sits above simulation, scene, render, camera and character
//! and below export/app. It may not name `anim_export`, so it owns this small
//! error vocabulary; `anim_export` maps each variant onto its existing public
//! variants without changing a single message.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum PlaybackError {
    #[error("simulation preparation failed: {0}")]
    Simulation(String),
    #[error("camera evaluation failed: {0}")]
    Camera(String),
    #[error("face solve failed: {0}")]
    FaceSolve(String),
    #[error("face cel draw extraction failed: {0}")]
    FaceDraw(String),
    #[error("face deform draw extraction failed: {0}")]
    FaceDeform(String),
    #[error("GPU render failure: {0}")]
    Render(String),
    #[error("invalid playback settings: {0}")]
    Invalid(String),
    /// A range was requested whose previous-render history is not declared.
    /// The blueprint forbids guessing: an unbounded or unknown history is a
    /// refusal, never a silent one-frame fallback.
    #[error("playback history is unknown: {0}")]
    UnknownHistory(String),
    #[error("playback cancelled")]
    Cancelled,
    #[error("missing L0 cel key blocks strict export (spec §41): override record {record} covers frame {frame} and the solved face key resolved to no cel-library entry")]
    MissingL0CelKey { record: u64, frame: i64 },
}

pub type PlaybackResult<T> = Result<T, PlaybackError>;

impl From<anim_sim::error::SimError> for PlaybackError {
    fn from(error: anim_sim::error::SimError) -> Self {
        Self::Simulation(error.to_string())
    }
}

impl From<anim_camera::CameraError> for PlaybackError {
    fn from(error: anim_camera::CameraError) -> Self {
        Self::Camera(error.to_string())
    }
}

impl From<anim_render::RenderError> for PlaybackError {
    fn from(error: anim_render::RenderError) -> Self {
        Self::Render(error.to_string())
    }
}
