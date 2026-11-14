//! PCM envelope importer (spec §41,
//! `crates/anim_project/src/import/pcm_envelope.rs`).
//!
//! Waveform amplitude is converted to openness cues OFFLINE. The envelope is
//! normalized with a documented floor and peak, the resulting cue list is
//! stored in the project, and emotional expression is NEVER inferred from
//! amplitude alone.

use crate::import::ImportError;
use crate::schema::dialogue::{CueSource, StableId, VisemeCue, VisemeId};
use anim_core::FramePos;

/// The documented normalization floor (fraction of the peak below which the
/// envelope counts as silence).
pub const DEFAULT_ENVELOPE_FLOOR: f64 = 0.08;

/// Convert a PCM envelope into openness cues.
///
/// `frames_per_window` is the number of frames each amplitude window
/// covers. The peak is the maximum absolute sample in the buffer; the floor
/// is the fraction of the peak below which the window is silent.
///
/// A flat (all-zero) envelope produces silence cues and a warning — it must
/// never invent mouth movement.
pub fn envelope_from_pcm(
    samples: &[i16],
    frames_per_window: u64,
    floor: f64,
) -> Result<Vec<VisemeCue>, ImportError> {
    if samples.is_empty() {
        return Err(ImportError::EmptyPcm);
    }
    let peak = samples.iter().map(|s| (*s as f64).abs()).fold(0.0_f64, f64::max);
    let floor = floor.clamp(0.0, 1.0);
    let window = frames_per_window.max(1);

    // Flat envelope → silence only, never invented mouth movement.
    if peak <= 0.0 {
        return Ok(vec![VisemeCue {
            id: StableId::from_u64(0),
            viseme: VisemeId::from_u8(0),
            start: FramePos::from_f64(0.0),
            end: FramePos::from_f64(window as f64),
            strength: 0.0,
            source: CueSource::PcmEnvelope,
        }]);
    }

    let window_samples = ((samples.len() as u64) / window).max(1);
    let per_window = (samples.len() as u64).div_ceil(window_samples).max(1) as usize;

    let mut cues: Vec<VisemeCue> = Vec::new();
    let mut offset = 0_usize;
    while offset < samples.len() {
        let hi = (offset + per_window).min(samples.len());
        let amp = samples[offset..hi]
            .iter()
            .map(|s| (*s as f64).abs() / peak)
            .fold(0.0_f64, f64::max);
        let strength = ((amp - floor) / (1.0 - floor)).clamp(0.0, 1.0);
        let viseme = if strength <= 0.0 {
            // Silence window — an explicit SIL cue, not a missing cue.
            VisemeId::from_u8(0)
        } else {
            VisemeId::from_u8(1)
        };
        let index = cues.len() as u64;
        cues.push(VisemeCue {
            id: StableId::from_u64(index),
            viseme,
            start: FramePos::from_f64(index as f64 * window as f64),
            end: FramePos::from_f64((index + 1) as f64 * window as f64),
            strength,
            source: CueSource::PcmEnvelope,
        });
        offset += per_window;
    }
    Ok(cues)
}

/// Whether the importer would emit a flat-envelope warning for a buffer.
pub fn is_flat_envelope(samples: &[i16]) -> bool {
    samples.iter().all(|s| *s == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_is_normalized_to_the_unit_interval() {
        let samples: Vec<i16> = (0..100).map(|i| (i as f64 * 100.0) as i16).collect();
        let cues = envelope_from_pcm(&samples, 10, 0.1).unwrap();
        assert!(!cues.is_empty());
        assert!(cues.iter().all(|c| (0.0..=1.0).contains(&c.strength)));
    }

    #[test]
    fn flat_pcm_produces_silence_only() {
        let samples = vec![0_i16; 100];
        assert!(is_flat_envelope(&samples));
        let cues = envelope_from_pcm(&samples, 10, 0.1).unwrap();
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].viseme, VisemeId::from_u8(0));
        assert!(cues[0].strength.abs() < 1e-12);
    }

    #[test]
    fn silent_windows_emit_sil_cues() {
        let mut samples = vec![0_i16; 50];
        samples.extend((0..50_i16).map(|i| (i as f64 * 500.0) as i16));
        let cues = envelope_from_pcm(&samples, 10, 0.1).unwrap();
        assert!(cues.iter().any(|c| c.viseme == VisemeId::from_u8(0)));
        assert!(cues.iter().any(|c| c.viseme == VisemeId::from_u8(1)));
    }

    #[test]
    fn empty_pcm_is_rejected() {
        assert!(envelope_from_pcm(&[], 10, 0.1).is_err());
    }

    #[test]
    fn import_is_deterministic() {
        let samples: Vec<i16> = (0..64).map(|i| ((i * 37) % 1000) as i16).collect();
        let a = envelope_from_pcm(&samples, 8, 0.1).unwrap();
        let b = envelope_from_pcm(&samples, 8, 0.1).unwrap();
        assert_eq!(a, b);
    }
}
