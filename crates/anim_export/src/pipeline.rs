//! Audio, render, encode, mux and verification stages (spec §18.6, §18.7, §18.9).
//!
//! Each job owns an isolated render/simulation context and immutable resolved
//! settings. The readback ring supplies backpressure so rendering cannot run
//! more than its slot capacity ahead of FFmpeg.

use crate::error::ExportResult;
use crate::manifest::ExportManifest;
use crate::progress::CancellationToken;
use crate::progress::ProgressSink;
use anim_assets::AssetStore;
use anim_project::ProjectDocument;

/// Export pipeline stages (spec §18.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PipelineStage {
    Validating,
    PreparingSimulation,
    RenderingAudio,
    StartingEncoder,
    RenderingFrames,
    EncodingFrames,
    FinalizingEncoder,
    Muxing,
    VerifyingOutput,
    Publishing,
    Completed,
    Failed,
}

pub type CameraSampler = fn(
    &anim_project::schema::camera::AuthoredCamera,
    anim_core::FramePos,
    anim_core::Rational,
) -> ExportResult<anim_render::camera::CameraView>;

/// Export job context (spec §18.6).
pub struct ExportJob {
    pub manifest: ExportManifest,
    pub resolved: crate::settings::ResolvedExport,
    pub project: ProjectDocument,
    pub asset_store: AssetStore,
    pub current_frame: u64,
    pub total_frames: u64,
    pub stage: PipelineStage,
    pub cancellation_token: CancellationToken,
    pub progress_sink: Box<dyn ProgressSink>,
    /// Collect DXGI local-memory samples from the export process.
    pub gpu_telemetry: bool,
    /// Strict face-cel enforcement (spec §41; CLI `--strict`). Governs ONLY
    /// the cel-key refusal (ADR-0031 R4): deform application rides the
    /// oracle, not this flag. A face-less document with `face_strict` true
    /// exports byte-identical to default (proven by the CLI test of the same
    /// claim).
    pub face_strict: bool,
    pub camera_sampler: Option<CameraSampler>,
    /// Driver-supplied solver outputs, consulted every frame WHEN PRESENT.
    /// The driver builds one for any document with face data, strict or not -
    /// the production solver feed since #29-R4. `anim_export` may not import
    /// the solver crate (spec §18.4; see `face_gate`); the driver that owns
    /// both edges constructs it. A strict export that reaches a record-covered
    /// frame with no oracle is a failure, not a silent pass.
    pub face_oracle: Option<Box<dyn crate::face_gate::FaceOracle>>,
}

/// Export pipeline executor (spec §18.5, §18.7).
pub struct ExportPipeline {
    job: ExportJob,
}

impl Drop for ExportPipeline {
    fn drop(&mut self) {
        // Also runs when the caller cancels the execution future or its deadline expires.
        let _ = crate::publish::cleanup_temp(&self.job.manifest.working_dir);
    }
}

impl ExportPipeline {
    pub fn new(job: ExportJob) -> Self {
        Self { job }
    }

    /// Execute the production path and remove this job's temporary artifacts.
    pub async fn execute(mut self) -> ExportResult<crate::manifest::ExportReport> {
        let result = crate::execution::run(&mut self.job).await;
        let cleanup = crate::publish::cleanup_temp(&self.job.manifest.working_dir);
        match result {
            Ok(report) => {
                cleanup?;
                Ok(report)
            }
            Err(error) => {
                self.job.progress_sink.on_error(&error);
                Err(error)
            }
        }
    }
}
