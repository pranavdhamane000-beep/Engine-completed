//! WP21 chunk 1 validation (spec §43): dope-sheet/X-sheet purity,
//! determinism, cache integrity and view agreement.

mod common;

use anim_editor::timing::{
    derive_dope_sheet, resolve_selection, ChannelRole, KeyHandle, KeyOrigin,
    TimingViewCache, ViewConfig, XSheetFilter, XSheetView,
};
use anim_project::schema::AnnotationId;
use common::*;

fn digest_of(doc: &anim_project::ProjectDocument) -> anim_assets::ContentHash {
    anim_project::schema::document_hash(doc).expect("valid document")
}

#[test]
fn five_hundred_derives_never_change_the_document_digest() {
    let document = build_document();
    let before = digest_of(&document);
    let config = fixture_config();
    let mut model_digests = Vec::new();
    for _ in 0..500 {
        let model = derive_dope_sheet(&document, document.revision(), &config)
            .expect("derive succeeds");
        model_digests.push(model.model_digest());
    }
    let after = digest_of(&document);
    assert_eq!(before, after, "read-only views must never mutate the document");
    // Every derive produced the identical model.
    assert!(model_digests.windows(2).all(|w| w[0] == w[1]));
}

#[test]
fn rows_cover_every_channel_source_with_correct_roles() {
    let document = build_document();
    let config = fixture_config();
    let model = derive_dope_sheet(&document, document.revision(), &config).unwrap();

    let role_of = |name: &str| -> Option<ChannelRole> {
        model.rows.iter().find(|r| r.name == name).map(|r| r.channel.role)
    };
    assert_eq!(role_of("opacity"), Some(ChannelRole::Property));
    assert_eq!(role_of("translation_x"), Some(ChannelRole::Camera));
    assert_eq!(role_of("camera"), Some(ChannelRole::Camera));
    assert_eq!(
        role_of("action.spine.rotation"),
        Some(ChannelRole::Action),
        "action-prefixed tracks take the Action role"
    );
    let face_rows: Vec<_> =
        model.rows.iter().filter(|r| r.channel.role == ChannelRole::Face).collect();
    assert_eq!(face_rows.len(), 1, "only channel 0 is keyed");
    assert!(face_rows[0].name.starts_with("face.00.brow_inner_up"));

    // Bake provenance marks the two action keys Generated; the manual
    // adjustment (same times here) is indistinguishable ONLY when present
    // in the record — opacity keys are all Authored.
    let action = model.rows.iter().find(|r| r.name == "action.spine.rotation").unwrap();
    assert!(action.keys.iter().all(|k| k.origin == KeyOrigin::Generated));
    let opacity = model.rows.iter().find(|r| r.name == "opacity").unwrap();
    assert!(opacity.keys.iter().all(|k| k.origin == KeyOrigin::Authored));

    // Subframe key: 601/576 s at 24 fps → frame 25, subframe 1/24 exactly.
    let off_grid = opacity.keys.iter().find(|k| k.time == rat(601, 576)).unwrap();
    assert_eq!(off_grid.frame, fp_sub(25, 1, 24));
    assert!(!off_grid.flags.contains(anim_editor::timing::KeyFlags::ON_FRAME));
}

#[test]
fn blocks_pair_keys_with_step_holds_and_tails() {
    let document = build_document();
    let config = fixture_config();
    let model = derive_dope_sheet(&document, document.revision(), &config).unwrap();
    let opacity = model.rows.iter().find(|r| r.name == "opacity").unwrap();
    assert_eq!(opacity.keys.len(), 3);
    let row_blocks: Vec<_> = model.blocks.iter().filter(|b| b.row == opacity.id).collect();
    // 2 interior + 1 tail. Key times 0, 601/576, 2 s → 0, 25+1/24, 48.
    assert_eq!(row_blocks.len(), 3);
    assert_eq!(row_blocks[0].start, fp(0));
    assert_eq!(row_blocks[0].end, fp_sub(25, 1, 24));
    assert_eq!(row_blocks[1].start, fp_sub(25, 1, 24));
    assert_eq!(row_blocks[1].end, fp(48));
    // The Step-eased off-grid key is keys[1]; its outgoing segment holds.
    assert!(!row_blocks[0].hold, "first key is Linear");
    assert!(row_blocks[1].hold, "Step-eased key must mark its block hold");
    assert!(row_blocks[2].tail);
    assert_eq!(row_blocks[2].start, row_blocks[2].end, "tail pins end=start");
    // Every row with N keys has exactly N blocks (N-1 interior + tail),
    // rows with 1 key have only the tail, empty rows none.
    for row in &model.rows {
        let n = model.blocks.iter().filter(|b| b.row == row.id).count();
        let expected = if row.keys.is_empty() { 0 } else { row.keys.len() };
        assert_eq!(n, expected, "block count for row {}", row.name);
    }
}

#[test]
fn markers_merge_persisted_cuts_and_generated_provenance() {
    let document = build_document();
    let config = fixture_config();
    let model = derive_dope_sheet(&document, document.revision(), &config).unwrap();

    use anim_editor::timing::MarkerViewOrigin::*;
    let has = |origin: _, tick: i64| {
        model.markers.iter().any(|m| m.origin == origin && m.tick == fp(tick))
    };
    assert!(has(Manual, 10), "persisted manual marker at frame 10");
    assert!(has(Generated, 12), "persisted generated marker at frame 12");
    assert!(has(Cut, 6), "scene Cut marker at frame 6");
    // Walk anchor is frame 4 (template default duration 32): leg
    // transitions must appear as derived Phase markers inside the window.
    let phases: Vec<_> = model
        .markers
        .iter()
        .filter(|m| m.origin == Phase)
        .map(|m| m.tick.frame())
        .collect();
    assert!(!phases.is_empty(), "WP20 leg boundaries resolve into phase markers");
    assert!(phases.iter().all(|f| (4..=35).contains(f)));
    // Markers canonically sorted, ids unique.
    assert!(model.markers.windows(2).all(|w| w[0] <= w[1] && w[0].id != w[1].id));
}

#[test]
fn dismissed_annotations_hide_unhide_by_config() {
    let document = build_document();
    let config = fixture_config();
    let model = derive_dope_sheet(&document, document.revision(), &config).unwrap();
    assert_eq!(model.annotations, vec![AnnotationId::from_u64(1)]);

    let mut show_all = config;
    show_all.hide_dismissed_annotations = false;
    let model2 = derive_dope_sheet(&document, document.revision(), &show_all).unwrap();
    assert_eq!(
        model2.annotations,
        vec![AnnotationId::from_u64(1), AnnotationId::from_u64(2)]
    );
    // The config difference must be visible in the digest (cache safety).
    assert_ne!(config.digest(), show_all.digest());
}

#[test]
fn role_filters_produce_strict_subsets_and_distinct_digests() {
    let document = build_document();
    let full = fixture_config();
    let full_model = derive_dope_sheet(&document, document.revision(), &full).unwrap();

    let mut faces_only = full;
    faces_only.include_property = false;
    faces_only.include_action = false;
    faces_only.include_camera = false;
    let face_model =
        derive_dope_sheet(&document, document.revision(), &faces_only).unwrap();
    assert!(!face_model.rows.is_empty());
    assert!(face_model.rows.iter().all(|r| r.channel.role == ChannelRole::Face));
    assert!(face_model.rows.len() < full_model.rows.len());
    assert_ne!(full.digest(), faces_only.digest());
}

#[test]
fn stale_revision_is_rejected_not_silently_read() {
    let document = build_document();
    let config = fixture_config();
    let stale = anim_core::Revision(document.revision.0 + 5);
    let err = derive_dope_sheet(&document, stale, &config).unwrap_err();
    assert!(matches!(err, anim_editor::timing::TimingError::Validation(_)));
}

#[test]
fn cache_hits_return_the_identical_model_and_misses_derive_fresh() {
    let document = build_document();
    let config = fixture_config();
    let mut cache = TimingViewCache::new();

    let first = cache.dope_sheet(&document, document.revision(), &config).unwrap();
    let second = cache.dope_sheet(&document, document.revision(), &config).unwrap();
    assert!(std::sync::Arc::ptr_eq(&first, &second), "cache hit reuses the Arc");
    assert_eq!(cache.counters(), (1, 1));

    // A cacheless derive is equal to the cached model.
    let fresh = derive_dope_sheet(&document, document.revision(), &config).unwrap();
    assert_eq!(fresh.model_digest(), first.model_digest());

    // Different config => different key => miss.
    let mut other = config;
    other.xsheet_filter = XSheetFilter::KeyChangesOnly;
    let _ = cache.dope_sheet(&document, document.revision(), &other).unwrap();
    assert_eq!(cache.counters(), (1, 2));
    assert_eq!(cache.len(), 2);
}

#[test]
fn cache_eviction_is_deterministic_and_bounded() {
    let document = build_document();
    let base = fixture_config();
    let mut cache = TimingViewCache::with_capacity(2);
    // 4 distinct configs (vary the window end deterministically).
    for extra in 0..4i64 {
        let mut config = base;
        config.end = fp(40 + extra);
        cache.dope_sheet(&document, document.revision(), &config).unwrap();
    }
    assert_eq!(cache.len(), 2, "capacity holds");
    // The two survivors are re-derivable and equal to fresh derives.
    for extra in 2..4i64 {
        let mut config = base;
        config.end = fp(40 + extra);
        let key = anim_editor::timing::cache_key(&document, &config).unwrap();
        let cached = cache.get(&key).expect("recent config still cached");
        let fresh = derive_dope_sheet(&document, document.revision(), &config).unwrap();
        assert_eq!(cached.model_digest(), fresh.model_digest());
    }
}

#[test]
fn xsheet_shares_the_model_and_reports_changes_vs_holds() {
    let document = build_document();
    let config = fixture_config();
    let model = derive_dope_sheet(&document, document.revision(), &config).unwrap();
    let sheet = XSheetView::from_model(&model, &config).unwrap();

    // One entry per frame in the window, ordered.
    assert_eq!(sheet.frames.len(), 51);
    assert_eq!(sheet.frames[0].frame, fp(0));
    assert_eq!(sheet.frames[50].frame, fp(50));

    // Opacity keys sit at frames 0, 25+1/24, 48: the off-grid key first
    // displays on frame 26 (the first whole output frame ≥ its position).
    let opacity = model.rows.iter().find(|r| r.name == "opacity").unwrap();
    let at0 = sheet
        .frames
        .iter()
        .find(|f| f.frame == fp(0))
        .unwrap()
        .sources
        .iter()
        .find(|s| s.row == opacity.id)
        .unwrap();
    assert!(at0.change && !at0.hold);
    assert_eq!(at0.key, opacity.keys[0].key);
    let at48 = sheet
        .frames
        .iter()
        .find(|f| f.frame == fp(48))
        .unwrap()
        .sources
        .iter()
        .find(|s| s.row == opacity.id)
        .unwrap();
    assert!(at48.change, "frame 48 hosts the third key");
    let at26 = sheet
        .frames
        .iter()
        .find(|f| f.frame == fp(26))
        .unwrap()
        .sources
        .iter()
        .find(|s| s.row == opacity.id)
        .unwrap();
    assert!(at26.change, "the off-grid key changes on frame 26 (its ceil)");
    assert_eq!(at26.key, opacity.keys[1].key);
    // Frame 1 holds the first key; frame 25 still displays it (the
    // off-grid key sits inside frame 25, not yet shown).
    let at1 = sheet
        .frames
        .iter()
        .find(|f| f.frame == fp(1))
        .unwrap()
        .sources
        .iter()
        .find(|s| s.row == opacity.id)
        .unwrap();
    assert!(!at1.change && at1.hold, "frame 1 holds the frame-0 source");
    assert_eq!(at1.key, opacity.keys[0].key);
    let at25 = sheet
        .frames
        .iter()
        .find(|f| f.frame == fp(25))
        .unwrap()
        .sources
        .iter()
        .find(|s| s.row == opacity.id)
        .unwrap();
    assert!(
        !at25.change && at25.hold && at25.key == opacity.keys[0].key,
        "frame 25 displays the frame-0 source; the 25+1/24 key appears at 26"
    );
    // The Step hold block 25+1/24→48 exposes a stepped hold at frame 26.
    assert!(at26.stepped, "the Step key at 25+1/24 exposes a stepped hold");

    // Every key changes on exactly one frame (its floor) — one displayed
    // source per row per frame — so in-window change cells = in-window keys.
    let expected_changes: usize = model
        .rows
        .iter()
        .map(|r| r.keys.iter().filter(|k| k.frame.frame() <= 50).count())
        .sum();
    assert_eq!(sheet.change_cells(), expected_changes);

    // Filters only REMOVE frames, never alter surviving cell content.
    let config_changes =
        ViewConfig { xsheet_filter: XSheetFilter::KeyChangesOnly, ..config };
    let changes_only = XSheetView::from_model(&model, &config_changes).unwrap();
    assert!(changes_only.frames.len() < sheet.frames.len());
    for frame in &changes_only.frames {
        assert!(frame.sources.iter().any(|s| s.change));
        let full_frame = sheet
            .frames
            .iter()
            .find(|f| f.frame == frame.frame)
            .expect("filtered frame exists in the full view");
        assert_eq!(&full_frame.sources, &frame.sources);
    }
}

#[test]
fn selection_resolution_splits_live_from_stale() {
    let document = build_document();
    let config = fixture_config();
    let model = derive_dope_sheet(&document, document.revision(), &config).unwrap();

    let opacity = model.rows.iter().find(|r| r.name == "opacity").unwrap();
    let live_a = KeyHandle { row: opacity.id, key: opacity.keys[0].key };
    let live_b = KeyHandle { row: opacity.id, key: opacity.keys[2].key };
    let stale =
        KeyHandle { row: opacity.id, key: anim_project::StableId::from_u64(0xDEAD_BEEF) };
    let out = resolve_selection(
        &model,
        &[live_b, live_a, stale, live_a], // shuffled + duplicated input
    );
    let mut expected_live = vec![live_a, live_b];
    expected_live.sort_unstable();
    expected_live.dedup();
    assert_eq!(out.live, expected_live, "canonical (sorted, deduped) order");
    assert_eq!(out.stale, vec![stale]);

    // Cross-row key ids never resolve (row must match, not just key id).
    let face = model.rows.iter().find(|r| r.channel.role == ChannelRole::Face).unwrap();
    let mismatch = KeyHandle { row: face.id, key: opacity.keys[0].key };
    let out2 = resolve_selection(&model, &[mismatch]);
    assert!(out2.live.is_empty() && out2.stale == vec![mismatch]);
}

#[test]
fn camera_property_names_are_the_scene_hierarchy_constants() {
    use anim_core::{NodeId, SceneId};
    // Single source of truth (WP21 repair): the editor must not keep a
    // hand-copied list that drifts from what anim_scene actually reads.
    let expected = [
        anim_scene::hierarchy::PROPERTY_CAMERA,
        anim_scene::hierarchy::PROPERTY_CAMERA_ZOOM,
        anim_scene::hierarchy::PROPERTY_TRANSLATION_X,
        anim_scene::hierarchy::PROPERTY_TRANSLATION_Y,
        anim_scene::hierarchy::PROPERTY_ROTATION,
        anim_scene::hierarchy::PROPERTY_SCALE_X,
        anim_scene::hierarchy::PROPERTY_SCALE_Y,
        anim_scene::hierarchy::PROPERTY_Z,
    ];
    assert_eq!(
        anim_editor::timing::CAMERA_PROPERTY_NAMES.as_slice(),
        expected.as_slice(),
        "camera row classification must use exactly the anim_scene properties"
    );
    // Camera-ness roles: a scale/zoom track on the camera node is camera
    // data (the old 5-name list silently classified it as plain Property).
    let document = build_document();
    let mut seeded = document.clone();
    {
        let scene = seeded.scenes.get_mut(&SceneId::from_u128(SCENE_ID_U128)).unwrap();
        let cam = scene.nodes.get_mut(&NodeId::from_u128(NODE_CAM_U128)).unwrap();
        let mut track = anim_project::property::PropertyTrack::new(Some(
            anim_project::property::PropertyValue::Float(1.0),
        ));
        track.upsert_key(anim_project::property::PropertyKey {
            time: rat(0, 1),
            value: anim_project::property::PropertyValue::Float(1.0),
            easing: anim_project::property::Easing::Linear,
        });
        cam.properties.insert("scale_x".to_string(), track);
    }
    let model = derive_dope_sheet(&seeded, seeded.revision(), &fixture_config()).unwrap();
    let scale = model.rows.iter().find(|r| r.name == "scale_x").expect("row present");
    assert_eq!(
        scale.channel.role,
        ChannelRole::Camera,
        "scale_x on a camera node must classify as Camera, not Property"
    );
}

#[test]
fn pathological_windows_are_refused_not_hung() {
    use anim_core::SceneId;
    use anim_editor::timing::{measure_phases, MAX_WINDOW_FRAMES};
    let document = build_document();
    let scene = SceneId::from_u128(SCENE_ID_U128);
    let huge_end = fp(1_000_000);
    let huge = ViewConfig { start: fp(0), end: huge_end, ..fixture_config() };
    assert!(
        matches!(huge.validate(), Err(anim_editor::timing::TimingError::Validation(_))),
        "ViewConfig must reject a span beyond MAX_WINDOW_FRAMES ({MAX_WINDOW_FRAMES})"
    );
    assert!(
        matches!(
            derive_dope_sheet(&document, document.revision(), &huge),
            Err(anim_editor::timing::TimingError::Validation(_))
        ),
        "the dope-sheet route must refuse, never grind per-frame resolutions"
    );
    // The X-sheet is the same windowed view: it must enforce the bound
    // itself and not rely on the caller having validated the config.
    let ok = fixture_config();
    let model = derive_dope_sheet(&document, document.revision(), &ok).unwrap();
    assert!(
        matches!(
            XSheetView::from_model(&model, &huge),
            Err(anim_editor::timing::TimingError::Validation(_))
        ),
        "XSheetView::from_model must validate the config window (honest contract)"
    );
    // Phase measurement resolves per frame too: the same window bound
    // applies to its direct start/end arguments.
    assert!(
        matches!(
            measure_phases(&document, scene, fp(0), huge_end),
            Err(anim_editor::timing::TimingError::Validation(_))
        ),
        "measure_phases must refuse a pathological window"
    );
    // A legal window at exactly the bound still derives (no off-by-one).
    let legal =
        ViewConfig { start: fp(0), end: fp(MAX_WINDOW_FRAMES - 1), ..fixture_config() };
    assert!(
        legal.validate().is_ok(),
        "a window of exactly MAX_WINDOW_FRAMES frames is legal"
    );
    assert!(
        matches!(
            ViewConfig { end: fp(MAX_WINDOW_FRAMES), ..legal }.validate(),
            Err(anim_editor::timing::TimingError::Validation(_))
        ),
        "one frame beyond the bound is refused"
    );
}
