//! WP21 chunk 2 validation (spec §43): every timing command supports
//! undo/redo with transaction atomicity, paste restores keys AND the
//! selection exactly, and malformed input leaves the document untouched.

mod common;

use anim_commands::commands::timing::{KeyMove, KeyRef, PastePolicy};
use anim_commands::{Command, CommandEnvelope, CommandProcessor};
use anim_core::{MechanicInstanceId, NodeId, Rational, SceneId};
use anim_editor::timing::{clipboard, ChannelRole, KeyHandle, KeySelection, TimingError};
use anim_project::property::{Easing, PropertyKey, PropertyValue};
use anim_project::schema::{
    Annotation, AnnotationId, AnnotationKind, AnnotationState, AnnotationSubject,
    ClipboardKey, ClipboardPayloadV1, DrawableGroupId, ExposureMapData, GhostChannelSample,
    MarkerId, MarkerOrigin, PhaseMarker, PoseGhostData, PoseGhostId, TimingPreferences,
};
use anim_project::ProjectDocument;
use common::*;

fn scene_id() -> SceneId {
    SceneId::from_u128(SCENE_ID_U128)
}

fn plain_node() -> NodeId {
    NodeId::from_u128(NODE_PLAIN_U128)
}

/// The fixture's opacity track times: 0 s, 601/576 s, 2 s.
fn opacity_times() -> Vec<Rational> {
    vec![rat(0, 1), rat(601, 576), rat(2, 1)]
}

fn track(
    doc: &ProjectDocument,
    node: NodeId,
    property: &str,
) -> anim_project::property::PropertyTrack {
    doc.scenes
        .get(&scene_id())
        .unwrap()
        .nodes
        .get(&node)
        .unwrap()
        .properties
        .get(property)
        .cloned()
        .unwrap_or_default()
}

fn scene(doc: &ProjectDocument) -> &anim_project::SceneData {
    doc.scenes.get(&scene_id()).unwrap()
}

fn doc_hash(doc: &ProjectDocument) -> anim_assets::ContentHash {
    anim_project::schema::document_hash(doc).unwrap()
}

/// Content identity with the revision field normalized away: WP03 makes
/// undo a NEW revision on purpose, so undo assertions compare content and
/// check the revision separately.
fn content_hash(doc: &ProjectDocument) -> anim_assets::ContentHash {
    let mut normalized = doc.clone();
    normalized.revision = anim_core::Revision::FIRST;
    doc_hash(&normalized)
}

fn same_content(actual: &ProjectDocument, expected: &ProjectDocument, context: &str) {
    assert_eq!(
        content_hash(actual),
        content_hash(expected),
        "document content (all scenes, face, assets) must match: {context}"
    );
}

/// A refused command must leave the document COMPLETELY untouched,
/// revision included.
fn untouched(actual: &ProjectDocument, expected: &ProjectDocument, context: &str) {
    assert_eq!(actual, expected, "refusal must not touch the document: {context}");
}

fn times_of(doc: &ProjectDocument, node: NodeId, property: &str) -> Vec<String> {
    track(doc, node, property).keys.iter().map(|k| k.time.to_string()).collect()
}

fn apply(proc: &mut CommandProcessor, label: &str, commands: Vec<Command>) {
    let env = CommandEnvelope::new(proc.document(), label, commands);
    proc.apply(env).unwrap();
}

fn try_apply(
    proc: &mut CommandProcessor,
    label: &str,
    commands: Vec<Command>,
) -> Result<(), anim_commands::CommandError> {
    let env = CommandEnvelope::new(proc.document(), label, commands);
    proc.apply(env).map(|_| ())
}

/// Derive a fresh model (the document revision changed after each apply).
fn model_of(doc: &ProjectDocument) -> std::sync::Arc<anim_editor::timing::DopeSheetModel> {
    let mut cache = anim_editor::timing::TimingViewCache::new();
    cache.dope_sheet(doc, doc.revision(), &fixture_config()).unwrap()
}

/// Handles for every key of one property row.
fn handles_for(model: &anim_editor::timing::DopeSheetModel, name: &str) -> Vec<KeyHandle> {
    let row = model.rows.iter().find(|r| r.name == name).expect("row present");
    row.keys.iter().map(|k| KeyHandle { row: row.id, key: k.key }).collect()
}

fn key_refs(times: &[Rational]) -> Vec<KeyRef> {
    times
        .iter()
        .map(|t| KeyRef { node: plain_node(), property: "opacity".into(), time: *t })
        .collect()
}

// ------------------------------------------------------------ move/scale

#[test]
fn move_keys_round_trips_through_undo_and_redo_exactly() {
    let mut proc = CommandProcessor::new(build_document());
    let base_doc = proc.document().clone();
    let node = plain_node();
    apply(
        &mut proc,
        "move opacity key",
        vec![Command::MoveKeys {
            scene_id: scene_id(),
            moves: vec![KeyMove {
                node,
                property: "opacity".into(),
                from: rat(0, 1),
                to: rat(3, 1),
            }],
        }],
    );
    let after = track(proc.document(), node, "opacity");
    assert!(after.key_at(&rat(3, 1)).is_some(), "key landed at 3 s");
    assert!(after.key_at(&rat(0, 1)).is_none(), "old slot vacated");
    assert_eq!(after.keys.len(), 3, "a move never changes the key count");
    assert_eq!(after.key_at(&rat(3, 1)).unwrap().value, PropertyValue::Float(1.0));

    proc.undo().unwrap();
    same_content(proc.document(), &base_doc, "undo restores the exact bytes");

    proc.redo().unwrap();
    assert_eq!(track(proc.document(), node, "opacity").keys, after.keys, "redo re-applies");
}

#[test]
fn moving_onto_an_occupied_time_is_refused_without_mutation() {
    let mut proc = CommandProcessor::new(build_document());
    let before_doc = proc.document().clone();
    let err = try_apply(
        &mut proc,
        "collide",
        vec![Command::MoveKeys {
            scene_id: scene_id(),
            moves: vec![KeyMove {
                node: plain_node(),
                property: "opacity".into(),
                from: rat(0, 1),
                to: rat(2, 1),
            }],
        }],
    )
    .unwrap_err();
    assert!(matches!(err, anim_commands::CommandError::Validation(_)));
    untouched(proc.document(), &before_doc, "refusal leaves the document identical");
    assert_eq!(proc.undo_depth(), 0, "no history entry for a rejected batch");
}

#[test]
fn moving_a_whole_block_onto_itself_succeeds_because_sources_free_first() {
    let mut proc = CommandProcessor::new(build_document());
    let base_doc = proc.document().clone();
    // Shift every key one second later: intermediate positions would
    // collide if sources were not vacated before targets were claimed.
    let moves: Vec<KeyMove> = opacity_times()
        .iter()
        .map(|t| KeyMove {
            node: plain_node(),
            property: "opacity".into(),
            from: *t,
            to: t.checked_add(rat(1, 1)).unwrap(),
        })
        .collect();
    apply(
        &mut proc,
        "block shift",
        vec![Command::MoveKeys { scene_id: scene_id(), moves }],
    );
    assert_eq!(
        times_of(proc.document(), plain_node(), "opacity"),
        vec![rat(1, 1).to_string(), rat(1177, 576).to_string(), rat(3, 1).to_string()]
    );
    proc.undo().unwrap();
    same_content(proc.document(), &base_doc, "");
}

#[test]
fn moving_keys_along_a_contiguous_chain_carries_each_payload_with_its_own_key() {
    let node = plain_node();
    // Distinct adjacent whole-second times so every `to` equals the next
    // `from` — the shape that aliases a re-searched carry list. Fixture
    // times (0, 601/576, 2) never have a `to` hit another `from`, so the
    // existing move tests cannot see this pairing.
    //
    // The chain keys are staged into the document BEFORE the processor is
    // created: a multi-transaction undo replays inverses in reverse order,
    // and placing them as four separate transactions would make the
    // chain-move's undo collide with the later placements' deletions.
    let mut seed = build_document();
    {
        let scene = seed.scenes.get_mut(&scene_id()).unwrap();
        let track =
            scene.nodes.get_mut(&node).unwrap().properties.get_mut("opacity").unwrap();
        for (t, v) in [(1i128, 10.0f64), (2, 20.0), (3, 30.0), (4, 40.0)] {
            track.upsert_key(PropertyKey {
                time: rat(t, 1),
                value: PropertyValue::Float(v),
                easing: Easing::Linear,
            });
        }
    }
    let mut proc = CommandProcessor::new(seed);
    let base_doc = proc.document().clone();
    let chain = [1i128, 2, 3, 4];
    let moves: Vec<KeyMove> = chain
        .iter()
        .map(|t| KeyMove {
            node,
            property: "opacity".into(),
            from: rat(*t, 1),
            to: rat(t + 1, 1),
        })
        .collect();
    apply(
        &mut proc,
        "chain shift",
        vec![Command::MoveKeys { scene_id: scene_id(), moves }],
    );
    let after = track(proc.document(), node, "opacity");
    // Assert the VALUE AT EACH RESULTING TIME, not just the time set.
    for (t, v) in [(2i128, 10.0f64), (3, 20.0), (4, 30.0), (5, 40.0)] {
        assert_eq!(
            after.key_at(&rat(t, 1)).unwrap().value,
            PropertyValue::Float(v),
            "key from {t} s must land at {} s with its own payload",
            t + 1
        );
    }
    proc.undo().unwrap();
    same_content(proc.document(), &base_doc, "undo restores the pre-chain state exactly");
    proc.redo().unwrap();
    let redone = track(proc.document(), node, "opacity");
    assert_eq!(redone.keys, after.keys, "redo reproduces the same value-time pairing");
}

#[test]
fn scale_keys_stretches_about_the_anchor_and_inverts_exactly() {
    let mut proc = CommandProcessor::new(build_document());
    let base_doc = proc.document().clone();
    apply(
        &mut proc,
        "scale x2",
        vec![Command::ScaleKeys {
            scene_id: scene_id(),
            keys: key_refs(&opacity_times()),
            anchor: rat(0, 1),
            factor: rat(2, 1),
        }],
    );
    assert_eq!(
        times_of(proc.document(), plain_node(), "opacity"),
        vec![rat(0, 1).to_string(), rat(601, 288).to_string(), rat(4, 1).to_string()],
        "each exact time doubled about the 0 anchor"
    );
    proc.undo().unwrap();
    same_content(proc.document(), &base_doc, "");
}

#[test]
fn a_zero_scale_is_refused_rather_than_collapsing_the_track() {
    let mut proc = CommandProcessor::new(build_document());
    let base_doc = proc.document().clone();
    try_apply(
        &mut proc,
        "scale x0",
        vec![Command::ScaleKeys {
            scene_id: scene_id(),
            keys: key_refs(&opacity_times()),
            anchor: rat(0, 1),
            factor: rat(0, 1),
        }],
    )
    .unwrap_err();
    same_content(proc.document(), &base_doc, "");
}

#[test]
fn nudge_keys_shifts_the_selection_by_an_exact_delta() {
    let mut proc = CommandProcessor::new(build_document());
    let base_doc = proc.document().clone();
    apply(
        &mut proc,
        "nudge +1 frame",
        vec![Command::NudgeKeys {
            scene_id: scene_id(),
            keys: key_refs(&opacity_times()),
            delta: rat(1, 24),
        }],
    );
    assert_eq!(
        times_of(proc.document(), plain_node(), "opacity"),
        // 601/576 + 1/24 = 625/576 exactly.
        vec![rat(1, 24).to_string(), rat(625, 576).to_string(), rat(49, 24).to_string()]
    );
    proc.undo().unwrap();
    same_content(proc.document(), &base_doc, "");
    // A zero nudge changes nothing and is refused rather than recorded.
    try_apply(
        &mut proc,
        "nudge 0",
        vec![Command::NudgeKeys {
            scene_id: scene_id(),
            keys: key_refs(&opacity_times()),
            delta: rat(0, 1),
        }],
    )
    .unwrap_err();
    same_content(proc.document(), &base_doc, "");
}

// ------------------------------------------------------- place / delete

#[test]
fn place_key_inserts_and_undo_removes_it_exactly() {
    let mut proc = CommandProcessor::new(build_document());
    let base_doc = proc.document().clone();
    let node = plain_node();
    let new_key = PropertyKey {
        time: rat(1, 3),
        value: PropertyValue::Float(0.4),
        easing: Easing::Smooth,
    };
    apply(
        &mut proc,
        "place key",
        vec![Command::PlaceKey {
            scene_id: scene_id(),
            node,
            property: "opacity".into(),
            key: new_key.clone(),
        }],
    );
    let after = track(proc.document(), node, "opacity");
    assert_eq!(after.keys.len(), 4);
    assert_eq!(after.key_at(&rat(1, 3)).unwrap(), &new_key);

    proc.undo().unwrap();
    same_content(proc.document(), &base_doc, "a new key's undo removes it");

    // Replacing an EXISTING key restores the old payload verbatim.
    let previous = track(proc.document(), node, "opacity").keys[0].clone();
    let replacement = PropertyKey { time: previous.time, ..new_key.clone() };
    apply(
        &mut proc,
        "replace key",
        vec![Command::PlaceKey {
            scene_id: scene_id(),
            node,
            property: "opacity".into(),
            key: replacement,
        }],
    );
    assert_eq!(track(proc.document(), node, "opacity").keys.len(), 4 - 1);
    proc.undo().unwrap();
    assert_eq!(track(proc.document(), node, "opacity").keys[0], previous);
    same_content(proc.document(), &base_doc, "");
}

#[test]
fn undoing_the_first_key_on_a_fresh_property_leaves_no_track_behind() {
    let mut proc = CommandProcessor::new(build_document());
    let base_doc = proc.document().clone();
    let node = plain_node();
    let fresh = "repair_probe_angle";
    let has_track = |doc: &ProjectDocument| -> bool {
        doc.scenes
            .get(&scene_id())
            .unwrap()
            .nodes
            .get(&node)
            .unwrap()
            .properties
            .contains_key(fresh)
    };
    assert!(!has_track(proc.document()), "fixture: property starts with NO track entry");
    apply(
        &mut proc,
        "first key ever",
        vec![Command::PlaceKey {
            scene_id: scene_id(),
            node,
            property: fresh.into(),
            key: PropertyKey {
                time: rat(1, 1),
                value: PropertyValue::Float(0.25),
                easing: Easing::Linear,
            },
        }],
    );
    assert!(has_track(proc.document()), "placing the first key creates the track");
    proc.undo().unwrap();
    assert!(
        !has_track(proc.document()),
        "undo of the FIRST-EVER key must remove the track entry, \
         not leave an empty one where nothing existed"
    );
    same_content(
        proc.document(),
        &base_doc,
        "byte-exact: absent entry and empty track are different documents",
    );
}

#[test]
fn undoing_the_first_key_on_an_authored_default_track_restores_the_default() {
    let node = plain_node();
    let prop = "authored_default_probe";
    // An EMPTY track that carries an authored default is real project data:
    // the artifact-purge rule (defaultless + keyless only) must not destroy
    // it, so undo of the first key on such a track restores it
    // empty-WITH-default byte-exactly rather than dropping the entry.
    let mut seed = build_document();
    {
        let scene = seed.scenes.get_mut(&scene_id()).unwrap();
        scene.nodes.get_mut(&node).unwrap().properties.insert(
            prop.to_string(),
            anim_project::property::PropertyTrack::new(Some(PropertyValue::Float(0.75))),
        );
    }
    let mut proc = CommandProcessor::new(seed);
    let base_doc = proc.document().clone();
    apply(
        &mut proc,
        "first key on authored default",
        vec![Command::PlaceKey {
            scene_id: scene_id(),
            node,
            property: prop.into(),
            key: PropertyKey {
                time: rat(1, 1),
                value: PropertyValue::Float(0.25),
                easing: Easing::Linear,
            },
        }],
    );
    proc.undo().unwrap();
    let restored = track(proc.document(), node, prop);
    assert!(restored.keys.is_empty(), "undo removes the placed key");
    assert_eq!(
        restored.default,
        Some(PropertyValue::Float(0.75)),
        "the authored default must survive the undo"
    );
    same_content(
        proc.document(),
        &base_doc,
        "empty-with-default is not the same as purged",
    );
}

#[test]
fn delete_selection_then_undo_restores_every_key_payload() {
    let mut proc = CommandProcessor::new(build_document());
    let base_doc = proc.document().clone();
    let model = model_of(proc.document());
    let handles = handles_for(&model, "opacity");
    let all = opacity_times();
    apply(
        &mut proc,
        "delete two of three",
        vec![Command::DeleteSelection { scene_id: scene_id(), keys: key_refs(&all[..2]) }],
    );
    assert_eq!(track(proc.document(), plain_node(), "opacity").keys.len(), 1);
    proc.undo().unwrap();
    same_content(proc.document(), &base_doc, "");
    assert_eq!(handles.len(), 3);
}

#[test]
fn deleting_an_absent_key_is_refused_and_applies_nothing() {
    let mut proc = CommandProcessor::new(build_document());
    let base_doc = proc.document().clone();
    let mut refs = key_refs(&[rat(0, 1)]);
    refs.push(KeyRef { node: plain_node(), property: "opacity".into(), time: rat(99, 1) });
    let err = try_apply(
        &mut proc,
        "partial delete",
        vec![Command::DeleteSelection { scene_id: scene_id(), keys: refs }],
    )
    .unwrap_err();
    assert!(matches!(err, anim_commands::CommandError::Validation(_)));
    same_content(proc.document(), &base_doc, "");
    assert_eq!(track(proc.document(), plain_node(), "opacity").keys.len(), 3);
}

// ---------------------------------------------------------- clipboard

#[test]
fn copy_is_canonical_and_order_independent() {
    let document = build_document();
    let model = model_of(&document);
    let handles = handles_for(&model, "opacity");
    let forwards = KeySelection::from_handles(handles.clone());
    let mut reversed = handles.clone();
    reversed.reverse();
    let backwards = KeySelection::from_handles(reversed);

    let a = clipboard::copy(&document, &model, scene_id(), &forwards).unwrap();
    let b = clipboard::copy(&document, &model, scene_id(), &backwards).unwrap();
    assert_eq!(a.payload, b.payload, "payload is canonical, not selection-ordered");
    assert_eq!(a.digest, b.digest, "the copy hash is selection-order independent");
    assert_eq!(a.payload.entries.len(), 3);
}

#[test]
fn copy_rejects_a_stale_selection_with_a_report() {
    let document = build_document();
    let model = model_of(&document);
    let mut handles = handles_for(&model, "opacity");
    handles.push(KeyHandle {
        row: handles[0].row,
        key: anim_project::StableId::from_u64(0x1234_5678),
    });
    let selection = KeySelection::from_handles(handles);
    let err = clipboard::copy(&document, &model, scene_id(), &selection).unwrap_err();
    match err {
        TimingError::Validation(message) => {
            assert!(message.contains("stale"), "the error names staleness: {message}");
        }
        other => panic!("unexpected error {other:?}"),
    }
}

#[test]
fn copy_refuses_face_rows_with_a_typed_error() {
    let document = build_document();
    let model = model_of(&document);
    let face_row = model
        .rows
        .iter()
        .find(|r| r.channel.role == ChannelRole::Face)
        .expect("face row present");
    let selection = KeySelection::from_handles(vec![KeyHandle {
        row: face_row.id,
        key: face_row.keys[0].key,
    }]);
    let err = clipboard::copy(&document, &model, scene_id(), &selection).unwrap_err();
    assert!(
        matches!(&err, TimingError::Validation(message) if message.contains("face")),
        "face keys route through the WP19 face commands: {err:?}"
    );
}

#[test]
fn paste_then_undo_restores_keys_and_the_original_selection() {
    let mut proc = CommandProcessor::new(build_document());
    let base_doc = proc.document().clone();
    let model = model_of(proc.document());
    let handles = handles_for(&model, "opacity");
    let selection = KeySelection::from_handles(handles.clone());
    let copied = clipboard::copy(proc.document(), &model, scene_id(), &selection).unwrap();

    // Paste one second later (no collision).
    let command =
        clipboard::paste_command(&copied, scene_id(), rat(1, 1), PastePolicy::Refuse);
    apply(&mut proc, "paste", vec![command]);
    let pasted = track(proc.document(), plain_node(), "opacity");
    assert_eq!(pasted.keys.len(), 6, "three originals + three copies");
    assert!(pasted.key_at(&rat(1, 1)).is_some(), "the copy of the 0 s key landed at 1 s");

    // Undo the paste: keys AND the re-derived selection match the original
    // handles exactly (spec §43 validation).
    proc.undo().unwrap();
    same_content(proc.document(), &base_doc, "");
    // A selection is a SET: compare the restored selection against the
    // original one after canonicalization (handle order is not semantic).
    let restored = KeySelection::from_handles(handles_for(
        model_of(proc.document()).as_ref(),
        "opacity",
    ));
    let original = KeySelection::from_handles(handles);
    assert_eq!(
        restored.handles(),
        original.handles(),
        "undo restores the selection exactly"
    );
}

#[test]
fn paste_collision_policy_decides_refuse_overwrite_and_shift() {
    for (policy, expected) in [
        (PastePolicy::Refuse, None),
        (PastePolicy::Overwrite, Some(3)),
        (PastePolicy::Shift, Some(6)),
    ] {
        let mut proc = CommandProcessor::new(build_document());
        let base_doc = proc.document().clone();
        let model = model_of(proc.document());
        let selection = KeySelection::from_handles(handles_for(&model, "opacity"));
        let copied =
            clipboard::copy(proc.document(), &model, scene_id(), &selection).unwrap();
        // Offset 0: every pasted time collides with an existing key.
        let result = try_apply(
            &mut proc,
            "colliding paste",
            vec![clipboard::paste_command(&copied, scene_id(), rat(0, 1), policy)],
        );
        match expected {
            None => {
                let err = result.unwrap_err();
                assert!(
                    matches!(err, anim_commands::CommandError::Validation(_)),
                    "Refuse must reject an overlapping paste"
                );
                same_content(proc.document(), &base_doc, "");
            }
            Some(count) => {
                result.unwrap_or_else(|e| panic!("{policy:?} paste failed: {e}"));
                assert_eq!(
                    track(proc.document(), plain_node(), "opacity").keys.len(),
                    count,
                    "{policy:?} produced the wrong key count"
                );
                proc.undo().unwrap();
                same_content(proc.document(), &base_doc, "{policy:?} undo is exact");
            }
        }
    }
}

#[test]
fn shift_policy_advances_the_block_by_deterministic_exact_steps() {
    // Copy ONLY the key at 0 s. The shift walk is fully determined:
    // 0 collides → step to the next existing key (601/576) → collides →
    // step to the one after (2) → collides → no later key, so step by the
    // fallback unit (1) → 3 is free.
    let mut proc = CommandProcessor::new(build_document());
    let base_doc = proc.document().clone();
    let model = model_of(proc.document());
    let row = model.rows.iter().find(|r| r.name == "opacity").unwrap();
    let selection =
        KeySelection::from_handles(vec![KeyHandle { row: row.id, key: row.keys[0].key }]);
    let copied = clipboard::copy(proc.document(), &model, scene_id(), &selection).unwrap();
    apply(
        &mut proc,
        "shift paste",
        vec![clipboard::paste_command(&copied, scene_id(), rat(0, 1), PastePolicy::Shift)],
    );
    assert_eq!(
        times_of(proc.document(), plain_node(), "opacity"),
        vec![
            rat(0, 1).to_string(),
            rat(601, 576).to_string(),
            rat(2, 1).to_string(),
            rat(3, 1).to_string(),
        ],
        "the shifted copy landed on the first collision-free exact time"
    );
    proc.undo().unwrap();
    same_content(proc.document(), &base_doc, "");
}

#[test]
fn overwrite_paste_restores_the_displaced_key_verbatim_on_undo() {
    let mut proc = CommandProcessor::new(build_document());
    let base_doc = proc.document().clone();
    let model = model_of(proc.document());
    let row = model.rows.iter().find(|r| r.name == "opacity").unwrap();
    // Copy the 2 s key (value 0.0) and paste it onto the 601/576 key
    // (value 0.5) with Overwrite.
    let selection =
        KeySelection::from_handles(vec![KeyHandle { row: row.id, key: row.keys[2].key }]);
    let copied = clipboard::copy(proc.document(), &model, scene_id(), &selection).unwrap();
    apply(
        &mut proc,
        "overwrite paste",
        vec![clipboard::paste_command(
            &copied,
            scene_id(),
            rat(601, 576).checked_sub(rat(2, 1)).unwrap(),
            PastePolicy::Overwrite,
        )],
    );
    let after = track(proc.document(), plain_node(), "opacity");
    assert_eq!(after.keys.len(), 3, "overwrite replaced, never added");
    assert_eq!(after.key_at(&rat(601, 576)).unwrap().value, PropertyValue::Float(0.0));
    proc.undo().unwrap();
    same_content(proc.document(), &base_doc, "the displaced key came back exactly");
}

#[test]
fn external_clipboard_text_is_version_and_field_gated() {
    let payload = ClipboardPayloadV1::new(vec![ClipboardKey {
        node: plain_node(),
        property: "opacity".into(),
        time: rat(0, 1),
        value: PropertyValue::Float(1.0),
        easing: Easing::Linear,
    }]);
    let good = clipboard::to_json(&payload).unwrap();
    assert_eq!(
        clipboard::parse_external(&good).unwrap(),
        payload,
        "round trip is lossless"
    );

    // Version mismatch → typed ClipboardVersion (never silently accepted).
    let mut bumped = good.clone();
    bumped["version"] = serde_json::json!(99);
    match clipboard::parse_external(&bumped).unwrap_err() {
        TimingError::ClipboardVersion { found, supported } => {
            assert_eq!((found, supported), (99, 1));
        }
        other => panic!("expected a version error, got {other:?}"),
    }

    // Unknown top-level field → rejected.
    let mut extra = good.clone();
    extra["surprise"] = serde_json::json!(1);
    assert!(matches!(
        clipboard::parse_external(&extra).unwrap_err(),
        TimingError::Validation(message) if message.contains("unknown field")
    ));

    // Unknown ENTRY field → rejected (a silently dropped field would paste
    // a different animation than the one copied).
    let mut entry_extra = good;
    entry_extra["entries"][0]["curve"] = serde_json::json!("bezier");
    assert!(matches!(
        clipboard::parse_external(&entry_extra).unwrap_err(),
        TimingError::Validation(message) if message.contains("unknown field")
    ));

    // Not an object at all.
    assert!(clipboard::parse_external(&serde_json::json!([])).is_err());
}

#[test]
fn out_of_order_external_payload_is_canonicalized_not_rejected() {
    // Two distinct entries so arrival order can actually differ.
    let a = ClipboardKey {
        node: plain_node(),
        property: "opacity".into(),
        time: rat(0, 1),
        value: PropertyValue::Float(1.0),
        easing: Easing::Linear,
    };
    let b = ClipboardKey {
        node: plain_node(),
        property: "translation_x".into(),
        time: rat(1, 1),
        value: PropertyValue::Float(2.0),
        easing: Easing::Linear,
    };
    let canonical = ClipboardPayloadV1::new(vec![a.clone(), b.clone()]);
    assert_eq!(canonical.entries[0].property, "opacity"); // sanity: sorted
    let mut shuffled = clipboard::to_json(&canonical).unwrap();
    let entries = shuffled["entries"].as_array_mut().unwrap();
    entries.reverse();
    // Same legitimate animation data, non-canonical arrival order: intake
    // must canonicalize (the way digest() already sorts) rather than
    // reject on arrival order.
    let parsed = clipboard::parse_external(&shuffled)
        .expect("out-of-order but legitimate payload must be accepted");
    assert_eq!(parsed, canonical, "parsing lands on the canonical payload");
    assert_eq!(
        parsed.digest().unwrap(),
        canonical.digest().unwrap(),
        "intake and hashing must agree on the same data"
    );
    // Field/version gates above stay strict — acceptance is order-only.
    let mut bad = shuffled.clone();
    bad["entries"][0]["surprise"] = serde_json::json!(1);
    assert!(clipboard::parse_external(&bad).is_err());
}

// ------------------------------------------------------- holds/compaction

#[test]
fn hold_range_steps_easings_and_undo_restores_each_one() {
    let mut proc = CommandProcessor::new(build_document());
    let base_doc = proc.document().clone();
    let node = plain_node();
    apply(
        &mut proc,
        "hold 0..1s",
        vec![Command::HoldRange {
            scene_id: scene_id(),
            node,
            property: "opacity".into(),
            start: rat(0, 1),
            end: rat(1, 1),
        }],
    );
    let held = track(proc.document(), node, "opacity");
    assert_eq!(held.keys[0].easing, Easing::Step, "the Linear key became stepped");
    assert_eq!(held.keys[1].easing, Easing::Step, "already Step");
    assert_eq!(held.keys[2].easing, Easing::Linear, "outside the range");
    assert_eq!(held.keys.len(), 3, "nothing added or removed");
    proc.undo().unwrap();
    same_content(proc.document(), &base_doc, "each previous easing restored");

    // An empty range is a refusal, not a no-op history entry.
    try_apply(
        &mut proc,
        "hold empty range",
        vec![Command::HoldRange {
            scene_id: scene_id(),
            node,
            property: "opacity".into(),
            start: rat(10, 1),
            end: rat(11, 1),
        }],
    )
    .unwrap_err();
    same_content(proc.document(), &base_doc, "the empty-range refusal changed nothing");
    assert_eq!(proc.undo_depth(), 0, "the refusal added no history entry");
}

#[test]
fn remove_holds_compacts_duplicate_values_and_undo_restores_them() {
    let mut proc = CommandProcessor::new(build_document());
    let node = plain_node();
    // Author a duplicate-value key at 1 s (a redundant hold).
    apply(
        &mut proc,
        "add duplicate",
        vec![Command::PlaceKey {
            scene_id: scene_id(),
            node,
            property: "opacity".into(),
            key: PropertyKey {
                time: rat(1, 1),
                value: PropertyValue::Float(1.0), // same as the key at 0 s
                easing: Easing::Step,
            },
        }],
    );
    let base_doc = proc.document().clone();
    assert_eq!(track(proc.document(), node, "opacity").keys.len(), 4);
    apply(
        &mut proc,
        "compact holds",
        vec![Command::RemoveHolds {
            scene_id: scene_id(),
            node,
            property: "opacity".into(),
            start: rat(1, 1),
            end: rat(19, 9),
        }],
    );
    let after = track(proc.document(), node, "opacity");
    assert_eq!(after.keys.len(), 3, "the redundant 1 s key is gone");
    assert!(after.key_at(&rat(1, 1)).is_none());
    proc.undo().unwrap();
    same_content(proc.document(), &base_doc, "undo restores it verbatim");
    assert_eq!(track(proc.document(), node, "opacity").keys.len(), 4, "the hold is back");

    // Redo re-applies the identical compaction, and a second attempt over
    // the SAME window now refuses: nothing redundant is left.
    proc.redo().unwrap();
    assert_eq!(track(proc.document(), node, "opacity").keys.len(), 3, "redo re-compacted");
    let compacted_doc = proc.document().clone();
    try_apply(
        &mut proc,
        "compact nothing",
        vec![Command::RemoveHolds {
            scene_id: scene_id(),
            node,
            property: "opacity".into(),
            start: rat(1, 1),
            end: rat(19, 9),
        }],
    )
    .unwrap_err();
    untouched(proc.document(), &compacted_doc, "a refusal adds neither keys nor history");
    assert_eq!(proc.undo_depth(), 2, "the refusal added no history entry");
}

// ------------------------------------------------------------ exposure

fn exposure(group: DrawableGroupId, per_output: u8) -> ExposureMapData {
    ExposureMapData {
        group,
        base: fp(0),
        displayed_per_output: per_output,
        source_ticks: vec![fp(0), fp(1), fp(2)],
        overrides: Vec::new(),
    }
}

#[test]
fn exposure_maps_install_replace_clear_and_undo_exactly() {
    let group = DrawableGroupId(plain_node());
    let ones = exposure(group, 1);
    let twos = exposure(group, 2);

    let mut proc = CommandProcessor::new(build_document());
    let base_doc = proc.document().clone();
    apply(
        &mut proc,
        "expose ones",
        vec![Command::ReexposeRange {
            scene_id: scene_id(),
            group,
            map: Some(ones.clone()),
        }],
    );
    assert_eq!(scene(proc.document()).timing.exposures.get(&group), Some(&ones));
    proc.undo().unwrap();
    assert!(scene(proc.document()).timing.exposures.is_empty());
    same_content(proc.document(), &base_doc, "");

    // Install → twos → clear, each step inverting exactly.
    apply(
        &mut proc,
        "expose ones",
        vec![Command::ReexposeRange {
            scene_id: scene_id(),
            group,
            map: Some(ones.clone()),
        }],
    );
    apply(
        &mut proc,
        "convert to twos",
        vec![Command::ReexposeRange {
            scene_id: scene_id(),
            group,
            map: Some(twos.clone()),
        }],
    );
    let at_twos_doc = proc.document().clone();
    assert_eq!(scene(proc.document()).timing.exposures.get(&group), Some(&twos));
    proc.undo().unwrap();
    assert_eq!(scene(proc.document()).timing.exposures.get(&group), Some(&ones));
    proc.undo().unwrap();
    assert!(scene(proc.document()).timing.exposures.is_empty());
    proc.redo().unwrap();
    proc.redo().unwrap();
    same_content(proc.document(), &at_twos_doc, "redo rebuilds the twos state");
    apply(
        &mut proc,
        "clear",
        vec![Command::ReexposeRange { scene_id: scene_id(), group, map: None }],
    );
    assert!(scene(proc.document()).timing.exposures.is_empty());
    proc.undo().unwrap();
    same_content(proc.document(), &at_twos_doc, "undo of a clear reinstalls the map");
}

#[test]
fn an_exposure_map_for_a_missing_node_or_bad_shape_is_refused() {
    let mut proc = CommandProcessor::new(build_document());
    let base_doc = proc.document().clone();
    let ghost_group = DrawableGroupId(NodeId::from_u128(0xF00D));
    try_apply(
        &mut proc,
        "expose ghost",
        vec![Command::ReexposeRange {
            scene_id: scene_id(),
            group: ghost_group,
            map: Some(exposure(ghost_group, 2)),
        }],
    )
    .unwrap_err();
    same_content(proc.document(), &base_doc, "");

    // A live node but an impossible schedule (four frames per output).
    let bad_group = DrawableGroupId(plain_node());
    try_apply(
        &mut proc,
        "expose four",
        vec![Command::ReexposeRange {
            scene_id: scene_id(),
            group: bad_group,
            map: Some(exposure(bad_group, 4)),
        }],
    )
    .unwrap_err();
    same_content(proc.document(), &base_doc, "");

    // Payload naming a different group than the command targets.
    try_apply(
        &mut proc,
        "group mismatch",
        vec![Command::ReexposeRange {
            scene_id: scene_id(),
            group: bad_group,
            map: Some(exposure(ghost_group, 2)),
        }],
    )
    .unwrap_err();
    same_content(proc.document(), &base_doc, "");
}

// --------------------------------------------- markers/annotations/ghosts

fn marker(id: u64, frame: i64, label: &str) -> PhaseMarker {
    PhaseMarker {
        id: MarkerId::from_u64(id),
        tick: fp(frame),
        label: label.into(),
        origin: MarkerOrigin::Manual,
        instance: None,
    }
}

#[test]
fn markers_place_replace_and_remove_with_exact_inverses() {
    let mut proc = CommandProcessor::new(build_document());
    let base_doc = proc.document().clone();
    let placed = marker(50, 7, "contact");
    apply(
        &mut proc,
        "place marker",
        vec![Command::PlaceMarker { scene_id: scene_id(), marker: placed.clone() }],
    );
    assert!(scene(proc.document()).timing.markers.contains_key(&placed.id));
    proc.undo().unwrap();
    assert!(!scene(proc.document()).timing.markers.contains_key(&placed.id));
    same_content(proc.document(), &base_doc, "");

    // Replace an EXISTING fixture marker; undo restores the old payload.
    let existing_id = MarkerId::from_u64(1);
    let before = scene(proc.document()).timing.markers.get(&existing_id).unwrap().clone();
    let replacement = PhaseMarker { label: "renamed".into(), ..before.clone() };
    apply(
        &mut proc,
        "replace marker",
        vec![Command::PlaceMarker { scene_id: scene_id(), marker: replacement }],
    );
    assert_eq!(
        scene(proc.document()).timing.markers.get(&existing_id).unwrap().label,
        "renamed"
    );
    proc.undo().unwrap();
    assert_eq!(scene(proc.document()).timing.markers.get(&existing_id).unwrap(), &before);

    // Remove a fixture marker; undo puts the identical record back.
    apply(
        &mut proc,
        "remove marker",
        vec![Command::RemoveMarker { scene_id: scene_id(), id: existing_id }],
    );
    assert!(!scene(proc.document()).timing.markers.contains_key(&existing_id));
    proc.undo().unwrap();
    assert_eq!(scene(proc.document()).timing.markers.get(&existing_id).unwrap(), &before);

    // A generated marker must reference a live mechanic instance.
    let before_refusals = proc.document().clone();
    let dangling = PhaseMarker {
        instance: Some(MechanicInstanceId::from_u128(0x999)),
        ..marker(51, 8, "orphan")
    };
    try_apply(
        &mut proc,
        "dangling marker",
        vec![Command::PlaceMarker { scene_id: scene_id(), marker: dangling }],
    )
    .unwrap_err();
    // Reserved id 0 is refused too.
    try_apply(
        &mut proc,
        "zero marker",
        vec![Command::PlaceMarker { scene_id: scene_id(), marker: marker(0, 9, "zero") }],
    )
    .unwrap_err();
    // Removing an absent marker is refused as well.
    try_apply(
        &mut proc,
        "absent marker",
        vec![Command::RemoveMarker { scene_id: scene_id(), id: MarkerId::from_u64(4242) }],
    )
    .unwrap_err();
    untouched(proc.document(), &before_refusals, "refusals added nothing");
    assert_eq!(proc.undo_depth(), 0, "no refusal produced a history entry");
    same_content(proc.document(), &base_doc, "the unwound stack is back to the fixture");
}

#[test]
fn annotations_survive_commands_and_reject_bad_subjects() {
    let mut proc = CommandProcessor::new(build_document());
    let base_doc = proc.document().clone();
    let annotation = Annotation {
        id: AnnotationId::from_u64(77),
        tick: rat(1, 2),
        kind: AnnotationKind::Arrow,
        subject: AnnotationSubject::Node(plain_node()),
        geometry: vec![0.0, 0.0, 1.5, 2.0],
        text: "arc flattens here".into(),
        state: AnnotationState::Open,
    };
    apply(
        &mut proc,
        "annotate",
        vec![Command::EditAnnotation {
            scene_id: scene_id(),
            annotation: annotation.clone(),
        }],
    );
    assert!(scene(proc.document()).annotations.items.contains_key(&annotation.id));
    proc.undo().unwrap();
    same_content(proc.document(), &base_doc, "");

    // Remove a fixture annotation, then undo and redo it.
    let existing = AnnotationId::from_u64(1);
    let before = scene(proc.document()).annotations.items.get(&existing).unwrap().clone();
    apply(
        &mut proc,
        "drop annotation",
        vec![Command::RemoveAnnotation { scene_id: scene_id(), id: existing }],
    );
    assert!(!scene(proc.document()).annotations.items.contains_key(&existing));
    let dropped_doc = proc.document().clone();
    proc.undo().unwrap();
    assert_eq!(scene(proc.document()).annotations.items.get(&existing).unwrap(), &before);
    proc.redo().unwrap();
    assert!(
        !scene(proc.document()).annotations.items.contains_key(&existing),
        "redo re-drops the annotation"
    );
    // Redo reaches the same CONTENT; the revision keeps climbing by design.
    same_content(proc.document(), &dropped_doc, "redo reproduces the dropped state");
    let reference = proc.document().clone();

    // Removing an absent annotation is refused.
    try_apply(
        &mut proc,
        "absent annotation",
        vec![Command::RemoveAnnotation {
            scene_id: scene_id(),
            id: AnnotationId::from_u64(4242),
        }],
    )
    .unwrap_err();
    untouched(proc.document(), &reference, "a refusal adds nothing");

    // Wrong geometry arity for the kind → refused.
    let mut broken = annotation.clone();
    broken.geometry.pop();
    try_apply(
        &mut proc,
        "broken arrow",
        vec![Command::EditAnnotation { scene_id: scene_id(), annotation: broken }],
    )
    .unwrap_err();

    // Subject node that does not exist → refused.
    let mut ghost_subject = annotation;
    ghost_subject.subject = AnnotationSubject::Node(NodeId::from_u128(0xBEEF));
    try_apply(
        &mut proc,
        "ghost subject",
        vec![Command::EditAnnotation { scene_id: scene_id(), annotation: ghost_subject }],
    )
    .unwrap_err();
    untouched(
        proc.document(),
        &reference,
        "invalid annotations never reached the document",
    );
}

#[test]
fn ghosts_store_capture_data_and_undo_to_removal() {
    let mut proc = CommandProcessor::new(build_document());
    let base_doc = proc.document().clone();
    let ghost = PoseGhostData {
        id: PoseGhostId::from_u64(3),
        offset: rat(-2, 1),
        mirror_x: false,
        label: "two frames back".into(),
        captured: vec![GhostChannelSample {
            node: plain_node(),
            property: "opacity".into(),
            time: rat(1, 1),
            value: PropertyValue::Float(0.75),
        }],
    };
    apply(
        &mut proc,
        "capture ghost",
        vec![Command::SetGhost { scene_id: scene_id(), ghost: ghost.clone() }],
    );
    assert_eq!(scene(proc.document()).timing.ghosts.get(&ghost.id), Some(&ghost));
    proc.undo().unwrap();
    same_content(proc.document(), &base_doc, "");

    // A ghost capturing a missing node is refused.
    let mut orphan = ghost;
    orphan.captured[0].node = NodeId::from_u128(0xABCD);
    let before_refusal = proc.document().clone();
    try_apply(
        &mut proc,
        "orphan ghost",
        vec![Command::SetGhost { scene_id: scene_id(), ghost: orphan }],
    )
    .unwrap_err();
    untouched(
        proc.document(),
        &before_refusal,
        "the invalid ghost never reached the document",
    );
    // An out-of-order capture list is refused by the schema validator.
    let unordered = PoseGhostData {
        id: PoseGhostId::from_u64(4),
        offset: rat(0, 1),
        mirror_x: false,
        label: "unordered".into(),
        captured: vec![
            GhostChannelSample {
                node: plain_node(),
                property: "translation".into(),
                time: rat(2, 1),
                value: PropertyValue::Float(1.0),
            },
            GhostChannelSample {
                node: plain_node(),
                property: "opacity".into(),
                time: rat(1, 1),
                value: PropertyValue::Float(0.5),
            },
        ],
    };
    try_apply(
        &mut proc,
        "unordered ghost",
        vec![Command::SetGhost { scene_id: scene_id(), ghost: unordered }],
    )
    .unwrap_err();
    untouched(proc.document(), &before_refusal, "canonical order is enforced, not assumed");
    assert_eq!(proc.undo_depth(), 0);
    same_content(proc.document(), &base_doc, "");
}

#[test]
fn preferences_round_trip_through_undo() {
    let mut proc = CommandProcessor::new(build_document());
    let base_doc = proc.document().clone();
    let prefs = TimingPreferences {
        xsheet_step: 2,
        onion_before: 3,
        onion_after: 1,
        highlight_generated: false,
    };
    apply(
        &mut proc,
        "prefs",
        vec![Command::SetTimingPreferences {
            scene_id: scene_id(),
            preferences: prefs.clone(),
        }],
    );
    assert_eq!(scene(proc.document()).timing.preferences, prefs);
    proc.undo().unwrap();
    same_content(proc.document(), &base_doc, "");

    // Out-of-range step refused.
    let reverted = proc.document().clone();
    try_apply(
        &mut proc,
        "bad prefs",
        vec![Command::SetTimingPreferences {
            scene_id: scene_id(),
            preferences: TimingPreferences { xsheet_step: 0, ..prefs },
        }],
    )
    .unwrap_err();
    untouched(proc.document(), &reverted, "an invalid preference set never persisted");
    same_content(proc.document(), &base_doc, "");

    // Onion depth beyond the documented 16-frame bound must be refused at
    // PERSISTENCE time — otherwise a SetTimingPreferences of 200 makes
    // onion_skin fail permanently on stored data.
    let depth = anim_editor::timing::MAX_ONION_DEPTH;
    try_apply(
        &mut proc,
        "bad onion depth",
        vec![Command::SetTimingPreferences {
            scene_id: scene_id(),
            preferences: TimingPreferences { onion_before: depth + 1, ..prefs.clone() },
        }],
    )
    .unwrap_err();
    untouched(proc.document(), &reverted, "over-cap onion depth never persisted");
    // Exactly at the bound is legal (and the two authorities must agree:
    // schema accepts depth, the view layer accepts depth).
    apply(
        &mut proc,
        "edge onion depth",
        vec![Command::SetTimingPreferences {
            scene_id: scene_id(),
            preferences: TimingPreferences {
                onion_before: depth,
                onion_after: depth,
                ..prefs.clone()
            },
        }],
    );
    assert_eq!(scene(proc.document()).timing.preferences.onion_before, depth);
    // The schema must refuse at its OWN level, not only via the command.
    let mut bad_prefs = prefs.clone();
    bad_prefs.onion_before = 200;
    assert!(
        bad_prefs.validate().is_err(),
        "schema validation must bound onion depth, not just the view layer"
    );
    assert!(
        anim_editor::timing::onion_skin(
            &anim_editor::timing::XSheetView::from_model(
                &model_of(proc.document()),
                &fixture_config()
            )
            .unwrap(),
            fp(1),
            depth + 1,
            0,
        )
        .is_err(),
        "the view-layer bound must stay at the same value the schema enforces"
    );
}

// ------------------------------------------------------------ batches

#[test]
fn a_batch_fails_atomically_when_its_second_command_is_invalid() {
    let mut proc = CommandProcessor::new(build_document());
    let base_doc = proc.document().clone();
    let good = Command::PlaceMarker { scene_id: scene_id(), marker: marker(60, 3, "ok") };
    let bad = Command::PlaceKey {
        scene_id: scene_id(),
        node: plain_node(),
        property: "opacity".into(),
        key: PropertyKey {
            time: rat(1, 4),
            value: PropertyValue::Float(f64::NAN),
            easing: Easing::Linear,
        },
    };
    try_apply(&mut proc, "mixed batch", vec![good, bad]).unwrap_err();
    same_content(proc.document(), &base_doc, "no prefix of the batch committed");
    assert_eq!(proc.undo_depth(), 0);
    assert_eq!(proc.redo_depth(), 0);
}

#[test]
fn dry_run_and_apply_agree_on_a_timing_command() {
    let mut proc = CommandProcessor::new(build_document());
    let command =
        Command::PlaceMarker { scene_id: scene_id(), marker: marker(70, 5, "dry run ok") };
    let before_dry = doc_hash(proc.document());
    let env = CommandEnvelope::new(proc.document(), "dry", vec![command.clone()]);
    let report = proc.dry_run(&env).unwrap();
    assert_eq!(report.applied, 1, "the dry run would apply exactly this command");
    assert_eq!(doc_hash(proc.document()), before_dry, "a dry run never mutates");
    let applied = try_apply(&mut proc, "real", vec![command]);
    assert!(applied.is_ok());

    let bad_env = CommandEnvelope::new(
        proc.document(),
        "dry bad",
        vec![Command::RemoveMarker { scene_id: scene_id(), id: MarkerId::from_u64(999) }],
    );
    assert!(
        proc.dry_run(&bad_env).is_err(),
        "the dry run reports the same failure as apply"
    );
    assert_eq!(proc.undo_depth(), 1, "the dry run added no history entry");
}

#[test]
fn timing_commands_are_json_dispatchable() {
    use anim_commands::registry::command_from_value;
    let node = plain_node();
    let commands = vec![
        Command::MoveKeys {
            scene_id: scene_id(),
            moves: vec![KeyMove {
                node,
                property: "opacity".into(),
                from: rat(0, 1),
                to: rat(1, 2),
            }],
        },
        Command::ScaleKeys {
            scene_id: scene_id(),
            keys: key_refs(&[rat(0, 1)]),
            anchor: rat(0, 1),
            factor: rat(3, 2),
        },
        Command::NudgeKeys {
            scene_id: scene_id(),
            keys: key_refs(&[rat(0, 1)]),
            delta: rat(1, 24),
        },
        Command::DeleteSelection { scene_id: scene_id(), keys: key_refs(&[rat(1, 2)]) },
        Command::SetKeyEasings {
            scene_id: scene_id(),
            node,
            property: "opacity".into(),
            easings: vec![(rat(1, 2), Easing::Step)],
        },
        Command::SetTimingPreferences {
            scene_id: scene_id(),
            preferences: TimingPreferences::default(),
        },
        Command::RemoveMarker { scene_id: scene_id(), id: MarkerId::from_u64(1) },
        Command::RemoveAnnotation { scene_id: scene_id(), id: AnnotationId::from_u64(1) },
        Command::RemoveGhost { scene_id: scene_id(), id: PoseGhostId::from_u64(1) },
        Command::ReexposeRange {
            scene_id: scene_id(),
            group: DrawableGroupId(node),
            map: None,
        },
    ];
    for command in commands {
        let tag = command.type_name().to_string();
        let json = serde_json::to_value(&command).unwrap();
        assert_eq!(json["type"], tag.as_str(), "{tag}: serde tag matches type_name");
        // The registry consumes the tag itself, so the FULL tagged object
        // is the automation input.
        let dispatched = command_from_value(&json)
            .unwrap_or_else(|e| panic!("{tag}: registry dispatch failed: {e}"));
        assert_eq!(dispatched, command, "{tag}: registry round trip is lossless");
    }
}
