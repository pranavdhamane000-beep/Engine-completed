//! Camera motion layers (spec §27 Algorithms).
//!
//! Motion layers are delta proposals applied in (priority, MotionLayerId)
//! order. Pan/tilt/roll rotate local axes; truck/pedestal/dolly translate
//! camera-local axes; zoom changes FOV without translation. A layer is a
//! delta proposal, not a mutable second timeline.

pub mod crane;
pub mod dolly;
pub mod pan;
pub mod rail;
pub mod zoom;

use crate::error::{CameraError, CameraResult};
use crate::track::{CameraKeyframe, Easing};
use serde::{Deserialize, Serialize};

/// Motion layer identifier.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Default,
    serde::Serialize,
    serde::Deserialize,
)]
pub struct MotionLayerId(pub u64);

impl MotionLayerId {
    pub fn from_u64(v: u64) -> Self {
        Self(v)
    }

    pub fn as_u64(self) -> u64 {
        self.0
    }
}

impl std::fmt::Display for MotionLayerId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Motion kind: the type of delta a layer proposes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MotionKind {
    Pan { delta: crate::Rational },
    Tilt { delta: crate::Rational },
    Roll { delta: crate::Rational },
    Truck { delta: f64 },
    Pedestal { delta: f64 },
    Dolly { delta: f64 },
    Crane { boom: crate::Rational },
    Rail { path: crate::PathId, distance: crate::Rational },
    Orbit { radius: f64, angle: crate::Rational },
    Zoom { fov_delta: crate::Rational },
    WhipPan { arc: crate::Rational, duration: crate::Rational },
    Shake { trauma_source: crate::NodeId },
    Handheld { intensity: f64 },
}

/// A motion layer: id, kind, time span, amount curve, reference frame, priority.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotionLayer {
    pub id: MotionLayerId,
    pub kind: MotionKind,
    pub span: (crate::FramePos, crate::FramePos),
    pub amount: CameraKeyframe,
    pub reference: crate::component::FrameReference,
    pub priority: u16,
}

/// Add a motion layer to a component, validating the kind and span.
pub fn add_motion_layer(
    component: &mut crate::component::CameraComponent,
    layer: MotionLayer,
) -> CameraResult<()> {
    if layer.span.0 > layer.span.1 {
        return Err(CameraError::InvalidTrack(format!(
            "motion layer {}: start > end",
            layer.id.as_u64()
        )));
    }
    component.motion.push(layer);
    // Tie-break by id: sorting by priority ALONE kept stable-insertion
    // order for equal priorities, so two documents that differed only
    // in the order layers were added produced different evaluation
    // order (ADR-0022 T2.d item 16).
    component.motion.sort_by_key(|l| (l.priority, l.id.as_u64()));
    Ok(())
}

/// Remove a motion layer by id.
pub fn remove_motion_layer(
    component: &mut crate::component::CameraComponent,
    id: MotionLayerId,
) -> CameraResult<()> {
    let idx = component
        .motion
        .iter()
        .position(|l| l.id == id)
        .ok_or_else(|| CameraError::CameraNotFound(crate::CameraId(id.as_u64())))?;
    component.motion.remove(idx);
    Ok(())
}

/// Evaluate all motion layers at a given time, returning composed deltas.
///
/// The ramp applied to each layer follows the AUTHORED easing on
/// `layer.amount` — the pre-fix code ignored that easing and always
/// emitted a linear ramp (ADR-0022 T2.d item 16). The result is still
/// quantized to 1/1000, the crate-wide canonical rationalization.
pub fn evaluate_motion_layers(
    layers: &[MotionLayer],
    at: crate::FramePos,
) -> Vec<(MotionLayerId, MotionKind, crate::Rational)> {
    let mut result = Vec::new();
    for layer in layers {
        if at.to_f64() >= layer.span.0.to_f64() && at.to_f64() <= layer.span.1.to_f64() {
            let amount = {
                let dt = layer.span.1.to_f64() - layer.span.0.to_f64();
                if dt == 0.0 {
                    crate::Rational::zero()
                } else {
                    let u = ((at.to_f64() - layer.span.0.to_f64()) / dt).clamp(0.0, 1.0);
                    let eased = match layer.amount.easing {
                        crate::Easing::Linear => u,
                        crate::Easing::Step => {
                            if u < 1.0 {
                                0.0
                            } else {
                                1.0
                            }
                        }
                        crate::Easing::EaseIn => u * u,
                        crate::Easing::EaseOut => 1.0 - (1.0 - u) * (1.0 - u),
                        crate::Easing::EaseInOut => {
                            if u < 0.5 {
                                2.0 * u * u
                            } else {
                                1.0 - (-2.0 * u + 2.0).powi(2) / 2.0
                            }
                        }
                    };
                    crate::Rational::new((eased * 1000.0) as i128, 1000).unwrap()
                }
            };
            result.push((layer.id, layer.kind.clone(), amount));
        }
    }
    result.sort_by_key(|(id, _, _)| *id);
    result
}

impl Default for MotionLayer {
    fn default() -> Self {
        Self {
            id: MotionLayerId::default(),
            kind: MotionKind::Pan { delta: crate::Rational::default() },
            span: (crate::FramePos::from_f64(0.0), crate::FramePos::from_f64(0.0)),
            amount: CameraKeyframe {
                time: crate::FramePos::from_f64(0.0),
                position: glam::Vec3::ZERO,
                rotation: glam::Quat::IDENTITY,
                roll: 0.0,
                fov_vertical: crate::Rational::default(),
                easing: Easing::default(),
            },
            reference: crate::component::FrameReference::CameraLocal,
            priority: 0,
        }
    }
}
