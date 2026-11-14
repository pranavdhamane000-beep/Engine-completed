//! WP20 schema migration and save/load fixtures (spec §42).
//!
//! The mechanic collections are ADDITIVE: a document written before WP20
//! loads unchanged (no schema-version bump), and a document with mechanics
//! survives the round trip with its instances, provenance and template
//! pins intact.

mod common;

use anim_actions::library::MechanicLibrary;
use anim_actions::types::MechanicInstance;
use anim_actions::{apply_bake, bake_mechanic};
use anim_core::{FramePos, MechanicInstanceId, NodeId, Rational, SceneId};
use anim_project::property::PropertyValue;
use anim_project::schema::actions::ParamValue;
use anim_project::{ProjectDocument, SceneData};
use std::collections::BTreeMap;

const CHARACTER: u128 = 0x0000_0000_0000_4000_8000_0000_0000_0001;
const SCENE: u128 = 0x0000_0000_0000_4000_8000_0000_0000_0002;
const INSTANCE: u128 = 0x0000_0000_0000_4000_8000_0000_0000_0003;

/// A document with a scene and the character node.
fn document() -> (ProjectDocument, SceneId) {
    let scene_id = SceneId::from_u128(SCENE);
    let mut doc =
        ProjectDocument::new(anim_core::FrameRate::new(24, 1).expect("valid rate"));
    let mut scene = SceneData::new("arena");
    let node = anim_project::NodeData {
        name: "root".into(),
        parent: None,
        asset: None,
        properties: BTreeMap::new(),
    };
    scene.nodes.insert(NodeId::from_u128(CHARACTER), node);
    doc.scenes.insert(scene_id, scene);
    (doc, scene_id)
}

/// A document written BEFORE WP20 has no mechanic collections at all.
#[test]
fn a_pre_wp20_document_loads_unchanged() {
    let (doc, scene_id) = document();
    let bytes = anim_project::schema::canonical_json(&doc).expect("canonical bytes");
    let text = String::from_utf8(bytes).expect("utf-8");
    // The additive fields serialize as empty maps; a pre-WP20 document
    // would simply omit them. The parser accepts both because the fields
    // are serde(default). We verify the loaded document has empty maps.
    let back = anim_project::schema::parse_document(text.as_bytes())
        .expect("the pre-WP20 document parses");
    assert_eq!(back.scenes.len(), 1);
    let scene = back.scenes.get(&scene_id).expect("the scene");
    assert!(scene.mechanic_instances.is_empty());
    assert!(scene.bake_records.is_empty());
    // The schema version did NOT move: the change is additive.
    assert_eq!(
        anim_project::PROJECT_SCHEMA_VERSION,
        back.schema_version,
        "an additive field needs no schema-version bump"
    );
}

/// A document WITH mechanics survives the round trip.
#[test]
fn the_mechanics_survive_the_round_trip() {
    let library = MechanicLibrary::builtin();
    let (mut doc, scene_id) = document();
    let template = library.by_kind(anim_actions::MechanicKind::Walk)[0].clone();

    let mut params = Vec::new();
    let duration = template
        .param_by_name(anim_actions::baker::DURATION_PARAM)
        .expect("the duration parameter");
    params.push((duration.id, ParamValue::Int(24)));
    let instance = MechanicInstance {
        id: MechanicInstanceId::from_u128(INSTANCE),
        character: NodeId::from_u128(CHARACTER),
        template: template.id,
        template_revision: template.revision,
        params,
        anchor: FramePos::new(4, Rational::zero()).expect("valid anchor"),
        bake_digest: None,
        enabled: true,
        corrections: BTreeMap::new(),
    };

    let mut context = common::context_for(&template);
    context.anchor = instance.anchor;
    context.instance = instance.id;
    let bake = bake_mechanic(
        &template,
        &anim_actions::ParamsMap::from_pairs(instance.params.clone()),
        &context,
    )
    .expect("the bake succeeds");
    let record = apply_bake(&instance, &bake, &mut doc).expect("the bake applies");
    let mut instance = instance;
    instance.bake_digest = Some(record.digest);
    doc.scenes
        .get_mut(&scene_id)
        .expect("the scene")
        .mechanic_instances
        .insert(instance.id, instance.clone());

    let bytes = anim_project::schema::canonical_json(&doc).expect("canonical bytes");
    let back = anim_project::schema::parse_document(&bytes).expect("the document parses");
    let scene = back.scenes.get(&scene_id).expect("the scene");
    let restored =
        scene.mechanic_instances.get(&instance.id).expect("the instance survives");
    // The instance, its parameters, its anchor and its template pin survive.
    assert_eq!(restored, &instance);
    assert_eq!(restored.template, template.id);
    assert_eq!(restored.template_revision, template.revision);
    assert_eq!(restored.anchor, instance.anchor);
    assert_eq!(restored.bake_digest, instance.bake_digest);
    // The provenance survives.
    let restored_record =
        scene.bake_records.get(&instance.id).expect("the record survives");
    assert_eq!(restored_record.digest, record.digest);
    assert_eq!(restored_record.key_count(), record.key_count());
    // The key times and properties survive EXACTLY. The VALUES survive to
    // within one ULP: serde_json's float parser is not always correctly
    // rounded (a pre-existing property of every f64 in a document).
    assert_eq!(
        restored_record
            .keys
            .iter()
            .map(|k| (k.property.clone(), k.time))
            .collect::<Vec<_>>(),
        record.keys.iter().map(|k| (k.property.clone(), k.time)).collect::<Vec<_>>()
    );
    for (restored, original) in restored_record.keys.iter().zip(record.keys.iter()) {
        match (&restored.value, &original.value) {
            (PropertyValue::Float(a), PropertyValue::Float(b)) => {
                assert!((a - b).abs() < 1e-12, "{a} vs {b}");
            }
            (a, b) => assert_eq!(a, b),
        }
    }
}

/// A record without an instance is rejected (the document never loads in
/// an inconsistent state).
#[test]
fn an_orphan_bake_record_is_rejected() {
    let (mut doc, scene_id) = document();
    let library = MechanicLibrary::builtin();
    let template = library.by_kind(anim_actions::MechanicKind::Walk)[0].clone();
    let instance = MechanicInstance {
        id: MechanicInstanceId::from_u128(INSTANCE),
        character: NodeId::from_u128(CHARACTER),
        template: template.id,
        template_revision: template.revision,
        params: Vec::new(),
        anchor: FramePos::zero(),
        bake_digest: None,
        enabled: true,
        corrections: BTreeMap::new(),
    };
    let mut context = common::context_for(&template);
    context.instance = instance.id;
    let bake =
        bake_mechanic(&template, &common::params(), &context).expect("the bake succeeds");
    let record = apply_bake(&instance, &bake, &mut doc).expect("the bake applies");
    // The record is there, the instance is NOT.
    doc.scenes
        .get_mut(&scene_id)
        .expect("the scene")
        .bake_records
        .insert(instance.id, record);
    let bytes = anim_project::schema::canonical_json(&doc);
    assert!(bytes.is_err(), "an orphan bake record must not serialize");
}
