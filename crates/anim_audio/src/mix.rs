//! Ordered mixing, gain, fades, looping and PCM conversion (spec Section17.7, Section17.8).
//!
//! For each output sample, process intersecting planned clips in canonical order.
//! Convert mono to stereo using declared gain; preserve stereo; reject unsupported
//! channel layouts. Apply source gain and sample-indexed fade gains. Accumulate in
//! f64 in stable order, clamp to [-1,1], and round once to signed 16-bit using
//! symmetric rule. No random dither. No adaptive normalization.

use crate::error::{AudioError, AudioResult};

/// Fade curve type (spec Section17.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FadeCurve {
    Linear,
    /// Equal power crossfade (cosine).
    EqualPower,
}

/// Compute fade gain for a sample position within a fade region.
fn fade_gain(pos: u64, len: u64, curve: FadeCurve) -> f64 {
    if len == 0 {
        return 1.0;
    }
    let t = (pos as f64) / (len as f64);
    match curve {
        FadeCurve::Linear => t,
        FadeCurve::EqualPower => {
            // Equal power: sin(t * π/2) for fade-in, cos(t * π/2) for fade-out
            (t * std::f64::consts::FRAC_PI_2).sin()
        }
    }
}

/// Gain at `frame` (counted from the clip's own timeline start) for the clip's
/// fade-in / fade-out windows.
///
/// Both ramps are the spec's EqualPower curve, `sin(t * pi/2)`, evaluated so the
/// two ends are explicit and testable over a window of F frames:
///   fade-in  frame 0      -> sin(0)          = 0 (silence)
///   fade-in  frame F-1    -> sin(pi/2*(F-1)/F) ~ 1
///   fade-out frame 0 of window -> sin(pi/2*(F-1)/F) ~ 1
///   fade-out last frame        -> sin(0)       = 0 (silence)
///
/// The fade-out half is where the previous code was wrong twice over: it
/// computed `source_len - abs_pos` as an UNSIGNED subtraction that panicked when
/// `abs_pos` passed `source_len` (measured at mix.rs:103 during this slice's red
/// run), and it fed the result through `fade_gain(fade_out_len - fade_pos, ...)`,
/// which ramps UP toward the end of the clip - the opposite of a fade-out.
fn fade_gain_at(clip: &crate::time::PlannedClip, frame: u64) -> f64 {
    let mut gain = 1.0;

    if clip.fade_in_samples > 0 && frame < clip.fade_in_samples {
        gain *= fade_gain(frame, clip.fade_in_samples, FadeCurve::EqualPower);
    }

    if clip.fade_out_samples > 0 && clip.timeline.len >= clip.fade_out_samples {
        let window_start = clip.timeline.len - clip.fade_out_samples;
        if frame >= window_start {
            let position = frame - window_start;
            let remaining = clip.fade_out_samples - 1 - position;
            gain *= fade_gain(remaining, clip.fade_out_samples, FadeCurve::EqualPower);
        }
    }

    gain
}

/// Mix a range of the plan into an output buffer (spec Section17.7, Section17.9).
///
/// Input:
/// - plan: the immutable mix plan
/// - assets: asset source providing canonical 48 kHz stereo PCM access
/// - range: sample range to mix (relative to plan start)
/// - out: output buffer (stereo i16, length = range.len * 2)
///
/// Returns number of sample frames written.
pub fn mix_range(
    plan: &crate::plan::MixPlan,
    assets: &dyn PcmAssetSource,
    range: crate::time::SampleRange,
    out: &mut [i16],
) -> AudioResult<u64> {
    let frame_count = range.len as usize;
    let stereo_len = frame_count * 2;

    if out.len() < stereo_len {
        return Err(AudioError::BufferCapacityExceeded {
            requested: stereo_len,
            capacity: out.len(),
        });
    }

    // Accumulator in f64 for stable mixing (spec: accumulate in f64).
    let mut accum = vec![0.0f64; stereo_len];

    // Get clips intersecting the range.
    let range_start = range.start.0;
    let range_end = range_start + frame_count as u64;

    for clip in &plan.clips {
        let clip_start = clip.timeline.start.0;
        let clip_end = clip_start + clip.timeline.len;

        // Check intersection.
        let start = clip_start.max(range_start);
        let end = clip_end.min(range_end);
        if start >= end {
            continue;
        }

        // spec 17.7: "Source position for an output sample is
        // source_start+(output_sample-clip_timeline_start)".
        let base_source = clip.source_start.0 + (start - clip_start);
        let frames_here = end - start;

        // The canonical length is asked of the ASSET, not read from the plan:
        // `PlannedClip::source_len` is the planner's estimate, which ADR-0023
        // already records as fabricated (every cue plans one second regardless of
        // the asset's real length), so deciding exhaustion or a loop wrap from it
        // could land inside a range with no data behind it.
        let source_frames = assets.frame_len(clip.asset_id)?;
        if clip.looped && source_frames == 0 {
            return Err(AudioError::ZeroLengthLoopedClip(clip.clip_id));
        }

        let mut contributed: u64 = 0;
        while contributed < frames_here {
            let requested = base_source + contributed;
            // "looping uses checked modulo by canonical source length".
            let position = if clip.looped { requested % source_frames } else { requested };
            if position >= source_frames {
                // spec 17.7: "Exhausted nonlooping sources contribute silence."
                // The accumulator is already zero-filled, and stopping here is
                // what makes that silence identical at every chunk size.
                break;
            }
            let take = (source_frames - position).min(frames_here - contributed);

            let data = assets.get_pcm(clip.asset_id, position, take)?;
            if data.len() != (take as usize) * 2 {
                return Err(AudioError::ShortAssetRead {
                    asset: clip.asset_id.to_string(),
                    expected: (take as usize) * 2,
                    actual: data.len(),
                });
            }

            let out_base = ((start - range_start + contributed) as usize) * 2;
            for (i, &sample) in data.iter().enumerate() {
                // `i` walks INTERLEAVED samples - two per output frame. The
                // defect this replaces multiplied `i` by 2 as if it counted
                // frames, so a 1024-frame clip wrote past a 2048-sample
                // accumulator (measured: "index out of bounds: the len is 2048
                // but the index is 2048"), and it also wrote ONE sample to both
                // channels, up-mono'ing a source that `get_pcm` documents as
                // already stereo. Canonical asset PCM is 48 kHz stereo
                // interleaved, so channel c of frame k is simply 2k + c.
                //
                // Fades are indexed by position WITHIN THE PLANNED CLIP, not by
                // position in the asset: a cue that starts mid-asset still fades
                // in over its own first frames, and an export range that begins
                // after the fade has elapsed must not replay it.
                let fade_frame = start - clip_start + contributed + (i as u64 / 2);
                let gain = clip.gain * fade_gain_at(clip, fade_frame);
                // i16 -> normalised f64. spec 17.7 says "Accumulate in f64 ...
                // clamp to [-1,1], and round once to signed 16-bit", which only
                // means anything once the samples live in [-1,1]; the previous
                // code added raw i16 magnitudes (up to 32767.0) into that clamp,
                // so ANY non-zero source saturated to full scale.
                accum[out_base + i] += f64::from(sample) / 32768.0 * gain;
            }
            contributed += take;
        }
    }

    // Clamp to [-1,1] and round once to i16 (symmetric rounding).
    for (i, &val) in accum.iter().enumerate() {
        let clamped = val.clamp(-1.0, 1.0);
        // Symmetric rounding: round half away from zero.
        let rounded = if clamped >= 0.0 {
            (clamped * 32767.0 + 0.5) as i16
        } else {
            (clamped * 32768.0 - 0.5) as i16
        };
        out[i] = rounded;
    }

    Ok(frame_count as u64)
}

/// Trait for canonical PCM asset access (spec Section17.9).
pub trait PcmAssetSource {
    /// Get canonical 48 kHz stereo PCM for a clip.
    /// `source_offset` is the sample frame offset into the resampled asset.
    /// `frame_count` is the number of frames to return.
    fn get_pcm(
        &self,
        asset_id: anim_core::id::AssetId,
        source_offset: u64,
        frame_count: u64,
    ) -> AudioResult<Vec<i16>>;

    /// How many canonical STEREO FRAMES this asset actually holds.
    ///
    /// `mix_range` needs it to decide, per spec 17.7, whether a source is
    /// exhausted (contributes silence) or must wrap (checked modulo). It cannot
    /// learn that from `PlannedClip::source_len`, which the planner fabricates as
    /// one second for every cue (ADR-0023's named debt), and it must not discover
    /// it by reading past the end and mapping a panic.
    fn frame_len(&self, asset_id: anim_core::id::AssetId) -> AudioResult<u64>;
}

/// Simple in-memory asset source for offline rendering.
#[derive(Default)]
pub struct MemoryAssetSource {
    pub assets: std::collections::HashMap<anim_core::id::AssetId, Vec<i16>>,
}

impl MemoryAssetSource {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, asset_id: anim_core::id::AssetId, pcm: Vec<i16>) {
        self.assets.insert(asset_id, pcm);
    }
}

impl PcmAssetSource for MemoryAssetSource {
    fn get_pcm(
        &self,
        asset_id: anim_core::id::AssetId,
        source_offset: u64,
        frame_count: u64,
    ) -> AudioResult<Vec<i16>> {
        let pcm = self
            .assets
            .get(&asset_id)
            .ok_or_else(|| AudioError::MissingAsset(asset_id.to_string()))?;
        let start = (source_offset * 2) as usize;
        let end = start + (frame_count * 2) as usize;
        if end > pcm.len() {
            return Err(AudioError::BufferCapacityExceeded {
                requested: end,
                capacity: pcm.len(),
            });
        }
        Ok(pcm[start..end].to_vec())
    }

    fn frame_len(&self, asset_id: anim_core::id::AssetId) -> AudioResult<u64> {
        let pcm = self
            .assets
            .get(&asset_id)
            .ok_or_else(|| AudioError::MissingAsset(asset_id.to_string()))?;
        // Interleaved stereo: two i16 per frame. A stored odd length cannot
        // describe a whole frame, so it is refused rather than silently rounded
        // down (the same reason mix_range refuses a partial asset read).
        if pcm.len() % 2 != 0 {
            return Err(AudioError::ShortAssetRead {
                asset: asset_id.to_string(),
                expected: pcm.len() + 1,
                actual: pcm.len(),
            });
        }
        Ok((pcm.len() / 2) as u64)
    }
}
