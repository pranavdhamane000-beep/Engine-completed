//! Payload handlers and schema dispatch (spec 12.3, 12.2, 12.5).
//!
//! The registry is the validation/dispatch FRONT DOOR for external
//! automation: JSON payloads with versioned schemas arrive here, are
//! shape-checked against the dispatched type, and are converted into typed
//! Commands. UI/headless callers may hand-construct envelopes; automation
//! goes through the registry. No privileged mutation route exists
//! (spec 12.10) — everything ends at the same CommandEnvelope → processor.

use crate::command::Command;
use crate::envelope::{CommandEnvelope, COMMAND_SCHEMA_VERSION};
use crate::{CommandError, CommandResult};
use serde_json::{Map as JsonMap, Value};
use uuid::Uuid;

/// Build one typed Command from a versionless payload VALUE (the object's
/// `"type"` tag selects the handler). Schema version is a whole-envelope
/// concern; this validates the single command's dispatch shape.
pub fn command_from_value(value: &Value) -> CommandResult<Command> {
    let obj = value
        .as_object()
        .ok_or_else(|| CommandError::UnknownCommand("payload is not an object".into()))?;
    let tag = obj
        .get("type")
        .and_then(|v| v.as_str())
        .ok_or_else(|| CommandError::UnknownCommand("missing type tag".into()))?;

    // Schema dispatch table: tag → payload handler.
    let payload = Value::Object(strip_tag(obj));
    let command = match tag {
        "upsert_asset" => {
            serde_json::from_value::<crate::models::UpsertAssetPayload>(payload)
                .map(Command::from)
        }
        "replace_asset" => {
            serde_json::from_value::<crate::models::ReplaceAssetPayload>(payload)
                .map(Command::from)
        }
        "remove_asset" => {
            serde_json::from_value::<crate::models::RemoveAssetPayload>(payload)
                .map(Command::from)
        }
        "upsert_scene" => {
            serde_json::from_value::<crate::models::UpsertScenePayload>(payload)
                .map(Command::from)
        }
        "rename_scene" => {
            serde_json::from_value::<crate::models::RenameScenePayload>(payload)
                .map(Command::from)
        }
        "remove_scene" => {
            serde_json::from_value::<crate::models::RemoveScenePayload>(payload)
                .map(Command::from)
        }
        "upsert_node" => {
            serde_json::from_value::<crate::models::UpsertNodePayload>(payload)
                .map(Command::from)
        }
        "remove_node" => {
            serde_json::from_value::<crate::models::RemoveNodePayload>(payload)
                .map(Command::from)
        }
        "set_node_property" => {
            serde_json::from_value::<crate::models::SetNodePropertyPayload>(payload)
                .map(Command::from)
        }
        "remove_node_property_key" => {
            serde_json::from_value::<crate::models::RemoveNodePropertyKeyPayload>(payload)
                .map(Command::from)
        }
        "set_camera" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Payload {
                scene_id: anim_core::SceneId,
                node_id: anim_core::NodeId,
                camera: Option<anim_project::schema::camera::AuthoredCamera>,
            }
            serde_json::from_value::<Payload>(payload).map(|p| Command::SetCamera {
                scene_id: p.scene_id,
                node_id: p.node_id,
                camera: p.camera,
            })
        }
        "set_shot_board" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Payload {
                scene_id: anim_core::SceneId,
                board: anim_project::schema::camera::ShotBoardV1,
            }
            serde_json::from_value::<Payload>(payload)
                .map(|p| Command::SetShotBoard { scene_id: p.scene_id, board: p.board })
        }
        "set_character_binding" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Payload {
                scene_id: anim_core::SceneId,
                owner: anim_core::NodeId,
                binding: Option<anim_project::schema::character::CharacterBinding>,
            }
            serde_json::from_value::<Payload>(payload).map(|p| {
                Command::SetCharacterBinding {
                    scene_id: p.scene_id,
                    owner: p.owner,
                    binding: p.binding,
                }
            })
        }
        "set_character_face_binding" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Payload {
                scene_id: anim_core::SceneId,
                owner: anim_core::NodeId,
                rig_id: Uuid,
                binding: Option<anim_project::schema::face_data::CharacterFaceBindingV1>,
            }
            serde_json::from_value::<Payload>(payload).map(|p| {
                Command::SetCharacterFaceBinding {
                    scene_id: p.scene_id,
                    owner: p.owner,
                    rig_id: p.rig_id,
                    binding: p.binding,
                }
            })
        }
        "set_skin_deformation" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Payload {
                scene_id: anim_core::SceneId,
                art: anim_core::NodeId,
                deformation: Option<anim_project::schema::deformation::SkinDeformationV1>,
            }
            serde_json::from_value::<Payload>(payload).map(|p| {
                Command::SetSkinDeformation {
                    scene_id: p.scene_id,
                    art: p.art,
                    deformation: p.deformation,
                }
            })
        }
        "set_bone_control" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Payload {
                scene_id: anim_core::SceneId,
                owner: anim_core::NodeId,
                bone: anim_core::NodeId,
                property: String,
                key: anim_project::PropertyKey,
            }
            serde_json::from_value::<Payload>(payload).map(|p| Command::SetBoneControl {
                scene_id: p.scene_id,
                owner: p.owner,
                bone: p.bone,
                property: p.property,
                key: p.key,
            })
        }
        "set_ik_target" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Payload {
                scene_id: anim_core::SceneId,
                owner: anim_core::NodeId,
                chain: Uuid,
                key: anim_project::schema::character::IkTargetKey,
            }
            serde_json::from_value::<Payload>(payload).map(|p| Command::SetIkTarget {
                scene_id: p.scene_id,
                owner: p.owner,
                chain: p.chain,
                key: p.key,
            })
        }
        "remove_ik_target" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Payload {
                scene_id: anim_core::SceneId,
                owner: anim_core::NodeId,
                chain: Uuid,
                at: anim_core::FramePos,
            }
            serde_json::from_value::<Payload>(payload).map(|p| Command::RemoveIkTarget {
                scene_id: p.scene_id,
                owner: p.owner,
                chain: p.chain,
                at: p.at,
            })
        }
        "set_ik_fk_blend" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Payload {
                scene_id: anim_core::SceneId,
                owner: anim_core::NodeId,
                chain: Uuid,
                blend: f64,
            }
            serde_json::from_value::<Payload>(payload).map(|p| Command::SetIkFkBlend {
                scene_id: p.scene_id,
                owner: p.owner,
                chain: p.chain,
                blend: p.blend,
            })
        }
        "set_contact_lock" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Payload {
                scene_id: anim_core::SceneId,
                owner: anim_core::NodeId,
                effector: anim_core::NodeId,
                lock: Option<crate::commands::character::ContactLockSpec>,
            }
            serde_json::from_value::<Payload>(payload).map(|p| Command::SetContactLock {
                scene_id: p.scene_id,
                owner: p.owner,
                effector: p.effector,
                lock: p.lock,
            })
        }
        "set_root_transform" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Payload {
                scene_id: anim_core::SceneId,
                owner: anim_core::NodeId,
                position: [f64; 2],
                rotation: f64,
                depth: f64,
            }
            serde_json::from_value::<Payload>(payload).map(|p| Command::SetRootTransform {
                scene_id: p.scene_id,
                owner: p.owner,
                position: p.position,
                rotation: p.rotation,
                depth: p.depth,
            })
        }
        "add_socket" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Payload {
                scene_id: anim_core::SceneId,
                owner: anim_core::NodeId,
                socket_id: Uuid,
                socket: anim_project::schema::character::SocketSpec,
            }
            serde_json::from_value::<Payload>(payload).map(|p| Command::AddSocket {
                scene_id: p.scene_id,
                owner: p.owner,
                socket_id: p.socket_id,
                socket: p.socket,
            })
        }
        "remove_socket" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Payload {
                scene_id: anim_core::SceneId,
                owner: anim_core::NodeId,
                socket_id: Uuid,
            }
            serde_json::from_value::<Payload>(payload).map(|p| Command::RemoveSocket {
                scene_id: p.scene_id,
                owner: p.owner,
                socket_id: p.socket_id,
            })
        }
        // ------------------------------------------------- combat (WP23 task 10)
        "set_combat_data" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Payload {
                scene_id: anim_core::SceneId,
                data: anim_project::schema::combat::CombatData,
            }
            serde_json::from_value::<Payload>(payload)
                .map(|p| Command::SetCombatData { scene_id: p.scene_id, data: p.data })
        }
        "set_combat_rig_bindings" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Payload {
                scene_id: anim_core::SceneId,
                participant: Uuid,
                bindings: std::collections::BTreeMap<
                    Uuid,
                    anim_project::schema::combat::CombatRigBindingV1,
                >,
            }
            serde_json::from_value::<Payload>(payload).map(|p| {
                Command::SetCombatRigBindings {
                    scene_id: p.scene_id,
                    participant: p.participant,
                    bindings: p.bindings,
                }
            })
        }
        "set_combat_sequence" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Payload {
                scene_id: anim_core::SceneId,
                sequence_id: Uuid,
                sequence: anim_project::schema::combat::WireCombatSequence,
            }
            serde_json::from_value::<Payload>(payload).map(|p| Command::SetCombatSequence {
                scene_id: p.scene_id,
                sequence_id: p.sequence_id,
                sequence: p.sequence,
            })
        }
        "remove_combat_sequence" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Payload {
                scene_id: anim_core::SceneId,
                sequence_id: Uuid,
            }
            serde_json::from_value::<Payload>(payload).map(|p| {
                Command::RemoveCombatSequence {
                    scene_id: p.scene_id,
                    sequence_id: p.sequence_id,
                }
            })
        }
        "upsert_weapon" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Payload {
                scene_id: anim_core::SceneId,
                weapon: anim_project::schema::combat::WireWeapon,
            }
            serde_json::from_value::<Payload>(payload)
                .map(|p| Command::UpsertWeapon { scene_id: p.scene_id, weapon: p.weapon })
        }
        "remove_weapon" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Payload {
                scene_id: anim_core::SceneId,
                weapon_id: Uuid,
            }
            serde_json::from_value::<Payload>(payload).map(|p| Command::RemoveWeapon {
                scene_id: p.scene_id,
                weapon_id: p.weapon_id,
            })
        }
        "upsert_grip" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Payload {
                scene_id: anim_core::SceneId,
                grip: anim_project::schema::combat::WireGripDefinition,
            }
            serde_json::from_value::<Payload>(payload)
                .map(|p| Command::UpsertGrip { scene_id: p.scene_id, grip: p.grip })
        }
        "remove_grip" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Payload {
                scene_id: anim_core::SceneId,
                grip_id: Uuid,
            }
            serde_json::from_value::<Payload>(payload)
                .map(|p| Command::RemoveGrip { scene_id: p.scene_id, grip_id: p.grip_id })
        }
        "upsert_weapon_track" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Payload {
                scene_id: anim_core::SceneId,
                track: anim_project::schema::combat::WireWeaponTrack,
            }
            serde_json::from_value::<Payload>(payload).map(|p| Command::UpsertWeaponTrack {
                scene_id: p.scene_id,
                track: p.track,
            })
        }
        "remove_weapon_track" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Payload {
                scene_id: anim_core::SceneId,
                weapon_id: Uuid,
            }
            serde_json::from_value::<Payload>(payload).map(|p| Command::RemoveWeaponTrack {
                scene_id: p.scene_id,
                weapon_id: p.weapon_id,
            })
        }
        "upsert_correction_proposal" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Payload {
                scene_id: anim_core::SceneId,
                proposal: anim_project::schema::combat::WireRootCorrectionProposal,
            }
            serde_json::from_value::<Payload>(payload).map(|p| {
                Command::UpsertCorrectionProposal {
                    scene_id: p.scene_id,
                    proposal: p.proposal,
                }
            })
        }
        "remove_correction_proposal" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Payload {
                scene_id: anim_core::SceneId,
                proposal_id: Uuid,
            }
            serde_json::from_value::<Payload>(payload).map(|p| {
                Command::RemoveCorrectionProposal {
                    scene_id: p.scene_id,
                    proposal_id: p.proposal_id,
                }
            })
        }
        "set_frame_rate" => {
            serde_json::from_value::<crate::models::SetFrameRatePayload>(payload)
                .map(Command::from)
        }
        // ---------------------------------------------- face (WP19)
        "add_face_key" => {
            serde_json::from_value::<crate::models::AddFaceKeyPayload>(payload)
                .map(Command::from)
        }
        "remove_face_keys" => {
            serde_json::from_value::<crate::models::RemoveFaceKeysPayload>(payload)
                .map(Command::from)
        }
        "apply_expression" => {
            serde_json::from_value::<crate::models::ApplyExpressionPayload>(payload)
                .map(Command::from)
        }
        "set_acting_lane" => {
            serde_json::from_value::<crate::models::SetActingLanePayload>(payload)
                .map(Command::from)
        }
        "remove_acting_lane" => {
            serde_json::from_value::<crate::models::RemoveActingLanePayload>(payload)
                .map(Command::from)
        }
        "add_blink" => serde_json::from_value::<crate::models::AddBlinkPayload>(payload)
            .map(Command::from),
        "remove_blink" => {
            serde_json::from_value::<crate::models::RemoveBlinkPayload>(payload)
                .map(Command::from)
        }
        "regenerate_blinks" => {
            serde_json::from_value::<crate::models::RegenerateBlinksPayload>(payload)
                .map(Command::from)
        }
        "add_gaze_fixation" => {
            serde_json::from_value::<crate::models::AddGazeFixationPayload>(payload)
                .map(Command::from)
        }
        "remove_gaze_fixation" => {
            serde_json::from_value::<crate::models::RemoveGazeFixationPayload>(payload)
                .map(Command::from)
        }
        "add_viseme_cue" => {
            serde_json::from_value::<crate::models::AddVisemeCuePayload>(payload)
                .map(Command::from)
        }
        "remove_viseme_cue" => {
            serde_json::from_value::<crate::models::RemoveVisemeCuePayload>(payload)
                .map(Command::from)
        }
        "replace_viseme_cues" => {
            serde_json::from_value::<crate::models::ReplaceVisemeCuesPayload>(payload)
                .map(Command::from)
        }
        "attach_dialogue" => {
            serde_json::from_value::<crate::models::AttachDialoguePayload>(payload)
                .map(Command::from)
        }
        "add_face_cel_override" => {
            serde_json::from_value::<crate::models::AddFaceCelOverridePayload>(payload)
                .map(Command::from)
        }
        "remove_face_cel_override" => {
            serde_json::from_value::<crate::models::RemoveFaceCelOverridePayload>(payload)
                .map(Command::from)
        }
        "set_face_parts" => {
            serde_json::from_value::<crate::models::SetFacePartsPayload>(payload)
                .map(Command::from)
        }
        "set_face_amplitude" => {
            serde_json::from_value::<crate::models::SetFaceAmplitudePayload>(payload)
                .map(Command::from)
        }
        // ---------------------------------------------- vfx (WP14)
        "attach_secondary_chain" => {
            serde_json::from_value::<crate::models::AttachSecondaryChainPayload>(payload)
                .map(Command::from)
        }
        "detach_secondary_chain" => {
            serde_json::from_value::<crate::models::DetachSecondaryChainPayload>(payload)
                .map(Command::from)
        }
        "set_chain_params" => {
            serde_json::from_value::<crate::models::SetChainParamsPayload>(payload)
                .map(Command::from)
        }
        "set_chain_collider_filter" => {
            serde_json::from_value::<crate::models::SetChainColliderFilterPayload>(payload)
                .map(Command::from)
        }
        "register_collider" => {
            serde_json::from_value::<crate::models::RegisterColliderPayload>(payload)
                .map(Command::from)
        }
        "remove_collider" => {
            serde_json::from_value::<crate::models::RemoveColliderPayload>(payload)
                .map(Command::from)
        }
        "set_follow_driver" => {
            serde_json::from_value::<crate::models::SetFollowDriverPayload>(payload)
                .map(Command::from)
        }
        "remove_follow_driver" => {
            serde_json::from_value::<crate::models::RemoveFollowDriverPayload>(payload)
                .map(Command::from)
        }
        "attach_emitter" => {
            serde_json::from_value::<crate::models::AttachEmitterPayload>(payload)
                .map(Command::from)
        }
        "remove_emitter" => {
            serde_json::from_value::<crate::models::RemoveEmitterPayload>(payload)
                .map(Command::from)
        }
        "set_emitter_preset" => {
            serde_json::from_value::<crate::models::SetEmitterPresetPayload>(payload)
                .map(Command::from)
        }
        "queue_vfx" => serde_json::from_value::<crate::models::QueueVfxPayload>(payload)
            .map(Command::from),
        "remove_vfx" => serde_json::from_value::<crate::models::RemoveVfxPayload>(payload)
            .map(Command::from),
        "set_vfx_intensity_curve" => {
            serde_json::from_value::<crate::models::SetVfxIntensityCurvePayload>(payload)
                .map(Command::from)
        }
        "push_post_effect" => {
            serde_json::from_value::<crate::models::PushPostEffectPayload>(payload)
                .map(Command::from)
        }
        "remove_post_effect" => {
            serde_json::from_value::<crate::models::RemovePostEffectPayload>(payload)
                .map(Command::from)
        }
        "replace_post_effect" => {
            serde_json::from_value::<crate::models::ReplacePostEffectPayload>(payload)
                .map(Command::from)
        }
        "register_cinematic_effect" => {
            serde_json::from_value::<crate::models::RegisterCinematicEffectPayload>(payload)
                .map(Command::from)
        }
        "remove_cinematic_effect" => {
            serde_json::from_value::<crate::models::RemoveCinematicEffectPayload>(payload)
                .map(Command::from)
        }
        "clear_vfx_at" => {
            serde_json::from_value::<crate::models::ClearVfxAtPayload>(payload)
                .map(Command::from)
        }
        // ---------------------------------------------- actions (WP20)
        "apply_mechanic" => {
            serde_json::from_value::<crate::models::ApplyMechanicPayload>(payload)
                .map(Command::from)
        }
        "update_mechanic_params" => {
            serde_json::from_value::<crate::models::UpdateMechanicParamsPayload>(payload)
                .map(Command::from)
        }
        "reapply_mechanic" => {
            serde_json::from_value::<crate::models::ReapplyMechanicPayload>(payload)
                .map(Command::from)
        }
        "set_mechanic_enabled" => {
            serde_json::from_value::<crate::models::SetMechanicEnabledPayload>(payload)
                .map(Command::from)
        }
        "detach_mechanic" => {
            serde_json::from_value::<crate::models::DetachMechanicPayload>(payload)
                .map(Command::from)
        }
        "delete_mechanic" => {
            serde_json::from_value::<crate::models::DeleteMechanicPayload>(payload)
                .map(Command::from)
        }
        "toggle_correction" => {
            serde_json::from_value::<crate::models::ToggleCorrectionPayload>(payload)
                .map(Command::from)
        }
        "reparent_mechanic_anchor" => {
            serde_json::from_value::<crate::models::ReparentMechanicAnchorPayload>(payload)
                .map(Command::from)
        }
        "resolve_merge_conflict" => {
            serde_json::from_value::<crate::models::ResolveMergeConflictPayload>(payload)
                .map(Command::from)
        }
        "restore_mechanic" => {
            serde_json::from_value::<crate::models::RestoreMechanicPayload>(payload)
                .map(Command::from)
        }
        "restore_mechanic_keys" => {
            serde_json::from_value::<crate::models::RestoreMechanicKeysPayload>(payload)
                .map(Command::from)
        }
        // ---------------------------------------------- timing (WP21)
        "move_keys" => serde_json::from_value::<crate::models::MoveKeysPayload>(payload)
            .map(Command::from),
        "scale_keys" => serde_json::from_value::<crate::models::ScaleKeysPayload>(payload)
            .map(Command::from),
        "nudge_keys" => serde_json::from_value::<crate::models::NudgeKeysPayload>(payload)
            .map(Command::from),
        "place_key" => serde_json::from_value::<crate::models::PlaceKeyPayload>(payload)
            .map(Command::from),
        "delete_selection" => {
            serde_json::from_value::<crate::models::DeleteSelectionPayload>(payload)
                .map(Command::from)
        }
        "restore_keys" => {
            serde_json::from_value::<crate::models::RestoreKeysPayload>(payload)
                .map(Command::from)
        }
        "hold_range" => serde_json::from_value::<crate::models::HoldRangePayload>(payload)
            .map(Command::from),
        "set_key_easings" => {
            serde_json::from_value::<crate::models::SetKeyEasingsPayload>(payload)
                .map(Command::from)
        }
        "remove_holds" => {
            serde_json::from_value::<crate::models::RemoveHoldsPayload>(payload)
                .map(Command::from)
        }
        "reexpose_range" => {
            serde_json::from_value::<crate::models::ReexposeRangePayload>(payload)
                .map(Command::from)
        }
        "place_marker" => {
            serde_json::from_value::<crate::models::PlaceMarkerPayload>(payload)
                .map(Command::from)
        }
        "remove_marker" => {
            serde_json::from_value::<crate::models::RemoveMarkerPayload>(payload)
                .map(Command::from)
        }
        "edit_annotation" => {
            serde_json::from_value::<crate::models::EditAnnotationPayload>(payload)
                .map(Command::from)
        }
        "remove_annotation" => {
            serde_json::from_value::<crate::models::RemoveAnnotationPayload>(payload)
                .map(Command::from)
        }
        "set_ghost" => serde_json::from_value::<crate::models::SetGhostPayload>(payload)
            .map(Command::from),
        "remove_ghost" => {
            serde_json::from_value::<crate::models::RemoveGhostPayload>(payload)
                .map(Command::from)
        }
        "clipboard_paste" => {
            serde_json::from_value::<crate::models::ClipboardPastePayload>(payload)
                .map(Command::from)
        }
        "remove_pasted_keys" => {
            serde_json::from_value::<crate::models::RemovePastedKeysPayload>(payload)
                .map(Command::from)
        }
        "set_timing_preferences" => {
            serde_json::from_value::<crate::models::SetTimingPreferencesPayload>(payload)
                .map(Command::from)
        }
        other => return Err(CommandError::UnknownCommand(other.to_string())),
    };
    command.map_err(|e| {
        CommandError::Validation(format!("command '{tag}' payload rejected: {e}"))
    })
}

fn strip_tag(obj: &JsonMap<String, Value>) -> JsonMap<String, Value> {
    obj.iter()
        .filter(|(k, _)| k.as_str() != "type")
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// Whole-envelope dispatch from external JSON (the automation route):
/// schema version checked FIRST, commands dispatched per-payload.
pub fn envelope_from_json(json: &Value) -> CommandResult<CommandEnvelope> {
    let schema_version =
        json.get("schema_version").and_then(|v| v.as_u64()).ok_or_else(|| {
            CommandError::Validation("envelope missing schema_version".into())
        })? as u32;
    if schema_version != COMMAND_SCHEMA_VERSION {
        return Err(CommandError::UnsupportedSchema {
            found: schema_version,
            supported: COMMAND_SCHEMA_VERSION,
        });
    }
    let envelope: CommandEnvelope = serde_json::from_value(json.clone())
        .map_err(|e| CommandError::Validation(format!("envelope payload rejected: {e}")))?;
    // The typed enum reserialization already validated tags; command
    // contents are validated at apply time (same path as UI callers).
    Ok(envelope)
}
