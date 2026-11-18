//! WP22 Tier 3 (ADR-0023 §7 then §8): the five frozen benchmark scenes WERE
//! manifests, not scenes, and nothing anywhere had compared the manifest's
//! claimed shape with the document that backs it.
//!
//! Measured at first writing, in this file's own words: `scenes::bundle()` took
//! the node/track/event numbers as ARGUMENTS and wrote them into the manifest,
//! while the document it returned was `fixed_document(fps)` — an empty
//! `ProjectDocument`. So `test_a` claimed 4 nodes / 4 tracks / 2 events over a
//! document holding **zero** of each, and `benchmarks/scenes/*/scene.frozen`
//! carried no document at all (two id lines plus the manifest JSON). The
//! manifests disclosed this themselves ("Content synthesis deferred to WP12+…
//! documents the ACCEPTANCE SHAPE per §20.13"), which made the numbers
//! legitimate as targets. What was not legitimate is that no artifact
//! distinguished target from content, so every downstream claim that says "on
//! the frozen scene" inherited an empty one.
//!
//! Two halves, both still enforced here:
//!   * the REGISTER half — content is measured against the claim, and any
//!     difference must be an explicit row in `tools/scene_content_waivers.txt`
//!     carrying today's exact measurement, so partial content trips the gate
//!     instead of riding an old waiver. Test A and Test D have since been
//!     synthesized and their rows deleted; B, C and E remain waived.
//!   * the SHAPE half — a matching triple is not accepted on its own, because
//!     counts can be satisfied by anonymous nodes. What a §20.13 character IS
//!     (parented joints, authored tracks, in-scene event sources) is asserted,
//!     and the assertion is controlled against filler that has the right numbers.

use anim_project::property::{Easing, PropertyKey, PropertyTrack, PropertyValue};
use anim_project::scene::{EventDefinition, EventKind, NodeData, SceneData, TrackData};
use anim_test_support::scenes::{
    build, manifest_json, SceneBundle, SceneContent, SceneManifest, TestSceneId,
    PROJECT_FILE_NAME,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The three quantities a manifest claims, measured over a document.
///
/// Aliased to `anim_project::SceneCounts` — the SAME type and the SAME
/// `SceneData::counts()` the §20.7 determinism runner uses to cross-check a
/// loaded document against the manifest beside it. Two private definitions of
/// "how many tracks is that" is how a waiver register and an enforcing check
/// start disagreeing, which is the defect class ADR-0023 exists to close.
type Counts = anim_project::SceneCounts;

/// Count what the document ACTUALLY holds, summed over its scenes.
fn measure(document: &anim_project::ProjectDocument) -> Counts {
    document.scenes.values().fold(Counts { nodes: 0, tracks: 0, events: 0 }, |mut c, s| {
        let m = s.counts();
        c.nodes += m.nodes;
        c.tracks += m.tracks;
        c.events += m.events;
        c
    })
}

/// The same count over ONE scene, so the filler controls below can be proven
/// counter-LEGAL (right numbers, wrong structure) without a document wrapper.
fn measure_scene(scene: &SceneData) -> Counts {
    scene.counts()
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

/// What "content" means beyond three numbers.
///
/// `nodes: 4, tracks: 4, events: 2` is satisfied by four unparented anonymous
/// nodes, one key each, and two events pointing at nothing — a count agreement
/// bought with filler would be a worse artifact than the honest 0/0/0 it
/// replaced, because it would let the §20.7 determinism gate be re-baselined
/// onto a scene that is not a character. So the scenes that declare
/// `SceneContent::Bodies` are checked as STRUCTURES: one parentless root per
/// body, a single-child chain in the declared joint order, an authored
/// (multi-key, non-constant, valid) track on the property that joint is
/// supposed to animate, and event definitions whose source node is in the scene
/// — the last of those verified by the engine's OWN
/// `SceneData::validate_event_definitions`, not a re-statement of it.
#[test]
fn the_synthesized_scenes_are_structures_not_filler() {
    for id in TestSceneId::ALL {
        let bundle = build(id);
        let dir = id.dir_name();
        let (bodies, events) = match bundle.content {
            SceneContent::NotSynthesized => {
                assert!(
                    bundle.document.scenes.is_empty(),
                    "{dir} declares SceneContent::NotSynthesized yet the builder put a \
                     scene in the document - partial content is exactly what the waiver \
                     register must not let through quietly; update the declaration and \
                     the row together"
                );
                continue;
            }
            SceneContent::Bodies { bodies, events } => (bodies, events),
        };
        let scene_count = bundle.document.scenes.len();
        assert_eq!(
            scene_count, 1,
            "{dir}: the scene content it declares is {bodies} bodies / {events} events \
             and it built {scene_count} scene(s)"
        );
        let scene = bundle.document.scenes.get(&bundle.scene_id).unwrap_or_else(|| {
            panic!(
                "{dir}: the manifest names scene {} and the built \
                 document does not contain it",
                bundle.scene_id
            )
        });
        let duration_secs = scene_duration_secs(&bundle);
        let violations = shape_violations(scene, bodies, events, duration_secs);
        assert!(
            violations.is_empty(),
            "{dir} agrees with its manifest on the counts but not on the shape:\n  {}",
            violations.join("\n  ")
        );
        // And the production validator agrees, on the empty manifest the builder
        // legitimately uses (no event carries an asset reference).
        scene
            .validate_event_definitions(&anim_assets::AssetManifest::default())
            .unwrap_or_else(|e| {
                panic!(
                    "{dir}: the acceptance document fails the engine's own event \
                        validation: {e}"
                )
            });
    }
}

/// THE CONTROL FOR THE CONTROL. `shape_violations` is only worth anything if it
/// rejects a scene that has the right counts and the wrong structure. Each case
/// below is a filler scene that would satisfy `measured == claimed`, and each
/// must be caught for the stated reason. The first case is the inverse pin: a
/// scene built HERE (independent of `src/scenes.rs`) that IS a real chain must
/// pass, or the checker is just pattern-matching the builder's own output.
#[test]
fn the_shape_checker_rejects_filler_that_matches_the_counts() {
    // (1) a legitimately-shaped, independently-built scene passes.
    let good = Filler::good().apply();
    assert_eq!(
        shape_violations(&good, 1, 2, r(5)),
        Vec::<String>::new(),
        "a hand-built 1-body/2-event chain must be accepted - if this fails, the \
         checker is measuring the builder's identity rather than the structure"
    );

    let cases: Vec<(Filler, &str, &str)> = vec![
        (
            Filler { parented: false, ..Filler::good() },
            "flat four nodes",
            "character roots",
        ),
        (Filler { keys: 1, ..Filler::good() }, "single-key tracks", "animates nothing"),
        (Filler { distinct: false, ..Filler::good() }, "constant track", "same value"),
        (
            Filler { detached_tail: true, ..Filler::good() },
            "detached last joint",
            "0 children",
        ),
        (
            Filler { fan: true, ..Filler::good() },
            "joint parented one level too high",
            "not reachable from a root",
        ),
        (
            Filler { source_in_scene: false, ..Filler::good() },
            "event source off-scene",
            "source",
        ),
        // The one every other rule in this file accepts: correct counts, correct
        // chain, valid rationals, distinct values — authored a minute late.
        (
            Filler { beyond_duration: true, ..Filler::good() },
            "keys and markers authored outside the timeline",
            "outside the scene",
        ),
    ];
    for (filler, what, needle) in cases {
        let scene = filler.apply();
        let all = shape_violations(&scene, 1, 2, r(5));
        assert!(
            !all.is_empty(),
            "{what} has the same node/track/event counts as the real scene and the \
             shape checker accepted it"
        );
        let joined = all.join(" | ");
        assert!(
            joined.contains(needle),
            "{what} was rejected, but not for the recorded reason (looking for \
             {needle:?} in {joined})"
        );
        assert_eq!(
            measure_scene(&scene),
            Counts { nodes: 4, tracks: 4, events: 2 },
            "{what} is supposed to be a COUNTER-LEGAL filler; if it no longer counts \
             as 4/4/2 it does not prove anything about counts being insufficient"
        );
    }
}

/// The joints an acceptance body must be built from, parent-first, with the
/// property each is authored on. This is the TEST's own statement of what
/// `src/scenes.rs` calls `CHAIN`: restating it here is the point — a checker
/// that imported the builder's table would accept whatever the builder emitted.
const CHAIN: [(&str, &str); 4] = [
    ("root", "position.x"),
    ("torso", "rotation"),
    ("arm_upper", "rotation"),
    ("arm_lower", "rotation"),
];

fn r(t: i128) -> anim_core::Rational {
    anim_core::Rational::new(t, 1).expect("integral time")
}

/// Every structural reason a scene's counts could be filler. Returns nothing
/// only when the document is `bodies` single-child 4-joint chains, each joint
/// carrying one authored (multi-key, non-constant, valid) track on the property
/// it is supposed to animate, plus `events` definitions whose sources are in the
/// scene and whose occurrence times can actually be ordered.
fn shape_violations(
    scene: &SceneData,
    bodies: usize,
    events: usize,
    duration_secs: anim_core::Rational,
) -> Vec<String> {
    let mut v = Vec::new();

    // (a) a parent reference must name a node in the same scene.
    for node in scene.nodes.values() {
        if let Some(p) = node.parent {
            if !scene.nodes.contains_key(&p) {
                v.push(format!("{}: parent {p} is not in the scene", node.name));
            }
        }
    }

    // (b) one parentless root per declared body — that is what "a rig" is.
    let roots: Vec<anim_core::NodeId> =
        scene.nodes.iter().filter(|(_, n)| n.parent.is_none()).map(|(id, _)| *id).collect();
    if roots.len() != bodies {
        v.push(format!(
            "{} character roots for {bodies} bod{} - a rig has exactly one joint with no \
             parent",
            roots.len(),
            if bodies == 1 { "y" } else { "ies" }
        ));
    }

    // (c) from each root: chain order by name, exactly one child per joint, and
    //     an authored track on the joint's property.
    let mut visited: std::collections::HashSet<anim_core::NodeId> =
        std::collections::HashSet::new();
    for root in roots {
        let label = scene
            .nodes
            .get(&root)
            .and_then(|n| n.name.strip_prefix("root_"))
            .unwrap_or("<unnamed>")
            .to_string();
        let mut cur = root;
        for (depth, (joint, property)) in CHAIN.iter().enumerate() {
            let Some(node) = scene.nodes.get(&cur) else {
                v.push(format!("body {label}: joint `{joint}` has no node at all"));
                break;
            };
            let want = format!("{joint}_{label}");
            if node.name != want {
                v.push(format!("{want}: is named {:?} at depth {depth}", node.name));
            }
            if node.properties.len() != 1 {
                v.push(format!(
                    "{want}: {} property track(s) - the track count only means keyframe \
                     channels if every joint carries exactly one",
                    node.properties.len()
                ));
            }
            v.extend(track_violations(&want, property, node, duration_secs));
            visited.insert(cur);
            let kids: Vec<anim_core::NodeId> = scene
                .nodes
                .iter()
                .filter(|(_, n)| n.parent == Some(cur))
                .map(|(id, _)| *id)
                .collect();
            if depth + 1 < CHAIN.len() {
                match kids.len() {
                    1 => cur = kids[0],
                    n => {
                        v.push(format!(
                            "{want}: {n} children, expected exactly 1 - a hierarchy, not \
                             a fan and not a dead end"
                        ));
                        break;
                    }
                }
            } else if !kids.is_empty() {
                v.push(format!(
                    "{want}: the declared chain is {} deep and this joint still has {} \
                     children",
                    CHAIN.len(),
                    kids.len()
                ));
            }
        }
    }
    let unreachable: Vec<String> = scene
        .nodes
        .iter()
        .filter(|(id, _)| !visited.contains(id))
        .map(|(_, n)| n.name.clone())
        .collect();
    if !unreachable.is_empty() {
        v.push(format!(
            "{} node(s) are not reachable from a root: {}",
            unreachable.len(),
            unreachable.join(", ")
        ));
    }

    // (d) events: the declared number, on in-scene nodes, with order to test.
    if scene.events.len() != events {
        v.push(format!("{} event definitions, expected {events}", scene.events.len()));
    }
    for (id, def) in &scene.events {
        if !scene.nodes.contains_key(&def.source) {
            v.push(format!(
                "event {id} ({}): source {} is not in the scene",
                def.name, def.source
            ));
        }
        if def.times.len() < 2 {
            v.push(format!(
                "event {id} ({}): {} occurrence time(s) - canonical ORDER, which is what \
                 the §20.13 event markers are for, cannot be reproduced from fewer than 2",
                def.name,
                def.times.len()
            ));
        }
        for w in def.times.windows(2) {
            if w[1] <= w[0] {
                v.push(format!("event {id}: occurrence times not strictly increasing"));
            }
        }
        // (f) Every occurrence must fall INSIDE the scene's own duration.
        //
        // This rule exists because of a specific defect the builder had. Key and
        // event times were authored as `Rational::new(frame_index, 1)` — a frame
        // count written into a field that means SECONDS — so every key of the
        // 96-frame scene at 24 fps sat at 24 s, 48 s, 72 s and 96 s, and its two
        // events at 32 s and 64 s, in a timeline 4 s long. Nothing above noticed:
        // the counts agreed, each track still held four strictly increasing keys
        // with distinct values, each event still had two increasing times and an
        // in-scene source, and the document validated. The §20.7 runner found it
        // by doing the only thing that can find a unit error — running the real
        // schedule and observing that two completely different scenes produced
        // identical simulation hashes, because in neither scene had any authored
        // moment yet arrived (ADR-0023 §9).
        for (i, time) in def.times.iter().enumerate() {
            if *time < anim_core::Rational::zero() || *time >= duration_secs {
                v.push(format!(
                    "event {id}: occurrence {i} is at {}/{} s, outside the scene's \
                     0..{}/{} s window - a marker nobody can reach is not content, it \
                     is a counting token",
                    time.num(),
                    time.den(),
                    duration_secs.num(),
                    duration_secs.den()
                ));
            }
        }
    }
    v
}

/// A keyframe channel that cannot change anything is not content.
///
/// `duration_secs` is the scene's own timeline end; keys authored beyond it are
/// unreachable, which is the defect recorded at rule (f) of `shape_violations`.
fn track_violations(
    what: &str,
    property: &str,
    node: &NodeData,
    duration_secs: anim_core::Rational,
) -> Vec<String> {
    let mut v = Vec::new();
    let Some(track) = node.properties.get(property) else {
        v.push(format!(
            "{what}: no track authored on `{property}` (has {})",
            node.properties.keys().cloned().collect::<Vec<_>>().join(", ")
        ));
        return v;
    };
    if track.keys.len() < 2 {
        v.push(format!(
            "{what}.{property}: {} key(s); a single key animates nothing",
            track.keys.len()
        ));
    }
    if let Err(e) = track.validate() {
        v.push(format!("{what}.{property}: invalid - {e}"));
    }
    let distinct: std::collections::HashSet<String> =
        track.keys.iter().map(|k| format!("{:?}", k.value)).collect();
    if track.keys.len() > 1 && distinct.len() < 2 {
        v.push(format!(
            "{what}.{property}: all {} keys hold the same value - a constant wearing a \
             track",
            track.keys.len()
        ));
    }
    for w in track.keys.windows(2) {
        if w[1].time <= w[0].time {
            v.push(format!("{what}.{property}: key times not strictly increasing"));
        }
    }
    // Reachability, the same rule (f) that events are held to: four increasing
    // keys beyond the end of the timeline animate nothing.
    for (i, key) in track.keys.iter().enumerate() {
        if key.time < anim_core::Rational::zero() || key.time >= duration_secs {
            v.push(format!(
                "{what}.{property}: key {i} is at {}/{} s, outside the scene's 0..{}/{} s \
                 window - see rule (f) in shape_violations for how this exact defect \
                 passed every other check in this file",
                key.time.num(),
                key.time.den(),
                duration_secs.num(),
                duration_secs.den()
            ));
        }
    }
    v
}

/// The scene's own timeline end in seconds: `duration_frames` at the manifest's
/// frame rate. Rule (f) needs it, and deriving it from the manifest rather than
/// restating a window means moving a scene's duration moves the reachability
/// bound with it, instead of leaving a hard-coded 4 seconds behind.
fn scene_duration_secs(bundle: &SceneBundle) -> anim_core::Rational {
    anim_core::Rational::new(
        i128::from(bundle.manifest.duration_frames) * i128::from(bundle.manifest.fps_den),
        i128::from(bundle.manifest.fps_num),
    )
    .expect("integral scene duration at a nonzero frame rate")
}

/// A scene with the RIGHT COUNTS (4 nodes / 4 tracks / 2 events) and any chosen
/// structural defect, so the checker above can be shown rejecting each one.
#[derive(Debug, Clone, Copy)]
struct Filler {
    parented: bool,
    keys: usize,
    distinct: bool,
    detached_tail: bool,
    /// The last joint parented to the one ABOVE its real parent: every node is
    /// in the scene, every parent link is legal, and the chain is still wrong.
    fan: bool,
    source_in_scene: bool,
    /// Keys and occurrences authored at 100 s+ inside a 5 s scene: right counts,
    /// right shapes, valid rationals, and nothing reachable by an in-timeline
    /// run. This is the defect rule (f) was written for, and every other rule in
    /// this file accepts it.
    beyond_duration: bool,
}

impl Filler {
    /// The defect-free control: a real 1-body chain here, built in this file.
    fn good() -> Self {
        Filler {
            parented: true,
            keys: 3,
            distinct: true,
            detached_tail: false,
            fan: false,
            source_in_scene: true,
            beyond_duration: false,
        }
    }

    fn apply(self) -> SceneData {
        let ids: Vec<anim_core::NodeId> = (0..CHAIN.len())
            .map(|i| anim_core::NodeId::from_u128(0xf_0000 + i as u128))
            .collect();
        let mut nodes = BTreeMap::new();
        // The reachability defect moves every authored moment an hour late while
        // leaving counts, ordering and values exactly as the rules above want them.
        let late = if self.beyond_duration { 100 } else { 0 };
        for (i, (joint, property)) in CHAIN.iter().enumerate() {
            let mut track = PropertyTrack::new(Some(PropertyValue::Float(0.0)));
            for k in 0..self.keys {
                track.upsert_key(PropertyKey {
                    time: r(k as i128 + 1 + late),
                    value: PropertyValue::Float(if self.distinct {
                        k as f64 * 0.25
                    } else {
                        0.5
                    }),
                    easing: Easing::Smooth,
                });
            }
            let mut properties = BTreeMap::new();
            properties.insert((*property).to_string(), track);
            // Detaching the tail keeps the node and its track, so the counts are
            // unchanged and only the STRUCTURE gives it away.
            let linked =
                i > 0 && self.parented && !(self.detached_tail && i + 1 == CHAIN.len());
            let parent = if !linked {
                None
            } else if self.fan && i + 1 == CHAIN.len() {
                Some(ids[i - 2])
            } else {
                Some(ids[i - 1])
            };
            nodes.insert(
                ids[i],
                NodeData { name: format!("{joint}_0"), parent, asset: None, properties },
            );
        }
        let source = if self.source_in_scene {
            ids[0]
        } else {
            anim_core::NodeId::from_u128(0xdead_beef)
        };
        let events = [
            (
                anim_core::EventDefinitionId::from_u128(0xe_0000),
                EventDefinition {
                    name: "contact_0".into(),
                    kind: EventKind::Spawn,
                    priority: 0,
                    source,
                    asset: None,
                    times: vec![r(1 + late), r(2 + late)],
                    params: BTreeMap::new(),
                },
            ),
            (
                anim_core::EventDefinitionId::from_u128(0xe_0001),
                EventDefinition {
                    name: "cue_1".into(),
                    kind: EventKind::Cue,
                    priority: 1,
                    source,
                    asset: None,
                    times: vec![r(3 + late), r(4 + late)],
                    params: BTreeMap::new(),
                },
            ),
        ]
        .into_iter()
        .collect();
        SceneData { name: "filler".into(), nodes, events, ..SceneData::default() }
    }
}

/// NON-VACUITY, in three parts. Without it, "measured 0/0/0" could be a struct
/// that never reads anything and the register above would pass for every scene
/// forever regardless of content.
#[test]
fn the_counters_count_and_the_unsynthesized_scenes_really_are_empty() {
    // (1) The scenes that declare NO content must still hold none. This is the
    //     half of the waiver register that says "0/0/0", and it is now a claim
    //     about a builder that CAN synthesize content.
    for id in [TestSceneId::TestB, TestSceneId::TestC, TestSceneId::TestE] {
        let bundle = build(id);
        assert!(
            bundle.document.scenes.is_empty(),
            "{} measures 0/0/0 in tools/scene_content_waivers.txt but now carries \
             scenes - partial content must trip the register, not ride an old row",
            id.dir_name()
        );
        assert_eq!(
            measure(&bundle.document),
            Counts { nodes: 0, tracks: 0, events: 0 },
            "{} is waived as empty; the waiver's measured triple is now wrong",
            id.dir_name()
        );
    }
    // (2) The scenes that declare content must measure NONZERO and agree with
    //     their own manifests - which is what proves the counters read something.
    for id in [TestSceneId::TestA, TestSceneId::TestD] {
        let bundle = build(id);
        let m = measure(&bundle.document);
        assert!(
            m.nodes > 0 && m.tracks > 0 && m.events > 0,
            "{} declares SceneContent::Bodies and measured {m:?}",
            id.dir_name()
        );
        assert_eq!(
            m,
            Counts {
                nodes: bundle.manifest.node_count,
                tracks: bundle.manifest.track_count,
                events: bundle.manifest.event_count
            },
            "{} built content that does not match its manifest",
            id.dir_name()
        );
    }

    // (3) The counters on a document nobody would mistake for either case: 2
    //     nodes (one carrying 1 property track), 1 scene track, 1 event.
    let mut document = build(TestSceneId::TestB).document;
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
    document.scenes.insert(anim_core::SceneId::from_u128(0xe5), scene.clone());
    assert_eq!(
        measure(&document),
        Counts { nodes: 2, tracks: 2, events: 1 },
        "a scene with 2 nodes (one carrying 1 property track), 1 scene track and 1 \
         event definition must measure 2/2/1 - if this is not what comes back, the \
         '0/0/0' reported for the waived scenes measures nothing at all"
    );
    // and the shape checker must reject it too: it is 2/2/1, not a character.
    assert!(
        !shape_violations(&scene, 1, 1, r(4)).is_empty(),
        "the probe scene is two nodes and an empty-key track; accepting it as a body \
         would mean the shape check is decorative"
    );
}

/// The fixtures vs the code that claims to generate them. The measurement this
/// file first made found a defect: BOTH `benchmarks/scenes/*/manifest.json` and
/// the manifest embedded in `scene.frozen` carried a `content_note` key that
/// `SceneManifest` did not model — regenerating a fixture silently deleted a
/// documented field, and no load path could tell it had gone (the first version
/// of this test guessed the two fixtures disagreed with each other; the run
/// disproved that: they agreed, and both exceeded the model).
///
/// FIXED in the direction Tier 3 has gone everywhere else: the key is DELETED
/// from all ten files and `SceneManifest` now carries `deny_unknown_fields`, so
/// an un-modelled key is a typed load error instead of a silent drop. Assertion
/// (d) below proves that guard is live rather than decorative. Nothing was lost
/// with the prose: the acceptance shape is now stated where it is ENFORCED —
/// `SceneContent` in the builder and `tools/scene_content_waivers.txt` in the
/// register, both of which a test reads.
///
/// What is pinned here is REPRODUCIBILITY, byte for byte. A future edit to a
/// manifest file that is not also an edit to the code fails, and so does the
/// reverse.
#[test]
fn the_frozen_fixtures_are_byte_identical_to_the_builder() {
    for id in TestSceneId::ALL {
        let dir = id.dir_name();
        let bundle = build(id);
        let read = |name: &str| -> String {
            let p = repo_root().join(format!("benchmarks/scenes/{dir}/{name}"));
            std::fs::read_to_string(&p)
                .unwrap_or_else(|e| panic!("{} missing: {e}", p.display()))
        };

        // (a) manifest.json IS the builder's serialization — not "equivalent in
        //     the fields we thought to compare", but the same bytes.
        let on_disk = read("manifest.json");
        let emitted = manifest_json(&bundle);
        assert!(
            !on_disk.contains('\r'),
            "{dir}: manifest.json arrived with CRLF. The `eol=lf` pin in .gitattributes \
             is what keeps this byte comparison honest on a core.autocrlf checkout - fix \
             the pin, do NOT normalize the comparison and call the false red solved"
        );
        assert_eq!(
            on_disk, emitted,
            "{dir}: benchmarks/scenes/{dir}/manifest.json is not what `manifest_json()` \
             emits. Fixture text and generating code have drifted; whichever side you \
             fix, the other must be regenerated, not hand-edited.\n--- file:\n{on_disk}\n\
             --- builder:\n{emitted}"
        );

        // (b) it loads back into the model and round-trips to the same bytes, so
        //     the Rust type is a complete description of the fixture.
        let parsed: SceneManifest = serde_json::from_str(&on_disk)
            .unwrap_or_else(|e| panic!("{dir}: the committed fixture does not load: {e}"));
        assert_eq!(
            parsed, bundle.manifest,
            "{dir}: the fixture deserializes into a SceneManifest that is not the one \
             the builder made"
        );
        assert_eq!(
            serde_json::to_string_pretty(&parsed).expect("re-serialize"),
            on_disk,
            "{dir}: loading and re-saving the fixture does not reproduce the file, so \
             the model and the artifact are not the same document"
        );

        // (c) scene.frozen is exactly what the §20.7 helper writes for it — and
        //     the helper's text is still project id / scene id / manifest, with no
        //     document anywhere. THAT is why the content above does not reach the
        //     determinism runner yet (task #12), and calling the helper here rather
        //     than re-typing its format string is what makes "the committed fixture
        //     and the code that regenerates it are one artifact" a measurement
        //     instead of two copies of the same expression.
        let frozen = read("scene.frozen");
        let tmp = tempfile::tempdir().expect("tempdir for the frozen-scene helper");
        let written = anim_test_support::determinism::frozen_scene_path(tmp.path(), id)
            .unwrap_or_else(|e| panic!("{dir}: the §20.7 helper refused: {e}"));
        let helper_text = std::fs::read_to_string(&written)
            .unwrap_or_else(|e| panic!("{} unreadable: {e}", written.display()));
        assert_eq!(
            helper_text, frozen,
            "{dir}: what `determinism::frozen_scene_path()` writes is not the committed \
             scene.frozen - the gate's fixture and the code that regenerates it have \
             forked, so one of them is not the artifact the determinism step reads"
        );
        let expected =
            format!("{}\n{}\n{}", bundle.document.project_id, bundle.scene_id, emitted);
        assert_eq!(
            helper_text, expected,
            "{dir}: the §20.7 helper no longer emits project id / scene id / manifest. \
             The document is deliberately a SIBLING file (assertion (e)), so if it ever \
             moves inside this text the fixture format changed twice in one commit and \
             crates/anim_headless/src/determinism.rs, this file and tools/verify_release.ps1 \
             all have to be re-read together."
        );
        let embedded: serde_json::Value = serde_json::from_str(&emitted).expect("manifest");
        assert!(
            embedded.get("scenes").is_none() && embedded.get("nodes").is_none(),
            "{dir}: the fixture now embeds a document - re-read this file's emptiness \
             claims and task #12 before treating it as a content fixture"
        );

        // (d) THE GUARD IS LIVE. Plant the deleted key back into the text and the
        //     load must REFUSE it. (The plant is checked before the verdict,
        //     because a substitution that silently does not apply has twice
        //     turned a red into a false green in this pass.)
        let polluted = on_disk.replace(
            "\"pcm_tolerance\": 0\n}",
            "\"pcm_tolerance\": 0,\n  \"content_note\": \"planted\"\n}",
        );
        assert_ne!(
            polluted, on_disk,
            "{dir}: the pollution plant did not apply - this control proves nothing \
             until that is fixed"
        );
        let err = serde_json::from_str::<SceneManifest>(&polluted)
            .expect_err("an un-modelled key must be a typed refusal, not a silent drop");
        assert!(
            err.to_string().contains("content_note"),
            "{dir}: the refusal did not name the key it objects to: {err}"
        );

        // (e) the DOCUMENT artifact. `scene.frozen` is deliberately still metadata
        //     (assertion above), so the content reaches the §20.7 runner through the
        //     sibling file the same helper writes. Pinned byte-for-byte for the same
        //     reason as the manifest: these files are generated, never hand-edited.
        let document_disk = read(PROJECT_FILE_NAME);
        let document_emitted = anim_test_support::scenes::project_json(&bundle);
        assert_eq!(
            document_disk, document_emitted,
            "{dir}: {dir}/{} is not what `project_json()` emits - the document the \
             determinism runner loads has drifted from the builder that is supposed to \
             produce it. Regenerate with the ignored test below, review the diff, do not \
             edit the file.",
            PROJECT_FILE_NAME
        );
        // And it is loadable by the production loader, which validates and
        // schema-gates: a fixture the runner cannot load is caught here rather
        // than at the gate step.
        let loaded = anim_project::load_document(
            &repo_root().join(format!("benchmarks/scenes/{dir}/{}", PROJECT_FILE_NAME)),
        )
        .unwrap_or_else(|e| panic!("{dir}: the committed document does not load: {e}"));
        let holds_scene = loaded.scenes.contains_key(&bundle.scene_id);
        match bundle.content {
            SceneContent::NotSynthesized => assert!(
                !holds_scene,
                "{dir} is waived as content-free yet its committed document now holds \
                 the scene - that is task #14 landing, and the waiver row plus the \
                 runner's refusal test both have to move with it"
            ),
            SceneContent::Bodies { .. } => {
                assert!(
                    holds_scene,
                    "{dir} declares content and the committed document \
                     lost it"
                );
                let counts = loaded.scenes[&bundle.scene_id].counts();
                assert_eq!(
                    counts,
                    Counts {
                        nodes: bundle.manifest.node_count,
                        tracks: bundle.manifest.track_count,
                        events: bundle.manifest.event_count
                    },
                    "{dir}: the LOADED document disagrees with the manifest the runner \
                     cross-checks against - the runner would refuse this fixture"
                );
            }
        }
    }
}

/// REGENERATION, for a human to run on purpose.
///
/// The committed acceptance fixtures are generated artifacts, so the way to
/// change them is to change the builder and re-run this — not to hand-edit JSON.
/// It is `#[ignore]`d so a normal suite run cannot rewrite tracked files, and
/// `benchmarks/scenes/*/…` is byte-pinned by the test above, so an uncommitted
/// regeneration shows up immediately as a red.
///
/// Deliberately NOT wired into the release gate: an automated step that rewrites
/// its own input could always make itself pass.
#[test]
#[ignore = "rewrites tracked fixtures in benchmarks/scenes/ - run explicitly, then \
            review the diff"]
fn regenerate_frozen_fixtures() {
    for id in TestSceneId::ALL {
        let dir = repo_root().join(format!("benchmarks/scenes/{}", id.dir_name()));
        std::fs::create_dir_all(&dir).expect("fixture directory exists");
        let tmp = tempfile::tempdir().expect("tempdir");
        // Generate through the production helper, then copy the two artifacts in.
        // Going via `frozen_scene_path` (rather than writing the format string
        // here) is what keeps the helper as the single definition of the format.
        let written = anim_test_support::determinism::frozen_scene_path(tmp.path(), id)
            .expect("helper wrote the fixture");
        let from = written.parent().expect("fixture directory");
        for name in ["scene.frozen", PROJECT_FILE_NAME] {
            std::fs::copy(from.join(name), dir.join(name))
                .unwrap_or_else(|e| panic!("copying {name} into {}: {e}", dir.display()));
        }
    }
}
