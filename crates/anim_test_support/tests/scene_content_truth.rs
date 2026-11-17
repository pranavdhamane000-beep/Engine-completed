//! WP22 Tier 3 (ADR-0023, T3.goldens): the five frozen benchmark scenes are
//! MANIFESTS, not scenes — and nothing anywhere had compared the manifest's
//! claimed shape with the document that backs it.
//!
//! Measured, in this file's own words: `scenes::bundle()` takes the
//! node/track/event numbers as ARGUMENTS and writes them into the manifest, while
//! the document it returns is `fixed_document(fps)` — an empty `ProjectDocument`.
//! So `test_a` claims 4 nodes / 4 tracks / 2 events over a document holding
//! **zero** of each, and `benchmarks/scenes/*/scene.frozen` carries no document at
//! all (two id lines plus the manifest JSON). The manifests disclose this
//! themselves ("Content synthesis deferred to WP12+… documents the ACCEPTANCE
//! SHAPE per §20.13"), which makes the numbers legitimate as targets. What was not
//! legitimate is that no artifact distinguished target from content, so every
//! downstream claim that says "on the frozen scene" inherits an empty one.
//!
//! This file does the verification-only half: it MEASURES content, compares it to
//! the claim, and forces any difference to be an explicit, dated waiver in
//! `tools/scene_content_waivers.txt`. When content is eventually built, the
//! mismatch either disappears (and the waiver becomes stale and fails) or moves
//! (and the waiver's recorded measurement stops matching, which also fails).

use anim_project::property::PropertyTrack;
use anim_project::scene::{EventDefinition, EventKind, NodeData, SceneData, TrackData};
use anim_test_support::scenes::{build, manifest_json, TestSceneId};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The three quantities a manifest claims, measured over a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Counts {
    nodes: u32,
    tracks: u32,
    events: u32,
}

/// Count what the document ACTUALLY holds. A "track" is a scene-level track plus
/// every node property track, because a manifest line calling keyframe channels
/// "tracks" covers both and the union is the only reading under which the claim
/// can be false in an interesting way.
fn measure(document: &anim_project::ProjectDocument) -> Counts {
    let mut c = Counts { nodes: 0, tracks: 0, events: 0 };
    for scene in document.scenes.values() {
        c.nodes += scene.nodes.len() as u32;
        c.tracks += scene.tracks.len() as u32;
        c.tracks += scene.nodes.values().map(|n| n.properties.len()).sum::<usize>() as u32;
        c.events += scene.events.len() as u32;
    }
    c
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Waiver {
    claimed: Counts,
    measured: Counts,
}

fn parse_counts(text: &str) -> Counts {
    let parts: Vec<&str> = text.trim().split('/').collect();
    assert_eq!(
        parts.len(),
        3,
        "waiver count field must be `nodes/tracks/events`, got {text:?}"
    );
    Counts {
        nodes: parts[0].trim().parse().unwrap_or_else(|e| panic!("{}: {e}", parts[0])),
        tracks: parts[1].trim().parse().unwrap_or_else(|e| panic!("{}: {e}", parts[1])),
        events: parts[2].trim().parse().unwrap_or_else(|e| panic!("{}: {e}", parts[2])),
    }
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().expect("repo root")
}

fn waivers() -> BTreeMap<String, Waiver> {
    let path = repo_root().join("tools/scene_content_waivers.txt");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{} must exist: {e}", path.display()));
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = line.split('|').map(|s| s.trim()).collect();
        assert!(
            f.len() >= 5,
            "waiver row needs scene | claimed | measured | reason | revisit, got {line:?}"
        );
        let previous = out.insert(
            f[0].to_string(),
            Waiver { claimed: parse_counts(f[1]), measured: parse_counts(f[2]) },
        );
        assert!(previous.is_none(), "duplicate waiver row for {}", f[0]);
    }
    out
}

/// THE RULE, both directions.
#[test]
fn every_scene_either_matches_its_manifest_or_is_waived_with_its_current_measurement() {
    let waivers = waivers();
    let mut report: Vec<String> = Vec::new();
    for id in TestSceneId::ALL {
        let bundle = build(id);
        let dir = id.dir_name().to_string();
        let claimed = Counts {
            nodes: bundle.manifest.node_count,
            tracks: bundle.manifest.track_count,
            events: bundle.manifest.event_count,
        };
        let measured = measure(&bundle.document);
        report.push(format!("{dir}: claimed {claimed:?} measured {measured:?}"));
        let waiver = waivers.get(&dir);
        if claimed == measured {
            assert!(
                waiver.is_none(),
                "{dir} now matches its manifest ({measured:?}) - delete its row from \
                 tools/scene_content_waivers.txt, which exists only to carry a gap"
            );
            continue;
        }
        let waiver = waiver.unwrap_or_else(|| {
            panic!(
                "{dir} claims {claimed:?} and measures {measured:?} with no waiver row. \
                 Build the content, correct the manifest, or add the row with the reason \
                 and the revisit condition."
            )
        });
        assert_eq!(
            waiver.claimed, claimed,
            "{dir}: the waiver records claimed {:?} but the manifest now says {claimed:?} \
             - the claim moved without the register moving",
            waiver.claimed
        );
        assert_eq!(
            waiver.measured, measured,
            "{dir}: the waiver records measured {:?} but the document now measures \
             {measured:?} - PARTIAL content is exactly what this row must not let \
             through quietly",
            waiver.measured
        );
    }
    // Every row must name a real scene: a renamed or deleted scene leaves a row
    // nobody can satisfy.
    let known: Vec<String> =
        TestSceneId::ALL.iter().map(|i| i.dir_name().to_string()).collect();
    for dir in waivers.keys() {
        assert!(known.contains(dir), "waiver row for unknown scene {dir}");
    }
    println!("{}", report.join("\n"));
}

/// NON-VACUITY. Every counter above is exercised on a document that HAS content;
/// without this, "measured 0/0/0" could be a struct that never reads anything, and
/// the rule above would pass for every scene forever regardless of content.
#[test]
fn the_counters_count_and_the_built_scenes_really_are_empty() {
    let mut document = build(TestSceneId::TestA).document;
    assert_eq!(
        measure(&document),
        Counts { nodes: 0, tracks: 0, events: 0 },
        "the shipped builder produced content - this test's premise (and the waiver \
         register) needs updating to match"
    );
    assert!(
        document.scenes.is_empty(),
        "the built document now carries scenes; the claim 'test_a measures 0/0/0' \
         came from an empty scene map"
    );

    let node_a = anim_core::NodeId::from_u128(0xa1);
    let node_b = anim_core::NodeId::from_u128(0xb2);
    let mut properties = BTreeMap::new();
    properties.insert("position.x".to_string(), PropertyTrack::new(None));
    let scene = SceneData {
        name: "probe".into(),
        nodes: [
            (
                node_a,
                NodeData { name: "root".into(), parent: None, asset: None, properties },
            ),
            (
                node_b,
                NodeData {
                    name: "child".into(),
                    parent: Some(node_a),
                    asset: None,
                    properties: BTreeMap::new(),
                },
            ),
        ]
        .into_iter()
        .collect(),
        tracks: [(
            anim_core::TrackId::from_u128(0xc3),
            TrackData {
                name: "combat".into(),
                target: node_a,
                layer: 0,
                property: "position.x".into(),
            },
        )]
        .into_iter()
        .collect(),
        events: [(
            anim_core::EventDefinitionId::from_u128(0xd4),
            EventDefinition {
                name: "contact".into(),
                kind: EventKind::Note,
                priority: 0,
                source: node_a,
                asset: None,
                times: Vec::new(),
                params: BTreeMap::new(),
            },
        )]
        .into_iter()
        .collect(),
        ..SceneData::default()
    };
    document.scenes.insert(anim_core::SceneId::from_u128(0xe5), scene);
    assert_eq!(
        measure(&document),
        Counts { nodes: 2, tracks: 2, events: 1 },
        "a scene with 2 nodes (one carrying 1 property track), 1 scene track and 1 \
         event definition must measure 2/2/1 - if this is not what comes back, the \
         '0/0/0' reported for all five frozen scenes measures nothing at all"
    );
}

/// The shipped fixtures vs the builder — measured, and the measurement found a
/// defect: BOTH `benchmarks/scenes/*/manifest.json` and the manifest embedded in
/// `scene.frozen` carry a `content_note` key that `SceneManifest` does not model,
/// so the fixtures are not reproducible from current code — regenerating them
/// silently deletes a documented field. (The first version of this test asserted
/// the two fixtures disagreed with each other; the run disproved that inference and
/// the assertion now pins the truth: they agree, and both exceed the model.)
/// Nothing checked any of this before, because `SceneManifest` has no
/// `deny_unknown_fields`, so the extra key is dropped silently on every load.
///
/// The assertions below PIN the state so it cannot grow or drift quietly: every
/// field the type DOES model must agree with the builder, the un-modelled set must
/// be exactly `content_note`, and the two fixtures must still agree with each
/// other. Adding a second un-modelled key, or changing a modelled value in one
/// file only, fails here.
#[test]
fn the_frozen_fixtures_are_the_builder_and_contain_no_document() {
    use serde_json::Value;
    for id in TestSceneId::ALL {
        let dir = id.dir_name();
        let bundle = build(id);
        let read = |name: &str| -> String {
            let p = repo_root().join(format!("benchmarks/scenes/{dir}/{name}"));
            std::fs::read_to_string(&p)
                .unwrap_or_else(|e| panic!("{} missing: {e}", p.display()))
        };
        let on_disk: Value =
            serde_json::from_str(&read("manifest.json")).expect("manifest.json parses");
        let from_builder: Value =
            serde_json::from_str(&manifest_json(&bundle)).expect("builder json parses");

        // (a) every modelled field agrees, by value.
        let keys: Vec<String> =
            from_builder.as_object().expect("manifest object").keys().cloned().collect();
        for key in &keys {
            assert_eq!(
                on_disk.get(key),
                from_builder.get(key),
                "{dir}: benchmarks/scenes/{dir}/manifest.json field `{key}` is not what \
                 the builder emits - the fixture and the code that claims to generate it \
                 have drifted"
            );
        }
        // (b) the un-modelled set is exactly the disclosed one.
        let extra: Vec<&String> = on_disk
            .as_object()
            .expect("manifest object")
            .keys()
            .filter(|k| !keys.contains(k))
            .collect();
        assert_eq!(
            extra,
            vec!["content_note"],
            "{dir}: manifest.json carries un-modelled keys {extra:?} besides the one \
             already recorded - a key no Rust field owns is read by nothing and is \
             dropped on every load (SceneManifest has no deny_unknown_fields)"
        );

        // (c) scene.frozen: two id lines + the SAME manifest JSON, and no document.
        let frozen = read("scene.frozen");
        let mut lines = frozen.lines();
        let project_line = lines.next().unwrap_or_default().to_string();
        let scene_line = lines.next().unwrap_or_default().to_string();
        let rest: String = lines.collect::<Vec<_>>().join("\n");
        assert_eq!(
            project_line,
            bundle.document.project_id.to_string(),
            "{dir}: scene.frozen line 1 is not the builder's project id"
        );
        assert_eq!(
            scene_line,
            bundle.scene_id.to_string(),
            "{dir}: scene.frozen line 2 is not the builder's scene id"
        );
        let embedded: Value =
            serde_json::from_str(&rest).unwrap_or_else(|e| panic!("{dir}: {e}"));
        assert!(
            embedded.get("node_count").is_some(),
            "{dir}: scene.frozen part 3 is not the manifest"
        );
        assert!(
            embedded.get("scenes").is_none() && embedded.get("nodes").is_none(),
            "{dir}: scene.frozen now embeds a document - re-read this file's emptiness \
             claims before treating it as a content fixture"
        );
        assert_eq!(
            embedded, on_disk,
            "{dir}: scene.frozen and manifest.json now disagree with each other - the \
             two fixtures are supposed to be the same manifest"
        );
        assert!(
            embedded.get("content_note").is_some()
                && from_builder.get("content_note").is_none(),
            "{dir}: the fixtures and the Rust model agree again - if `content_note` was \
             added to SceneManifest, this assertion and ADR-0023's entry are the ones to \
             retire; if it was deleted from the fixtures, say which process did it"
        );
    }
}
