//! Commands with validation, forward mutation and EXACT inverse generation
//! (spec 12.3, 12.5 step 2, 12.9).
//!
//! Contract of `Command::apply`:
//!   * validates against CURRENT transactional state (the processor is a
//!     single writer; commands see a cloned document mid-batch)
//!   * mutates forward
//!   * returns the inverse command that restores the pre-state EXACTLY
//!   * any error leaves the document UNCHANGED (the processor drops the
//!     whole clone + inverses — no batch prefix ever commits, spec 12.11)

use crate::CommandError;
use anim_assets::AssetManifestEntry;
use anim_core::{AssetId, NodeId, SceneId};
use anim_project::{NodeData, ProjectDocument, PropertyKey, SceneData};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    /// Create an asset record (id must not exist; content from WP02 store).
    UpsertAsset {
        entry: AssetManifestEntry,
    },
    /// Re-import at the same identity with new content (new manifest
    /// revision of that asset; spec 11.6).
    ReplaceAsset {
        entry: AssetManifestEntry,
    },
    RemoveAsset {
        asset_id: AssetId,
    },
    /// Create when missing; renaming when present.
    UpsertScene {
        scene_id: SceneId,
        name: String,
    },
    RenameScene {
        scene_id: SceneId,
        name: String,
    },
    RemoveScene {
        scene_id: SceneId,
    },
    /// Create or update a node (name/parent/asset fields).
    UpsertNode {
        scene_id: SceneId,
        node_id: NodeId,
        name: String,
        parent: Option<NodeId>,
        asset: Option<AssetId>,
    },
    RemoveNode {
        scene_id: SceneId,
        node_id: NodeId,
    },
    /// Exact key upsert (replace-at-time); inverse restores the old key.
    SetNodeProperty {
        scene_id: SceneId,
        node_id: NodeId,
        property: String,
        key: PropertyKey,
    },
    RemoveNodePropertyKey {
        scene_id: SceneId,
        node_id: NodeId,
        property: String,
        key_time: anim_core::Rational,
    },
    SetFrameRate {
        num: u32,
        den: u32,
    },
    /// Restore a deleted scene verbatim (internal; the inverse of
    /// RemoveScene — serializable so undo re-materializes through the SAME
    /// command path, never a back door).
    RestoreSceneData {
        scene_id: SceneId,
        data: SceneData,
    },
    /// Restore a deleted node verbatim (the inverse of RemoveNode).
    RestoreNodeData {
        scene_id: SceneId,
        node_id: NodeId,
        data: NodeData,
    },

    // ------------------------------------------------------- face (WP19)
    /// Add (or replace) one keyed face channel value.
    AddFaceKey {
        key: anim_project::schema::face_timeline::FaceKeyframe,
    },
    /// Remove the keyed face values at the given ticks of one channel.
    RemoveFaceKeys {
        channel: anim_project::schema::face_rig::FaceChannelId,
        ticks: Vec<anim_core::FramePos>,
    },
    /// Restore keyed face values verbatim (the undo side of a removal).
    RestoreFaceKeys {
        keys: Vec<anim_project::schema::face_timeline::FaceKeyframe>,
    },
    /// Apply the baseline expression of the face.
    ApplyExpression {
        preset: anim_project::schema::expression_library::ExpressionPresetId,
        intensity: f64,
    },
    /// Set (or replace) an acting lane.
    SetActingLane {
        lane: anim_project::schema::face_timeline::ActingLane,
    },
    /// Remove an acting lane.
    RemoveActingLane {
        id: anim_project::schema::face_timeline::ActingLaneId,
    },
    /// Restore the whole face timeline verbatim.
    RestoreFaceTimeline {
        timeline: anim_project::schema::face_timeline::FaceTimeline,
    },
    /// Restore the whole face container verbatim.
    RestoreFaceData {
        face: anim_project::schema::face_data::FaceData,
    },
    /// Add a blink to the stored schedule.
    AddBlink {
        blink: anim_project::schema::face_blink::BlinkEvent,
    },
    /// Remove a blink from the stored schedule.
    RemoveBlink {
        start: anim_core::FramePos,
    },
    /// Replace the stored blink schedule (the generator is NOT re-run).
    RegenerateBlinks {
        profile: anim_project::schema::face_blink::BlinkProfile,
        blinks: Vec<anim_project::schema::face_blink::BlinkEvent>,
    },
    /// Add an authored gaze fixation.
    AddGazeFixation {
        fixation: anim_project::schema::face_gaze::GazeFixation,
    },
    /// Remove an authored gaze fixation.
    RemoveGazeFixation {
        onset: anim_core::FramePos,
    },
    /// Add a viseme cue to a dialogue line.
    AddVisemeCue {
        line: usize,
        cue: anim_project::schema::dialogue::VisemeCue,
    },
    /// Remove a viseme cue from a dialogue line.
    RemoveVisemeCue {
        line: usize,
        id: anim_project::schema::dialogue::StableId,
    },
    /// Replace the whole viseme cue list of a dialogue line.
    ReplaceVisemeCues {
        line: usize,
        cues: Vec<anim_project::schema::dialogue::VisemeCue>,
    },
    /// Attach a dialogue line (with its viseme cues) to the project.
    AttachDialogue {
        line: anim_project::schema::dialogue::DialogueLine,
    },
    /// Remove an attached dialogue line.
    RemoveDialogueLine {
        index: usize,
    },
    /// Add a close-up cel override.
    AddFaceCelOverride {
        record: anim_project::schema::face_override::FaceCelOverride,
    },
    /// Remove a close-up cel override.
    RemoveFaceCelOverride {
        key: anim_project::schema::face_override::FaceKey,
    },
    /// Set the face-part bindings the override cull masks resolve through.
    SetFaceParts {
        parts: Vec<anim_project::schema::face_data::FacePartBinding>,
    },
    /// Set the global face amplitude.
    SetFaceAmplitude {
        amplitude: f64,
    },
    /// Set the blink epoch (re-keys the blink stream; 0 = default).
    SetBlinkEpoch {
        epoch: u32,
    },

    /// Replace or remove a camera's track, movement settings, and saved plan.
    SetCamera {
        scene_id: SceneId,
        node_id: NodeId,
        camera: Option<anim_project::schema::camera::AuthoredCamera>,
    },
    /// Replace the scene-wide authored shot board.
    SetShotBoard {
        scene_id: SceneId,
        board: anim_project::schema::camera::ShotBoardV1,
    },

    // ------------------------------------------------------- character (WP23)
    /// Set or remove a character binding on an owner node.
    SetCharacterBinding {
        scene_id: SceneId,
        owner: NodeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        binding: Option<anim_project::schema::character::CharacterBinding>,
    },
    /// Set or remove the face node mapping on one concrete character rig.
    SetCharacterFaceBinding {
        scene_id: SceneId,
        owner: NodeId,
        rig_id: Uuid,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        binding: Option<anim_project::schema::face_data::CharacterFaceBindingV1>,
    },
    /// Set or remove rest-space morph/FFD channels on weighted artwork.
    SetSkinDeformation {
        scene_id: SceneId,
        art: NodeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        deformation: Option<anim_project::schema::deformation::SkinDeformationV1>,
    },
    /// Upsert a bone control key on a rig pivot node.
    SetBoneControl {
        scene_id: SceneId,
        owner: NodeId,
        bone: NodeId,
        property: String,
        key: anim_project::PropertyKey,
    },
    /// Upsert an IK target key on a chain.
    SetIkTarget {
        scene_id: SceneId,
        owner: NodeId,
        chain: Uuid,
        key: anim_project::schema::character::IkTargetKey,
    },
    /// Remove an IK target key from a chain (inverse of SetIkTarget for insertions).
    RemoveIkTarget {
        scene_id: SceneId,
        owner: NodeId,
        chain: Uuid,
        at: anim_core::FramePos,
    },
    /// Set the FK/IK blend weight of a chain.
    SetIkFkBlend {
        scene_id: SceneId,
        owner: NodeId,
        chain: Uuid,
        blend: f64,
    },
    /// Set or clear a contact lock on an effector.
    SetContactLock {
        scene_id: SceneId,
        owner: NodeId,
        effector: NodeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lock: Option<crate::commands::character::ContactLockSpec>,
    },
    /// Set the root transform of the rig.
    SetRootTransform {
        scene_id: SceneId,
        owner: NodeId,
        position: [f64; 2],
        rotation: f64,
        depth: f64,
    },
    /// Add a socket to the rig.
    AddSocket {
        scene_id: SceneId,
        owner: NodeId,
        socket_id: Uuid,
        socket: anim_project::schema::character::SocketSpec,
    },
    /// Remove a socket from the rig.
    RemoveSocket {
        scene_id: SceneId,
        owner: NodeId,
        socket_id: Uuid,
    },

    // ------------------------------------------------------- combat (WP23 task 10)
    /// Replace the entire CombatData section for a scene (atomic replace).
    SetCombatData {
        scene_id: SceneId,
        data: anim_project::schema::combat::CombatData,
    },
    /// Replace one participant's complete combat rig mapping catalog.
    SetCombatRigBindings {
        scene_id: SceneId,
        participant: Uuid,
        bindings: BTreeMap<Uuid, anim_project::schema::combat::CombatRigBindingV1>,
    },
    /// Replace a single combat sequence in a scene.
    SetCombatSequence {
        scene_id: SceneId,
        sequence_id: Uuid,
        sequence: anim_project::schema::combat::WireCombatSequence,
    },
    /// Remove a combat sequence from a scene.
    RemoveCombatSequence {
        scene_id: SceneId,
        sequence_id: Uuid,
    },
    /// Add or update a weapon definition.
    UpsertWeapon {
        scene_id: SceneId,
        weapon: anim_project::schema::combat::WireWeapon,
    },
    /// Remove a weapon definition.
    RemoveWeapon {
        scene_id: SceneId,
        weapon_id: Uuid,
    },
    /// Add or update a grip definition.
    UpsertGrip {
        scene_id: SceneId,
        grip: anim_project::schema::combat::WireGripDefinition,
    },
    /// Remove a grip definition.
    RemoveGrip {
        scene_id: SceneId,
        grip_id: Uuid,
    },
    /// Add or update a weapon track.
    UpsertWeaponTrack {
        scene_id: SceneId,
        track: anim_project::schema::combat::WireWeaponTrack,
    },
    /// Remove a weapon track.
    RemoveWeaponTrack {
        scene_id: SceneId,
        weapon_id: Uuid,
    },
    /// Add or update a correction proposal.
    UpsertCorrectionProposal {
        scene_id: SceneId,
        proposal: anim_project::schema::combat::WireRootCorrectionProposal,
    },
    /// Remove a correction proposal.
    RemoveCorrectionProposal {
        scene_id: SceneId,
        proposal_id: Uuid,
    },

    // ------------------------------------------------------- vfx (WP14)
    /// Attach a secondary motion chain to a scene.
    AttachSecondaryChain {
        scene_id: SceneId,
        chain: anim_project::schema::secondary::SecondaryChainComponent,
    },
    /// Remove a secondary motion chain from a scene.
    DetachSecondaryChain {
        scene_id: SceneId,
        chain: anim_core::ChainId,
    },
    /// Set the parameters of a secondary motion chain.
    SetChainParams {
        scene_id: SceneId,
        chain: anim_core::ChainId,
        params: anim_project::schema::secondary::ChainParams,
    },
    /// Set the collider filter of a secondary motion chain.
    SetChainColliderFilter {
        scene_id: SceneId,
        chain: anim_core::ChainId,
        colliders: Vec<anim_project::schema::secondary::ColliderId>,
    },
    /// Register a collider shape in a scene.
    RegisterCollider {
        scene_id: SceneId,
        id: anim_project::schema::secondary::ColliderId,
        shape: anim_project::schema::secondary::ColliderShape,
    },
    /// Remove a collider shape from a scene.
    RemoveCollider {
        scene_id: SceneId,
        id: anim_project::schema::secondary::ColliderId,
    },
    /// Set a follow driver on a node.
    SetFollowDriver {
        scene_id: SceneId,
        bone: NodeId,
        driver: anim_project::schema::secondary::FollowDriverComponent,
    },
    /// Remove a follow driver.
    RemoveFollowDriver {
        scene_id: SceneId,
        bone: NodeId,
    },
    /// Attach a particle emitter to a scene.
    AttachEmitter {
        scene_id: SceneId,
        emitter: anim_project::schema::vfx::EmitterSpec,
    },
    /// Remove a particle emitter.
    RemoveEmitter {
        scene_id: SceneId,
        id: anim_project::schema::vfx::EmitterId,
    },
    /// Set the preset of a particle emitter.
    SetEmitterPreset {
        scene_id: SceneId,
        id: anim_project::schema::vfx::EmitterId,
        preset: String,
    },
    /// Queue a stylized effect request.
    QueueVfx {
        scene_id: SceneId,
        request: anim_project::schema::vfx::StylizedEffectRequest,
    },
    /// Remove a queued stylized effect.
    RemoveVfx {
        scene_id: SceneId,
        id: anim_project::schema::vfx::StylizedEffectId,
    },
    /// Set the intensity curve of a stylized effect.
    SetVfxIntensityCurve {
        scene_id: SceneId,
        id: anim_project::schema::vfx::StylizedEffectId,
        curve: anim_project::schema::vfx::IntensityCurve,
    },
    /// Push a post-effect request onto the stack.
    PushPostEffect {
        scene_id: SceneId,
        request: anim_project::schema::vfx::PostEffectRequest,
    },
    /// Remove a post-effect request.
    RemovePostEffect {
        scene_id: SceneId,
        id: anim_project::schema::vfx::PostEffectId,
    },
    /// Replace a post-effect request.
    ReplacePostEffect {
        scene_id: SceneId,
        id: anim_project::schema::vfx::PostEffectId,
        request: anim_project::schema::vfx::PostEffectRequest,
    },
    /// Register a reusable cinematic effect template.
    RegisterCinematicEffect {
        scene_id: SceneId,
        effect: anim_project::schema::vfx::CinematicEffect,
    },
    /// Remove a registered cinematic effect template.
    RemoveCinematicEffect {
        scene_id: SceneId,
        name: String,
    },
    /// Clear every VFX request that is active at a frame.
    ClearVfxAt {
        scene_id: SceneId,
        at: anim_core::FramePos,
    },
    /// Restore removed VFX requests verbatim (the undo side of a clear).
    RestoreVfx {
        scene_id: SceneId,
        stylized: Vec<anim_project::schema::vfx::StylizedEffectRequest>,
        post: Vec<anim_project::schema::vfx::PostEffectRequest>,
    },
    /// ------------------------------------------------- actions (WP20)
    /// Apply a mechanic: bake it into the scene as ordinary keyframe data.
    ApplyMechanic {
        scene_id: SceneId,
        instance: anim_core::MechanicInstanceId,
        template: anim_core::MechanicTemplateId,
        params:
            Vec<(anim_core::MechanicParamId, anim_project::schema::actions::ParamValue)>,
        anchor: anim_core::FramePos,
        character: anim_core::NodeId,
    },
    /// Update the parameters of a mechanic instance.
    UpdateMechanicParams {
        scene_id: SceneId,
        instance: anim_core::MechanicInstanceId,
        params:
            Vec<(anim_core::MechanicParamId, anim_project::schema::actions::ParamValue)>,
    },
    /// Reapply a mechanic after a parameter or template change.
    ReapplyMechanic {
        scene_id: SceneId,
        instance: anim_core::MechanicInstanceId,
    },
    /// Enable or disable a mechanic instance.
    SetMechanicEnabled {
        scene_id: SceneId,
        instance: anim_core::MechanicInstanceId,
        enabled: bool,
    },
    /// Detach a mechanic instance (the generated keys stay in the document).
    DetachMechanic {
        scene_id: SceneId,
        instance: anim_core::MechanicInstanceId,
    },
    /// Delete a mechanic instance and the keys it generated.
    DeleteMechanic {
        scene_id: SceneId,
        instance: anim_core::MechanicInstanceId,
    },
    /// Toggle a correction kind on a mechanic instance.
    ToggleCorrection {
        scene_id: SceneId,
        instance: anim_core::MechanicInstanceId,
        kind: anim_project::schema::actions::CorrectionKind,
        enabled: bool,
    },
    /// Reparent the anchor (and character) of a mechanic instance.
    ReparentMechanicAnchor {
        scene_id: SceneId,
        instance: anim_core::MechanicInstanceId,
        anchor: anim_core::FramePos,
        character: anim_core::NodeId,
    },
    /// Resolve a merge conflict explicitly.
    ResolveMergeConflict {
        scene_id: SceneId,
        instance: anim_core::MechanicInstanceId,
        property: String,
        time: anim_core::Rational,
        resolution: anim_project::schema::actions::ConflictResolution,
    },
    /// Restore a mechanic instance, its provenance and its key values.
    RestoreMechanic {
        scene_id: SceneId,
        instance: anim_project::schema::actions::MechanicInstance,
        record: Option<anim_project::schema::actions::BakeRecord>,
        keys: Vec<anim_project::schema::actions::MechanicKeyValue>,
    },
    /// Restore the key values a reapply changed.
    RestoreMechanicKeys {
        scene_id: SceneId,
        instance: anim_core::MechanicInstanceId,
        previous: Vec<anim_project::schema::actions::MechanicKeyValue>,
        record: Option<anim_project::schema::actions::BakeRecord>,
    },

    // ------------------------------------------------------- timing (WP21)
    /// Relocate keys along the timeline (spec §43).
    MoveKeys {
        scene_id: SceneId,
        moves: Vec<crate::commands::timing::KeyMove>,
    },
    /// Stretch/compress key times about an exact anchor.
    ScaleKeys {
        scene_id: SceneId,
        keys: Vec<crate::commands::timing::KeyRef>,
        anchor: anim_core::Rational,
        factor: anim_core::Rational,
    },
    /// Shift keys by an exact relative delta.
    NudgeKeys {
        scene_id: SceneId,
        keys: Vec<crate::commands::timing::KeyRef>,
        delta: anim_core::Rational,
    },
    /// Place (or replace) one authored key.
    PlaceKey {
        scene_id: SceneId,
        node: NodeId,
        property: String,
        key: PropertyKey,
    },
    /// Remove every key in the selection.
    DeleteSelection {
        scene_id: SceneId,
        keys: Vec<crate::commands::timing::KeyRef>,
    },
    /// Re-insert keys removed by a timing command (undo side).
    RestoreKeys {
        scene_id: SceneId,
        keys: Vec<anim_project::schema::timing::ClipboardKey>,
    },
    /// Step-hold every key in `[start, end)`.
    HoldRange {
        scene_id: SceneId,
        node: NodeId,
        property: String,
        start: anim_core::Rational,
        end: anim_core::Rational,
    },
    /// Set explicit per-key easings (also the inverse of `HoldRange`).
    SetKeyEasings {
        scene_id: SceneId,
        node: NodeId,
        property: String,
        easings: Vec<(anim_core::Rational, anim_project::property::Easing)>,
    },
    /// Compact away duplicate-value hold keys in a range.
    RemoveHolds {
        scene_id: SceneId,
        node: NodeId,
        property: String,
        start: anim_core::Rational,
        end: anim_core::Rational,
    },
    /// Install or clear a group's exposure schedule (`None` = clear).
    ReexposeRange {
        scene_id: SceneId,
        group: anim_project::schema::timing::DrawableGroupId,
        map: Option<anim_project::schema::timing::ExposureMapData>,
    },
    /// Place or replace a persisted phase marker.
    PlaceMarker {
        scene_id: SceneId,
        marker: anim_project::schema::timing::PhaseMarker,
    },
    /// Remove a persisted phase marker.
    RemoveMarker {
        scene_id: SceneId,
        id: anim_project::schema::timing::MarkerId,
    },
    /// Place or replace a review annotation.
    EditAnnotation {
        scene_id: SceneId,
        annotation: anim_project::schema::annotations::Annotation,
    },
    /// Remove a review annotation.
    RemoveAnnotation {
        scene_id: SceneId,
        id: anim_project::schema::annotations::AnnotationId,
    },
    /// Persist a captured pose ghost.
    SetGhost {
        scene_id: SceneId,
        ghost: anim_project::schema::timing::PoseGhostData,
    },
    /// Remove a pose ghost.
    RemoveGhost {
        scene_id: SceneId,
        id: anim_project::schema::timing::PoseGhostId,
    },
    /// Paste a canonical clipboard payload under an explicit policy.
    ClipboardPaste {
        scene_id: SceneId,
        payload: anim_project::schema::timing::ClipboardPayloadV1,
        offset: anim_core::Rational,
        policy: crate::commands::timing::PastePolicy,
    },
    /// Undo a paste: remove inserted keys, restore overwritten originals.
    RemovePastedKeys {
        scene_id: SceneId,
        placed: Vec<anim_project::schema::timing::ClipboardKey>,
        overwritten: Vec<anim_project::schema::timing::ClipboardKey>,
    },
    /// Replace the scene's persisted timing preferences.
    SetTimingPreferences {
        scene_id: SceneId,
        preferences: anim_project::schema::timing::TimingPreferences,
    },
}

impl Command {
    pub fn type_name(&self) -> &'static str {
        match self {
            Command::UpsertAsset { .. } => "upsert_asset",
            Command::ReplaceAsset { .. } => "replace_asset",
            Command::RemoveAsset { .. } => "remove_asset",
            Command::UpsertScene { .. } => "upsert_scene",
            Command::RenameScene { .. } => "rename_scene",
            Command::RemoveScene { .. } => "remove_scene",
            Command::UpsertNode { .. } => "upsert_node",
            Command::RemoveNode { .. } => "remove_node",
            Command::SetNodeProperty { .. } => "set_node_property",
            Command::RemoveNodePropertyKey { .. } => "remove_node_property_key",
            Command::SetFrameRate { .. } => "set_frame_rate",
            Command::RestoreSceneData { .. } => "restore_scene_data",
            Command::RestoreNodeData { .. } => "restore_node_data",
            Command::AddFaceKey { .. } => "add_face_key",
            Command::RemoveFaceKeys { .. } => "remove_face_keys",
            Command::RestoreFaceKeys { .. } => "restore_face_keys",
            Command::ApplyExpression { .. } => "apply_expression",
            Command::SetActingLane { .. } => "set_acting_lane",
            Command::RemoveActingLane { .. } => "remove_acting_lane",
            Command::RestoreFaceTimeline { .. } => "restore_face_timeline",
            Command::RestoreFaceData { .. } => "restore_face_data",
            Command::AddBlink { .. } => "add_blink",
            Command::RemoveBlink { .. } => "remove_blink",
            Command::RegenerateBlinks { .. } => "regenerate_blinks",
            Command::AddGazeFixation { .. } => "add_gaze_fixation",
            Command::RemoveGazeFixation { .. } => "remove_gaze_fixation",
            Command::AddVisemeCue { .. } => "add_viseme_cue",
            Command::RemoveVisemeCue { .. } => "remove_viseme_cue",
            Command::ReplaceVisemeCues { .. } => "replace_viseme_cues",
            Command::AttachDialogue { .. } => "attach_dialogue",
            Command::RemoveDialogueLine { .. } => "remove_dialogue_line",
            Command::AddFaceCelOverride { .. } => "add_face_cel_override",
            Command::RemoveFaceCelOverride { .. } => "remove_face_cel_override",
            Command::SetFaceParts { .. } => "set_face_parts",
            Command::SetFaceAmplitude { .. } => "set_face_amplitude",
            Command::SetCamera { .. } => "set_camera",
            Command::SetShotBoard { .. } => "set_shot_board",
            Command::SetBlinkEpoch { .. } => "set_blink_epoch",
            // ------------------------------------------------- character (WP23)
            Command::SetCharacterBinding { .. } => "set_character_binding",
            Command::SetCharacterFaceBinding { .. } => "set_character_face_binding",
            Command::SetSkinDeformation { .. } => "set_skin_deformation",
            Command::SetBoneControl { .. } => "set_bone_control",
            Command::SetIkTarget { .. } => "set_ik_target",
            Command::RemoveIkTarget { .. } => "remove_ik_target",
            Command::SetIkFkBlend { .. } => "set_ik_fk_blend",
            Command::SetContactLock { .. } => "set_contact_lock",
            Command::SetRootTransform { .. } => "set_root_transform",
            Command::AddSocket { .. } => "add_socket",
            Command::RemoveSocket { .. } => "remove_socket",
            // ------------------------------------------------- combat (WP23 task 10)
            Command::SetCombatData { .. } => "set_combat_data",
            Command::SetCombatRigBindings { .. } => "set_combat_rig_bindings",
            Command::SetCombatSequence { .. } => "set_combat_sequence",
            Command::RemoveCombatSequence { .. } => "remove_combat_sequence",
            Command::UpsertWeapon { .. } => "upsert_weapon",
            Command::RemoveWeapon { .. } => "remove_weapon",
            Command::UpsertGrip { .. } => "upsert_grip",
            Command::RemoveGrip { .. } => "remove_grip",
            Command::UpsertWeaponTrack { .. } => "upsert_weapon_track",
            Command::RemoveWeaponTrack { .. } => "remove_weapon_track",
            Command::UpsertCorrectionProposal { .. } => "upsert_correction_proposal",
            Command::RemoveCorrectionProposal { .. } => "remove_correction_proposal",
            // ------------------------------------------------- vfx (WP14)
            Command::AttachSecondaryChain { .. } => "attach_secondary_chain",
            Command::DetachSecondaryChain { .. } => "detach_secondary_chain",
            Command::SetChainParams { .. } => "set_chain_params",
            Command::SetChainColliderFilter { .. } => "set_chain_collider_filter",
            Command::RegisterCollider { .. } => "register_collider",
            Command::RemoveCollider { .. } => "remove_collider",
            Command::SetFollowDriver { .. } => "set_follow_driver",
            Command::RemoveFollowDriver { .. } => "remove_follow_driver",
            Command::AttachEmitter { .. } => "attach_emitter",
            Command::RemoveEmitter { .. } => "remove_emitter",
            Command::SetEmitterPreset { .. } => "set_emitter_preset",
            Command::QueueVfx { .. } => "queue_vfx",
            Command::RemoveVfx { .. } => "remove_vfx",
            Command::SetVfxIntensityCurve { .. } => "set_vfx_intensity_curve",
            Command::PushPostEffect { .. } => "push_post_effect",
            Command::RemovePostEffect { .. } => "remove_post_effect",
            Command::ReplacePostEffect { .. } => "replace_post_effect",
            Command::RegisterCinematicEffect { .. } => "register_cinematic_effect",
            Command::RemoveCinematicEffect { .. } => "remove_cinematic_effect",
            Command::ClearVfxAt { .. } => "clear_vfx_at",
            Command::RestoreVfx { .. } => "restore_vfx",
            // ---------------------------------------------- actions (WP20)
            Command::ApplyMechanic { .. } => "apply_mechanic",
            Command::UpdateMechanicParams { .. } => "update_mechanic_params",
            Command::ReapplyMechanic { .. } => "reapply_mechanic",
            Command::SetMechanicEnabled { .. } => "set_mechanic_enabled",
            Command::DetachMechanic { .. } => "detach_mechanic",
            Command::DeleteMechanic { .. } => "delete_mechanic",
            Command::ToggleCorrection { .. } => "toggle_correction",
            Command::ReparentMechanicAnchor { .. } => "reparent_mechanic_anchor",
            Command::ResolveMergeConflict { .. } => "resolve_merge_conflict",
            Command::RestoreMechanic { .. } => "restore_mechanic",
            Command::RestoreMechanicKeys { .. } => "restore_mechanic_keys",
            // ---------------------------------------------- timing (WP21)
            Command::MoveKeys { .. } => "move_keys",
            Command::ScaleKeys { .. } => "scale_keys",
            Command::NudgeKeys { .. } => "nudge_keys",
            Command::PlaceKey { .. } => "place_key",
            Command::DeleteSelection { .. } => "delete_selection",
            Command::RestoreKeys { .. } => "restore_keys",
            Command::HoldRange { .. } => "hold_range",
            Command::SetKeyEasings { .. } => "set_key_easings",
            Command::RemoveHolds { .. } => "remove_holds",
            Command::ReexposeRange { .. } => "reexpose_range",
            Command::PlaceMarker { .. } => "place_marker",
            Command::RemoveMarker { .. } => "remove_marker",
            Command::EditAnnotation { .. } => "edit_annotation",
            Command::RemoveAnnotation { .. } => "remove_annotation",
            Command::SetGhost { .. } => "set_ghost",
            Command::RemoveGhost { .. } => "remove_ghost",
            Command::ClipboardPaste { .. } => "clipboard_paste",
            Command::RemovePastedKeys { .. } => "remove_pasted_keys",
            Command::SetTimingPreferences { .. } => "set_timing_preferences",
        }
    }

    /// Apply against the transactional document; returns the EXACT inverse.
    pub fn apply(&self, txn: &mut ProjectDocument) -> Result<Command, CommandError> {
        match self {
            Command::UpsertAsset { entry } => upsert_asset(txn, entry, false),
            Command::ReplaceAsset { entry } => upsert_asset(txn, entry, true),
            Command::RemoveAsset { asset_id } => remove_asset(txn, *asset_id),
            Command::UpsertScene { scene_id, name } => upsert_scene(txn, *scene_id, name),
            Command::RenameScene { scene_id, name } => rename_scene(txn, *scene_id, name),
            Command::RemoveScene { scene_id } => remove_scene(txn, *scene_id),
            Command::UpsertNode { scene_id, node_id, name, parent, asset } => {
                upsert_node(txn, *scene_id, *node_id, name, *parent, *asset)
            }
            Command::RemoveNode { scene_id, node_id } => {
                remove_node(txn, *scene_id, *node_id)
            }
            Command::SetNodeProperty { scene_id, node_id, property, key } => {
                set_node_property(txn, *scene_id, *node_id, property, key)
            }
            Command::RemoveNodePropertyKey { scene_id, node_id, property, key_time } => {
                remove_node_property_key(txn, *scene_id, *node_id, property, key_time)
            }
            Command::SetFrameRate { num, den } => set_frame_rate(txn, *num, *den),
            // Restore commands are the undo-side of removals: they re-insert
            // the stored verbatim data; their notional inverse (discarded
            // by undo/redo machinery) is the removal that created them.
            Command::RestoreSceneData { scene_id, data } => {
                if txn.scenes.contains_key(scene_id) {
                    return Err(CommandError::Validation(format!(
                        "scene {scene_id} already present — restore only re-creates absent scenes"
                    )));
                }
                txn.scenes.insert(*scene_id, data.clone());
                Ok(Command::RemoveScene { scene_id: *scene_id })
            }
            Command::RestoreNodeData { scene_id, node_id, data } => {
                if scene_mut(txn, *scene_id)?.nodes.contains_key(node_id) {
                    return Err(CommandError::Validation(format!(
                        "node {node_id} already present — restore only re-creates absent nodes"
                    )));
                }
                scene_mut(txn, *scene_id)?.nodes.insert(*node_id, data.clone());
                Ok(Command::RemoveNode { scene_id: *scene_id, node_id: *node_id })
            }
            // ---------------------------------------------------- face (WP19)
            Command::AddFaceKey { key } => {
                crate::commands::face::add_face_key(txn, key.clone())
            }
            Command::RemoveFaceKeys { channel, ticks } => {
                crate::commands::face::remove_face_keys(txn, *channel, ticks)
            }
            Command::RestoreFaceKeys { keys } => {
                crate::commands::face::restore_face_keys(txn, keys.clone())
            }
            Command::ApplyExpression { preset, intensity } => {
                crate::commands::face::apply_expression(txn, *preset, *intensity)
            }
            Command::SetActingLane { lane } => {
                crate::commands::face::set_acting_lane(txn, lane.clone())
            }
            Command::RemoveActingLane { id } => {
                crate::commands::face::remove_acting_lane(txn, *id)
            }
            Command::RestoreFaceTimeline { timeline } => {
                crate::commands::face::restore_face_timeline(txn, timeline.clone())
            }
            Command::RestoreFaceData { face } => {
                crate::commands::face::restore_face_data(txn, face.clone())
            }
            Command::AddBlink { blink } => {
                crate::commands::face::add_blink(txn, blink.clone())
            }
            Command::RemoveBlink { start } => {
                crate::commands::face::remove_blink(txn, *start)
            }
            Command::SetBlinkEpoch { epoch } => {
                crate::commands::face::set_blink_epoch(txn, *epoch)
            }
            Command::RegenerateBlinks { profile, blinks } => {
                crate::commands::face::regenerate_blinks(txn, *profile, blinks.clone())
            }
            Command::AddGazeFixation { fixation } => {
                crate::commands::face::add_gaze_fixation(txn, *fixation)
            }
            Command::RemoveGazeFixation { onset } => {
                crate::commands::face::remove_gaze_fixation(txn, *onset)
            }
            Command::AddVisemeCue { line, cue } => {
                crate::commands::face::add_viseme_cue(txn, *line, cue.clone())
            }
            Command::RemoveVisemeCue { line, id } => {
                crate::commands::face::remove_viseme_cue(txn, *line, *id)
            }
            Command::ReplaceVisemeCues { line, cues } => {
                crate::commands::face::replace_viseme_cues(txn, *line, cues.clone())
            }
            Command::AttachDialogue { line } => {
                crate::commands::face::attach_dialogue(txn, line.clone())
            }
            Command::RemoveDialogueLine { index } => {
                crate::commands::face::remove_dialogue_line(txn, *index)
            }
            Command::AddFaceCelOverride { record } => {
                crate::commands::face::add_face_cel_override(txn, record.clone())
            }
            Command::RemoveFaceCelOverride { key } => {
                crate::commands::face::remove_face_cel_override(txn, *key)
            }
            Command::SetFaceParts { parts } => {
                crate::commands::face::set_face_parts(txn, parts.clone())
            }
            Command::SetFaceAmplitude { amplitude } => {
                crate::commands::face::set_face_amplitude(txn, *amplitude)
            }
            Command::SetCamera { scene_id, node_id, camera } => {
                let scene = scene_mut(txn, *scene_id)?;
                let previous = match camera {
                    Some(camera) => scene.authored_cameras.insert(*node_id, camera.clone()),
                    None => scene.authored_cameras.remove(node_id),
                };
                Ok(Command::SetCamera {
                    scene_id: *scene_id,
                    node_id: *node_id,
                    camera: previous,
                })
            }
            Command::SetShotBoard { scene_id, board } => {
                let scene = scene_mut(txn, *scene_id)?;
                let previous = scene.shot_board.clone();
                scene.shot_board = board.clone();
                Ok(Command::SetShotBoard { scene_id: *scene_id, board: previous })
            }
            Command::SetCharacterBinding { scene_id, owner, binding } => {
                crate::commands::character::set_character_binding(
                    txn,
                    *scene_id,
                    *owner,
                    binding.clone(),
                )
            }
            Command::SetCharacterFaceBinding { scene_id, owner, rig_id, binding } => {
                crate::commands::character::set_character_face_binding(
                    txn,
                    *scene_id,
                    *owner,
                    *rig_id,
                    binding.clone(),
                )
            }
            Command::SetSkinDeformation { scene_id, art, deformation } => {
                crate::commands::character::set_skin_deformation(
                    txn,
                    *scene_id,
                    *art,
                    deformation.clone(),
                )
            }
            Command::SetBoneControl { scene_id, owner, bone, property, key } => {
                crate::commands::character::set_bone_control(
                    txn,
                    *scene_id,
                    *owner,
                    *bone,
                    property.clone(),
                    key.clone(),
                )
            }
            Command::SetIkTarget { scene_id, owner, chain, key } => {
                crate::commands::character::set_ik_target(
                    txn,
                    *scene_id,
                    *owner,
                    *chain,
                    key.clone(),
                )
            }
            Command::RemoveIkTarget { scene_id, owner, chain, at } => {
                crate::commands::character::remove_ik_target(
                    txn, *scene_id, *owner, *chain, *at,
                )
            }
            Command::SetIkFkBlend { scene_id, owner, chain, blend } => {
                crate::commands::character::set_ik_fk_blend(
                    txn, *scene_id, *owner, *chain, *blend,
                )
            }
            Command::SetContactLock { scene_id, owner, effector, lock } => {
                crate::commands::character::set_contact_lock(
                    txn,
                    *scene_id,
                    *owner,
                    *effector,
                    lock.clone(),
                )
            }
            Command::SetRootTransform { scene_id, owner, position, rotation, depth } => {
                crate::commands::character::set_root_transform(
                    txn, *scene_id, *owner, *position, *rotation, *depth,
                )
            }
            Command::AddSocket { scene_id, owner, socket_id, socket } => {
                crate::commands::character::add_socket(
                    txn,
                    *scene_id,
                    *owner,
                    *socket_id,
                    socket.clone(),
                )
            }
            Command::RemoveSocket { scene_id, owner, socket_id } => {
                crate::commands::character::remove_socket(
                    txn, *scene_id, *owner, *socket_id,
                )
            }
            Command::SetCombatData { scene_id, data } => {
                crate::commands::combat::set_combat_data(txn, *scene_id, data.clone())
            }
            Command::SetCombatRigBindings { scene_id, participant, bindings } => {
                crate::commands::combat::set_combat_rig_bindings(
                    txn,
                    *scene_id,
                    *participant,
                    bindings.clone(),
                )
            }
            Command::SetCombatSequence { scene_id, sequence_id, sequence } => {
                crate::commands::combat::set_combat_sequence(
                    txn,
                    *scene_id,
                    *sequence_id,
                    sequence.clone(),
                )
            }
            Command::RemoveCombatSequence { scene_id, sequence_id } => {
                crate::commands::combat::remove_combat_sequence(
                    txn,
                    *scene_id,
                    *sequence_id,
                )
            }
            Command::UpsertWeapon { scene_id, weapon } => {
                crate::commands::combat::upsert_weapon(txn, *scene_id, weapon.clone())
            }
            Command::RemoveWeapon { scene_id, weapon_id } => {
                crate::commands::combat::remove_weapon(txn, *scene_id, *weapon_id)
            }
            Command::UpsertGrip { scene_id, grip } => {
                crate::commands::combat::upsert_grip(txn, *scene_id, grip.clone())
            }
            Command::RemoveGrip { scene_id, grip_id } => {
                crate::commands::combat::remove_grip(txn, *scene_id, *grip_id)
            }
            Command::UpsertWeaponTrack { scene_id, track } => {
                crate::commands::combat::upsert_weapon_track(txn, *scene_id, track.clone())
            }
            Command::RemoveWeaponTrack { scene_id, weapon_id } => {
                crate::commands::combat::remove_weapon_track(txn, *scene_id, *weapon_id)
            }
            Command::UpsertCorrectionProposal { scene_id, proposal } => {
                crate::commands::combat::upsert_correction_proposal(
                    txn,
                    *scene_id,
                    proposal.clone(),
                )
            }
            Command::RemoveCorrectionProposal { scene_id, proposal_id } => {
                crate::commands::combat::remove_correction_proposal(
                    txn,
                    *scene_id,
                    *proposal_id,
                )
            }
            // ------------------------------------------------- vfx (WP14)
            Command::AttachSecondaryChain { scene_id, chain } => {
                crate::commands::vfx::attach_secondary_chain(txn, *scene_id, chain.clone())
            }
            Command::DetachSecondaryChain { scene_id, chain } => {
                crate::commands::vfx::detach_secondary_chain(txn, *scene_id, *chain)
            }
            Command::SetChainParams { scene_id, chain, params } => {
                crate::commands::vfx::set_chain_params(txn, *scene_id, *chain, *params)
            }
            Command::SetChainColliderFilter { scene_id, chain, colliders } => {
                crate::commands::vfx::set_chain_collider_filter(
                    txn,
                    *scene_id,
                    *chain,
                    colliders.clone(),
                )
            }
            Command::RegisterCollider { scene_id, id, shape } => {
                crate::commands::vfx::register_collider(txn, *scene_id, *id, *shape)
            }
            Command::RemoveCollider { scene_id, id } => {
                crate::commands::vfx::remove_collider(txn, *scene_id, *id)
            }
            Command::SetFollowDriver { scene_id, bone, driver } => {
                crate::commands::vfx::set_follow_driver(txn, *scene_id, *bone, *driver)
            }
            Command::RemoveFollowDriver { scene_id, bone } => {
                crate::commands::vfx::remove_follow_driver(txn, *scene_id, *bone)
            }
            Command::AttachEmitter { scene_id, emitter } => {
                crate::commands::vfx::attach_emitter(txn, *scene_id, emitter.clone())
            }
            Command::RemoveEmitter { scene_id, id } => {
                crate::commands::vfx::remove_emitter(txn, *scene_id, *id)
            }
            Command::SetEmitterPreset { scene_id, id, preset } => {
                crate::commands::vfx::set_emitter_preset(
                    txn,
                    *scene_id,
                    *id,
                    preset.clone(),
                )
            }
            Command::QueueVfx { scene_id, request } => {
                crate::commands::vfx::queue_vfx(txn, *scene_id, request.clone())
            }
            Command::RemoveVfx { scene_id, id } => {
                crate::commands::vfx::remove_vfx(txn, *scene_id, *id)
            }
            Command::SetVfxIntensityCurve { scene_id, id, curve } => {
                crate::commands::vfx::set_vfx_intensity_curve(
                    txn,
                    *scene_id,
                    *id,
                    curve.clone(),
                )
            }
            Command::PushPostEffect { scene_id, request } => {
                crate::commands::vfx::push_post_effect(txn, *scene_id, request.clone())
            }
            Command::RemovePostEffect { scene_id, id } => {
                crate::commands::vfx::remove_post_effect(txn, *scene_id, *id)
            }
            Command::ReplacePostEffect { scene_id, id, request } => {
                crate::commands::vfx::replace_post_effect(
                    txn,
                    *scene_id,
                    *id,
                    request.clone(),
                )
            }
            Command::RegisterCinematicEffect { scene_id, effect } => {
                crate::commands::vfx::register_cinematic_effect(
                    txn,
                    *scene_id,
                    effect.clone(),
                )
            }
            Command::RemoveCinematicEffect { scene_id, name } => {
                crate::commands::vfx::remove_cinematic_effect(txn, *scene_id, name.clone())
            }
            Command::ClearVfxAt { scene_id, at } => {
                crate::commands::vfx::clear_vfx_at(txn, *scene_id, *at)
            }
            Command::RestoreVfx { scene_id, stylized, post } => {
                crate::commands::vfx::restore_vfx(
                    txn,
                    *scene_id,
                    stylized.clone(),
                    post.clone(),
                )
            }
            // ---------------------------------------------- actions (WP20)
            Command::ApplyMechanic {
                scene_id,
                instance,
                template,
                params,
                anchor,
                character,
            } => crate::commands::actions::apply_mechanic(
                txn,
                *scene_id,
                *instance,
                *template,
                params.clone(),
                *anchor,
                *character,
            ),
            Command::UpdateMechanicParams { scene_id, instance, params } => {
                crate::commands::actions::update_mechanic_params(
                    txn,
                    *scene_id,
                    *instance,
                    params.clone(),
                )
            }
            Command::ReapplyMechanic { scene_id, instance } => {
                crate::commands::actions::reapply_mechanic(txn, *scene_id, *instance)
            }
            Command::SetMechanicEnabled { scene_id, instance, enabled } => {
                crate::commands::actions::set_mechanic_enabled(
                    txn, *scene_id, *instance, *enabled,
                )
            }
            Command::DetachMechanic { scene_id, instance } => {
                crate::commands::actions::detach_mechanic(txn, *scene_id, *instance)
            }
            Command::DeleteMechanic { scene_id, instance } => {
                crate::commands::actions::delete_mechanic(txn, *scene_id, *instance)
            }
            Command::ToggleCorrection { scene_id, instance, kind, enabled } => {
                crate::commands::actions::toggle_correction(
                    txn, *scene_id, *instance, *kind, *enabled,
                )
            }
            Command::ReparentMechanicAnchor { scene_id, instance, anchor, character } => {
                crate::commands::actions::reparent_mechanic_anchor(
                    txn, *scene_id, *instance, *anchor, *character,
                )
            }
            Command::ResolveMergeConflict {
                scene_id,
                instance,
                property,
                time,
                resolution,
            } => crate::commands::actions::resolve_merge_conflict(
                txn,
                *scene_id,
                *instance,
                property.clone(),
                *time,
                *resolution,
            ),
            Command::RestoreMechanic { scene_id, instance, record, keys } => {
                crate::commands::actions::restore_mechanic(
                    txn,
                    *scene_id,
                    instance.clone(),
                    record.clone(),
                    keys.clone(),
                )
            }
            Command::RestoreMechanicKeys { scene_id, instance, previous, record } => {
                crate::commands::actions::restore_mechanic_keys(
                    txn,
                    *scene_id,
                    *instance,
                    previous.clone(),
                    record.clone(),
                )
            }
            // ---------------------------------------------- timing (WP21)
            Command::MoveKeys { scene_id, moves } => {
                crate::commands::timing::move_keys(txn, *scene_id, moves.clone())
            }
            Command::ScaleKeys { scene_id, keys, anchor, factor } => {
                crate::commands::timing::scale_keys(
                    txn,
                    *scene_id,
                    keys.clone(),
                    *anchor,
                    *factor,
                )
            }
            Command::NudgeKeys { scene_id, keys, delta } => {
                crate::commands::timing::nudge_keys(txn, *scene_id, keys.clone(), *delta)
            }
            Command::PlaceKey { scene_id, node, property, key } => {
                crate::commands::timing::place_key(
                    txn,
                    *scene_id,
                    *node,
                    property.clone(),
                    key.clone(),
                )
            }
            Command::DeleteSelection { scene_id, keys } => {
                crate::commands::timing::delete_selection(txn, *scene_id, keys.clone())
            }
            Command::RestoreKeys { scene_id, keys } => {
                crate::commands::timing::restore_keys(txn, *scene_id, keys.clone())
            }
            Command::HoldRange { scene_id, node, property, start, end } => {
                crate::commands::timing::hold_range(
                    txn,
                    *scene_id,
                    *node,
                    property.clone(),
                    *start,
                    *end,
                )
            }
            Command::SetKeyEasings { scene_id, node, property, easings } => {
                crate::commands::timing::set_key_easings(
                    txn,
                    *scene_id,
                    *node,
                    property.clone(),
                    easings.clone(),
                )
            }
            Command::RemoveHolds { scene_id, node, property, start, end } => {
                crate::commands::timing::remove_holds(
                    txn,
                    *scene_id,
                    *node,
                    property.clone(),
                    *start,
                    *end,
                )
            }
            Command::ReexposeRange { scene_id, group, map } => {
                crate::commands::timing::reexpose_range(txn, *scene_id, *group, map.clone())
            }
            Command::PlaceMarker { scene_id, marker } => {
                crate::commands::timing::place_marker(txn, *scene_id, marker.clone())
            }
            Command::RemoveMarker { scene_id, id } => {
                crate::commands::timing::remove_marker(txn, *scene_id, *id)
            }
            Command::EditAnnotation { scene_id, annotation } => {
                crate::commands::timing::edit_annotation(txn, *scene_id, annotation.clone())
            }
            Command::RemoveAnnotation { scene_id, id } => {
                crate::commands::timing::remove_annotation(txn, *scene_id, *id)
            }
            Command::SetGhost { scene_id, ghost } => {
                crate::commands::timing::set_ghost(txn, *scene_id, ghost.clone())
            }
            Command::RemoveGhost { scene_id, id } => {
                crate::commands::timing::remove_ghost(txn, *scene_id, *id)
            }
            Command::ClipboardPaste { scene_id, payload, offset, policy } => {
                crate::commands::timing::clipboard_paste(
                    txn,
                    *scene_id,
                    payload.clone(),
                    *offset,
                    *policy,
                )
            }
            Command::RemovePastedKeys { scene_id, placed, overwritten } => {
                crate::commands::timing::remove_pasted_keys(
                    txn,
                    *scene_id,
                    placed.clone(),
                    overwritten.clone(),
                )
            }
            Command::SetTimingPreferences { scene_id, preferences } => {
                crate::commands::timing::set_timing_preferences(
                    txn,
                    *scene_id,
                    preferences.clone(),
                )
            }
        }
    }
}

fn scene_mut(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
) -> Result<&mut SceneData, CommandError> {
    txn.scenes
        .get_mut(&scene_id)
        .ok_or_else(|| CommandError::Validation(format!("scene {scene_id} not found")))
}

fn node_mut(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    node_id: NodeId,
) -> Result<&mut NodeData, CommandError> {
    scene_mut(txn, scene_id)?.nodes.get_mut(&node_id).ok_or_else(|| {
        CommandError::Validation(format!("node {node_id} not found in scene {scene_id}"))
    })
}

// ----------------------------------------------------------------- assets

fn upsert_asset(
    txn: &mut ProjectDocument,
    entry: &AssetManifestEntry,
    allow_replace: bool,
) -> Result<Command, CommandError> {
    // Rebuild through the VALIDATED constructor — deserialized payloads must
    // pass the same invariants (sorted unique deps, no self-cycle).
    let entry = AssetManifestEntry::new(
        entry.asset_id,
        entry.content_hash,
        entry.byte_length,
        entry.kind,
        entry.importer_version,
        entry.dependencies.clone(),
        entry.display_name.clone(),
    )
    .map_err(|e| CommandError::Validation(format!("asset entry: {e}")))?;

    let existing = txn.assets.get(&entry.asset_id).cloned();
    match (&existing, allow_replace) {
        (Some(prev), _)
            if prev.content_hash == entry.content_hash
                && prev.byte_length == entry.byte_length
                && prev.dependencies == entry.dependencies =>
        {
            // idempotent no-op; applying the inverse (same upsert) is also a
            // no-op — exact inverse semantics preserved trivially.
            Ok(Command::UpsertAsset { entry: prev.clone() })
        }
        (Some(_), false) => Err(CommandError::Validation(format!(
            "asset {} already exists with different content — use replace_asset",
            entry.asset_id
        ))),
        (None, true) => Err(CommandError::Validation(format!(
            "asset {} does not exist — replace_asset only replaces existing records",
            entry.asset_id
        ))),
        _ => {
            if allow_replace {
                txn.assets
                    .replace(entry.clone())
                    .map_err(|e| CommandError::Validation(format!("manifest: {e}")))?;
            } else {
                txn.assets
                    .insert(entry.clone())
                    .map_err(|e| CommandError::Validation(format!("manifest: {e}")))?;
            }
            // inverse: restore the previous revision (recreate = upsert when
            // there was none; replace when there was)
            Ok(match existing {
                Some(prev) => Command::ReplaceAsset { entry: prev },
                None => Command::UpsertAsset { entry },
            })
        }
    }
}

fn remove_asset(
    txn: &mut ProjectDocument,
    asset_id: AssetId,
) -> Result<Command, CommandError> {
    let entry =
        txn.assets.get(&asset_id).cloned().ok_or_else(|| {
            CommandError::Validation(format!("asset {asset_id} not found"))
        })?;
    // integrity: no scene node may reference it
    for (sid, scene) in &txn.scenes {
        for (nid, node) in &scene.nodes {
            if node.asset == Some(asset_id) {
                return Err(CommandError::Validation(format!(
                    "asset {asset_id} still referenced by node {nid} in scene {sid}"
                )));
            }
        }
    }
    txn.assets
        .records
        .remove(&asset_id)
        .ok_or_else(|| CommandError::Validation(format!("asset {asset_id} vanished")))?;
    Ok(Command::UpsertAsset { entry })
}

// ----------------------------------------------------------------- scenes

fn upsert_scene(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    name: &str,
) -> Result<Command, CommandError> {
    match txn.scenes.get_mut(&scene_id) {
        Some(existing) => {
            let old_name = existing.name.clone();
            existing.name = name.to_string();
            Ok(Command::RenameScene { scene_id, name: old_name })
        }
        None => {
            txn.scenes.insert(scene_id, SceneData::new(name));
            Ok(Command::RemoveScene { scene_id })
        }
    }
}

fn rename_scene(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    name: &str,
) -> Result<Command, CommandError> {
    let existing = scene_mut(txn, scene_id)?;
    let old = existing.name.clone();
    existing.name = name.to_string();
    Ok(Command::RenameScene { scene_id, name: old })
}

fn remove_scene(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
) -> Result<Command, CommandError> {
    let data = txn
        .scenes
        .remove(&scene_id)
        .ok_or_else(|| CommandError::Validation(format!("scene {scene_id} not found")))?;
    Ok(Command::RestoreSceneData { scene_id, data })
}

// ------------------------------------------------------------------ nodes

fn upsert_node(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    node_id: NodeId,
    name: &str,
    parent: Option<NodeId>,
    asset: Option<AssetId>,
) -> Result<Command, CommandError> {
    // asset referential integrity (payload persisted BEFORE the manifest
    // command, spec 12.2; the manifest record must exist first)
    if let Some(a) = asset {
        if txn.assets.get(&a).is_none() {
            return Err(CommandError::Validation(format!(
                "asset {a} not in manifest — import must precede node reference"
            )));
        }
    }
    {
        let scene = scene_mut(txn, scene_id)?;
        if let Some(p) = parent {
            if !scene.nodes.contains_key(&p) {
                return Err(CommandError::Validation(format!(
                    "parent {p} not found in scene {scene_id}"
                )));
            }
            // cycle guard: node must never appear in its own ancestry
            let mut cursor = Some(p);
            while let Some(id) = cursor {
                if id == node_id {
                    return Err(CommandError::Validation(format!(
                        "parenting {node_id} under {p} would create a cycle"
                    )));
                }
                cursor = scene.nodes.get(&id).and_then(|n| n.parent);
            }
        }
    }
    // strip parent immutability by re-borrowing fresh (borrow checker path)
    let old = {
        let scene = scene_mut(txn, scene_id)?;
        scene.nodes.get(&node_id).cloned()
    };
    let data = NodeData {
        name: name.to_string(),
        parent,
        asset,
        properties: old.as_ref().map(|o| o.properties.clone()).unwrap_or_default(),
    };
    let scene = scene_mut(txn, scene_id)?;
    scene.nodes.insert(node_id, data);
    Ok(match old {
        Some(prev) => Command::UpsertNode {
            scene_id,
            node_id,
            name: prev.name,
            parent: prev.parent,
            asset: prev.asset,
        },
        None => Command::RemoveNode { scene_id, node_id },
    })
}

fn remove_node(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    node_id: NodeId,
) -> Result<Command, CommandError> {
    {
        let scene = scene_mut(txn, scene_id)?;
        if !scene.nodes.contains_key(&node_id) {
            return Err(CommandError::Validation(format!(
                "node {node_id} not found in scene {scene_id}"
            )));
        }
        // integrity: children would dangle
        for (other_id, other) in &scene.nodes {
            if other.parent == Some(node_id) {
                return Err(CommandError::Validation(format!(
                    "node {node_id} has child {other_id} — reparent or remove children first"
                )));
            }
        }
        // integrity: tracks targeting this node would dangle
        for (tid, track) in &scene.tracks {
            if track.target == node_id {
                return Err(CommandError::Validation(format!(
                    "track {tid} targets node {node_id} — remove the track first"
                )));
            }
        }
    }
    let data = scene_mut(txn, scene_id)?
        .nodes
        .remove(&node_id)
        .ok_or_else(|| CommandError::Validation("node vanished mid-command".into()))?;
    Ok(Command::RestoreNodeData { scene_id, node_id, data })
}

// ------------------------------------------------------------- properties

fn set_node_property(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    node_id: NodeId,
    property: &str,
    key: &PropertyKey,
) -> Result<Command, CommandError> {
    if property.is_empty() {
        return Err(CommandError::Validation("property name must not be empty".into()));
    }
    key.value.validate().map_err(|e| CommandError::Validation(e.to_string()))?;
    let node = node_mut(txn, scene_id, node_id)?;
    let track = node.properties.entry(property.to_string()).or_default();
    // capture the OLD key BEFORE the upsert replaces it at that exact time
    let old = track.key_at(&key.time).cloned();
    track.upsert_key(key.clone());
    Ok(match old {
        Some(prev) => Command::SetNodeProperty {
            scene_id,
            node_id,
            property: property.to_string(),
            key: prev,
        },
        None => Command::RemoveNodePropertyKey {
            scene_id,
            node_id,
            property: property.to_string(),
            key_time: key.time,
        },
    })
}

fn remove_node_property_key(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    node_id: NodeId,
    property: &str,
    key_time: &anim_core::Rational,
) -> Result<Command, CommandError> {
    let node = node_mut(txn, scene_id, node_id)?;
    let track = node.properties.get_mut(property).ok_or_else(|| {
        CommandError::Validation(format!("property {property} not found"))
    })?;
    let removed = track.remove_key(key_time).ok_or_else(|| {
        CommandError::Validation(format!("no key at {key_time} in property {property}"))
    })?;
    Ok(Command::SetNodeProperty {
        scene_id,
        node_id,
        property: property.to_string(),
        key: removed,
    })
}

fn set_frame_rate(
    txn: &mut ProjectDocument,
    num: u32,
    den: u32,
) -> Result<Command, CommandError> {
    let old = (txn.frame_rate.num, txn.frame_rate.den);
    let new_rate = anim_core::FrameRate::new(num, den)
        .map_err(|e| CommandError::Validation(format!("frame rate: {e}")))?;
    txn.frame_rate = new_rate;
    Ok(Command::SetFrameRate { num: old.0, den: old.1 })
}
