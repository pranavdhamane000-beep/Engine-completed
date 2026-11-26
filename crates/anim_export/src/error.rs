//! Export error types (spec §18.11).
//!
//! Stable categories for validation, asset, simulation, GPU, memory,
//! encoder, mux, verification, I/O, cancellation and publication.
//! Broken pipes include FFmpeg status and bounded diagnostics.
//! Timeouts kill and reap the process. Disk-full, short readback,
//! malformed output and verification failures prevent publication.
//! An existing destination without overwrite fails before rendering.
//! Errors never trigger a lower-quality retry or an unverified codec fallback.

use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ExportError {
    #[error("invalid export settings: {0}")]
    InvalidSettings(String),
    #[error("missing or changed asset: {0}")]
    MissingAsset(String),
    #[error("face cel resolution failed: {0}")]
    FaceCel(#[from] anim_scene::face_cel_override::CelOverrideError),
    /// A resolved face cel could not be applied to the draw list. This is a
    /// CPU-side extraction failure, NOT a GPU one: labelling it
    /// `GpuRenderFailed` sends the next reader to the device, the adapter or the
    /// shader when the document's face bindings are what's wrong.
    #[error("face cel draw extraction failed: {0}")]
    FaceDraw(String),
    /// A face-deform packet could not be applied to the draw list - CPU-side,
    /// same discipline as `FaceDraw`: never blame the GPU for a draw-list fact.
    #[error("face deform draw extraction failed: {0}")]
    FaceDeform(String),
    /// Spec §41, verbatim: "Missing L0 cel key blocks strict export." Emitted
    /// only when strict mode is on (`ExportJob::face_strict`); like `FaceDraw`
    /// this is a document/solver fact, so the wording must not name the GPU.
    #[error("missing L0 cel key blocks strict export (spec §41): override record {record} covers frame {frame} and the solved face key resolved to no cel-library entry")]
    MissingL0CelKey { record: u64, frame: i64 },
    /// The driver's face solver refused one frame during a strict export.
    #[error("face solve failed: {0}")]
    FaceSolve(String),
    #[error("camera evaluation failed: {0}")]
    Camera(String),
    #[error("asset hash mismatch: expected {expected}, got {actual}")]
    AssetHashMismatch { expected: String, actual: String },
    #[error("simulation preparation failed: {0}")]
    SimulationFailed(String),
    #[error("GPU render failure: {0}")]
    GpuRenderFailed(String),
    #[error("GPU telemetry failed: {0}")]
    GpuTelemetry(String),
    #[error("memory budget exceeded: {0}")]
    MemoryBudgetExceeded(String),
    #[error("readback failure: {0}")]
    ReadbackFailed(String),
    #[error("FFmpeg not found or invalid: {0}")]
    FfmpegNotFound(String),
    #[error("FFmpeg executable hash mismatch: expected {expected}, got {actual}")]
    FfmpegHashMismatch { expected: String, actual: String },
    #[error("FFmpeg capability missing: {0}")]
    FfmpegCapabilityMissing(String),
    #[error("FFmpeg process failed: {0}")]
    FfmpegProcessFailed(String),
    #[error("FFmpeg stderr: {0}")]
    FfmpegStderr(String),
    #[error("encoder start failed: {0}")]
    EncoderStartFailed(String),
    #[error("encoder write failed: {0}")]
    EncoderWriteFailed(String),
    #[error("mux exit failure: {0}")]
    MuxExitFailure(String),
    #[error("decode verification failed: {0}")]
    DecodeVerifyFailed(String),
    #[error("frame count mismatch: expected {expected}, got {actual}")]
    FrameCountMismatch { expected: u64, actual: u64 },
    /// The container is tagged with a rate the export never asked for. Added with
    /// the fps-vs-document rule: `--fps` is now an assertion about the document,
    /// so verification has to say which of the two disagreed.
    #[error("frame rate mismatch: expected {expected}, got {actual}")]
    FrameRateMismatch { expected: String, actual: String },
    /// A container built with `--audio none` nevertheless carries a track.
    #[error("expected no audio stream, found {0}")]
    UnexpectedAudioStream(String),
    #[error("audio sample count mismatch: expected {expected}, got {actual}")]
    AudioSampleCountMismatch { expected: u64, actual: u64 },
    #[error("disk full: {0}")]
    DiskFull(String),
    #[error("short readback: expected {expected} bytes, got {actual}")]
    ShortReadback { expected: usize, actual: usize },
    #[error("malformed output: {0}")]
    MalformedOutput(String),
    #[error("disk full during write: {0}")]
    DiskFullWrite(String),
    #[error("cancellation requested")]
    Cancelled,
    #[error("timeout: {0}")]
    Timeout(String),
    #[error("device lost: {0}")]
    DeviceLost(String),
    #[error("publication failure: {0}")]
    PublicationFailed(String),
    #[error("destination exists and overwrite=false: {0}")]
    DestinationExists(PathBuf),
    #[error("atomic replace failed: {0}")]
    AtomicReplaceFailed(String),
    #[error("invalid codec for container: codec={codec}, container={container}")]
    InvalidCodecContainer { codec: String, container: String },
    #[error("odd dimensions not supported for codec: {width}x{height}")]
    OddDimensions { width: u32, height: u32 },
    #[error("alpha not supported for codec without opaque background: {codec}")]
    AlphaNotSupported { codec: String },
    #[error("verification failed: {0}")]
    VerificationFailed(String),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
}

pub type ExportResult<T> = Result<T, ExportError>;

impl From<anim_playback::PlaybackError> for ExportError {
    /// Map the shared playback vocabulary onto the public export variants. Each
    /// message is preserved; only the wrapper changes, so a reader sees the
    /// same reason string whichever crate produced it.
    fn from(error: anim_playback::PlaybackError) -> Self {
        use anim_playback::PlaybackError;
        match error {
            PlaybackError::Simulation(message) => Self::SimulationFailed(message),
            PlaybackError::Camera(message) => Self::Camera(message),
            PlaybackError::FaceSolve(message) => Self::FaceSolve(message),
            PlaybackError::FaceDraw(message) => Self::FaceDraw(message),
            PlaybackError::FaceDeform(message) => Self::FaceDeform(message),
            PlaybackError::Render(message) => Self::GpuRenderFailed(message),
            PlaybackError::Invalid(message) | PlaybackError::UnknownHistory(message) => {
                Self::InvalidSettings(message)
            }
            PlaybackError::Cancelled => Self::Cancelled,
            PlaybackError::MissingL0CelKey { record, frame } => {
                Self::MissingL0CelKey { record, frame }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The defect this variant exists for: a CPU-side failure applying a resolved
    /// face cel was reported through `GpuRenderFailed`, which points the next
    /// reader at the device, the adapter or the shader when the document's face
    /// bindings are what is wrong. Asserting the WORDING of both variants is the
    /// only thing that keeps the mislabel from creeping back — the call site
    /// itself is exercised on a real adapter, so a unit test cannot guard it.
    #[test]
    fn a_face_cel_draw_failure_does_not_claim_to_be_a_gpu_failure() {
        let drawn =
            ExportError::FaceDraw("node 7 has no bound part".to_string()).to_string();
        assert!(
            drawn.contains("face cel"),
            "the face-cel draw refusal must name itself, got: {drawn}"
        );
        for gpu_word in ["gpu", "device", "adapter", "shader"] {
            assert!(
                !drawn.to_lowercase().contains(gpu_word),
                "FaceDraw's message mentions {gpu_word:?} - it would misdirect a                  reader to the GPU path: {drawn}"
            );
        }
        // The pair must stay distinguishable: if both messages lost the word
        // "face", the assertion above would pass while the mislabel returned.
        let gpu = ExportError::GpuRenderFailed("attachment lost".to_string()).to_string();
        assert!(
            gpu.to_lowercase().contains("gpu"),
            "GpuRenderFailed no longer says GPU, so the two are indistinguishable: {gpu}"
        );
        assert!(
            !gpu.contains("face cel"),
            "the GPU label absorbed the face wording: {gpu}"
        );
    }

    /// Guards the MAPPING, not just the label. The `#36` plant showed that reverting
    /// the call site to `GpuRenderFailed` passed the whole suite, because the export
    /// tests assert the inner message, which survives either wrapper - so a wording
    /// test alone cannot protect this.
    #[test]
    fn a_face_cel_draw_failure_keeps_the_face_draw_variant() {
        let mapped = ExportError::from(anim_playback::PlaybackError::FaceDraw(
            "target node 7 produced no item".to_string(),
        ));
        match mapped {
            ExportError::FaceDraw(message) => assert!(
                message.contains("target node 7 produced no item"),
                "the mapped error lost the underlying reason: {message}"
            ),
            other => panic!("a face-cel draw failure mapped to {other:?}, not FaceDraw"),
        }
    }
}
