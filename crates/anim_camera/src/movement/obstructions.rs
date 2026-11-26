//! Resolve planar camera constraints before publishing pose and motion history.

use super::collision::{self, CameraCollider};
use super::config::LayerMask;
use super::occlusion::{self, Occluder};
use anim_project::schema::secondary::ColliderId;
use glam::DVec2;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq)]
pub enum ColliderSource {
    #[default]
    Unavailable,
    Missing(ColliderId),
    Known(Vec<CameraCollider>),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ObstructionGeometry {
    pub colliders: ColliderSource,
    pub occluders: Option<Vec<Occluder>>,
    pub offsets: Vec<DVec2>,
    pub fallback: Option<DVec2>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ObstructionDiagnostic {
    MissingCollisionGeometry { collider: Option<ColliderId> },
    MissingOcclusionGeometry,
    MissingSubject,
    CollisionCorrected { collider: ColliderId, fraction: f64 },
    OcclusionOffset { index: usize },
    UsedFallback,
    UnsatisfiedFraming,
}

pub(super) struct Resolution {
    pub point: DVec2,
    pub safe: Option<DVec2>,
    pub framing_weight: f64,
    pub diagnostics: Vec<ObstructionDiagnostic>,
}

pub(super) struct Query {
    pub start: DVec2,
    pub desired: DVec2,
    pub subject: Option<DVec2>,
    pub previous_safe: Option<DVec2>,
    pub layers: LayerMask,
    pub padding: f64,
    pub protected_position: bool,
}

impl ObstructionGeometry {
    pub(super) fn resolve(&self, query: Query) -> crate::CameraResult<Resolution> {
        use ObstructionDiagnostic::*;
        let as_camera = |point: DVec2| point.as_vec2().as_dvec2();
        let desired = as_camera(query.desired);
        let start = as_camera(query.previous_safe.unwrap_or(query.start));
        let fallback = self.fallback.map(as_camera);
        if !desired.is_finite()
            || !start.is_finite()
            || !query.padding.is_finite()
            || query.padding < 0.0
            || fallback.is_some_and(|p| !p.is_finite())
            || self.offsets.iter().any(|p| !p.is_finite())
            || self
                .occluders
                .iter()
                .flatten()
                .any(|o| !o.from.is_finite() || !o.to.is_finite())
        {
            return Err(crate::CameraError::InvalidTrack(
                "invalid camera obstruction inputs".into(),
            ));
        }
        let collision_on = query.layers.contains(LayerMask::COLLISION);
        let occlusion_on = query.layers.contains(LayerMask::OCCLUSION);
        let mut diagnostics = Vec::new();
        let colliders = match &self.colliders {
            ColliderSource::Known(shapes) => Some(shapes.as_slice()),
            ColliderSource::Unavailable | ColliderSource::Missing(_) => {
                let collider = match self.colliders {
                    ColliderSource::Missing(id) => Some(id),
                    _ => None,
                };
                diagnostics.push(MissingCollisionGeometry { collider });
                None
            }
        };
        if occlusion_on {
            if self.occluders.is_none() {
                diagnostics.push(MissingOcclusionGeometry);
            }
            if query.subject.is_none() {
                diagnostics.push(MissingSubject);
            }
        }

        // Every candidate must be outside all shapes and reachable from the
        // last safe point. If the initial camera is embedded, allow only a
        // normal correction until a clear point exists.
        let is_clear = |point: DVec2, colliders: &[CameraCollider]| {
            collision::clear(point, colliders, query.padding)
        };
        let mut safe_desired = None;
        if let Some(shapes) = colliders {
            if let Some(hit) = collision::sweep(start, desired, shapes, query.padding) {
                if collision_on && !query.protected_position {
                    safe_desired =
                        collision::corrected(start, desired, hit, shapes, query.padding);
                    if safe_desired.is_some() {
                        diagnostics.push(CollisionCorrected {
                            collider: hit.id,
                            fraction: hit.fraction,
                        });
                    }
                }
            } else if is_clear(desired, shapes) {
                safe_desired = Some(desired);
            }
        }
        let can_move = |point: DVec2| {
            colliders.is_some_and(|shapes| {
                is_clear(point, shapes)
                    && collision::sweep(start, point, shapes, query.padding).is_none()
            })
        };
        let has_sight = |point: DVec2| match (query.subject, self.occluders.as_deref()) {
            (Some(subject), Some(occluders)) => {
                !occlusion::is_occluded(point, subject, occluders)
            }
            _ => false,
        };
        if let Some(point) = safe_desired {
            if !occlusion_on || has_sight(point) {
                return Ok(Resolution {
                    point,
                    safe: Some(point),
                    framing_weight: 1.0,
                    diagnostics,
                });
            }
        }

        if occlusion_on && !query.protected_position {
            let anchor = safe_desired.unwrap_or(desired);
            for (index, offset) in self.offsets.iter().enumerate() {
                let point = as_camera(anchor + *offset);
                if can_move(point) && has_sight(point) {
                    diagnostics.push(OcclusionOffset { index });
                    return Ok(Resolution {
                        point,
                        safe: Some(point),
                        framing_weight: 1.0,
                        diagnostics,
                    });
                }
            }
        }

        if !query.protected_position {
            if let Some(point) = fallback.filter(|p| {
                let clearance = colliders.is_none() || can_move(*p);
                let sight = !occlusion_on
                    || self.occluders.is_none()
                    || query.subject.is_none()
                    || has_sight(*p);
                clearance && sight
            }) {
                diagnostics.push(UsedFallback);
                let verified = colliders.is_some() && (!occlusion_on || has_sight(point));
                if !verified {
                    diagnostics.push(UnsatisfiedFraming);
                }
                return Ok(Resolution {
                    point,
                    safe: colliders.is_some().then_some(point),
                    framing_weight: if verified { 1.0 } else { 0.0 },
                    diagnostics,
                });
            }
        }

        diagnostics.push(UnsatisfiedFraming);
        let safe = colliders.and_then(|shapes| {
            query
                .previous_safe
                .filter(|p| is_clear(*p, shapes))
                .or_else(|| is_clear(start, shapes).then_some(start))
                .or(safe_desired)
        });
        let point = safe.unwrap_or(start);
        if colliders.is_some() && safe.is_none() {
            // No last safe point exists and the initial camera is embedded.
            // Publishing a known unsafe pose would break the clearance contract.
            return Err(crate::CameraError::InvalidTrack(
                "camera obstruction has no clear starting position or fallback".into(),
            ));
        }
        Ok(Resolution { point, safe, framing_weight: 0.0, diagnostics })
    }
}
