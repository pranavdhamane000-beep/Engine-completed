use anim_commands::{Command, CommandError};
use anim_core::{FramePos, NodeId, Rational, SceneId};
use anim_project::schema::character_variant::resolve_active_rigs;
use anim_project::schema::deformation::SkinDeformationV1;
use anim_project::schema::skin::SkinBindingV1;
use anim_project::{
    ProjectDocument, ProjectError, ProjectResult, PropertyKey, PropertyValue, SceneData,
};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RigChoice {
    pub rig_id: Uuid,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeightedArtChoice {
    pub art: NodeId,
    pub label: String,
    pub vertex_count: usize,
}

pub fn rig_choices(scene: &SceneData, owner: NodeId) -> ProjectResult<Vec<RigChoice>> {
    let default = scene
        .characters
        .get(&owner)
        .ok_or_else(|| validation(format!("character owner {owner} not found")))?;
    let mut choices =
        vec![RigChoice { rig_id: default.rig_id, label: rig_label(scene, default) }];
    if let Some(variants) = scene.character_variants.get(&owner) {
        for binding in variants.values() {
            choices.push(RigChoice {
                rig_id: binding.rig_id,
                label: rig_label(scene, binding),
            });
        }
    }
    choices.sort_by_key(|choice| choice.rig_id);
    Ok(choices)
}

pub fn weighted_art_choices(scene: &SceneData, owner: NodeId) -> Vec<WeightedArtChoice> {
    let mut skins = std::collections::BTreeMap::new();
    if let Some(default) = scene.characters.get(&owner) {
        for (art, skin) in &default.skins {
            skins.insert(*art, skin);
        }
    }
    if let Some(variants) = scene.character_variants.get(&owner) {
        for binding in variants.values() {
            for (art, skin) in &binding.skins {
                skins.entry(*art).or_insert(skin);
            }
        }
    }
    skins
        .into_iter()
        .map(|(art, skin)| WeightedArtChoice {
            art,
            label: scene
                .nodes
                .get(&art)
                .map(|node| node.name.clone())
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| art.to_string()),
            vertex_count: skin.vertices.len(),
        })
        .collect()
}

pub fn active_rig(
    scene: &SceneData,
    frame_rate: anim_core::FrameRate,
    owner: NodeId,
    frame: i64,
) -> ProjectResult<Uuid> {
    let position = FramePos::new(frame, Rational::zero())
        .map_err(|error| validation(error.to_string()))?;
    resolve_active_rigs(scene, frame_rate, position)?
        .remove(&owner)
        .ok_or_else(|| validation(format!("character owner {owner} not found")))
}

pub fn rig_key_command(
    document: &ProjectDocument,
    scene_id: SceneId,
    owner: NodeId,
    rig_id: Uuid,
    frame: i64,
) -> ProjectResult<Command> {
    let scene = document
        .scenes
        .get(&scene_id)
        .ok_or_else(|| validation(format!("scene {scene_id} not found")))?;
    if !scene.characters.contains_key(&owner) {
        return Err(validation(format!("character owner {owner} not found")));
    }
    let belongs = scene.characters[&owner].rig_id == rig_id
        || scene
            .character_variants
            .get(&owner)
            .is_some_and(|variants| variants.contains_key(&rig_id));
    if !belongs {
        return Err(validation(format!(
            "rig {rig_id} does not belong to character {owner}"
        )));
    }
    let position = FramePos::new(frame, Rational::zero())
        .map_err(|error| validation(error.to_string()))?;
    let time = document
        .frame_rate
        .time_of(position)
        .map_err(|error| validation(error.to_string()))?;
    Ok(Command::SetNodeProperty {
        scene_id,
        node_id: owner,
        property: anim_project::property::PROPERTY_CHARACTER_RIG.into(),
        key: PropertyKey {
            time,
            value: PropertyValue::Text(rig_id.to_string()),
            easing: anim_project::Easing::Step,
        },
    })
}

pub fn deformation_command(
    scene: &SceneData,
    scene_id: SceneId,
    art: NodeId,
    deformation: Option<SkinDeformationV1>,
) -> Result<Command, CommandError> {
    let Some(skin) = skin_for_art(scene, art) else {
        return Err(CommandError::Validation(format!(
            "weighted skin for art node {art} not found"
        )));
    };
    if let Some(deformation) = &deformation {
        deformation.validate(skin.vertices.len())?;
    }
    Ok(Command::SetSkinDeformation { scene_id, art, deformation })
}

fn skin_for_art(scene: &SceneData, art: NodeId) -> Option<&SkinBindingV1> {
    scene.characters.values().find_map(|binding| binding.skins.get(&art)).or_else(|| {
        scene.character_variants.values().find_map(|variants| {
            variants.values().find_map(|binding| binding.skins.get(&art))
        })
    })
}

fn rig_label(
    scene: &SceneData,
    binding: &anim_project::schema::character::CharacterBinding,
) -> String {
    let root = scene
        .nodes
        .get(&binding.root)
        .map(|node| node.name.as_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("rig");
    let short = binding.rig_id.simple().to_string();
    format!("{root} [{short}]")
}

fn validation(message: impl Into<String>) -> ProjectError {
    ProjectError::Validation(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_core::FrameRate;
    use anim_project::schema::character::{
        ArtBinding, BoneRest, CharacterBinding, CharacterBone, WireJointLimit,
        CHARACTER_SCHEMA_VERSION,
    };
    use anim_project::schema::deformation::{MorphTargetV1, SKIN_DEFORMATION_VERSION};
    use anim_project::schema::skin::{SkinBindingV1, SkinVertex, WireMatrix3};
    use anim_project::{Easing, NodeData, PropertyTrack, SceneData};
    use std::collections::BTreeMap;

    fn scene() -> (SceneData, NodeId, NodeId, NodeId, Uuid, Uuid) {
        let owner = NodeId::from_u128(10);
        let root_a = NodeId::from_u128(11);
        let root_b = NodeId::from_u128(12);
        let art = NodeId::from_u128(13);
        let rig_a = Uuid::from_u128(0xA1);
        let rig_b = Uuid::from_u128(0xB2);
        let node = |parent: Option<NodeId>| NodeData {
            name: String::new(),
            parent,
            asset: None,
            properties: BTreeMap::new(),
        };
        let mut scene = SceneData::new("character panel");
        scene.nodes.insert(owner, node(None));
        scene.nodes.insert(root_a, node(Some(owner)));
        scene.nodes.insert(root_b, node(Some(owner)));
        scene.nodes.insert(art, node(Some(root_a)));
        let binding = |root, rig| CharacterBinding {
            version: CHARACTER_SCHEMA_VERSION,
            rig_id: rig,
            root,
            bones: BTreeMap::from([(
                root,
                CharacterBone {
                    parent: None,
                    rest: BoneRest { x: 0.0, y: 0.0, rotation: 0.0, depth: 0.0 },
                    length: 0.0,
                    limit: WireJointLimit::Fixed,
                    deform: false,
                },
            )]),
            sockets: BTreeMap::new(),
            bindings: BTreeMap::from([(art, ArtBinding { bone: root })]),
            skins: BTreeMap::new(),
            chains: BTreeMap::new(),
            targets: BTreeMap::new(),
            contacts: BTreeMap::new(),
            pelvis_correction_limit_world: 0.0,
            mechanic: None,
            face: None,
        };
        scene.characters.insert(owner, binding(root_a, rig_a));
        scene
            .character_variants
            .insert(owner, BTreeMap::from([(rig_b, binding(root_b, rig_b))]));
        (scene, owner, root_a, art, rig_a, rig_b)
    }

    #[test]
    fn rig_key_is_exact_step_text_and_unknown_rigs_fail() {
        let (mut scene, owner, _root, _art, rig_a, rig_b) = scene();
        let scene_id = SceneId::from_u128(1);
        let mut document = ProjectDocument::with_id(
            anim_core::ProjectId::from_u128(1),
            FrameRate::new(24, 1).unwrap(),
        );
        document.scenes.insert(scene_id, std::mem::take(&mut scene));
        let command = rig_key_command(&document, scene_id, owner, rig_b, 7).unwrap();
        let Command::SetNodeProperty { key, property, .. } = command else {
            panic!("expected rig property command");
        };
        assert_eq!(property, anim_project::property::PROPERTY_CHARACTER_RIG);
        assert_eq!(key.time, Rational::new(7, 24).unwrap());
        assert_eq!(key.easing, Easing::Step);
        assert_eq!(key.value, PropertyValue::Text(rig_b.to_string()));
        assert!(rig_key_command(&document, scene_id, owner, rig_a, 7).is_ok());
        assert!(rig_key_command(&document, scene_id, owner, Uuid::from_u128(9), 7).is_err());
    }

    #[test]
    fn deformation_command_checks_vertex_count_and_allows_clear() {
        let (mut scene, _owner, _root, art, _rig_a, _rig_b) = scene();
        let skin = SkinBindingV1 {
            version: 1,
            rest_owner: WireMatrix3 {
                m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            },
            rest_art: WireMatrix3 {
                m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            },
            bones: vec![],
            vertices: vec![SkinVertex {
                bind: [0.0, 0.0],
                uv: [0.0, 0.0],
                influences: vec![],
            }],
            triangles: vec![],
        };
        scene.characters.get_mut(&NodeId::from_u128(10)).unwrap().skins.insert(art, skin);
        let scene_id = SceneId::from_u128(2);
        let mut document = ProjectDocument::with_id(
            anim_core::ProjectId::from_u128(2),
            FrameRate::new(24, 1).unwrap(),
        );
        document.scenes.insert(scene_id, scene);
        let deformation = SkinDeformationV1 {
            version: SKIN_DEFORMATION_VERSION,
            morphs: vec![MorphTargetV1 {
                name: "bend".into(),
                weight: PropertyTrack::new(Some(PropertyValue::Float(0.5))),
                deltas: vec![[0.25, 0.0]],
            }],
            ffd_lattices: vec![],
        };
        assert!(matches!(
            deformation_command(&document.scenes[&scene_id], scene_id, art, Some(deformation.clone())).unwrap(),
            Command::SetSkinDeformation { deformation: Some(value), .. } if value == deformation
        ));
        let mut invalid = deformation;
        invalid.morphs[0].deltas.clear();
        assert!(deformation_command(
            &document.scenes[&scene_id],
            scene_id,
            art,
            Some(invalid)
        )
        .is_err());
        assert!(matches!(
            deformation_command(&document.scenes[&scene_id], scene_id, art, None).unwrap(),
            Command::SetSkinDeformation { deformation: None, .. }
        ));
    }

    #[test]
    fn choices_are_deterministic_and_include_variant_skins() {
        let (mut scene, owner, _root, art, _rig_a, _rig_b) = scene();
        let skin = SkinBindingV1 {
            version: 1,
            rest_owner: WireMatrix3 {
                m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            },
            rest_art: WireMatrix3 {
                m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            },
            bones: vec![],
            vertices: vec![],
            triangles: vec![],
        };
        scene
            .character_variants
            .get_mut(&owner)
            .unwrap()
            .values_mut()
            .next()
            .unwrap()
            .skins
            .insert(art, skin);
        assert_eq!(rig_choices(&scene, owner).unwrap().len(), 2);
        let weighted = weighted_art_choices(&scene, owner);
        assert_eq!(weighted.len(), 1);
        assert_eq!(weighted[0].art, art);
        assert_eq!(weighted[0].vertex_count, 0);
    }
}
