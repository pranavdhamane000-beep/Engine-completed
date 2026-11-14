//! Object-conforming finger targets (spec §40 Algorithms).
//!
//! A prop grasp proxy is cylinder, sphere, box or plate. An authored contact
//! band is sampled, offset by the finger pad thickness, then per-digit
//! targets are created. Geometry outside the hand's reach is rejected.

use crate::hand::chain::HandChain;
use crate::hand::error::{HandError, HandResult};
use crate::hand::grips::{EnvelopeShape, GripEnvelope, GripPreset};
use crate::hand::solve::FingerTarget;
use glam::{DVec2, DVec3};

/// The grip frame: origin, handle axis and surface normal at the band.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GripFrame {
    /// Origin of the handle axis in world space.
    pub origin_w: DVec3,
    /// Unit axis of the handle.
    pub axis_w: DVec3,
    /// Unit surface normal at the contact band.
    pub normal_w: DVec3,
}

/// Sample the contact band of an envelope in the grip frame.
///
/// Returns the world-space band center and the band's half-width along the
/// handle axis.
pub fn sample_contact_band(
    envelope: &GripEnvelope,
    frame: &GripFrame,
    band_center: f64,
    band_half_width: f64,
) -> (DVec3, f64) {
    let offset = band_center.clamp(-1.0, 1.0) * envelope.band_extent * 0.5;
    let center = frame.origin_w + frame.axis_w * offset;
    let half = (band_half_width.clamp(0.0, 1.0) * envelope.band_extent) * 0.5;
    (center, half)
}

/// Build the per-digit finger targets for a grip.
///
/// Each participating digit gets a target on the sampled contact band,
/// offset outward by the finger pad thickness. Geometry outside the hand's
/// reach is rejected.
pub fn fit_grip(
    preset: &GripPreset,
    envelope: &GripEnvelope,
    chain: &HandChain,
    frame: GripFrame,
) -> HandResult<Vec<FingerTarget>> {
    if preset.object_fit.digits.is_empty() {
        return Err(HandError::GripOutOfReach { grip: preset.id.0, distance: 0.0 });
    }

    let (band_center, band_half) = sample_contact_band(
        envelope,
        &frame,
        preset.object_fit.band_center,
        preset.object_fit.band_half_width,
    );

    let reach = chain.max_reach();
    let mut targets = Vec::with_capacity(preset.object_fit.digits.len());

    for (i, digit) in preset.object_fit.digits.iter().enumerate() {
        // Digits are distributed along the contact band in canonical order.
        let t = if preset.object_fit.digits.len() == 1 {
            0.0
        } else {
            (i as f64 / (preset.object_fit.digits.len() - 1) as f64) * 2.0 - 1.0
        };
        let along = band_center + frame.axis_w * (t * band_half);
        // Offset outward by the pad thickness.
        let point = along + frame.normal_w * chain.pad_thickness;

        let distance = (point - frame.origin_w).length();
        if distance > reach {
            return Err(HandError::GripOutOfReach { grip: preset.id.0, distance });
        }

        targets.push(FingerTarget::new(
            *digit,
            point,
            frame.normal_w,
            preset.object_fit.curl,
        ));
    }

    Ok(targets)
}

/// Half-width of the grasp volume perpendicular to the handle axis.
pub fn envelope_half_width(envelope: &GripEnvelope) -> f64 {
    match envelope.shape {
        EnvelopeShape::Cylinder | EnvelopeShape::Sphere => envelope.handle_radius,
        EnvelopeShape::Box | EnvelopeShape::Plate => {
            envelope.half_extents.x.max(envelope.half_extents.y)
        }
    }
}

/// Radial offset of the finger pads from the handle axis.
pub fn pad_offset(envelope: &GripEnvelope, pad_thickness: f64) -> f64 {
    envelope_half_width(envelope) + pad_thickness
}

/// A planar projection helper used by the digit solver.
pub fn project_to_plane(point: DVec3, origin: DVec3, direction: DVec3) -> DVec2 {
    let d = point - origin;
    DVec2::new(d.dot(direction), d.length() - d.dot(direction))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hand::grips::builtin_presets;
    use crate::hand::grips::GripKind;

    fn chain() -> HandChain {
        let bones: Vec<crate::BoneId> =
            (0..16).map(|i| crate::BoneId::from_u128(i as u128 + 1)).collect();
        // Realistic finger segment lengths: 5 cm each, 15 cm reach.
        let links: Vec<DVec2> = (0..16).map(|_| DVec2::new(0.05, 0.05)).collect();
        HandChain::from_bones(crate::hand::limits::Side::Right, bones, links, 0.002)
            .unwrap()
    }

    fn frame() -> GripFrame {
        GripFrame { origin_w: DVec3::ZERO, axis_w: DVec3::X, normal_w: DVec3::Y }
    }

    #[test]
    fn grip_fit_produces_one_target_per_digit() {
        let presets = builtin_presets();
        let fist = presets.iter().find(|p| p.kind == GripKind::Fist).unwrap();
        let envelope = GripEnvelope::cylinder(0.02, 0.3);
        let targets = fit_grip(fist, &envelope, &chain(), frame()).unwrap();
        assert_eq!(targets.len(), fist.object_fit.digits.len());
        assert!(targets.iter().all(|t| t.load > 0.0));
    }

    #[test]
    fn out_of_reach_geometry_is_rejected() {
        let presets = builtin_presets();
        let fist = presets.iter().find(|p| p.kind == GripKind::Fist).unwrap();
        let envelope = GripEnvelope::cylinder(5.0, 30.0);
        assert!(fit_grip(fist, &envelope, &chain(), frame()).is_err());
    }

    #[test]
    fn empty_digit_list_is_rejected() {
        let presets = builtin_presets();
        let mut fist = presets.iter().find(|p| p.kind == GripKind::Fist).unwrap().clone();
        fist.object_fit.digits.clear();
        let envelope = GripEnvelope::cylinder(0.02, 0.3);
        assert!(fit_grip(&fist, &envelope, &chain(), frame()).is_err());
    }

    #[test]
    fn band_sampling_is_deterministic() {
        let envelope = GripEnvelope::cylinder(0.02, 0.3);
        let (c1, h1) = sample_contact_band(&envelope, &frame(), 0.5, 0.5);
        let (c2, h2) = sample_contact_band(&envelope, &frame(), 0.5, 0.5);
        assert_eq!(c1, c2);
        assert!((h1 - h2).abs() < 1e-12);
        assert!(h1 > 0.0);
    }

    #[test]
    fn pad_offset_adds_thickness() {
        let envelope = GripEnvelope::cylinder(0.02, 0.3);
        assert!((pad_offset(&envelope, 0.005) - 0.025).abs() < 1e-12);
    }
}
