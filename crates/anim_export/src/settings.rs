//! Export settings, validation, immutable resolved settings and codec matrix (spec §18.3, §18.4, §18.5).
//!
//! Defines the export configuration schema, validates against project capabilities,
//! and resolves to immutable settings used by the export pipeline.

use crate::error::{ExportError, ExportResult};
use anim_core::time::{FrameRange, FrameRate};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Codec identifier (spec §18.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CodecId {
    /// H.264 in MP4 container
    H264Mp4,
    /// H.264 in MOV container
    H264Mov,
    /// ProRes 4444 in MOV container
    ProresMov,
    /// PNG sequence
    PngSequence,
}

/// Quality profile (spec §18.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QualityProfile {
    /// Lossless / visually lossless
    Lossless,
    /// High quality (CRF 18 for H.264, standard for ProRes)
    High,
    /// Medium quality (CRF 23 for H.264)
    Medium,
    /// Preview quality (CRF 28 for H.264)
    Preview,
}

/// Alpha handling mode (spec §18.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportAlphaMode {
    /// Reject alpha (fail if present)
    Reject,
    /// Premultiply alpha into RGB (for opaque output)
    Premultiply,
    /// Keep alpha channel (only for codecs/containers that support it)
    Keep,
    /// Composite over opaque background color
    CompositeOver,
}

/// Audio output mode (spec §18.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioMode {
    /// No audio track
    None,
    /// PCM 16-bit little-endian (WAV)
    PcmS16le,
    /// AAC (lossy)
    Aac,
}

/// On-disk export settings (spec §18.8).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportSettings {
    /// Schema version for forward compatibility
    pub schema_version: u32,
    /// Frame range to export [first, end)
    pub frames: FrameRange,
    /// Frame rate (rational)
    pub fps: FrameRate,
    /// Output width in pixels
    pub width: u32,
    /// Output height in pixels
    pub height: u32,
    /// Video codec
    pub codec: CodecId,
    /// Quality profile
    pub quality: QualityProfile,
    /// Alpha handling
    pub alpha: ExportAlphaMode,
    /// Audio mode
    pub audio: AudioMode,
    /// Output file path
    pub destination: PathBuf,
    /// Overwrite existing file
    pub overwrite: bool,
    /// Optional opaque background color for alpha compositing (RGBA u8)
    pub background_color: Option<[u8; 4]>,
    /// Chunk samples for audio (default 1024)
    pub chunk_samples: u32,
    /// How many concurrent readback slots the render loop may hold (spec 20.7
    /// lists this as a tunable that must not change the artifact). Landed here
    /// because `anim_export::execution` is the only production code that owns a
    /// `ReadbackRing`; until now the ring's capacity was a literal 3 in the
    /// middle of the export path and the CLI flag existed only on `determinism`,
    /// where nothing consumed it (task #20).
    #[serde(default = "default_readback_slots")]
    pub readback_slots: u32,
}

pub(crate) fn default_readback_slots() -> u32 {
    3
}

impl Default for ExportSettings {
    fn default() -> Self {
        Self {
            schema_version: 1,
            frames: FrameRange::new(0, 100).unwrap(),
            fps: anim_core::time::FrameRate::new(24000, 1001).unwrap(),
            width: 1920,
            height: 1080,
            codec: CodecId::H264Mp4,
            quality: QualityProfile::High,
            alpha: ExportAlphaMode::Reject,
            audio: AudioMode::None,
            destination: PathBuf::from("output.mp4"),
            overwrite: false,
            background_color: None,
            chunk_samples: 1024,
            readback_slots: default_readback_slots(),
        }
    }
}

/// Resolved, immutable export configuration (spec §18.5 step 1).
/// Created by `validate()` and passed to the export pipeline.
#[derive(Debug, Clone)]
pub struct ResolvedExport {
    pub settings: ExportSettings,
    pub profile: CodecProfile,
    pub ffmpeg_path: std::path::PathBuf,
    pub ffprobe_path: std::path::PathBuf,
    pub ffmpeg_version: String,
    pub ffmpeg_hash: String,
    pub ffprobe_version: String,
}

/// Codec profile with explicit FFmpeg arguments (spec §18.6, §18.7).
#[derive(Debug, Clone)]
pub struct CodecProfile {
    pub codec: CodecId,
    pub quality: QualityProfile,
    pub container: ContainerFormat,
    pub video_codec: String,
    pub video_args: Vec<String>,
    pub audio_codec: Option<String>,
    pub audio_args: Vec<String>,
    pub muxer_args: Vec<String>,
    pub file_extension: String,
    pub supports_alpha: bool,
    pub requires_even_dimensions: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerFormat {
    Mp4,
    Mov,
    PngSequence,
}

/// FFmpeg/FFprobe tool paths and versions (spec §18.3, §18.7).
#[derive(Debug, Clone)]
pub struct FFmpegTools {
    pub ffmpeg_path: std::path::PathBuf,
    pub ffprobe_path: std::path::PathBuf,
    pub ffmpeg_version: String,
    pub ffprobe_version: String,
    pub ffmpeg_hash: String,
}

impl ExportSettings {
    /// Validate settings against project and resolve codec profile (spec §18.5 step 1-2).
    pub fn validate(
        &self,
        project: &anim_project::ProjectDocument,
    ) -> ExportResult<ResolvedExport> {
        // Schema version
        if self.schema_version != 1 {
            return Err(ExportError::InvalidSettings(format!(
                "unsupported schema version: {}",
                self.schema_version
            )));
        }

        // The document owns its frame rate. `--fps` is an ASSERTION about it, not
        // an override: exporting a 24/1 document at 30000/1001 made the per-frame
        // sample points disagree with the document's own `frame_containing`, which
        // was measured duplicating and skipping document frames (0,0,1,2,3,4,4,5 for
        // the first eight) while still tagging the container 30000/1001 and exiting
        // 0. Comparison is exact-rational, so 48/2 and 24000/1000 name the rate the
        // document holds.
        let requested =
            anim_core::Rational::new(i128::from(self.fps.num), i128::from(self.fps.den))
                .map_err(|e| ExportError::InvalidSettings(e.to_string()))?;
        let authored = anim_core::Rational::new(
            i128::from(project.frame_rate.num),
            i128::from(project.frame_rate.den),
        )
        .map_err(|e| ExportError::InvalidSettings(e.to_string()))?;
        if requested != authored {
            return Err(ExportError::InvalidSettings(format!(
                "export frame rate {}/{} disagrees with the document frame rate {}/{}",
                self.fps.num, self.fps.den, project.frame_rate.num, project.frame_rate.den
            )));
        }

        // Frame range
        if self.frames.start >= self.frames.end {
            return Err(ExportError::InvalidSettings(
                "empty or reversed frame range".into(),
            ));
        }

        // Dimensions
        if self.width == 0 || self.height == 0 {
            return Err(ExportError::InvalidSettings("zero dimensions".into()));
        }
        // A ring with no slots cannot be constructed, and the claim being made
        // here is that this tunable is LIVE - refusing 0 is what distinguishes a
        // consumed parameter from one that is merely accepted (task #20).
        if self.readback_slots == 0 {
            return Err(ExportError::InvalidSettings(
                "readback slots must be nonzero; a ring with no capacity cannot                  be constructed"
                    .into(),
            ));
        }
        if self.width > 8192
            || self.height > 8192
            || self.chunk_samples == 0
            || self.frames.start < 0
        {
            return Err(ExportError::InvalidSettings("export requires nonnegative frames, nonzero chunks, and dimensions at most 8192".into()));
        }
        FrameRate::new(self.fps.num, self.fps.den)
            .map_err(|e| ExportError::InvalidSettings(e.to_string()))?;
        if !matches!(
            (self.codec, self.audio),
            (_, AudioMode::None)
                | (CodecId::H264Mp4, AudioMode::Aac)
                | (CodecId::ProresMov, AudioMode::PcmS16le)
                | (CodecId::PngSequence, AudioMode::PcmS16le)
        ) {
            return Err(ExportError::InvalidSettings(
                "audio codec is incompatible with the container".into(),
            ));
        }

        // Codec/container validation
        let profile = self.resolve_codec_profile()?;

        // Even dimensions for H.264
        if profile.requires_even_dimensions
            && (!self.width.is_multiple_of(2) || !self.height.is_multiple_of(2))
        {
            return Err(ExportError::OddDimensions {
                width: self.width,
                height: self.height,
            });
        }

        // Alpha handling
        if self.alpha == ExportAlphaMode::CompositeOver
            && self.background_color.map(|c| c[3]) != Some(255)
        {
            return Err(ExportError::InvalidSettings(
                "compositing requires an explicit opaque background".into(),
            ));
        }
        if self.alpha == ExportAlphaMode::Keep && !profile.supports_alpha {
            return Err(ExportError::AlphaNotSupported {
                codec: format!("{:?}", self.codec),
            });
        }

        // Destination
        if self.destination.exists() && !self.overwrite {
            return Err(ExportError::DestinationExists(self.destination.clone()));
        }

        // Parent directory must exist
        if let Some(parent) = self.destination.parent() {
            if !parent.as_os_str().is_empty() && !parent.exists() {
                return Err(ExportError::InvalidSettings(format!(
                    "destination parent directory does not exist: {}",
                    parent.display()
                )));
            }
        }

        // Find FFmpeg/FFprobe
        let (ffmpeg_path, ffprobe_path, ffmpeg_version, ffprobe_version, ffmpeg_hash) =
            Self::find_ffmpeg()?;

        Ok(ResolvedExport {
            settings: self.clone(),
            profile,
            ffmpeg_path,
            ffprobe_path,
            ffmpeg_version,
            ffmpeg_hash,
            ffprobe_version,
        })
    }

    fn resolve_codec_profile(&self) -> ExportResult<CodecProfile> {
        use CodecId::*;
        use ExportAlphaMode::*;
        use QualityProfile::*;

        let profile = match (self.codec, self.quality, self.alpha) {
            (H264Mp4, Lossless, Reject | CompositeOver) => CodecProfile {
                codec: H264Mp4,
                quality: Lossless,
                container: ContainerFormat::Mp4,
                video_codec: "libx264".into(),
                video_args: vec![
                    "-crf".into(),
                    "0".into(),
                    "-preset".into(),
                    "veryslow".into(),
                    "-pix_fmt".into(),
                    "yuv420p".into(),
                ],
                audio_codec: None,
                audio_args: vec![],
                muxer_args: vec!["-movflags".into(), "+faststart".into()],
                file_extension: "mp4".into(),
                supports_alpha: false,
                requires_even_dimensions: true,
            },
            (H264Mp4, High, Reject | CompositeOver) => CodecProfile {
                codec: H264Mp4,
                quality: High,
                container: ContainerFormat::Mp4,
                video_codec: "libx264".into(),
                video_args: vec![
                    "-crf".into(),
                    "18".into(),
                    "-preset".into(),
                    "slow".into(),
                    "-pix_fmt".into(),
                    "yuv420p".into(),
                ],
                audio_codec: None,
                audio_args: vec![],
                muxer_args: vec!["-movflags".into(), "+faststart".into()],
                file_extension: "mp4".into(),
                supports_alpha: false,
                requires_even_dimensions: true,
            },
            (H264Mp4, Medium, Reject | CompositeOver) => CodecProfile {
                codec: H264Mp4,
                quality: Medium,
                container: ContainerFormat::Mp4,
                video_codec: "libx264".into(),
                video_args: vec![
                    "-crf".into(),
                    "23".into(),
                    "-preset".into(),
                    "medium".into(),
                    "-pix_fmt".into(),
                    "yuv420p".into(),
                ],
                audio_codec: None,
                audio_args: vec![],
                muxer_args: vec!["-movflags".into(), "+faststart".into()],
                file_extension: "mp4".into(),
                supports_alpha: false,
                requires_even_dimensions: true,
            },
            (H264Mp4, Preview, Reject | CompositeOver) => CodecProfile {
                codec: H264Mp4,
                quality: Preview,
                container: ContainerFormat::Mp4,
                video_codec: "libx264".into(),
                video_args: vec![
                    "-crf".into(),
                    "28".into(),
                    "-preset".into(),
                    "fast".into(),
                    "-pix_fmt".into(),
                    "yuv420p".into(),
                ],
                audio_codec: None,
                audio_args: vec![],
                muxer_args: vec!["-movflags".into(), "+faststart".into()],
                file_extension: "mp4".into(),
                supports_alpha: false,
                requires_even_dimensions: true,
            },
            (H264Mov, _, Keep) => CodecProfile {
                codec: H264Mov,
                quality: self.quality,
                container: ContainerFormat::Mov,
                video_codec: "libx264".into(),
                video_args: Self::h264_args(self.quality),
                audio_codec: None,
                audio_args: vec![],
                muxer_args: vec!["-movflags".into(), "+faststart".into()],
                file_extension: "mov".into(),
                supports_alpha: false, // H.264 doesn't truly support alpha
                requires_even_dimensions: true,
            },
            (ProresMov, Lossless, Keep) => CodecProfile {
                codec: ProresMov,
                quality: Lossless,
                container: ContainerFormat::Mov,
                video_codec: "prores_ks".into(),
                video_args: vec![
                    "-profile:v".into(),
                    "4444".into(),
                    "-pix_fmt".into(),
                    "yuva444p10le".into(),
                ],
                audio_codec: None,
                audio_args: vec![],
                muxer_args: vec![],
                file_extension: "mov".into(),
                supports_alpha: true,
                requires_even_dimensions: false,
            },
            (ProresMov, High, Keep) => CodecProfile {
                codec: ProresMov,
                quality: High,
                container: ContainerFormat::Mov,
                video_codec: "prores_ks".into(),
                video_args: vec![
                    "-profile:v".into(),
                    "4444".into(),
                    "-pix_fmt".into(),
                    "yuva444p10le".into(),
                ],
                audio_codec: None,
                audio_args: vec![],
                muxer_args: vec![],
                file_extension: "mov".into(),
                supports_alpha: true,
                requires_even_dimensions: false,
            },
            (PngSequence, _, _) => CodecProfile {
                codec: PngSequence,
                quality: self.quality,
                container: ContainerFormat::PngSequence,
                video_codec: "png".into(),
                video_args: vec!["-pix_fmt".into(), "rgba".into()],
                audio_codec: None,
                audio_args: vec![],
                muxer_args: vec![],
                file_extension: "png".into(),
                supports_alpha: true,
                requires_even_dimensions: false,
            },
            _ => {
                return Err(ExportError::InvalidCodecContainer {
                    codec: format!("{:?}", self.codec),
                    container: format!("{:?}", self.quality),
                })
            }
        };

        Ok(profile)
    }

    fn h264_args(quality: QualityProfile) -> Vec<String> {
        match quality {
            QualityProfile::Lossless => {
                vec!["-crf".into(), "0".into(), "-preset".into(), "veryslow".into()]
            }
            QualityProfile::High => {
                vec!["-crf".into(), "18".into(), "-preset".into(), "slow".into()]
            }
            QualityProfile::Medium => {
                vec!["-crf".into(), "23".into(), "-preset".into(), "medium".into()]
            }
            QualityProfile::Preview => {
                vec!["-crf".into(), "28".into(), "-preset".into(), "fast".into()]
            }
        }
    }

    fn find_ffmpeg(
    ) -> ExportResult<(std::path::PathBuf, std::path::PathBuf, String, String, String)>
    {
        // Resolution order, and why each step exists:
        //   1. `$ANIM_ENGINE_CONFIG` - an explicit setting that silently fell back
        //      would be worse than no setting at all, so a value naming no file is
        //      a hard refusal rather than a retry.
        //   2. `config/default.toml` found by walking up from the working directory
        //      (a CLI launched inside the repo) or from the executable (a shipped
        //      tree keeps config/ beside the binaries).
        //   3. system PATH - what this call did before the paths were pinned, and
        //      what HEAD's `which::which` resolved. The editor reaches `validate()`
        //      as a pre-launch check from whatever directory the host process
        //      lives in, and the build cache here is NOT under the repository, so
        //      an ancestor search cannot always find the file. Guessing must not
        //      turn into a hard failure, but a PATH hit is recorded below as the
        //      unpinned branch it is.
        let (ffmpeg_path, ffprobe_path) = match locate_default_config() {
            ConfigLookup::Found(path) => {
                let config = std::fs::read_to_string(&path)?;
                read_tools_from_config(&config).map_err(|e| {
                    ExportError::FfmpegNotFound(format!("{}: {e}", path.display()))
                })?
            }
            ConfigLookup::Absent => {
                let ffmpeg = which::which("ffmpeg").map_err(|_| {
                    ExportError::FfmpegNotFound(
                        "ffmpeg resolved from neither config/default.toml nor PATH".into(),
                    )
                })?;
                let ffprobe = which::which("ffprobe").map_err(|_| {
                    ExportError::FfmpegNotFound(
                        "ffprobe resolved from neither config/default.toml nor PATH".into(),
                    )
                })?;
                (ffmpeg, ffprobe)
            }
            ConfigLookup::Invalid(path) => {
                return Err(ExportError::FfmpegNotFound(format!(
                    "ANIM_ENGINE_CONFIG names no file: {}",
                    path.display()
                )));
            }
        };

        // Get versions
        let ffmpeg_version = std::process::Command::new(&ffmpeg_path)
            .arg("-version")
            .output()
            .map_err(|e| ExportError::FfmpegProcessFailed(e.to_string()))?
            .stdout;
        let ffmpeg_version = String::from_utf8_lossy(&ffmpeg_version)
            .lines()
            .next()
            .unwrap_or("unknown")
            .to_string();

        let ffprobe_version = std::process::Command::new(&ffprobe_path)
            .arg("-version")
            .output()
            .map_err(|e| ExportError::FfmpegProcessFailed(e.to_string()))?
            .stdout;
        let ffprobe_version = String::from_utf8_lossy(&ffprobe_version)
            .lines()
            .next()
            .unwrap_or("unknown")
            .to_string();

        // Hash the ffmpeg executable
        let ffmpeg_bytes = std::fs::read(&ffmpeg_path)
            .map_err(|e| ExportError::FfmpegProcessFailed(e.to_string()))?;
        let ffmpeg_hash = blake3::hash(&ffmpeg_bytes).to_string();

        Ok((ffmpeg_path, ffprobe_path, ffmpeg_version, ffprobe_version, ffmpeg_hash))
    }
}

/// Locates `config/default.toml` WITHOUT depending on the process working
/// directory. The version this replaces read the literal path
/// `"config/default.toml"`, so `validate()` — which every caller reaches,
/// including `anim_editor::Session::request_export` — failed with os error 3 for
/// any process not launched from the repository root. That is what broke the
/// editor end-to-end test, and a production export is exactly the thing that
/// must not care where it was launched from.
///
/// Order: `$ANIM_ENGINE_CONFIG` (a named file, or a typed refusal — an explicit
/// setting that silently falls back would be worse than no setting), then
/// ancestor search from the working directory, then ancestor search from the
/// executable's directory (a shipped tree has `config/` next to the binaries).
fn locate_default_config() -> ConfigLookup {
    const RELATIVE: &str = "config/default.toml";
    if let Some(explicit) = std::env::var_os("ANIM_ENGINE_CONFIG") {
        let path = PathBuf::from(explicit);
        return if path.is_file() {
            ConfigLookup::Found(path)
        } else {
            ConfigLookup::Invalid(path)
        };
    }
    let mut starts: Vec<PathBuf> = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        starts.push(cwd);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(directory) = exe.parent() {
            starts.push(directory.to_path_buf());
        }
    }
    for start in starts {
        let mut ancestor = Some(start.as_path());
        while let Some(candidate) = ancestor {
            let path = candidate.join(RELATIVE);
            if path.is_file() {
                return ConfigLookup::Found(path);
            }
            ancestor = candidate.parent();
        }
    }
    ConfigLookup::Absent
}

/// Where the pinned tool paths came from. Three outcomes are separated on
/// purpose: found, absent anywhere (so PATH is a legitimate answer), and
/// "an explicit setting is wrong" — which must be refused, not retried.
enum ConfigLookup {
    Found(PathBuf),
    Absent,
    Invalid(PathBuf),
}

/// Reads the two pinned tool paths out of `config/default.toml`. The file is
/// TOML and `toml` is not a workspace dependency, so this extracts the two keys
/// it needs by hand; it stays deliberately narrow. An unknown key is ignored, a
/// MISSING one is an error, and every value must be a quoted absolute path that
/// exists — a relative or absent path is refused rather than trusted.
fn read_tools_from_config(config: &str) -> ExportResult<(PathBuf, PathBuf)> {
    let tool_path = |key: &str| -> ExportResult<PathBuf> {
        let value = config
            .lines()
            .filter_map(|line| line.split_once('='))
            .find(|(name, _)| name.trim() == key)
            .ok_or_else(|| {
                ExportError::FfmpegNotFound(format!("missing config key {key}"))
            })?
            .1
            .trim();
        let path: String = serde_json::from_str(value)
            .map_err(|e| ExportError::FfmpegNotFound(format!("{key}: {e}")))?;
        let path = PathBuf::from(path);
        if !path.is_absolute() || !path.is_file() {
            return Err(ExportError::FfmpegNotFound(path.display().to_string()));
        }
        Ok(path)
    };
    Ok((tool_path("ffmpeg_local")?, tool_path("ffprobe_local")?))
}
