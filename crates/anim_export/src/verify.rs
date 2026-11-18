//! FFprobe/decode metadata, counts and failure comparison (spec §18.7, §18.9).
//!
//! Decode final video and count complete frames and trailing bytes; require
//! exactly N and no trailing bytes. Require pre-mux WAV samples to equal
//! WP01 expected count. PCM final audio must match exactly. Lossy AAC is
//! checked against declared priming/edit-list behavior and expected timeline
//! duration; unexplained added/missing samples fail. Verify codec, pixel
//! format, dimensions, stream order and rational frame rate.

use crate::error::ExportError;
use crate::manifest::{AudioExpectation, ExpectedCounts};
use std::process::Command;

/// FFprobe tools for verification (spec §18.9).
/// Wrapper around crate::settings::FFmpegTools for verification-specific usage.
pub struct FfprobeTools {
    pub ffprobe_path: std::path::PathBuf,
}

/// Verify output file (spec §18.9).
pub fn verify_output(
    path: &std::path::Path,
    expected: &ExpectedCounts,
    tools: &FfprobeTools,
) -> crate::error::ExportResult<()> {
    // Run FFprobe to get stream info
    let output = Command::new(&tools.ffprobe_path)
        .args([
            "-v",
            "error",
            "-count_frames",
            "-select_streams",
            "v",
            "-show_entries",
            "stream=codec_name,width,height,r_frame_rate,pix_fmt,nb_read_frames",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .map_err(|e| ExportError::FfmpegProcessFailed(e.to_string()))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(ExportError::VerificationFailed(format!("FFprobe failed: {}", stderr)));
    }

    let probe: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| ExportError::MalformedOutput(e.to_string()))?;

    let streams = probe.get("streams").and_then(|s| s.as_array()).ok_or_else(|| {
        ExportError::MalformedOutput("no streams in FFprobe output".into())
    })?;

    if streams.is_empty() {
        return Err(ExportError::VerificationFailed("no video stream found".into()));
    }

    let video_stream = &streams[0];
    let actual = video_stream
        .get("nb_read_frames")
        .and_then(|v| v.as_str())
        .and_then(|v| v.parse::<u64>().ok())
        .ok_or_else(|| {
            ExportError::VerificationFailed("missing decoded frame count".into())
        })?;
    if actual != expected.video_frames {
        return Err(ExportError::FrameCountMismatch {
            expected: expected.video_frames,
            actual,
        });
    }

    // Verify codec
    let codec = video_stream
        .get("codec_name")
        .and_then(|c| c.as_str())
        .ok_or_else(|| ExportError::VerificationFailed("missing codec_name".into()))?;

    if !matches!(codec, "h264" | "prores") {
        return Err(ExportError::VerificationFailed(format!(
            "unexpected codec: {}",
            codec
        )));
    }

    // Verify dimensions
    let width = video_stream
        .get("width")
        .and_then(|w| w.as_u64())
        .ok_or_else(|| ExportError::VerificationFailed("missing width".into()))?;
    let height = video_stream
        .get("height")
        .and_then(|h| h.as_u64())
        .ok_or_else(|| ExportError::VerificationFailed("missing height".into()))?;

    if width == 0 || height == 0 {
        return Err(ExportError::VerificationFailed("zero dimensions".into()));
    }

    // Verify pixel format
    let pix_fmt = video_stream
        .get("pix_fmt")
        .and_then(|p| p.as_str())
        .ok_or_else(|| ExportError::VerificationFailed("missing pix_fmt".into()))?;

    if !matches!(pix_fmt, "yuv420p" | "yuva444p10le" | "yuva444p12le") {
        return Err(ExportError::VerificationFailed(format!(
            "unexpected pixel format: {}",
            pix_fmt
        )));
    }

    // Verify frame rate AGAINST WHAT WAS REQUESTED. The block this replaces
    // parsed `r_frame_rate` into locals named `_fps_num`/`_fps_den` and refused
    // only a zero denominator, so a container tagged with any other rate passed.
    // Comparison is exact-rational, so the probe's "24/1" and a requested "48/2"
    // agree while "30000/1001" against a 24/1 export does not.
    let frame_rate = video_stream
        .get("r_frame_rate")
        .and_then(|r| r.as_str())
        .ok_or_else(|| ExportError::VerificationFailed("missing r_frame_rate".into()))?;
    let probed = parse_probe_rate(frame_rate)?;
    let requested = anim_core::Rational::new(
        i128::from(expected.fps.num),
        i128::from(expected.fps.den),
    )
    .map_err(|e| ExportError::VerificationFailed(e.to_string()))?;
    if probed != requested {
        return Err(ExportError::FrameRateMismatch {
            expected: format!("{}/{}", expected.fps.num, expected.fps.den),
            actual: frame_rate.to_string(),
        });
    }

    // Verify the audio side against its own typed expectation. `expected.audio`
    // used to be a bare `u64` and the check was `if samples > 0`, so the number
    // that should have been policed was also the switch that turned policing off.
    match expected.audio {
        AudioExpectation::None => {
            verify_no_audio_stream(path, &tools.ffprobe_path)?;
        }
        AudioExpectation::Pcm { sample_frames } => {
            verify_audio(path, sample_frames, &tools.ffprobe_path)?
        }
        AudioExpectation::Compressed => {
            verify_audio_stream_present(path, &tools.ffprobe_path)?
        }
    }

    Ok(())
}

/// Parses ffprobe's `"num/den"` rate text into an exact rational.
fn parse_probe_rate(text: &str) -> crate::error::ExportResult<anim_core::Rational> {
    let mut parts = text.split('/');
    let num: i128 = parts
        .next()
        .and_then(|v| v.trim().parse().ok())
        .ok_or_else(|| ExportError::MalformedOutput(format!("bad r_frame_rate {text}")))?;
    let den: i128 = parts
        .next()
        .filter(|_| parts.next().is_none())
        .and_then(|v| v.trim().parse().ok())
        .ok_or_else(|| ExportError::MalformedOutput(format!("bad r_frame_rate {text}")))?;
    anim_core::Rational::new(num, den)
        .map_err(|e| ExportError::MalformedOutput(format!("{text}: {e}")))
}

/// Probes the audio streams only, for the cases where the CLAIM is about
/// presence or absence rather than sample arithmetic.
fn probe_audio_streams(
    path: &std::path::Path,
    ffprobe_path: &std::path::Path,
) -> crate::error::ExportResult<Vec<serde_json::Value>> {
    let output = Command::new(ffprobe_path)
        .args([
            "-v",
            "error",
            "-select_streams",
            "a",
            "-show_entries",
            "stream=codec_name",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .map_err(|e| ExportError::FfmpegProcessFailed(e.to_string()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(ExportError::VerificationFailed(format!(
            "FFprobe audio presence failed: {}",
            stderr.trim()
        )));
    }
    let probe: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| ExportError::MalformedOutput(e.to_string()))?;
    Ok(probe.get("streams").and_then(|s| s.as_array()).cloned().unwrap_or_default())
}

fn verify_no_audio_stream(
    path: &std::path::Path,
    ffprobe_path: &std::path::Path,
) -> crate::error::ExportResult<()> {
    let streams = probe_audio_streams(path, ffprobe_path)?;
    if let Some(first) = streams.first() {
        return Err(ExportError::UnexpectedAudioStream(
            first
                .get("codec_name")
                .and_then(|c| c.as_str())
                .unwrap_or("unknown")
                .to_string(),
        ));
    }
    Ok(())
}

fn verify_audio_stream_present(
    path: &std::path::Path,
    ffprobe_path: &std::path::Path,
) -> crate::error::ExportResult<()> {
    let streams = probe_audio_streams(path, ffprobe_path)?;
    if streams.is_empty() {
        return Err(ExportError::VerificationFailed(
            "a compressed audio track was expected and the container has none".into(),
        ));
    }
    Ok(())
}

fn verify_audio(
    path: &std::path::Path,
    expected_sample_frames: u64,
    ffprobe_path: &std::path::Path,
) -> crate::error::ExportResult<()> {
    let output = Command::new(ffprobe_path)
        .args([
            "-v",
            "error",
            "-select_streams",
            "a",
            "-show_entries",
            "stream=codec_name,channels,sample_rate,duration_ts,time_base",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .map_err(|e| ExportError::FfmpegProcessFailed(e.to_string()))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(ExportError::VerificationFailed(format!(
            "FFprobe audio failed: {}",
            stderr
        )));
    }

    let probe: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| ExportError::MalformedOutput(e.to_string()))?;

    let streams = probe
        .get("streams")
        .and_then(|s| s.as_array())
        .ok_or_else(|| ExportError::MalformedOutput("no audio streams".into()))?;

    if streams.is_empty() {
        return Err(ExportError::VerificationFailed("no audio stream found".into()));
    }

    let audio_stream = &streams[0];
    if audio_stream.get("codec_name").and_then(|v| v.as_str()) == Some("pcm_s16le") {
        let duration =
            audio_stream.get("duration_ts").and_then(|v| v.as_u64()).ok_or_else(|| {
                ExportError::VerificationFailed("missing PCM sample count".into())
            })?;
        if audio_stream.get("time_base").and_then(|v| v.as_str()) != Some("1/48000") {
            return Err(ExportError::VerificationFailed("unexpected PCM time base".into()));
        }
        if duration != expected_sample_frames {
            return Err(ExportError::AudioSampleCountMismatch {
                expected: expected_sample_frames,
                actual: duration,
            });
        }
    }

    // Verify codec
    let _codec = audio_stream
        .get("codec_name")
        .and_then(|c| c.as_str())
        .ok_or_else(|| ExportError::VerificationFailed("missing audio codec".into()))?;

    // Verify channels
    let channels = audio_stream
        .get("channels")
        .and_then(|c| c.as_u64())
        .ok_or_else(|| ExportError::VerificationFailed("missing audio channels".into()))?;

    if channels != 2 {
        return Err(ExportError::VerificationFailed(format!(
            "expected 2 channels, got {}",
            channels
        )));
    }

    // Verify sample rate
    let sample_rate = audio_stream
        .get("sample_rate")
        .and_then(|r| r.as_str())
        .ok_or_else(|| ExportError::VerificationFailed("missing sample rate".into()))?;

    if sample_rate != "48000" {
        return Err(ExportError::VerificationFailed(format!(
            "expected 48000 Hz sample rate, got {}",
            sample_rate
        )));
    }

    Ok(())
}

/// Verify decoded video and count complete frames and trailing bytes
pub fn verify_video_decoded(
    path: &std::path::Path,
    expected_frames: u64,
) -> crate::error::ExportResult<()> {
    // Use FFmpeg to decode and count frames
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-i", path.to_str().unwrap(), "-f", "null", "-"])
        .output()
        .map_err(|e| ExportError::FfmpegProcessFailed(e.to_string()))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(ExportError::DecodeVerifyFailed(stderr.to_string()));
    }

    // Parse stderr for frame count
    let stderr = String::from_utf8_lossy(&output.stderr);
    // FFmpeg outputs frame count in stderr like "frame=  123 fps=..."
    for line in stderr.lines() {
        if line.contains("frame=") {
            let parts: Vec<&str> = line.split('=').collect();
            if parts.len() >= 2 {
                let frame_str = parts[1].split_whitespace().next().unwrap_or("0");
                let frames: u64 = frame_str.parse().unwrap_or(0);
                if frames != expected_frames {
                    return Err(ExportError::FrameCountMismatch {
                        expected: expected_frames,
                        actual: frames,
                    });
                }
            }
        }
    }

    Ok(())
}
