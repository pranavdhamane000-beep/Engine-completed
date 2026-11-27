//! Validation and canonical serialization (spec 12.3, 12.5 step 1).
//!
//! Canonical bytes: `serde_json::to_vec` over a struct whose every map is a
//! BTreeMap keyed by byte-order IDs and whose Vectors carry only persisted
//! (deterministic) order. No timestamps inside the document — the document
//! hash is then reproducible across processes (G3-style requirement).

use crate::document::{check_schema_version, ProjectDocument};
use crate::ProjectError;
use anim_core::NodeId;
use std::path::Path;

pub mod actions;
pub mod annotations;
pub mod camera;
pub mod cel;
pub mod character;
pub mod character_pack;
pub mod combat;
pub mod dialogue;
pub mod expression_library;
pub mod face_blink;
pub mod face_data;
pub mod face_gaze;
pub mod face_override;
pub mod face_rig;
pub mod face_timeline;
pub mod secondary;
pub mod skin;
pub mod timing;
pub mod vfx;

pub use annotations::{
    Annotation, AnnotationId, AnnotationKind, AnnotationState, AnnotationSubject,
    TimingAnnotations, ANNOTATIONS_VERSION,
};

pub use actions::{
    ActionPhaseEvent, ActionPhaseLeg, ActionTick, BakeRecord, ChannelWrite,
    ConflictResolution, CorrectionKind, MechanicInstance, MechanicKeyValue, ParamValue,
    RootKey,
};
pub use cel::{validate_cel_tables, CelEntry, CelLocalDelta, CelTable};
pub use character::{
    ArtBinding, BoneRest, CharacterBinding, CharacterBone, ContactPin, ContactSpan,
    IkChainSpec, IkTargetKey, MechanicOwner, SocketLocal, SocketSpec, WireFaceSocketKind,
    WireJointLimit, WirePoleSource, WireSocketKind, WireSolverKind,
    CHARACTER_SCHEMA_VERSION,
};
pub use combat::{
    CombatData, WireActionRecord, WireAttachState, WireAttackerPoint, WireCapsule2,
    WireCombatSequence, WireContactMarker, WireGripDefinition, WireLocalTransform,
    WireParticipant, WireReactionEvent, WireReactionKind, WireRootCorrectionProposal,
    WireRootTransform, WireTargetPoint, WireTimingLink, WireTrailSpec, WireWeapon,
    WireWeaponAction, WireWeaponAnchor, WireWeaponTrack, COMBAT_SCHEMA_VERSION,
};
pub use dialogue::{
    CueSource, DialogueLine, DialogueScript, StableId, VisemeCue, VisemeId,
    DIALOGUE_VERSION,
};
pub use expression_library::{
    EmotionFamily, ExpressionLibrary, ExpressionPreset, ExpressionPresetId,
    EXPRESSION_LIBRARY_VERSION,
};
pub use face_blink::{
    blink_event, blink_key, blink_stream_signature, interval_frames, regenerate_blinks,
    BlinkEvent, BlinkKind, BlinkProfile, BLINK_STREAM_DOMAIN, BLINK_STREAM_VERSION,
};
pub use face_data::FaceData;
pub use face_gaze::{GazeFixation, GazeTarget};
pub use face_override::{
    CelRef, DeformMask, FaceCelBlend, FaceCelLayer, FaceCelLibrary, FaceCelOverride,
    FaceKey, OverrideId,
};
pub use face_rig::{
    FaceChannel, FaceChannelId, FaceRig, FaceRigId, FaceZone, FACE_RIG_VERSION,
};
pub use face_timeline::{
    ActingLane, ActingLaneId, FaceKeyframe, FaceTimeline, FACE_TIMELINE_VERSION,
};
pub use secondary::{
    ChainParams, ColliderId, ColliderShape, FollowDriverComponent, SecondaryChainComponent,
    WarmupSpec,
};
pub use skin::{
    SkinBindingV1, SkinBone, SkinInfluence, SkinVertex, WireMatrix3, SKIN_BINDING_VERSION,
};
pub use timing::{
    ClipboardKey, ClipboardPayloadV1, DrawableGroupId, ExposureMapData, GhostChannelSample,
    MarkerId, MarkerOrigin, PhaseMarker, PoseGhostData, PoseGhostId, TimingData,
    TimingPreferences, TIMING_CLIPBOARD_VERSION, TIMING_VERSION,
};
pub use vfx::{
    CinematicEffect, EmitterId, EmitterSpec, IntensityCurve, PostEffectId, PostEffectKind,
    PostEffectRequest, StylizedEffectId, StylizedEffectKind, StylizedEffectRequest,
    MAX_ENABLED_POST_EFFECTS,
};

/// Full document validation. Assumes callers may have touched fields
/// directly (serde construction); checks EVERY documented invariant.
pub fn validate_document(doc: &ProjectDocument) -> Result<(), ProjectError> {
    check_schema_version(doc)?;

    // frame_rate fields are pub (WP01) — re-validate here.
    let rate = anim_core::FrameRate::new(doc.frame_rate.num, doc.frame_rate.den)?;
    let _ = rate;

    // Simulation settings invariants (WP05 §14.2).
    doc.simulation
        .validate()
        .map_err(|e| ProjectError::Validation(format!("simulation settings: {e}")))?;

    // Manifest entry invariants (Deserialize bypasses the checked ctor).
    for entry in doc.assets.records.values() {
        entry.validate().map_err(|e| ProjectError::Validation(format!("manifest: {e}")))?;
    }

    if doc.project_id.0.is_nil() {
        return Err(ProjectError::Validation("project id must not be nil".into()));
    }

    for (scene_id, scene) in &doc.scenes {
        if scene_id.0.is_nil() {
            return Err(ProjectError::Validation("scene id must not be nil".into()));
        }
        scene.validate_node_parents()?;
        validate_cel_tables(scene, &doc.assets)?;
        scene.validate_event_definitions(&doc.assets)?;
        scene.validate_simulation_inputs()?;
        for (node_id, node) in &scene.nodes {
            if node_id.0.is_nil() {
                return Err(ProjectError::Validation("node id must not be nil".into()));
            }
            if let Some(asset) = node.asset {
                if doc.assets.get(&asset).is_none() {
                    return Err(ProjectError::Validation(format!(
                        "node {node_id}: asset {asset} not present in manifest"
                    )));
                }
            }
            for (name, track) in &node.properties {
                if name.is_empty() {
                    return Err(ProjectError::Validation(
                        "property name must not be empty".into(),
                    ));
                }
                track.validate()?;
            }
        }
        for (node_id, camera) in &scene.authored_cameras {
            let role = scene
                .nodes
                .get(node_id)
                .and_then(|node| node.properties.get(crate::property::PROPERTY_CAMERA));
            if !role.is_some_and(|track| {
                track.default == Some(crate::PropertyValue::Bool(true))
            }) {
                return Err(ProjectError::Validation(format!(
                    "authored camera {node_id}: expected a camera node in the scene"
                )));
            }
            camera.validate_for_scene(scene)?;
        }
        scene.shot_board.validate(scene)?;
        // Saved character rigs (blueprint task 03): one tree of scene pivots
        // per owner, no pivot shared with another rig, and no pivot used as a
        // spring endpoint. Per-binding rules live on `CharacterBinding`.
        let mut bone_owner: std::collections::BTreeMap<NodeId, NodeId> =
            std::collections::BTreeMap::new();
        let mut art_owner: std::collections::BTreeMap<NodeId, NodeId> =
            std::collections::BTreeMap::new();
        for (owner, binding) in &scene.characters {
            binding.validate(*owner, scene)?;
            for bone_node in binding.bones.keys() {
                if let Some(previous) = bone_owner.insert(*bone_node, *owner) {
                    return Err(ProjectError::Validation(format!(
                        "character {owner}: pivot node {bone_node} is already owned by character {previous}"
                    )));
                }
            }
            for art_node in binding.bindings.keys() {
                if let Some(previous) = art_owner.insert(*art_node, *owner) {
                    return Err(ProjectError::Validation(format!(
                        "character {owner}: art node {art_node} is already owned by character {previous}"
                    )));
                }
            }
        }
        // Saved combat choreography (blueprint task 10): validate all
        // weapons, grips, sequences, tracks and proposals against the scene.
        if !scene.combat.is_empty() {
            scene.combat.validate(scene)?;
        }
        for (track_id, track) in &scene.tracks {
            if track_id.0.is_nil() {
                return Err(ProjectError::Validation("track id must not be nil".into()));
            }
            if !scene.nodes.contains_key(&track.target) {
                return Err(ProjectError::Validation(format!(
                    "track {track_id}: target node missing from scene"
                )));
            }
            if track.property.is_empty() {
                return Err(ProjectError::Validation(
                    "track property must not be empty".into(),
                ));
            }
        }
        // WP20 mechanic instances: the driven character must exist in the
        // scene, and every bake record must belong to a live instance.
        for (instance_id, instance) in &scene.mechanic_instances {
            if !scene.nodes.contains_key(&instance.character) {
                return Err(ProjectError::Validation(format!(
                    "mechanic instance {instance_id}: character node missing from scene"
                )));
            }
            for (param_id, value) in &instance.params {
                value.validate().map_err(|e| {
                    ProjectError::Validation(format!(
                        "mechanic instance {instance_id}: parameter {param_id}: {e}"
                    ))
                })?;
            }
        }
        for (instance_id, record) in &scene.bake_records {
            if !scene.mechanic_instances.contains_key(instance_id) {
                return Err(ProjectError::Validation(format!(
                    "bake record {instance_id}: no mechanic instance in scene"
                )));
            }
            if record.instance != *instance_id {
                return Err(ProjectError::Validation(format!(
                    "bake record {instance_id}: record belongs to another instance"
                )));
            }
            for key in &record.keys {
                if !scene.nodes.contains_key(&key.node) {
                    return Err(ProjectError::Validation(format!(
                        "bake record {instance_id}: key node missing from scene"
                    )));
                }
            }
        }
        // WP21 timing + annotation invariants (spec §43): structural checks
        // plus scene-node references (markers/ghosts/exposures/subjects must
        // point at live scene objects).
        scene
            .timing
            .validate()
            .map_err(|e| ProjectError::Validation(format!("scene {scene_id}: {e}")))?;
        for marker in scene.timing.markers.values() {
            if let Some(instance) = marker.instance {
                if !scene.mechanic_instances.contains_key(&instance) {
                    return Err(ProjectError::Validation(format!(
                        "scene {scene_id}: marker {} references missing mechanic instance {instance}",
                        marker.id
                    )));
                }
            }
        }
        for ghost in scene.timing.ghosts.values() {
            for sample in &ghost.captured {
                if !scene.nodes.contains_key(&sample.node) {
                    return Err(ProjectError::Validation(format!(
                        "scene {scene_id}: ghost {} captures missing node {}",
                        ghost.id, sample.node
                    )));
                }
            }
        }
        for group in scene.timing.exposures.keys() {
            if !scene.nodes.contains_key(&group.0) {
                return Err(ProjectError::Validation(format!(
                    "scene {scene_id}: exposure group node {} missing from scene",
                    group.0
                )));
            }
        }
        scene
            .annotations
            .validate()
            .map_err(|e| ProjectError::Validation(format!("scene {scene_id}: {e}")))?;
        for annotation in scene.annotations.items.values() {
            if let crate::schema::annotations::AnnotationSubject::Node(node) =
                annotation.subject
            {
                if !scene.nodes.contains_key(&node) {
                    return Err(ProjectError::Validation(format!(
                        "scene {scene_id}: annotation {} targets missing node {node}",
                        annotation.id
                    )));
                }
            }
        }
    }
    // WP19 face data invariants (spec §41): a missing rig is allowed, an
    // invalid rig or a non-canonical timeline aborts the load.
    doc.face.validate().map_err(|e| ProjectError::Validation(format!("face: {e}")))?;

    Ok(())
}

/// Deterministic canonical serialization (serde_json compact; BTreeMaps are
/// serialization-ordered; Vecs are persisted order).
pub fn canonical_json(doc: &ProjectDocument) -> Result<Vec<u8>, ProjectError> {
    // validate first — never serialize an invalid document (spec 12.7
    // "Validate and serialize before touching disk").
    validate_document(doc)?;
    let bytes = serde_json::to_vec(doc)
        .map_err(|e| ProjectError::Serialize(format!("canonical serialization: {e}")))?;
    // Canonical JSON: floats are finite (validation guarantees), BTreeMaps
    // serialize in key order.
    Ok(bytes)
}

/// Parse + full-validate a document from bytes (the load path).
pub fn parse_document(bytes: &[u8]) -> Result<ProjectDocument, ProjectError> {
    let doc: ProjectDocument = serde_json::from_slice(bytes)
        .map_err(|e| ProjectError::Validation(format!("parse: {e}")))?;
    validate_document(&doc)?;
    Ok(doc)
}

/// Load a document file (the reopen path in the Phase 1 exit demo).
pub fn load_document(destination: &Path) -> Result<ProjectDocument, ProjectError> {
    let bytes =
        std::fs::read(destination).map_err(|e| ProjectError::Io(format!("read: {e}")))?;
    parse_document(&bytes)
}

/// Prove a document's canonical bytes hash to the SAME value in a fresh
/// process — used by the Phase 1 exit demo (save → hash → reopen → hash).
pub fn document_hash(
    doc: &ProjectDocument,
) -> Result<anim_assets::ContentHash, ProjectError> {
    let bytes = canonical_json(doc)?;
    let mut hasher = anim_assets::hash::StreamingHasher::new();
    for chunk in bytes.chunks(anim_assets::store::STREAM_CHUNK) {
        hasher.update(chunk);
    }
    Ok(hasher.finalize())
}
