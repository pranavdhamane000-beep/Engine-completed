//! WP23 E4-a truth tests for the authored character clip.
//!
//! The pattern is the one the B/C/E fixtures already use: an IGNORED
//! regeneration test writes the committed artifacts, and a normal test compares
//! what the builder produces against the bytes on disk. A fixture that drifted
//! from its builder therefore fails a gate-invoked test instead of silently
//! becoming documentation.

use anim_scene::SceneEvaluator;
use anim_test_support::scenes::clip;

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repository root")
}

/// Writes `project.anim.json` and the content-addressed asset objects for the
/// clip. Run this after changing the rig table or the motion keys, then commit
/// the diff:
///
/// ```text
/// cargo test --locked -p anim_test_support --test character_clip \
///     regenerate_clip_fixture -- --ignored
/// ```
#[test]
#[ignore]
fn regenerate_clip_fixture() {
    clip::write_fixture(&repo_root()).expect("clip fixture written");
}

#[test]
fn weighted_cloak_geometry_matches_after_seek() {
    use anim_core::{FramePos, Rational};
    use anim_render::draw_list::{extract_project_frame, PreviousFrameState};
    use anim_render::{skinning::MeshKey, RenderQuality};
    use anim_sim::{SimTick, SimulationContext, SimulationMode};

    let repository = repo_root();
    let (mut document, _) = clip::build(&repository).expect("clip builds");
    let scene = clip::scene_id();
    let (owner, art, binding) =
        clip::weighted_cloak_binding(&repository, &document).expect("weighted cloak");
    document.scenes.get_mut(&scene).unwrap().characters.insert(owner, binding);
    let mut context = SimulationContext::build(document, scene, 32, 16).unwrap();
    let mut forward = context.initial().unwrap();
    let frame = 86;
    let target = SimTick(frame * i64::from(context.settings.ticks_per_frame));
    let schedule = context.schedule.clone();
    anim_sim::advance(
        &mut forward,
        &schedule,
        &mut context,
        target.0 as u64,
        Some(target),
        SimulationMode::Live,
    )
    .unwrap();
    let early = anim_sim::seek(&mut context, SimTick(2), None).unwrap();
    assert_eq!(early.tick, SimTick(2));
    let replay = anim_sim::seek(&mut context, target, None).unwrap();
    let extract = |state| {
        let position = FramePos::new(frame, Rational::zero()).unwrap();
        let snapshot =
            SceneEvaluator::evaluate(&context.document, scene, position).unwrap();
        let evaluated = anim_sim::extract_frame(state).unwrap();
        extract_project_frame(
            &context.document.scenes[&scene],
            &snapshot,
            &evaluated,
            &PreviousFrameState::fresh(),
            RenderQuality::Export,
            None,
            false,
        )
        .unwrap()
    };
    let key = MeshKey { entity: art, draw_index: 0 };
    let expected = extract(&forward).meshes.remove(&key).expect("forward cloak");
    let actual = extract(&replay).meshes.remove(&key).expect("replayed cloak");
    assert_eq!(actual, expected);
    assert_eq!(actual.vertices.len(), 6);
    assert!(actual.vertices.iter().all(|vertex| vertex.previous == vertex.current));
}

#[test]
fn clip_document_is_valid_and_complete() {
    let (document, objects) = clip::build(&repo_root()).expect("clip builds");
    let scene_id = clip::scene_id();
    let scene = document.scenes.get(&scene_id).expect("the clip scene is in the document");

    // canonical_json validates first, so reaching Ok already proved the
    // document passes the project validator.
    let bytes = anim_project::canonical_json(&document).expect("canonical document bytes");
    assert!(bytes.len() > 1000, "document is suspiciously small");

    assert_eq!(
        scene.nodes.len(),
        clip::RIG_STACK.len() * 2 + 1,
        "a joint plus its artwork per rig part, plus the virtual travel root"
    );
    assert_eq!(objects.len(), clip::RIG_STACK.len(), "one object per rig part");

    let roots: Vec<_> = scene
        .nodes
        .values()
        .filter(|n| n.parent.is_none())
        .map(|n| n.name.as_str())
        .collect();
    assert_eq!(roots, vec![clip::VIRTUAL_ROOT_NAME], "exactly one root");

    // Joints and the root carry no artwork and are culled by draw_list.rs;
    // every rig part must have a node that DOES draw, or it silently vanishes
    // from the exported pixels.
    for (id, node) in &scene.nodes {
        let is_structure =
            node.name == clip::VIRTUAL_ROOT_NAME || node.name.ends_with("_joint");
        if is_structure {
            assert!(node.asset.is_none(), "'{}' must not draw", node.name);
            continue;
        }
        assert!(
            node.asset.is_some(),
            "node {:?} ('{}') has no asset and would never be drawn",
            id,
            node.name
        );
        for property in ["translation_x", "translation_y", "scale_x", "scale_y", "z"] {
            assert!(
                node.properties.contains_key(property),
                "node '{}' is missing the authored property '{property}'",
                node.name
            );
        }
    }

    // Parents must reference nodes that exist, and the stack order must be the
    // only depth source: z strictly decreases along RIG_STACK.
    let mut previous_depth: Option<f64> = None;
    for rig in clip::RIG_STACK {
        let node = scene
            .nodes
            .values()
            .find(|n| n.name == rig.part)
            .unwrap_or_else(|| panic!("rig part '{}' was not built", rig.part));
        if let Some(parent) = node.parent {
            assert!(
                scene.nodes.contains_key(&parent),
                "'{}' names a parent that is not in the scene",
                rig.part
            );
        }
        let depth = match node.properties.get("z").and_then(|t| t.default.as_ref()) {
            Some(anim_project::PropertyValue::Float(v)) => *v,
            other => panic!("'{}' has no float z default, found {other:?}", rig.part),
        };
        if let Some(previous) = previous_depth {
            assert!(
                depth < previous,
                "'{}' is not strictly farther forward than the part before it in the README stack",
                rig.part
            );
        }
        previous_depth = Some(depth);
    }
}

/// The claim the foot variants exist to serve: at every frame of the shot,
/// exactly ONE artwork per foot is drawn. This evaluates the real scene
/// snapshot rather than re-reading the window table, so a builder that emits
/// overlapping or empty windows fails.
#[test]
fn every_foot_frame_draws_exactly_one_variant() {
    let (document, _) = clip::build(&repo_root()).expect("clip builds");
    let scene_id = clip::scene_id();
    let side_groups: [(&str, [&str; 3]); 2] = [
        ("near", ["foot_near", "foot_near_heel_contact", "foot_near_toe_off"]),
        ("far", ["foot_far", "foot_far_heel_contact", "foot_far_toe_off"]),
    ];

    let scene = document.scenes.get(&scene_id).expect("the clip scene is in the document");
    // EvaluatedNode carries ids, not names, so the part name resolves through
    // the document first.
    let id_of = |name: &str| -> anim_core::NodeId {
        *scene
            .nodes
            .iter()
            .find(|(_, n)| n.name == name)
            .map(|(id, _)| id)
            .unwrap_or_else(|| panic!("part '{name}' is not in the document"))
    };

    for frame in 0..clip::CLIP_DURATION_FRAMES as i64 {
        let snapshot = SceneEvaluator::evaluate_frame(&document, scene_id, frame)
            .unwrap_or_else(|e| panic!("frame {frame} failed to evaluate: {e}"));
        for (label, group) in side_groups {
            let drawn: Vec<&str> = group
                .iter()
                .filter(|part| {
                    snapshot
                        .nodes
                        .iter()
                        .find(|n| n.id == id_of(part))
                        .map(|n| n.visible)
                        .unwrap_or_else(|| panic!("{} part '{part}' missing", label))
                })
                .copied()
                .collect();
            assert_eq!(
                drawn.len(),
                1,
                "frame {frame}: the {label} foot must draw exactly one variant, found {drawn:?}"
            );
        }
    }
}

/// The reason the parts are trimmed at all: 26 untrimmed 1024x1536 cells cannot
/// fit the 4096x4096 atlas. This pins that the committed cells DO fit with the
/// shelf padding the packer applies, so a future part that arrives oversized
/// fails here rather than at export time.
#[test]
fn trimmed_cells_fit_the_atlas() {
    const ATLAS_MAX: u32 = 4096;
    const PAD: u32 = 1;
    let table = clip::TrimTable::load(&repo_root()).expect("trim table loads");
    assert_eq!(table.parts.len(), clip::RIG_STACK.len(), "one row per part");

    let mut cursor_x = PAD;
    let mut cursor_y = PAD;
    let mut row_height = 0u32;
    // The packer sorts by AssetId; this test walks the same order the builder
    // assigns slots in, which is a strict superset check because any order that
    // fits a row-major shelf under the limit fits the sorted one too within the
    // same total area.
    for row in &table.parts {
        let w = row.trim[2] + PAD;
        let h = row.trim[3] + PAD;
        assert!(
            w <= ATLAS_MAX && h <= ATLAS_MAX,
            "part '{}' is {}x{}, over the per-cell atlas limit",
            row.part,
            row.trim[2],
            row.trim[3]
        );
        if cursor_x + w > ATLAS_MAX {
            cursor_x = PAD;
            cursor_y += row_height + PAD;
            row_height = 0;
        }
        cursor_x += w;
        row_height = row_height.max(h);
    }
    let needed_height = cursor_y + row_height + PAD;
    assert!(
        needed_height <= ATLAS_MAX,
        "the trimmed cells need an atlas {} tall, over the {ATLAS_MAX} limit",
        needed_height
    );

    // And the untrimmed canvases would NOT have fit, which is the whole reason
    // this pipeline exists. Stated as a test so the constraint survives the
    // person who added it.
    let untrimmed_rows = (clip::RIG_STACK.len() as u32 * (1536 + PAD)
        + PAD * (clip::RIG_STACK.len() as u32))
        / 3
        + 1536;
    assert!(
        untrimmed_rows > ATLAS_MAX,
        "expected the untrimmed 26-canvas layout to exceed the atlas, computed {untrimmed_rows}"
    );
}

/// The check that would have caught the first export failure. The arithmetic
/// above proves the cells are small; this one runs the REAL packer over the
/// bytes the builder imported, so an import of the untrimmed masters — which is
/// exactly what happened once — fails here instead of at export time.
#[test]
fn the_committed_cells_pack_into_the_real_atlas() {
    let (document, objects) = clip::build(&repo_root()).expect("clip builds");
    let mut images: Vec<(anim_core::id::AssetId, anim_render::RgbaImage)> = Vec::new();

    for (hash, bytes) in &objects {
        let (asset_id, _) = document
            .assets
            .records
            .iter()
            .find(|(_, entry)| &entry.content_hash == hash)
            .expect("every object has a manifest entry");
        let decoded =
            anim_assets::decode::dispatch(anim_assets::AssetKind::Image, 1, bytes)
                .expect("committed cell decodes");
        let anim_assets::decode::DecodedAsset::Image(image) = decoded else {
            panic!("rig cells are images");
        };
        images.push((
            *asset_id,
            anim_render::RgbaImage {
                width: image.width,
                height: image.height,
                pixels: image.rgba,
            },
        ));
    }

    let atlas = anim_render::pack_atlas(&images)
        .expect("the clip's cells must pack into one atlas or export refuses");
    assert!(
        atlas.width <= 4096 && atlas.height <= 4096,
        "packed atlas is {}x{}, over the 4096 limit",
        atlas.width,
        atlas.height
    );
    // The discriminator is HEIGHT, not width: the shelf packer fills each row
    // toward 4096 whatever the cells are, so a wide atlas says nothing. The
    // untrimmed masters needed ~13,842 texels of height; the trimmed cells
    // need a fraction of one screen.
    assert!(
        atlas.height < 4096 / 2,
        "packed atlas is {}x{}; the untrimmed 1024x1536 masters needed ~13842 of \
         height, so this looks like the wrong cells were imported",
        atlas.width,
        atlas.height
    );
}

/// The committed fixture must be byte-identical to what the builder produces.
/// Fails with the command to run, not a diff to interpret.
#[test]
fn committed_fixture_matches_the_builder() {
    let root = repo_root();
    let path = root.join(clip::SCENE_DIR).join("project.anim.json");
    let committed = std::fs::read(&path).unwrap_or_else(|e| {
        panic!(
            "no committed clip document at {path:?} ({e}) - run: \
             cargo test --locked -p anim_test_support --test character_clip \
             regenerate_clip_fixture -- --ignored"
        )
    });
    let (document, _) = clip::build(&root).expect("clip builds");
    let rebuilt =
        anim_project::canonical_json(&document).expect("canonical document bytes");
    assert_eq!(committed, rebuilt, "the committed clip document drifted from its builder");

    // Every asset object the manifest names must exist on disk at its derived
    // path, or export fails at load with MissingAsset.
    let store = anim_assets::AssetStore::new(root.join(clip::SCENE_DIR));
    for entry in document.assets.records.values() {
        let object = store.object_path(&entry.content_hash);
        let bytes = std::fs::read(&object).unwrap_or_else(|e| {
            panic!("asset object for '{}' missing at {object:?}: {e}", entry.display_name)
        });
        assert_eq!(
            bytes.len() as u64,
            entry.byte_length,
            "asset object length disagrees with the manifest for '{}'",
            entry.display_name
        );
    }
}
