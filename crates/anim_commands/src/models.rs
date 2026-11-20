//! Versioned JSON command payload models (spec 12.2: "All command payload
//! types have versioned JSON schemas"). THE RUST TYPES HERE ARE THAT SCHEMA:
//! serde on these structs is the enforcing parser, `COMMAND_SCHEMA_VERSION` is
//! the version tag, and `registry.rs` shape-checks every payload against the
//! dispatched type. A former hand-written JSON Schema copy of these shapes
//! drifted from them and was opened by no code path, so the whole directory was
//! deleted (WP22 Tier 3, ADR-0023); verify_release.ps1 fails if any source file
//! names that retired path again, so an unenforced duplicate cannot return
//! silently. (This comment deliberately avoids the path literal: the guard
//! treats ANY mention in a scanned file as a dangling reference, and it caught
//! this sentence twice before it was reworded.)
//!
//! The models are 1:1 with `Command` variants minus the type tag — the
//! registry has already consumed the tag. Serde is the ENFORCING parser;
//! these mirrors exist so the dispatch table can name each payload type.

use crate::command::Command;
use anim_assets::AssetManifestEntry;
use anim_core::{AssetId, NodeId, SceneId};
use anim_project::PropertyKey;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpsertAssetPayload {
    pub entry: AssetManifestEntry,
}

impl From<UpsertAssetPayload> for Command {
    fn from(p: UpsertAssetPayload) -> Self {
        Command::UpsertAsset { entry: p.entry }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplaceAssetPayload {
    pub entry: AssetManifestEntry,
}

impl From<ReplaceAssetPayload> for Command {
    fn from(p: ReplaceAssetPayload) -> Self {
        Command::ReplaceAsset { entry: p.entry }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoveAssetPayload {
    pub asset_id: AssetId,
}

impl From<RemoveAssetPayload> for Command {
    fn from(p: RemoveAssetPayload) -> Self {
        Command::RemoveAsset { asset_id: p.asset_id }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpsertScenePayload {
    pub scene_id: SceneId,
    pub name: String,
}

impl From<UpsertScenePayload> for Command {
    fn from(p: UpsertScenePayload) -> Self {
        Command::UpsertScene { scene_id: p.scene_id, name: p.name }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenameScenePayload {
    pub scene_id: SceneId,
    pub name: String,
}

impl From<RenameScenePayload> for Command {
    fn from(p: RenameScenePayload) -> Self {
        Command::RenameScene { scene_id: p.scene_id, name: p.name }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoveScenePayload {
    pub scene_id: SceneId,
}

impl From<RemoveScenePayload> for Command {
    fn from(p: RemoveScenePayload) -> Self {
        Command::RemoveScene { scene_id: p.scene_id }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpsertNodePayload {
    pub scene_id: SceneId,
    pub node_id: NodeId,
    pub name: String,
    pub parent: Option<NodeId>,
    pub asset: Option<AssetId>,
}

impl From<UpsertNodePayload> for Command {
    fn from(p: UpsertNodePayload) -> Self {
        Command::UpsertNode {
            scene_id: p.scene_id,
            node_id: p.node_id,
            name: p.name,
            parent: p.parent,
            asset: p.asset,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoveNodePayload {
    pub scene_id: SceneId,
    pub node_id: NodeId,
}

impl From<RemoveNodePayload> for Command {
    fn from(p: RemoveNodePayload) -> Self {
        Command::RemoveNode { scene_id: p.scene_id, node_id: p.node_id }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetNodePropertyPayload {
    pub scene_id: SceneId,
    pub node_id: NodeId,
    pub property: String,
    pub key: PropertyKey,
}

impl From<SetNodePropertyPayload> for Command {
    fn from(p: SetNodePropertyPayload) -> Self {
        Command::SetNodeProperty {
            scene_id: p.scene_id,
            node_id: p.node_id,
            property: p.property,
            key: p.key,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoveNodePropertyKeyPayload {
    pub scene_id: SceneId,
    pub node_id: NodeId,
    pub property: String,
    pub key_time: anim_core::Rational,
}

impl From<RemoveNodePropertyKeyPayload> for Command {
    fn from(p: RemoveNodePropertyKeyPayload) -> Self {
        Command::RemoveNodePropertyKey {
            scene_id: p.scene_id,
            node_id: p.node_id,
            property: p.property,
            key_time: p.key_time,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetFrameRatePayload {
    pub num: u32,
    pub den: u32,
}

impl From<SetFrameRatePayload> for Command {
    fn from(p: SetFrameRatePayload) -> Self {
        Command::SetFrameRate { num: p.num, den: p.den }
    }
}

// ------------------------------------------------------------ face (WP19)

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AddFaceKeyPayload {
    pub key: anim_project::schema::face_timeline::FaceKeyframe,
}

impl From<AddFaceKeyPayload> for Command {
    fn from(p: AddFaceKeyPayload) -> Self {
        Command::AddFaceKey { key: p.key }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoveFaceKeysPayload {
    pub channel: anim_project::schema::face_rig::FaceChannelId,
    pub ticks: Vec<anim_core::FramePos>,
}

impl From<RemoveFaceKeysPayload> for Command {
    fn from(p: RemoveFaceKeysPayload) -> Self {
        Command::RemoveFaceKeys { channel: p.channel, ticks: p.ticks }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApplyExpressionPayload {
    pub preset: anim_project::schema::expression_library::ExpressionPresetId,
    pub intensity: f64,
}

impl From<ApplyExpressionPayload> for Command {
    fn from(p: ApplyExpressionPayload) -> Self {
        Command::ApplyExpression { preset: p.preset, intensity: p.intensity }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetActingLanePayload {
    pub lane: anim_project::schema::face_timeline::ActingLane,
}

impl From<SetActingLanePayload> for Command {
    fn from(p: SetActingLanePayload) -> Self {
        Command::SetActingLane { lane: p.lane }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoveActingLanePayload {
    pub id: anim_project::schema::face_timeline::ActingLaneId,
}

impl From<RemoveActingLanePayload> for Command {
    fn from(p: RemoveActingLanePayload) -> Self {
        Command::RemoveActingLane { id: p.id }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AddBlinkPayload {
    pub blink: anim_project::schema::face_blink::BlinkEvent,
}

impl From<AddBlinkPayload> for Command {
    fn from(p: AddBlinkPayload) -> Self {
        Command::AddBlink { blink: p.blink }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoveBlinkPayload {
    pub start: anim_core::FramePos,
}

impl From<RemoveBlinkPayload> for Command {
    fn from(p: RemoveBlinkPayload) -> Self {
        Command::RemoveBlink { start: p.start }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegenerateBlinksPayload {
    pub profile: anim_project::schema::face_blink::BlinkProfile,
    pub blinks: Vec<anim_project::schema::face_blink::BlinkEvent>,
}

impl From<RegenerateBlinksPayload> for Command {
    fn from(p: RegenerateBlinksPayload) -> Self {
        Command::RegenerateBlinks { profile: p.profile, blinks: p.blinks }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AddGazeFixationPayload {
    pub fixation: anim_project::schema::face_gaze::GazeFixation,
}

impl From<AddGazeFixationPayload> for Command {
    fn from(p: AddGazeFixationPayload) -> Self {
        Command::AddGazeFixation { fixation: p.fixation }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoveGazeFixationPayload {
    pub onset: anim_core::FramePos,
}

impl From<RemoveGazeFixationPayload> for Command {
    fn from(p: RemoveGazeFixationPayload) -> Self {
        Command::RemoveGazeFixation { onset: p.onset }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AddVisemeCuePayload {
    pub line: usize,
    pub cue: anim_project::schema::dialogue::VisemeCue,
}

impl From<AddVisemeCuePayload> for Command {
    fn from(p: AddVisemeCuePayload) -> Self {
        Command::AddVisemeCue { line: p.line, cue: p.cue }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoveVisemeCuePayload {
    pub line: usize,
    pub id: anim_project::schema::dialogue::StableId,
}

impl From<RemoveVisemeCuePayload> for Command {
    fn from(p: RemoveVisemeCuePayload) -> Self {
        Command::RemoveVisemeCue { line: p.line, id: p.id }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplaceVisemeCuesPayload {
    pub line: usize,
    pub cues: Vec<anim_project::schema::dialogue::VisemeCue>,
}

impl From<ReplaceVisemeCuesPayload> for Command {
    fn from(p: ReplaceVisemeCuesPayload) -> Self {
        Command::ReplaceVisemeCues { line: p.line, cues: p.cues }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AttachDialoguePayload {
    pub line: anim_project::schema::dialogue::DialogueLine,
}

impl From<AttachDialoguePayload> for Command {
    fn from(p: AttachDialoguePayload) -> Self {
        Command::AttachDialogue { line: p.line }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AddFaceCelOverridePayload {
    pub record: anim_project::schema::face_override::FaceCelOverride,
}

impl From<AddFaceCelOverridePayload> for Command {
    fn from(p: AddFaceCelOverridePayload) -> Self {
        Command::AddFaceCelOverride { record: p.record }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoveFaceCelOverridePayload {
    pub key: anim_project::schema::face_override::FaceKey,
}

impl From<RemoveFaceCelOverridePayload> for Command {
    fn from(p: RemoveFaceCelOverridePayload) -> Self {
        Command::RemoveFaceCelOverride { key: p.key }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetFacePartsPayload {
    pub parts: Vec<anim_project::schema::face_data::FacePartBinding>,
}

impl From<SetFacePartsPayload> for Command {
    fn from(p: SetFacePartsPayload) -> Self {
        Command::SetFaceParts { parts: p.parts }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetFaceAmplitudePayload {
    pub amplitude: f64,
}

impl From<SetFaceAmplitudePayload> for Command {
    fn from(p: SetFaceAmplitudePayload) -> Self {
        Command::SetFaceAmplitude { amplitude: p.amplitude }
    }
}

// ------------------------------------------------------------ vfx (WP14)

macro_rules! scene_payload {
    ($payload:ident, $variant:ident, $field:ident, $ty:ty) => {
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        pub struct $payload {
            pub scene_id: SceneId,
            pub $field: $ty,
        }

        impl From<$payload> for Command {
            fn from(p: $payload) -> Self {
                Command::$variant { scene_id: p.scene_id, $field: p.$field }
            }
        }
    };
}

scene_payload!(
    AttachSecondaryChainPayload,
    AttachSecondaryChain,
    chain,
    anim_project::schema::secondary::SecondaryChainComponent
);
scene_payload!(
    DetachSecondaryChainPayload,
    DetachSecondaryChain,
    chain,
    anim_core::ChainId
);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetChainParamsPayload {
    pub scene_id: SceneId,
    pub chain: anim_core::ChainId,
    pub params: anim_project::schema::secondary::ChainParams,
}

impl From<SetChainParamsPayload> for Command {
    fn from(p: SetChainParamsPayload) -> Self {
        Command::SetChainParams { scene_id: p.scene_id, chain: p.chain, params: p.params }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetChainColliderFilterPayload {
    pub scene_id: SceneId,
    pub chain: anim_core::ChainId,
    pub colliders: Vec<anim_project::schema::secondary::ColliderId>,
}

impl From<SetChainColliderFilterPayload> for Command {
    fn from(p: SetChainColliderFilterPayload) -> Self {
        Command::SetChainColliderFilter {
            scene_id: p.scene_id,
            chain: p.chain,
            colliders: p.colliders,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegisterColliderPayload {
    pub scene_id: SceneId,
    pub id: anim_project::schema::secondary::ColliderId,
    pub shape: anim_project::schema::secondary::ColliderShape,
}

impl From<RegisterColliderPayload> for Command {
    fn from(p: RegisterColliderPayload) -> Self {
        Command::RegisterCollider { scene_id: p.scene_id, id: p.id, shape: p.shape }
    }
}

scene_payload!(
    RemoveColliderPayload,
    RemoveCollider,
    id,
    anim_project::schema::secondary::ColliderId
);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetFollowDriverPayload {
    pub scene_id: SceneId,
    pub bone: NodeId,
    pub driver: anim_project::schema::secondary::FollowDriverComponent,
}

impl From<SetFollowDriverPayload> for Command {
    fn from(p: SetFollowDriverPayload) -> Self {
        Command::SetFollowDriver { scene_id: p.scene_id, bone: p.bone, driver: p.driver }
    }
}

scene_payload!(RemoveFollowDriverPayload, RemoveFollowDriver, bone, NodeId);
scene_payload!(
    AttachEmitterPayload,
    AttachEmitter,
    emitter,
    anim_project::schema::vfx::EmitterSpec
);
scene_payload!(
    RemoveEmitterPayload,
    RemoveEmitter,
    id,
    anim_project::schema::vfx::EmitterId
);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetEmitterPresetPayload {
    pub scene_id: SceneId,
    pub id: anim_project::schema::vfx::EmitterId,
    pub preset: String,
}

impl From<SetEmitterPresetPayload> for Command {
    fn from(p: SetEmitterPresetPayload) -> Self {
        Command::SetEmitterPreset { scene_id: p.scene_id, id: p.id, preset: p.preset }
    }
}

scene_payload!(
    QueueVfxPayload,
    QueueVfx,
    request,
    anim_project::schema::vfx::StylizedEffectRequest
);
scene_payload!(
    RemoveVfxPayload,
    RemoveVfx,
    id,
    anim_project::schema::vfx::StylizedEffectId
);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetVfxIntensityCurvePayload {
    pub scene_id: SceneId,
    pub id: anim_project::schema::vfx::StylizedEffectId,
    pub curve: anim_project::schema::vfx::IntensityCurve,
}

impl From<SetVfxIntensityCurvePayload> for Command {
    fn from(p: SetVfxIntensityCurvePayload) -> Self {
        Command::SetVfxIntensityCurve { scene_id: p.scene_id, id: p.id, curve: p.curve }
    }
}

scene_payload!(
    PushPostEffectPayload,
    PushPostEffect,
    request,
    anim_project::schema::vfx::PostEffectRequest
);
scene_payload!(
    RemovePostEffectPayload,
    RemovePostEffect,
    id,
    anim_project::schema::vfx::PostEffectId
);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplacePostEffectPayload {
    pub scene_id: SceneId,
    pub id: anim_project::schema::vfx::PostEffectId,
    pub request: anim_project::schema::vfx::PostEffectRequest,
}

impl From<ReplacePostEffectPayload> for Command {
    fn from(p: ReplacePostEffectPayload) -> Self {
        Command::ReplacePostEffect { scene_id: p.scene_id, id: p.id, request: p.request }
    }
}

scene_payload!(
    RegisterCinematicEffectPayload,
    RegisterCinematicEffect,
    effect,
    anim_project::schema::vfx::CinematicEffect
);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoveCinematicEffectPayload {
    pub scene_id: SceneId,
    pub name: String,
}

impl From<RemoveCinematicEffectPayload> for Command {
    fn from(p: RemoveCinematicEffectPayload) -> Self {
        Command::RemoveCinematicEffect { scene_id: p.scene_id, name: p.name }
    }
}

scene_payload!(ClearVfxAtPayload, ClearVfxAt, at, anim_core::FramePos);

// ------------------------------------------------------- actions (WP20)

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApplyMechanicPayload {
    pub scene_id: SceneId,
    pub instance: anim_core::MechanicInstanceId,
    pub template: anim_core::MechanicTemplateId,
    pub params:
        Vec<(anim_core::MechanicParamId, anim_project::schema::actions::ParamValue)>,
    pub anchor: anim_core::FramePos,
    pub character: anim_core::NodeId,
}

impl From<ApplyMechanicPayload> for Command {
    fn from(p: ApplyMechanicPayload) -> Self {
        Command::ApplyMechanic {
            scene_id: p.scene_id,
            instance: p.instance,
            template: p.template,
            params: p.params,
            anchor: p.anchor,
            character: p.character,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpdateMechanicParamsPayload {
    pub scene_id: SceneId,
    pub instance: anim_core::MechanicInstanceId,
    pub params:
        Vec<(anim_core::MechanicParamId, anim_project::schema::actions::ParamValue)>,
}

impl From<UpdateMechanicParamsPayload> for Command {
    fn from(p: UpdateMechanicParamsPayload) -> Self {
        Command::UpdateMechanicParams {
            scene_id: p.scene_id,
            instance: p.instance,
            params: p.params,
        }
    }
}

scene_payload!(
    ReapplyMechanicPayload,
    ReapplyMechanic,
    instance,
    anim_core::MechanicInstanceId
);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetMechanicEnabledPayload {
    pub scene_id: SceneId,
    pub instance: anim_core::MechanicInstanceId,
    pub enabled: bool,
}

impl From<SetMechanicEnabledPayload> for Command {
    fn from(p: SetMechanicEnabledPayload) -> Self {
        Command::SetMechanicEnabled {
            scene_id: p.scene_id,
            instance: p.instance,
            enabled: p.enabled,
        }
    }
}

scene_payload!(
    DetachMechanicPayload,
    DetachMechanic,
    instance,
    anim_core::MechanicInstanceId
);

scene_payload!(
    DeleteMechanicPayload,
    DeleteMechanic,
    instance,
    anim_core::MechanicInstanceId
);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToggleCorrectionPayload {
    pub scene_id: SceneId,
    pub instance: anim_core::MechanicInstanceId,
    pub kind: anim_project::schema::actions::CorrectionKind,
    pub enabled: bool,
}

impl From<ToggleCorrectionPayload> for Command {
    fn from(p: ToggleCorrectionPayload) -> Self {
        Command::ToggleCorrection {
            scene_id: p.scene_id,
            instance: p.instance,
            kind: p.kind,
            enabled: p.enabled,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReparentMechanicAnchorPayload {
    pub scene_id: SceneId,
    pub instance: anim_core::MechanicInstanceId,
    pub anchor: anim_core::FramePos,
    pub character: anim_core::NodeId,
}

impl From<ReparentMechanicAnchorPayload> for Command {
    fn from(p: ReparentMechanicAnchorPayload) -> Self {
        Command::ReparentMechanicAnchor {
            scene_id: p.scene_id,
            instance: p.instance,
            anchor: p.anchor,
            character: p.character,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolveMergeConflictPayload {
    pub scene_id: SceneId,
    pub instance: anim_core::MechanicInstanceId,
    pub property: String,
    pub time: anim_core::Rational,
    pub resolution: anim_project::schema::actions::ConflictResolution,
}

impl From<ResolveMergeConflictPayload> for Command {
    fn from(p: ResolveMergeConflictPayload) -> Self {
        Command::ResolveMergeConflict {
            scene_id: p.scene_id,
            instance: p.instance,
            property: p.property,
            time: p.time,
            resolution: p.resolution,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RestoreMechanicPayload {
    pub scene_id: SceneId,
    pub instance: anim_project::schema::actions::MechanicInstance,
    pub record: Option<anim_project::schema::actions::BakeRecord>,
    pub keys: Vec<anim_project::schema::actions::MechanicKeyValue>,
}

impl From<RestoreMechanicPayload> for Command {
    fn from(p: RestoreMechanicPayload) -> Self {
        Command::RestoreMechanic {
            scene_id: p.scene_id,
            instance: p.instance,
            record: p.record,
            keys: p.keys,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RestoreMechanicKeysPayload {
    pub scene_id: SceneId,
    pub instance: anim_core::MechanicInstanceId,
    pub previous: Vec<anim_project::schema::actions::MechanicKeyValue>,
    pub record: Option<anim_project::schema::actions::BakeRecord>,
}

impl From<RestoreMechanicKeysPayload> for Command {
    fn from(p: RestoreMechanicKeysPayload) -> Self {
        Command::RestoreMechanicKeys {
            scene_id: p.scene_id,
            instance: p.instance,
            previous: p.previous,
            record: p.record,
        }
    }
}

// ----------------------------------------------------------- timing (WP21)

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MoveKeysPayload {
    pub scene_id: SceneId,
    pub moves: Vec<crate::commands::timing::KeyMove>,
}

impl From<MoveKeysPayload> for Command {
    fn from(p: MoveKeysPayload) -> Self {
        Command::MoveKeys { scene_id: p.scene_id, moves: p.moves }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScaleKeysPayload {
    pub scene_id: SceneId,
    pub keys: Vec<crate::commands::timing::KeyRef>,
    pub anchor: anim_core::Rational,
    pub factor: anim_core::Rational,
}

impl From<ScaleKeysPayload> for Command {
    fn from(p: ScaleKeysPayload) -> Self {
        Command::ScaleKeys {
            scene_id: p.scene_id,
            keys: p.keys,
            anchor: p.anchor,
            factor: p.factor,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NudgeKeysPayload {
    pub scene_id: SceneId,
    pub keys: Vec<crate::commands::timing::KeyRef>,
    pub delta: anim_core::Rational,
}

impl From<NudgeKeysPayload> for Command {
    fn from(p: NudgeKeysPayload) -> Self {
        Command::NudgeKeys { scene_id: p.scene_id, keys: p.keys, delta: p.delta }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaceKeyPayload {
    pub scene_id: SceneId,
    pub node: NodeId,
    pub property: String,
    pub key: PropertyKey,
}

impl From<PlaceKeyPayload> for Command {
    fn from(p: PlaceKeyPayload) -> Self {
        Command::PlaceKey {
            scene_id: p.scene_id,
            node: p.node,
            property: p.property,
            key: p.key,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeleteSelectionPayload {
    pub scene_id: SceneId,
    pub keys: Vec<crate::commands::timing::KeyRef>,
}

impl From<DeleteSelectionPayload> for Command {
    fn from(p: DeleteSelectionPayload) -> Self {
        Command::DeleteSelection { scene_id: p.scene_id, keys: p.keys }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RestoreKeysPayload {
    pub scene_id: SceneId,
    pub keys: Vec<anim_project::schema::timing::ClipboardKey>,
}

impl From<RestoreKeysPayload> for Command {
    fn from(p: RestoreKeysPayload) -> Self {
        Command::RestoreKeys { scene_id: p.scene_id, keys: p.keys }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HoldRangePayload {
    pub scene_id: SceneId,
    pub node: NodeId,
    pub property: String,
    pub start: anim_core::Rational,
    pub end: anim_core::Rational,
}

impl From<HoldRangePayload> for Command {
    fn from(p: HoldRangePayload) -> Self {
        Command::HoldRange {
            scene_id: p.scene_id,
            node: p.node,
            property: p.property,
            start: p.start,
            end: p.end,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetKeyEasingsPayload {
    pub scene_id: SceneId,
    pub node: NodeId,
    pub property: String,
    pub easings: Vec<(anim_core::Rational, anim_project::property::Easing)>,
}

impl From<SetKeyEasingsPayload> for Command {
    fn from(p: SetKeyEasingsPayload) -> Self {
        Command::SetKeyEasings {
            scene_id: p.scene_id,
            node: p.node,
            property: p.property,
            easings: p.easings,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoveHoldsPayload {
    pub scene_id: SceneId,
    pub node: NodeId,
    pub property: String,
    pub start: anim_core::Rational,
    pub end: anim_core::Rational,
}

impl From<RemoveHoldsPayload> for Command {
    fn from(p: RemoveHoldsPayload) -> Self {
        Command::RemoveHolds {
            scene_id: p.scene_id,
            node: p.node,
            property: p.property,
            start: p.start,
            end: p.end,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReexposeRangePayload {
    pub scene_id: SceneId,
    pub group: anim_project::schema::timing::DrawableGroupId,
    pub map: Option<anim_project::schema::timing::ExposureMapData>,
}

impl From<ReexposeRangePayload> for Command {
    fn from(p: ReexposeRangePayload) -> Self {
        Command::ReexposeRange { scene_id: p.scene_id, group: p.group, map: p.map }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaceMarkerPayload {
    pub scene_id: SceneId,
    pub marker: anim_project::schema::timing::PhaseMarker,
}

impl From<PlaceMarkerPayload> for Command {
    fn from(p: PlaceMarkerPayload) -> Self {
        Command::PlaceMarker { scene_id: p.scene_id, marker: p.marker }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoveMarkerPayload {
    pub scene_id: SceneId,
    pub id: anim_project::schema::timing::MarkerId,
}

impl From<RemoveMarkerPayload> for Command {
    fn from(p: RemoveMarkerPayload) -> Self {
        Command::RemoveMarker { scene_id: p.scene_id, id: p.id }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EditAnnotationPayload {
    pub scene_id: SceneId,
    pub annotation: anim_project::schema::annotations::Annotation,
}

impl From<EditAnnotationPayload> for Command {
    fn from(p: EditAnnotationPayload) -> Self {
        Command::EditAnnotation { scene_id: p.scene_id, annotation: p.annotation }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoveAnnotationPayload {
    pub scene_id: SceneId,
    pub id: anim_project::schema::annotations::AnnotationId,
}

impl From<RemoveAnnotationPayload> for Command {
    fn from(p: RemoveAnnotationPayload) -> Self {
        Command::RemoveAnnotation { scene_id: p.scene_id, id: p.id }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetGhostPayload {
    pub scene_id: SceneId,
    pub ghost: anim_project::schema::timing::PoseGhostData,
}

impl From<SetGhostPayload> for Command {
    fn from(p: SetGhostPayload) -> Self {
        Command::SetGhost { scene_id: p.scene_id, ghost: p.ghost }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoveGhostPayload {
    pub scene_id: SceneId,
    pub id: anim_project::schema::timing::PoseGhostId,
}

impl From<RemoveGhostPayload> for Command {
    fn from(p: RemoveGhostPayload) -> Self {
        Command::RemoveGhost { scene_id: p.scene_id, id: p.id }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipboardPastePayload {
    pub scene_id: SceneId,
    pub payload: anim_project::schema::timing::ClipboardPayloadV1,
    pub offset: anim_core::Rational,
    pub policy: crate::commands::timing::PastePolicy,
}

impl From<ClipboardPastePayload> for Command {
    fn from(p: ClipboardPastePayload) -> Self {
        Command::ClipboardPaste {
            scene_id: p.scene_id,
            payload: p.payload,
            offset: p.offset,
            policy: p.policy,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemovePastedKeysPayload {
    pub scene_id: SceneId,
    pub placed: Vec<anim_project::schema::timing::ClipboardKey>,
    pub overwritten: Vec<anim_project::schema::timing::ClipboardKey>,
}

impl From<RemovePastedKeysPayload> for Command {
    fn from(p: RemovePastedKeysPayload) -> Self {
        Command::RemovePastedKeys {
            scene_id: p.scene_id,
            placed: p.placed,
            overwritten: p.overwritten,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetTimingPreferencesPayload {
    pub scene_id: SceneId,
    pub preferences: anim_project::schema::timing::TimingPreferences,
}

impl From<SetTimingPreferencesPayload> for Command {
    fn from(p: SetTimingPreferencesPayload) -> Self {
        Command::SetTimingPreferences { scene_id: p.scene_id, preferences: p.preferences }
    }
}
