//! Typed error set for the WP21 timing tools (spec §43 error handling).

use thiserror::Error;

/// Every §43 failure mode is typed here; read-only views never mutate the
/// document, so there is no partial-application variant — commands are
/// atomic at the WP03 layer and surface `CommandError` instead.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TimingError {
    /// Structural/config/argument invalidity (message-carrying, project
    /// convention).
    #[error("timing validation: {0}")]
    Validation(String),

    /// The requested scene is not in the document.
    #[error("timing: scene {0} missing from document")]
    MissingScene(String),

    /// §43: "One key cannot produce spacing/arc derivatives" — the view
    /// shows insufficient samples; the caller must NOT extrapolate.
    #[error("timing: insufficient samples ({0} available, {1} required)")]
    InsufficientSamples(usize, usize),

    /// A channel/row reference did not resolve against the current model.
    #[error("timing: unknown channel {0}")]
    UnknownChannel(String),

    // NOTE (WP21 repair): two variants — NonfiniteSample and
    // PasteCollision — were removed here, never having been constructed.
    // Nonfinite measurements are GAPS (SampleDiagnostic), and paste
    // collisions are refused at the COMMAND layer with
    // CommandError::Validation; keeping unconstructible "documented
    // behavior" variants advertised handling no caller ever produced.
    /// §43: clipboard version mismatch is rejected unless an explicit
    /// re-quantize/import command is issued.
    #[error("timing: clipboard version mismatch (found {found}, supported {supported})")]
    ClipboardVersion { found: u32, supported: u32 },
}

/// Result alias for timing views.
pub type TimingResult<T> = Result<T, TimingError>;
