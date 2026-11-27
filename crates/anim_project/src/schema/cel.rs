//! General per-art-node sprite cel tables and validation.

use crate::property::PROPERTY_CEL;
use crate::{
    AssetKind, AssetManifest, Easing, ProjectError, ProjectResult, PropertyValue, SceneData,
};
use anim_core::AssetId;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct CelTable {
    pub entries: BTreeMap<i64, CelEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CelEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub asset: AssetId,
    #[serde(default)]
    pub delta: CelLocalDelta,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CelLocalDelta {
    pub translation_x: f64,
    pub translation_y: f64,
    pub rotation: f64,
    pub scale_x: f64,
    pub scale_y: f64,
}

impl Default for CelLocalDelta {
    fn default() -> Self {
        Self {
            translation_x: 0.0,
            translation_y: 0.0,
            rotation: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
        }
    }
}

impl CelLocalDelta {
    pub fn is_identity(&self) -> bool {
        self.translation_x == 0.0
            && self.translation_y == 0.0
            && self.rotation == 0.0
            && self.scale_x == 1.0
            && self.scale_y == 1.0
    }
}

pub fn validate_cel_tables(scene: &SceneData, assets: &AssetManifest) -> ProjectResult<()> {
    for (node_id, table) in &scene.cel_tables {
        let node = scene.nodes.get(node_id).ok_or_else(|| {
            validation(format!("cel table node {node_id} is missing from the scene"))
        })?;
        let base_asset = node.asset.ok_or_else(|| {
            validation(format!("cel table node '{node_id}' has no base asset"))
        })?;
        if table.entries.is_empty() {
            return Err(validation(format!("cel table '{node_id}' is empty")));
        }
        let base = table.entries.get(&0).ok_or_else(|| {
            validation(format!("cel table '{node_id}' has no neutral index 0"))
        })?;
        if base.asset != base_asset || !base.delta.is_identity() {
            return Err(validation(format!(
                "cel table '{node_id}' index 0 must match the node asset with an identity delta"
            )));
        }
        if scene.characters.values().any(|binding| binding.skins.contains_key(node_id)) {
            return Err(validation(format!(
                "cel table node '{node_id}' uses skinned art, which is not supported"
            )));
        }

        let mut names = BTreeSet::new();
        for (index, entry) in &table.entries {
            if *index < 0 {
                return Err(validation(format!(
                    "cel table '{node_id}' has negative index {index}"
                )));
            }
            let asset = assets.get(&entry.asset).ok_or_else(|| {
                validation(format!("cel table '{node_id}' index {index} asset is missing"))
            })?;
            if asset.kind != AssetKind::Image {
                return Err(validation(format!(
                    "cel table '{node_id}' index {index} must reference an image asset"
                )));
            }
            if let Some(name) = &entry.name {
                if name.trim().is_empty() || !names.insert(name.clone()) {
                    return Err(validation(format!(
                        "cel table '{node_id}' has an empty or duplicate cel name"
                    )));
                }
            }
            let delta = &entry.delta;
            if !delta.translation_x.is_finite()
                || !delta.translation_y.is_finite()
                || !delta.rotation.is_finite()
                || !delta.scale_x.is_finite()
                || !delta.scale_y.is_finite()
                || delta.scale_x == 0.0
                || delta.scale_y == 0.0
            {
                return Err(validation(format!(
                    "cel table '{node_id}' index {index} has an invalid local delta"
                )));
            }
        }

        if let Some(track) = node.properties.get(PROPERTY_CEL) {
            track.validate()?;
            if let Some(default) = &track.default {
                validate_cel_index(default, node_id, table)?;
            } else if track.keys.is_empty() {
                return Err(validation(format!(
                    "cel table node '{node_id}' has an empty cel track without a default"
                )));
            }
            for key in &track.keys {
                validate_cel_index(&key.value, node_id, table)?;
                if key.easing != Easing::Step {
                    return Err(validation(format!(
                        "cel table node '{node_id}' requires Step easing for cel keys"
                    )));
                }
            }
        }
    }
    Ok(())
}

fn validate_cel_index(
    value: &PropertyValue,
    node_id: &anim_core::NodeId,
    table: &CelTable,
) -> ProjectResult<()> {
    let PropertyValue::Int(index) = value else {
        return Err(validation(format!(
            "cel table node '{node_id}' requires an integer cel value"
        )));
    };
    if !table.entries.contains_key(index) {
        return Err(validation(format!(
            "cel table node '{node_id}' selects missing index {index}"
        )));
    }
    Ok(())
}

fn validation(message: impl Into<String>) -> ProjectError {
    ProjectError::Validation(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AssetManifestEntry, NodeData, PropertyKey, PropertyTrack};
    use anim_core::NodeId;

    fn scene_with_table() -> (SceneData, NodeId) {
        let node_id = NodeId::from_u128(1);
        let mut scene = SceneData::new("cel");
        scene.nodes.insert(
            node_id,
            NodeData {
                name: "art".into(),
                parent: None,
                asset: Some(AssetId::from_u128(10)),
                properties: BTreeMap::new(),
            },
        );
        scene.cel_tables.insert(
            node_id,
            CelTable {
                entries: BTreeMap::from([
                    (
                        0,
                        CelEntry {
                            name: None,
                            asset: AssetId::from_u128(10),
                            delta: CelLocalDelta::default(),
                        },
                    ),
                    (
                        1,
                        CelEntry {
                            name: Some("fist".into()),
                            asset: AssetId::from_u128(11),
                            delta: CelLocalDelta::default(),
                        },
                    ),
                ]),
            },
        );
        (scene, node_id)
    }

    fn assets() -> AssetManifest {
        let mut assets = AssetManifest::new();
        for id in [10, 11] {
            assets
                .insert(
                    AssetManifestEntry::new(
                        AssetId::from_u128(id),
                        crate::ContentHash([id as u8; 32]),
                        4,
                        AssetKind::Image,
                        1,
                        Vec::new(),
                        format!("asset-{id}.png"),
                    )
                    .expect("entry"),
                )
                .expect("insert");
        }
        assets
    }

    #[test]
    fn empty_cel_tables_are_omitted_from_scene_json() {
        let scene = SceneData::new("legacy");
        let value = serde_json::to_value(&scene).expect("scene json");
        assert!(value.get("cel_tables").is_none());
    }

    #[test]
    fn valid_table_and_step_selection_pass() {
        let (mut scene, node) = scene_with_table();
        scene.nodes.get_mut(&node).expect("node").properties.insert(
            PROPERTY_CEL.into(),
            PropertyTrack {
                default: Some(PropertyValue::Int(0)),
                keys: vec![PropertyKey {
                    time: anim_core::Rational::new(1, 24).expect("time"),
                    value: PropertyValue::Int(1),
                    easing: Easing::Step,
                }],
            },
        );
        validate_cel_tables(&scene, &assets()).expect("valid table");
    }

    #[test]
    fn unsorted_cel_keys_are_rejected_before_evaluation() {
        let (mut scene, node) = scene_with_table();
        scene.nodes.get_mut(&node).expect("node").properties.insert(
            PROPERTY_CEL.into(),
            PropertyTrack {
                default: Some(PropertyValue::Int(0)),
                keys: vec![
                    PropertyKey {
                        time: anim_core::Rational::new(2, 24).expect("time"),
                        value: PropertyValue::Int(1),
                        easing: Easing::Step,
                    },
                    PropertyKey {
                        time: anim_core::Rational::new(1, 24).expect("time"),
                        value: PropertyValue::Int(0),
                        easing: Easing::Step,
                    },
                ],
            },
        );
        let error = validate_cel_tables(&scene, &assets()).expect_err("unsorted keys");
        assert!(error.to_string().contains("unsorted or duplicate"));
    }

    #[test]
    fn missing_zero_unknown_index_and_non_step_are_rejected() {
        let (mut scene, node) = scene_with_table();
        scene.cel_tables.get_mut(&node).expect("table").entries.remove(&0);
        assert!(validate_cel_tables(&scene, &assets()).is_err());

        let (mut scene, node) = scene_with_table();
        scene.nodes.get_mut(&node).expect("node").properties.insert(
            PROPERTY_CEL.into(),
            PropertyTrack { default: Some(PropertyValue::Int(9)), keys: Vec::new() },
        );
        assert!(validate_cel_tables(&scene, &assets()).is_err());

        let (mut scene, node) = scene_with_table();
        scene.nodes.get_mut(&node).expect("node").properties.insert(
            PROPERTY_CEL.into(),
            PropertyTrack {
                default: Some(PropertyValue::Int(0)),
                keys: vec![PropertyKey {
                    time: anim_core::Rational::new(1, 24).expect("time"),
                    value: PropertyValue::Int(1),
                    easing: Easing::Linear,
                }],
            },
        );
        assert!(validate_cel_tables(&scene, &assets()).is_err());
    }
}
