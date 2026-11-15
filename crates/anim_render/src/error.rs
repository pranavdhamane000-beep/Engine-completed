//! WP06 error taxonomy (spec §15.11): every failure is typed and LOUD.
//! No silent backend, transfer-function or quality fallback is allowed.
//!
//! Entity fields are formatted descriptions (NodeId display form) so the
//! error type stays independent of engine internals.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum RenderError {
    #[error("missing required texture format or usage: {0}")]
    MissingRequiredFormat(String),

    /// Zero-extent resize is REJECTED and the last valid targets are kept
    /// intact (§15.8: targets are recreated atomically, never destroyed
    /// by a bad resize).
    #[error("zero extent {0}x{1}x{2} rejected; last valid targets retained")]
    ZeroExtent(u32, u32, u32),

    #[error("non-finite transform or draw data on entity {0} (draw_index {1})")]
    NaNTransform(String, u32),

    #[error("non-finite or invalid camera/viewport data: {0}")]
    NonfiniteCamera(String),

    #[error("alpha cutoff {0} invalid; must be finite and within (0.0, 1.0]")]
    InvalidAlphaCutoff(f32),

    #[error("non-finite view depth on entity {0}")]
    NonfiniteViewDepth(String),

    #[error("duplicate sort identity (entity {0}, draw_index {1})")]
    DuplicateSortIdentity(String, u32),

    #[error("node opacity {0} outside [0, 1]")]
    InvalidOpacity(f64),

    /// Authored z whose quantized layer would reach or exceed the
    /// particle band (PARTICLE_LAYER_ORDER), where "particles draw on
    /// top" silently stopped holding. Refused typed instead
    /// (ADR-0022 T2.f item 22).
    #[error("node {0}: z {1} exceeds MAX_SCENE_Z (particle band would be defeated)")]
    ZOutOfRange(String, f64),

    /// A caller-chosen texture format with no block copy size. The
    /// pre-fix path called unreachable!() for it, aborting the export
    /// process from a library (ADR-0022 T2.f item 23).
    #[error("unsupported readback texture format: {0}")]
    UnsupportedReadbackFormat(String),

    #[error("malformed snapshot: {0}")]
    InvalidSnapshot(String),

    #[error("invalid render graph configuration: {0}")]
    InvalidGraph(String),

    /// A request the pinned render profile cannot honestly consume.
    /// ADR-0022 item 19: authored post-effect requests carrying
    /// numeric parameters are REFUSED typed here rather than silently
    /// dropped on the floor (the v1 numeric post profile is pinned by
    /// §15.7 / graph::PINNED_POST_PROFILE and is not per-request
    /// authorable; silently discarding authored values would repeat
    /// the exact "fabricated default masquerading as authorship"
    /// defect this pass repairs).
    #[error("render feature unsupported: {0}")]
    Unsupported(String),

    /// Surface lost/outdated → the receiver reconfigures (§15.11).
    #[error("surface lost; reconfiguration required")]
    SurfaceLost,
    #[error("surface outdated; reconfiguration required")]
    SurfaceOutdated,

    #[error("device lost; history and GPU targets invalidated; clean re-initialization required")]
    DeviceLost,

    #[error("out of memory: {0}")]
    OutOfMemory(String),

    #[error("export failure: {0}")]
    ExportError(String),
}

pub type RenderResult<T> = Result<T, RenderError>;
