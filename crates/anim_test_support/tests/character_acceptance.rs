//! WP23 Task 09 acceptance: real contact locks, flight clearance, landing
//! recovery, exact review frames, and independent mutation plants.

use anim_actions::types::{ActionClip, BakeContext, LoopMode, ParamsMap};
use anim_actions::{
    bake_digest, bake_mechanic, resolve_action_phase, ActionPhaseLeg, ActionTick,
    MechanicLibrary,
};
use anim_core::{FramePos, NodeId, Rational};
use anim_project::{ProjectDocument, SceneData};
use anim_render::draw_bones::apply_character_attachments;
use anim_render::{draw_list, PreviousFrameState, RenderQuality};
use anim_scene::snapshot::SceneSnapshot;
use anim_scene::SceneEvaluator;
use anim_sim::state::SimulationFrame;
use anim_sim::{seek, step_once, SimTick, SimulationContext};
use anim_test_support::scenes::clip;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const TICKS_PER_FRAME: u32 = 4;
const REVIEW_FRAMES: [(&str, i64); 6] = [
    ("planted", 2),
    ("passing", 15),
    ("running", 30),
    ("airborne", 86),
    ("touchdown", 96),
    ("recovered", 118),
];
const ARTICULATED: [&str; 15] = [
    "upper_torso_collar",
    "pelvis",
    "head_neck",
    "thigh_near",
    "shin_near",
    "foot_near",
    "thigh_far",
    "shin_far",
    "foot_far",
    "upper_arm_near",
    "forearm_near",
    "hand_near",
    "upper_arm_far",
    "forearm_far",
    "hand_far",
];

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().expect("repo root")
}

fn document() -> ProjectDocument {
    let (mut document, _) = clip::build(&repo_root()).expect("clip builds");
    document.simulation.ticks_per_frame = TICKS_PER_FRAME;
    document
}

fn scene(document: &ProjectDocument) -> &SceneData {
    &document.scenes[&clip::scene_id()]
}

fn node_id(scene: &SceneData, name: &str) -> NodeId {
    *scene.nodes.iter().find(|(_, node)| node.name == name).expect(name).0
}

fn binding_bone_for_part(part: &str) -> &'static str {
    if let Some(part) = ARTICULATED.iter().copied().find(|candidate| *candidate == part) {
        return part;
    }
    let base = part
        .strip_suffix("_heel_contact")
        .or_else(|| part.strip_suffix("_toe_off"))
        .unwrap_or(part);
    if let Some(base) = ARTICULATED.iter().copied().find(|candidate| *candidate == base) {
        return base;
    }
    let mut parent = clip::RIG_STACK
        .iter()
        .find(|rig| rig.part == part)
        .expect(part)
        .parent
        .expect("decorative parent");
    while !ARTICULATED.contains(&parent) {
        parent = clip::RIG_STACK
            .iter()
            .find(|rig| rig.part == parent)
            .and_then(|rig| rig.parent)
            .expect("articulated ancestor");
    }
    parent
}

fn sole_offsets() -> BTreeMap<String, [f64; 2]> {
    use anim_assets::decode::{dispatch, DecodedAsset};
    use anim_assets::AssetKind;

    let root = repo_root();
    let table = clip::TrimTable::load(&root).expect("trim table");
    let mut offsets = BTreeMap::new();
    for side in ["foot_near", "foot_far"] {
        let ankle = table.row(side).expect("ankle");
        for suffix in ["", "_heel_contact", "_toe_off"] {
            let variant = format!("{side}{suffix}");
            let path = root
                .join(clip::SCENE_DIR)
                .join(clip::TRIMMED_SUBDIR)
                .join(format!("{variant}.png"));
            let bytes = std::fs::read(path).expect("foot variant");
            let image = match dispatch(AssetKind::Image, 1, &bytes).expect("decode foot") {
                DecodedAsset::Image(image) => image,
                DecodedAsset::Audio(_) => panic!("foot variant decoded as audio"),
            };
            let bottom = (0..image.height)
                .rev()
                .find(|y| {
                    (0..image.width)
                        .any(|x| image.rgba[((y * image.width + x) * 4) as usize + 3] > 32)
                })
                .expect("opaque sole");
            let sole_x: Vec<u32> = (0..image.width)
                .filter(|x| image.rgba[((bottom * image.width + x) * 4) as usize + 3] > 32)
                .collect();
            let contact_x = sole_x.iter().sum::<u32>() as f64 / sole_x.len() as f64;
            let row = table.row(&variant).expect("foot variant");
            offsets.insert(
                variant,
                [
                    (f64::from(row.trim[0]) + contact_x - f64::from(ankle.pivot[0]))
                        * clip::UNITS_PER_PIXEL
                        * clip::CLIP_SCALE,
                    (f64::from(row.trim[1]) + f64::from(bottom)
                        - f64::from(ankle.pivot[1]))
                        * clip::UNITS_PER_PIXEL
                        * clip::CLIP_SCALE,
                ],
            );
        }
    }
    offsets
}

#[test]
fn binding_contains_only_articulated_bones_and_binds_every_picture() {
    let document = document();
    let scene = scene(&document);
    let owner = node_id(scene, clip::VIRTUAL_ROOT_NAME);
    let binding = &scene.characters[&owner];
    let expected: BTreeSet<_> =
        ARTICULATED.iter().map(|part| node_id(scene, &format!("{part}_joint"))).collect();
    let actual: BTreeSet<_> = binding.bones.keys().copied().collect();
    assert_eq!(
        actual, expected,
        "decorative panels and alternate foot pictures are not bones"
    );
    assert_eq!(binding.bindings.len(), clip::RIG_STACK.len());
    for rig in clip::RIG_STACK {
        let art = node_id(scene, rig.part);
        let bone = node_id(scene, &format!("{}_joint", binding_bone_for_part(rig.part)));
        assert_eq!(binding.bindings[&art].bone, bone, "binding for {}", rig.part);
    }
}

#[derive(Debug, Clone)]
struct FootTrace {
    side: &'static str,
    contact: Option<String>,
    contact_point: Option<&'static str>,
    requested_pin: Option<[f64; 2]>,
    achieved_sole: Option<[f64; 2]>,
    residual_pixels: Option<f64>,
    ankle_angle: Option<f64>,
    ankle_position: Option<[f64; 2]>,
    height_pixels: Option<f64>,
    variant: String,
}

#[derive(Debug, Clone)]
struct TraceRow {
    tick: u64,
    frame: i64,
    owner: u128,
    near: FootTrace,
    far: FootTrace,
    pelvis_y: Option<f64>,
    diagnostic_count: usize,
    phases: Vec<ActionPhaseLeg>,
}

fn rotate(angle: f64, [x, y]: [f64; 2]) -> [f64; 2] {
    let (sin, cos) = angle.sin_cos();
    [cos * x - sin * y, sin * x + cos * y]
}

fn add(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] + b[0], a[1] + b[1]]
}

fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

fn visible_variant(scene: &SceneData, snapshot: &SceneSnapshot, side: &str) -> String {
    let names =
        [format!("{side}_heel_contact"), format!("{side}_toe_off"), side.to_string()];
    let mut visible: Vec<_> = names
        .into_iter()
        .filter(|name| {
            let id = node_id(scene, name);
            snapshot.nodes.iter().find(|node| node.id == id).expect("foot picture").visible
        })
        .collect();
    assert_eq!(
        visible.len(),
        1,
        "frame {}: {side} variants {visible:?}",
        snapshot.position.frame()
    );
    visible.remove(0)
}

fn foot_trace(
    scene: &SceneData,
    snapshot: &SceneSnapshot,
    frame: &anim_sim::stages::character::CharacterFrame,
    at: FramePos,
    side: &'static str,
    offsets: &BTreeMap<String, [f64; 2]>,
) -> FootTrace {
    let owner = node_id(scene, clip::VIRTUAL_ROOT_NAME);
    let binding = &scene.characters[&owner];
    let foot = node_id(scene, &format!("{side}_joint"));
    let affine = frame
        .world_affines
        .iter()
        .find(|(id, _)| *id == foot.0.as_u128())
        .expect("solved foot")
        .1;
    let variant = visible_variant(scene, snapshot, side);
    let active =
        binding.contacts[&foot].iter().find(|span| span.start <= at && at < span.end);
    let contact_point = active.and_then(|span| span.pin).and_then(|pin| {
        let point = [pin.x, pin.y];
        if distance(point, offsets[&format!("{side}_heel_contact")]) < 1e-12 {
            Some("heel")
        } else if distance(point, offsets[&format!("{side}_toe_off")]) < 1e-12 {
            Some("toe")
        } else {
            None
        }
    });
    let offset = active
        .and_then(|span| span.pin)
        .map(|pin| [pin.x, pin.y])
        .unwrap_or_else(|| offsets[&variant]);
    let sole = add([affine[3], affine[4]], rotate(affine[0], offset));
    let pin =
        frame.pins.iter().find(|(id, _)| *id == foot.0.as_u128()).map(|(_, pin)| *pin);
    let contact = active.map(|span| format!("{side}:{}", span.start.frame()));
    FootTrace {
        side,
        contact,
        contact_point,
        requested_pin: pin,
        achieved_sole: Some(sole),
        residual_pixels: pin.map(|pin| distance(sole, pin) / clip::UNITS_PER_PIXEL),
        ankle_angle: Some(affine[0]),
        ankle_position: Some([affine[3], affine[4]]),
        height_pixels: Some((clip::GROUND_Y_UNITS - sole[1]) / clip::UNITS_PER_PIXEL),
        variant,
    }
}

fn trace(document: &ProjectDocument) -> Vec<TraceRow> {
    let scene = scene(document);
    let owner = node_id(scene, clip::VIRTUAL_ROOT_NAME);
    let pelvis = node_id(scene, "pelvis_joint");
    let instances: Vec<_> = scene.mechanic_instances.values().cloned().collect();
    let library = MechanicLibrary::builtin();
    let mut context = SimulationContext::build(document.clone(), clip::scene_id(), 16, 32)
        .expect("context");
    let mut state = context.initial().expect("initial");
    let schedule = context.schedule.clone();
    let total = clip::CLIP_DURATION_FRAMES * u64::from(TICKS_PER_FRAME);
    let offsets = sole_offsets();
    let mut rows = Vec::with_capacity(total as usize);
    for tick in 0..total {
        let at = context
            .document
            .frame_rate
            .frame_containing(state.clock.time_of_tick(state.tick).expect("time"))
            .expect("position");
        let snapshot =
            SceneEvaluator::evaluate(document, clip::scene_id(), at).expect("snapshot");
        let frame = state
            .character
            .as_ref()
            .and_then(|frames| frames.iter().find(|frame| frame.owner == owner))
            .expect("character");
        let phases = resolve_action_phase(ActionTick(at.frame()), &instances, &library)
            .into_iter()
            .map(|event| event.leg)
            .collect();
        let pelvis_y = frame
            .local_rotations
            .iter()
            .find(|(id, _, _)| *id == pelvis.0.as_u128())
            .map(|(_, _, translation)| translation[1]);
        rows.push(TraceRow {
            tick: state.tick.0 as u64,
            frame: at.frame(),
            owner: frame.owner.0.as_u128(),
            near: foot_trace(scene, &snapshot, frame, at, "foot_near", &offsets),
            far: foot_trace(scene, &snapshot, frame, at, "foot_far", &offsets),
            pelvis_y,
            diagnostic_count: frame.diagnostic_count,
            phases,
        });
        if tick < total {
            step_once(&mut state, &schedule, &mut context).expect("step");
        }
    }
    rows
}

fn row_at(rows: &[TraceRow], frame: i64) -> &TraceRow {
    rows.iter()
        .find(|row| row.frame == frame && row.tick % u64::from(TICKS_PER_FRAME) == 0)
        .expect("frame")
}

#[test]
fn per_tick_trace_proves_stance_flight_and_landing() {
    assert_eq!(document().simulation.ticks_per_frame, TICKS_PER_FRAME);
    let document = document();
    let rows = trace(&document);
    assert_eq!(rows.len(), 480);
    let mut pins = BTreeMap::<String, [f64; 2]>::new();
    let mut worst_by_contact = BTreeMap::<String, f64>::new();
    let mut max_residual = 0.0f64;
    for row in &rows {
        assert_eq!(
            row.owner,
            node_id(scene(&document), clip::VIRTUAL_ROOT_NAME).0.as_u128()
        );
        for foot in [&row.near, &row.far] {
            assert!(foot
                .achieved_sole
                .expect("sole")
                .iter()
                .all(|value| value.is_finite()));
            assert!(foot.ankle_angle.expect("angle").is_finite());
            match (&foot.contact, foot.requested_pin) {
                (Some(contact), Some(pin)) => {
                    let residual = foot.residual_pixels.expect("residual");
                    if residual >= 1.0 {
                        eprintln!("tick {} {} {contact}: {residual}px pin={pin:?} sole={:?} ankle={:?} angle={:?} diagnostics={} variant={}", row.tick, foot.side, foot.achieved_sole, foot.ankle_position, foot.ankle_angle, row.diagnostic_count, foot.variant);
                    }
                    worst_by_contact
                        .entry(contact.clone())
                        .and_modify(|worst| *worst = worst.max(residual))
                        .or_insert(residual);
                    max_residual = max_residual.max(residual);
                    if let Some(first) = pins.insert(contact.clone(), pin) {
                        assert!(distance(first, pin) < 1e-9, "{contact} reacquired pin");
                    }
                    let expected_variant = match foot.contact_point {
                        Some("heel") => format!("{}_heel_contact", foot.side),
                        Some("toe") => format!("{}_toe_off", foot.side),
                        _ => {
                            panic!("tick {}: unknown contact point for {contact}", row.tick)
                        }
                    };
                    assert_eq!(
                        foot.variant, expected_variant,
                        "tick {}: {contact} drew the wrong contact variant",
                        row.tick
                    );
                    assert!(
                        row.phases.contains(&ActionPhaseLeg::Contact),
                        "tick {}: {contact} phases {:?}",
                        row.tick,
                        row.phases
                    );
                }
                (None, None) => {}
                (contact, pin) => panic!("tick {}: mismatch {contact:?} {pin:?}", row.tick),
            }
        }
    }
    assert!(max_residual > 0.0, "acceptance must measure a nonzero residual");
    for (contact, residual) in &worst_by_contact {
        eprintln!("contact {contact}: worst_residual_px={residual:.12}");
    }
    for row in rows.iter().filter(|row| (72..94).contains(&row.frame)) {
        assert!(
            row.near.contact.is_none() && row.far.contact.is_none(),
            "tick {}: airborne lock",
            row.tick
        );
        assert!(
            row.near.requested_pin.is_none() && row.far.requested_pin.is_none(),
            "tick {}: airborne pin",
            row.tick
        );
    }
    for row in rows.iter().filter(|row| (72..94).contains(&row.frame)) {
        assert!(
            row.near.height_pixels.expect("height") > 0.0,
            "tick {}: near below ground at {:?}",
            row.tick,
            row.near.achieved_sole
        );
        assert!(
            row.far.height_pixels.expect("height") > 0.0,
            "tick {}: far below ground at {:?}",
            row.tick,
            row.far.achieved_sole
        );
    }
    let min_flight_height = rows
        .iter()
        .filter(|row| (72..94).contains(&row.frame))
        .map(|row| {
            row.near
                .height_pixels
                .expect("near height")
                .min(row.far.height_pixels.expect("far height"))
        })
        .fold(f64::INFINITY, f64::min);
    assert!(max_residual < 1.0, "maximum stance residual {max_residual}px exceeds 1px");
    let compression = row_at(&rows, 96).pelvis_y.expect("compression");
    let recovery = row_at(&rows, 104).pelvis_y.expect("recovery");
    let neutral = row_at(&rows, 118).pelvis_y.expect("neutral");
    assert!(compression > recovery + 0.05, "{compression} !> {recovery}");
    assert!(recovery > neutral, "{recovery} !> {neutral}");
    eprintln!("acceptance summary: max_stance_residual_px={max_residual:.12} min_flight_height_px={min_flight_height:.6} compression={compression:.6} recovery={recovery:.6} neutral={neutral:.6}");
    for (label, frame) in REVIEW_FRAMES {
        let row = row_at(&rows, frame);
        eprintln!("review {label}: frame={frame} tick={} near={:?} far={:?} pelvis={:?} phases={:?}", row.tick, row.near, row.far, row.pelvis_y, row.phases);
    }
}

fn seek_frame(document: &ProjectDocument, frame: i64) -> (SimulationFrame, SceneSnapshot) {
    let mut context = SimulationContext::build(document.clone(), clip::scene_id(), 16, 32)
        .expect("context");
    let state = seek(&mut context, SimTick(frame * i64::from(TICKS_PER_FRAME)), None)
        .expect("seek");
    let at = FramePos::new(frame, Rational::zero()).expect("position");
    (
        anim_sim::extract_frame(&state).expect("sim frame"),
        SceneEvaluator::evaluate(document, clip::scene_id(), at)
            .expect("snapshot")
            .as_ref()
            .clone(),
    )
}

fn foot_at_frame(
    document: &ProjectDocument,
    frame: i64,
    side: &'static str,
    offsets: &BTreeMap<String, [f64; 2]>,
) -> FootTrace {
    let (sim, snapshot) = seek_frame(document, frame);
    let scene = scene(document);
    let owner = node_id(scene, clip::VIRTUAL_ROOT_NAME);
    let character =
        sim.characters.iter().find(|frame| frame.owner == owner).expect("character");
    foot_trace(
        scene,
        &snapshot,
        character,
        FramePos::new(frame, Rational::zero()).expect("position"),
        side,
        offsets,
    )
}

#[test]
fn zero_pelvis_correction_limit_breaks_landing_contact() {
    let baseline = document();
    let offsets = sole_offsets();
    let solved = foot_at_frame(&baseline, 96, "foot_near", &offsets);
    assert!(solved.contact.is_some(), "landing must be a contact span");
    assert!(solved.residual_pixels.expect("residual") < 1.0);

    let mut uncorrected = baseline.clone();
    let scene = uncorrected.scenes.get_mut(&clip::scene_id()).expect("scene");
    let owner = node_id(scene, clip::VIRTUAL_ROOT_NAME);
    scene.characters.get_mut(&owner).expect("binding").pelvis_correction_limit_world = 0.0;
    let solved_without_correction = foot_at_frame(&uncorrected, 96, "foot_near", &offsets);
    assert!(
        solved_without_correction.residual_pixels.expect("residual") > 1.0,
        "zero correction limit must break the landing pin: {:?}",
        solved_without_correction
    );
    assert!(
        distance(
            solved_without_correction.ankle_position.expect("ankle"),
            solved.ankle_position.expect("ankle"),
        ) > 0.01,
        "bounded pelvis correction must move the solved leg"
    );
}

#[test]
fn removing_one_contact_span_removes_exactly_that_pin() {
    let mut baseline = document();
    let before = trace(&baseline);
    let removed = "foot_near:0";
    assert!(before.iter().any(|row| row.near.contact.as_deref() == Some(removed)));
    let scene = baseline.scenes.get_mut(&clip::scene_id()).expect("scene");
    let owner = node_id(scene, clip::VIRTUAL_ROOT_NAME);
    let near = node_id(scene, "foot_near_joint");
    let contacts = scene
        .characters
        .get_mut(&owner)
        .expect("binding")
        .contacts
        .get_mut(&near)
        .expect("contacts");
    let index = contacts
        .iter()
        .position(|span| format!("foot_near:{}", span.start.frame()) == removed)
        .expect("removed span");
    contacts.remove(index);
    let after = trace(&baseline);
    assert_eq!(before.len(), after.len());
    let mut removed_ticks = 0usize;
    for (before, after) in before.iter().zip(&after) {
        for (old, new) in [(&before.near, &after.near), (&before.far, &after.far)] {
            if old.contact.as_deref() == Some(removed) {
                removed_ticks += 1;
                assert!(
                    new.contact.is_none(),
                    "tick {}: removed contact survived",
                    after.tick
                );
                assert!(
                    new.requested_pin.is_none(),
                    "tick {}: removed pin survived",
                    after.tick
                );
            } else {
                assert_eq!(
                    new.contact, old.contact,
                    "tick {}: unrelated contact changed",
                    after.tick
                );
                assert_eq!(
                    new.requested_pin, old.requested_pin,
                    "tick {}: unrelated pin changed",
                    after.tick
                );
            }
        }
    }
    assert_eq!(removed_ticks, 4 * TICKS_PER_FRAME as usize);
}

#[test]
fn moving_one_airborne_target_moves_the_solved_foot() {
    let mut baseline = document();
    let scene = scene(&baseline);
    let owner = node_id(scene, clip::VIRTUAL_ROOT_NAME);
    let near = node_id(scene, "foot_near_joint");
    let chain = scene.characters[&owner]
        .chains
        .iter()
        .find(|(_, chain)| chain.effector == near)
        .map(|(id, _)| *id)
        .expect("chain");
    assert!(scene.characters[&owner].targets[&chain]
        .iter()
        .any(|key| key.at.frame() == 86));
    let before = {
        let (sim, _) = seek_frame(&baseline, 86);
        sim.characters[0]
            .world_affines
            .iter()
            .find(|(id, _)| *id == near.0.as_u128())
            .expect("affine")
            .1
    };
    let scene = baseline.scenes.get_mut(&clip::scene_id()).expect("scene");
    let owner = node_id(scene, clip::VIRTUAL_ROOT_NAME);
    scene
        .characters
        .get_mut(&owner)
        .expect("binding")
        .targets
        .get_mut(&chain)
        .expect("targets")
        .iter_mut()
        .find(|key| key.at.frame() == 86)
        .expect("target")
        .x += 0.25;
    let after = {
        let (sim, _) = seek_frame(&baseline, 86);
        sim.characters[0]
            .world_affines
            .iter()
            .find(|(id, _)| *id == near.0.as_u128())
            .expect("affine")
            .1
    };
    assert!(distance([before[3], before[4]], [after[3], after[4]]) > 0.05);
}

#[test]
fn removing_one_leg_binding_leaves_its_artwork_authored() {
    let mut document = document();
    let scene_data = scene(&document);
    let owner = node_id(scene_data, clip::VIRTUAL_ROOT_NAME);
    let near = node_id(scene_data, "foot_near_joint");
    let art = node_id(scene_data, "foot_near");
    let chain = scene_data.characters[&owner]
        .chains
        .iter()
        .find(|(_, chain)| chain.effector == near)
        .map(|(id, _)| *id)
        .expect("chain");
    let scene_mut = document.scenes.get_mut(&clip::scene_id()).expect("scene");
    let owner = node_id(scene_mut, clip::VIRTUAL_ROOT_NAME);
    scene_mut
        .characters
        .get_mut(&owner)
        .expect("binding")
        .targets
        .get_mut(&chain)
        .expect("targets")
        .iter_mut()
        .find(|key| key.at.frame() == 86)
        .expect("target")
        .x += 0.25;
    let (sim, snapshot) = seek_frame(&document, 86);
    let mut render = draw_list::extract_frame(
        &snapshot,
        &sim,
        &PreviousFrameState::fresh(),
        RenderQuality::Preview,
    )
    .expect("draw");
    let mut solved = BTreeMap::new();
    for frame in &sim.characters {
        for (id, affine) in &frame.world_affines {
            solved.insert(
                NodeId::from_u128(*id),
                anim_render::draw_bones::character_affine_to_mat4(*affine),
            );
        }
    }
    let scene_data = scene(&document);
    let owner = node_id(scene_data, clip::VIRTUAL_ROOT_NAME);
    let mut bindings: BTreeMap<_, _> = scene_data.characters[&owner]
        .bindings
        .iter()
        .map(|(art, binding)| (*art, binding.bone))
        .collect();
    let authored: BTreeMap<_, _> =
        snapshot.nodes.iter().map(|node| (node.id, node.clone())).collect();
    let authored_art =
        render.items.iter().find(|item| item.entity == art).expect("art").current_transform;
    apply_character_attachments(&mut render, &solved, &authored, &bindings, 0.0)
        .expect("attachments");
    assert_ne!(
        render.items.iter().find(|item| item.entity == art).expect("art").current_transform,
        authored_art
    );
    bindings.remove(&art);
    let mut render = draw_list::extract_frame(
        &snapshot,
        &sim,
        &PreviousFrameState::fresh(),
        RenderQuality::Preview,
    )
    .expect("draw");
    apply_character_attachments(&mut render, &solved, &authored, &bindings, 0.0)
        .expect("without binding");
    assert_eq!(
        render.items.iter().find(|item| item.entity == art).expect("art").current_transform,
        authored_art
    );
}

#[test]
fn seek_matches_cold_trace_and_review_variants_are_exact() {
    let document = document();
    let rows = trace(&document);
    let expected = [
        ("planted", 2, "foot_near_heel_contact", "foot_far_toe_off"),
        ("passing", 15, "foot_near_toe_off", "foot_far_heel_contact"),
        ("running", 30, "foot_near_heel_contact", "foot_far_toe_off"),
        ("airborne", 86, "foot_near", "foot_far"),
        ("touchdown", 96, "foot_near_heel_contact", "foot_far"),
        ("recovered", 118, "foot_near", "foot_far"),
    ];
    for (label, frame, near, far) in expected {
        let row = row_at(&rows, frame);
        assert_eq!(row.near.variant, near, "{label} near");
        assert_eq!(row.far.variant, far, "{label} far");
        let (sim, _) = seek_frame(&document, frame);
        assert_eq!(
            sim.characters[0].pins,
            cold_pins(&document, frame),
            "seek pins at {frame}"
        );
    }
}

fn cold_pins(document: &ProjectDocument, frame: i64) -> Vec<(u128, [f64; 2])> {
    let mut context = SimulationContext::build(document.clone(), clip::scene_id(), 16, 32)
        .expect("context");
    let mut state = context.initial().expect("initial");
    let schedule = context.schedule.clone();
    for _ in 0..frame * i64::from(TICKS_PER_FRAME) {
        step_once(&mut state, &schedule, &mut context).expect("step");
    }
    state.character.expect("character")[0].pins.clone()
}

#[test]
fn airborne_targets_and_phase_linked_stance_records_are_authored() {
    let document = document();
    let scene = scene(&document);
    let owner = node_id(scene, clip::VIRTUAL_ROOT_NAME);
    let binding = &scene.characters[&owner];
    assert_eq!(binding.targets.len(), 2);
    for side in ["foot_near", "foot_far"] {
        let foot = node_id(scene, &format!("{side}_joint"));
        let chain = binding
            .chains
            .iter()
            .find(|(_, chain)| chain.effector == foot)
            .map(|(id, _)| *id)
            .expect("chain");
        let keys = &binding.targets[&chain];
        assert_eq!(keys.len(), 192, "{side}: frames 72..119 at four ticks");
        for (index, key) in keys.iter().enumerate() {
            assert_eq!(key.at.frame(), 72 + (index / 4) as i64);
            assert_eq!(
                key.at.subframe(),
                &Rational::new((index % 4) as i128, 4).expect("subframe")
            );
            assert_eq!(key.weight, 1.0);
            assert!(key.node.is_none());
        }
    }
    let mut ids = BTreeSet::new();
    for (foot, spans) in &binding.contacts {
        for span in spans {
            assert!(ids.insert(format!("{}@{}", foot.0.as_u128(), span.start.frame())));
        }
    }
    assert_eq!(ids.len(), 10);
    assert_eq!(scene.mechanic_instances.len(), ids.len());
    assert_eq!(scene.bake_records.len(), ids.len());
    let library = MechanicLibrary::builtin();
    let template = library.by_kind(anim_actions::types::MechanicKind::Walk)[0];
    let duration_param = template
        .param_by_name(anim_actions::baker::DURATION_PARAM)
        .expect("duration parameter")
        .id;
    let spans: Vec<_> = binding.contacts.values().flatten().collect();
    for (id, instance) in &scene.mechanic_instances {
        let record = &scene.bake_records[id];
        assert_eq!(record.instance, *id);
        assert_eq!(record.template, instance.template);
        assert_eq!(record.template_revision, instance.template_revision);
        assert_eq!(record.digest, instance.bake_digest.expect("instance digest"));
        assert_eq!(record.mixer_version, anim_actions::layers::POSE_MIXER_VERSION);
        assert_eq!(
            record.root_motion_version,
            anim_actions::root_motion::ROOT_MOTION_ALGORITHM_VERSION
        );
        assert!(instance.enabled);

        let total = instance
            .param(duration_param)
            .and_then(|value| value.as_i64())
            .expect("duration");
        let span = spans
            .iter()
            .find(|span| {
                let length = span.end.frame() - span.start.frame();
                total == length * 4
                    && instance.anchor.frame() + length == span.start.frame()
            })
            .expect("phase-linked contact span");
        let phases =
            anim_actions::phases::allocate(&template.phases, total).expect("phases");
        let contact = phases
            .iter()
            .find(|phase| phase.leg == ActionPhaseLeg::Contact)
            .expect("contact phase");
        assert_eq!(instance.anchor.frame() + contact.start.frame(), span.start.frame());
        assert_eq!(instance.anchor.frame() + contact.end.frame(), span.end.frame());

        let mut context = BakeContext {
            character: instance.character,
            instance: instance.id,
            anchor: instance.anchor,
            frame_rate: document.frame_rate,
            rig: Vec::new(),
            clips: BTreeMap::new(),
            base_values: BTreeMap::new(),
            current_positions: BTreeMap::new(),
            correction_cap: template.corrections.cap,
            seed: None,
        };
        for bone in &template.required_bones {
            context.rig.push(bone.name.clone());
            context.current_positions.insert(bone.name.clone(), [0.0, 0.0]);
        }
        for bones in template.corrections.bones.values() {
            for bone in bones {
                if !context.rig.contains(bone) {
                    context.rig.push(bone.clone());
                }
                context.current_positions.insert(bone.clone(), [0.0, 0.0]);
            }
        }
        let clip_duration = Rational::new(i128::from(total), 1).expect("clip duration");
        for layer in &template.required_layers {
            context.clips.insert(
                layer.clip.clone(),
                ActionClip::single(
                    &layer.clip,
                    clip_duration,
                    LoopMode::Loop,
                    "spine.rotation",
                    vec![(Rational::zero(), 0.0), (clip_duration, 1.0)],
                ),
            );
        }
        let bake = bake_mechanic(
            template,
            &ParamsMap::from_pairs(instance.params.clone()),
            &context,
        )
        .expect("independent stance bake");
        assert_eq!(bake.error_count(), 0);
        assert!(!bake.keys.is_empty(), "stance bake must contain ordinary keys");
        assert!(
            !bake.contact_locks.is_empty(),
            "stance bake must contain contact proposals"
        );
        assert_eq!(bake_digest(&bake).expect("digest"), record.digest);
        assert_eq!(bake.keys, record.keys);
        assert_eq!(bake.root_motion, record.root_motion);
    }
}

#[test]
fn manifest_matches_measured_scene_and_binding_counts() {
    let document = document();
    let scene = scene(&document);
    let counts = scene.counts();
    let manifest: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(repo_root().join(clip::SCENE_DIR).join("manifest.json"))
            .expect("manifest"),
    )
    .expect("json");
    assert_eq!(manifest["node_count"], counts.nodes);
    assert_eq!(manifest["track_count"], counts.tracks);
    assert_eq!(manifest["event_count"], counts.events);
    let owner = node_id(scene, clip::VIRTUAL_ROOT_NAME);
    let binding = &scene.characters[&owner];
    assert_eq!(manifest["resource_counts"]["bones"], binding.bones.len());
    assert_eq!(
        manifest["resource_counts"]["contact_spans"],
        binding.contacts.values().map(Vec::len).sum::<usize>()
    );
    assert_eq!(
        manifest["resource_counts"]["airborne_target_keys"],
        binding.targets.values().map(Vec::len).sum::<usize>()
    );
    assert_eq!(manifest["ticks_per_frame"], document.simulation.ticks_per_frame);
}
