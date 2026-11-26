//! Lens variant layer (spec §32).
//!
//! Lens presets carry FOV, aperture, focal length and shutter angle. A
//! transition blends between the outgoing and incoming preset over the
//! configured duration. A lens change invalidates motion history.

pub use crate::movement::config::LensPreset;
use anim_core::Rational;

/// A lens parameter set resolved for one tick.
#[derive(Debug, Clone, PartialEq)]
pub struct LensParams {
    pub fov: Rational,
    pub aperture: f64,
    pub focal_length: f64,
    pub shutter_angle: Rational,
}

impl LensParams {
    pub fn from_preset(preset: &LensPreset) -> Self {
        Self {
            fov: preset.fov,
            aperture: preset.aperture,
            focal_length: preset.focal_length,
            shutter_angle: preset.shutter_angle,
        }
    }
}

/// Blend two lens parameter sets.
///
/// `t` is the normalized transition progress in [0, 1].
pub fn blend_lens(a: LensParams, b: LensParams, t: f64) -> LensParams {
    let t = t.clamp(0.0, 1.0);
    if t == 0.0 {
        return a;
    }
    if t == 1.0 {
        return b;
    }
    let fov = a.fov.to_f64() + (b.fov.to_f64() - a.fov.to_f64()) * t;
    let shutter = a.shutter_angle.to_f64()
        + (b.shutter_angle.to_f64() - a.shutter_angle.to_f64()) * t;
    LensParams {
        fov: Rational::new((fov * 1000.0) as i128, 1000).unwrap_or(a.fov),
        aperture: a.aperture + (b.aperture - a.aperture) * t,
        focal_length: a.focal_length + (b.focal_length - a.focal_length) * t,
        shutter_angle: Rational::new((shutter * 1000.0) as i128, 1000)
            .unwrap_or(a.shutter_angle),
    }
}

/// Resolve the lens parameters for a transition progress.
pub fn resolve_lens(
    presets: &[LensPreset],
    from_index: usize,
    to_index: usize,
    progress: f64,
) -> Option<LensParams> {
    let from = presets.get(from_index)?;
    let to = presets.get(to_index)?;
    Some(blend_lens(LensParams::from_preset(from), LensParams::from_preset(to), progress))
}

/// Whether the lens parameters changed discontinuously.
///
/// A lens change invalidates motion history (spec §32 Motion vectors).
pub fn lens_discontinuity(a: LensParams, b: LensParams) -> bool {
    (a.fov.to_f64() - b.fov.to_f64()).abs() > 1e-9
        || (a.focal_length - b.focal_length).abs() > 1e-9
        || (a.aperture - b.aperture).abs() > 1e-9
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(name: &str, fov: i128) -> LensPreset {
        LensPreset {
            name: name.into(),
            fov: Rational::new(fov, 1).unwrap(),
            aperture: 2.8,
            focal_length: 35.0,
            shutter_angle: Rational::new(180, 1).unwrap(),
        }
    }

    #[test]
    fn blend_endpoints_are_exact() {
        let a = LensParams::from_preset(&preset("a", 45));
        let b = LensParams::from_preset(&preset("b", 90));
        assert_eq!(blend_lens(a.clone(), b.clone(), 0.0).fov, a.fov);
        assert_eq!(blend_lens(a.clone(), b.clone(), 1.0).fov, b.fov);
    }

    #[test]
    fn blend_is_monotonic() {
        let a = LensParams::from_preset(&preset("a", 45));
        let b = LensParams::from_preset(&preset("b", 90));
        let mut prev = a.fov.to_f64();
        for i in 0..=50 {
            let v = blend_lens(a.clone(), b.clone(), i as f64 / 50.0).fov.to_f64();
            assert!(v >= prev);
            prev = v;
        }
    }

    #[test]
    fn resolve_lens_rejects_unknown_preset() {
        let presets = vec![preset("a", 45)];
        assert!(resolve_lens(&presets, 0, 9, 0.5).is_none());
        assert!(resolve_lens(&presets, 0, 0, 0.5).is_some());
    }

    #[test]
    fn discontinuity_detected_on_fov_change() {
        let a = LensParams::from_preset(&preset("a", 45));
        let b = LensParams::from_preset(&preset("b", 90));
        assert!(lens_discontinuity(a.clone(), b.clone()));
        assert!(!lens_discontinuity(a.clone(), a.clone()));
    }
}
