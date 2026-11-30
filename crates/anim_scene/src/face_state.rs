//! The scene-layer publication of a resolved close-up cel (spec §41's
//! `anim_scene/src/face_state.rs`, deferred by ADR-0017 and landed here).
//!
//! One step above [`crate::face_cel_override`]: after the covering record is
//! chosen, its `CelRef` — a string, because that is what the spec's cel identity
//! is — has to become an `AssetId` the renderer can sample from the atlas. That
//! resolution is where the authored document can be wrong in ways a range check
//! cannot see (name absent, name shared by two assets, name pointing at a WAV),
//! and every one of those is a typed refusal naming what it found.
//!
//! A configured character rig resolves the logical cel through its asset map.
//! Legacy bindings use manifest display names and refuse name collisions.

use crate::face_cel_override::{
    resolved_weight, select_covering, select_matching, CelOverrideError,
};
use anim_assets::{AssetKind, AssetManifest};
use anim_core::{AssetId, FramePos, NodeId, Rational};
use anim_project::schema::face_data::FaceData;
use anim_project::schema::face_override::{
    CelRef, DeformMask, FaceCelBlend, FaceCelLayer, FaceCelOverride, FaceKey, OverrideId,
};
use std::collections::BTreeMap;

/// Cel-name → asset lookup, built once per run from the asset manifest.
///
/// Values are vectors on purpose: a name is allowed to collide, and the collision
/// has to be reported rather than resolved by whichever `AssetId` sorts first.
/// The manifest is a `BTreeMap` keyed by `AssetId`, so each vector is already in
/// ascending id order and the refusal that prints it is deterministic.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CelAssetIndex {
    by_name: BTreeMap<String, Vec<(AssetId, AssetKind)>>,
    by_id: BTreeMap<AssetId, AssetKind>,
}

impl CelAssetIndex {
    /// Index every manifest entry by its display name.
    pub fn from_manifest(manifest: &AssetManifest) -> Self {
        let mut by_name: BTreeMap<String, Vec<(AssetId, AssetKind)>> = BTreeMap::new();
        for (id, entry) in manifest.records.iter() {
            by_name.entry(entry.display_name.clone()).or_default().push((*id, entry.kind));
        }
        Self {
            by_name,
            by_id: manifest.records.iter().map(|(id, entry)| (*id, entry.kind)).collect(),
        }
    }

    fn lookup(&self, cel: &CelRef) -> &[(AssetId, AssetKind)] {
        self.by_name.get(cel.0.as_str()).map(Vec::as_slice).unwrap_or(&[])
    }
}

/// The drawable and optional artwork catalog selected together for this frame.
#[derive(Clone, Copy)]
pub struct FaceCelTarget<'a> {
    pub node: Option<NodeId>,
    pub rig_cels: Option<(u128, &'a BTreeMap<CelRef, AssetId>)>,
}

/// What the renderer is told to draw for one frame of one face.
///
/// `record` is kept so a refusal or a review note can point back at the exact
/// authored record, and `cull_mask` is kept because publishing a mask that
/// ADR-0028 went to the trouble of storing and then dropping it at the next layer
/// would repeat the defect that ADR recorded.
#[derive(Debug, Clone, PartialEq)]
pub struct PublishedCelOverride {
    /// The frame this was resolved for.
    pub at: FramePos,
    /// The scene node the cel replaces artwork on.
    pub target: NodeId,
    /// The authored record that won.
    pub record: OverrideId,
    /// The cel name as authored, retained beside the resolved id.
    pub cel: CelRef,
    /// The image asset to sample.
    pub asset: AssetId,
    pub layer: FaceCelLayer,
    pub blend: FaceCelBlend,
    /// Exact contribution of the selected cel in [0, 1], derived from `at`.
    pub weight: Rational,
    pub cull_mask: DeformMask,
}

/// Resolve the close-up cel for one frame, or explain why there isn't one.
///
/// `Ok(None)` is the ordinary path: no authored record covers this frame, so the
/// node draws its own artwork. Every `Err` is a document the author believes is
/// finished and the engine cannot draw.
pub fn publish_face_cel(
    face: &FaceData,
    index: &CelAssetIndex,
    at: FramePos,
) -> Result<Option<PublishedCelOverride>, CelOverrideError> {
    publish_face_cel_to(
        face,
        index,
        FaceCelTarget { node: face.target_node, rig_cels: None },
        at,
    )
}

pub fn publish_face_cel_to(
    face: &FaceData,
    index: &CelAssetIndex,
    target: FaceCelTarget<'_>,
    at: FramePos,
) -> Result<Option<PublishedCelOverride>, CelOverrideError> {
    select_covering(&face.overrides, at)?
        .map(|record| publish_record(index, target, at, record))
        .transpose()
}

/// Resolve a covering record for the exact key selected by the face solver.
pub fn publish_keyed_face_cel(
    face: &FaceData,
    index: &CelAssetIndex,
    at: FramePos,
    key: FaceKey,
) -> Result<Option<PublishedCelOverride>, CelOverrideError> {
    publish_keyed_face_cel_to(
        face,
        index,
        FaceCelTarget { node: face.target_node, rig_cels: None },
        at,
        key,
    )
}

pub fn publish_keyed_face_cel_to(
    face: &FaceData,
    index: &CelAssetIndex,
    target: FaceCelTarget<'_>,
    at: FramePos,
    key: FaceKey,
) -> Result<Option<PublishedCelOverride>, CelOverrideError> {
    select_matching(&face.overrides, at, |record| record.key == key)?
        .map(|record| publish_record(index, target, at, record))
        .transpose()
}

fn publish_record(
    index: &CelAssetIndex,
    target: FaceCelTarget<'_>,
    at: FramePos,
    record: &FaceCelOverride,
) -> Result<PublishedCelOverride, CelOverrideError> {
    let node = target.node.ok_or(CelOverrideError::NoTargetNode { record: record.id })?;
    let (asset, kind) = resolve_asset(index, target, record)?;
    if kind != AssetKind::Image {
        return Err(CelOverrideError::CelNotImage { cel: record.cel.clone(), asset, kind });
    }
    Ok(PublishedCelOverride {
        at,
        target: node,
        record: record.id,
        cel: record.cel.clone(),
        asset,
        layer: record.layer,
        blend: record.blend.clone(),
        weight: resolved_weight(record, at)?,
        cull_mask: record.cull_mask,
    })
}

fn resolve_asset(
    index: &CelAssetIndex,
    target: FaceCelTarget<'_>,
    record: &FaceCelOverride,
) -> Result<(AssetId, AssetKind), CelOverrideError> {
    if let Some((rig, cels)) = target.rig_cels {
        let asset =
            *cels.get(&record.cel).ok_or_else(|| CelOverrideError::RigCelUnmapped {
                record: record.id,
                cel: record.cel.clone(),
                rig,
            })?;
        let kind = *index.by_id.get(&asset).ok_or_else(|| {
            CelOverrideError::RigCelAssetMissing { cel: record.cel.clone(), asset, rig }
        })?;
        return Ok((asset, kind));
    }
    match index.lookup(&record.cel) {
        [] => Err(CelOverrideError::CelUnresolved {
            record: record.id,
            cel: record.cel.clone(),
        }),
        [(asset, kind)] => Ok((*asset, *kind)),
        many => Err(CelOverrideError::CelNameCollision {
            cel: record.cel.clone(),
            ids: many.iter().map(|(id, _)| *id).collect(),
        }),
    }
}
