//! Product-path checks for Task 12. All motion is authored in the project.

use anim_core::{
    EmitterSettings, EventDefinitionId, FramePos, FrameRate, NodeId, Rational, SceneId,
};
use anim_project::schema::{character::*, combat::*};
use anim_project::{NodeData, ProjectDocument, PropertyTrack, PropertyValue, SceneData};
use anim_sim::{
    advance, capture_checkpoint, restore_checkpoint, seek, step_once, SimState, SimTick,
    SimulationContext, SimulationMode,
};
use std::collections::BTreeMap;
use std::f64::consts::{FRAC_PI_2, PI};
use uuid::Uuid;

const SCENE: SceneId = SceneId(Uuid::from_u128(1));
const ATTACKER: Uuid = Uuid::from_u128(2);
const DEFENDER: Uuid = Uuid::from_u128(3);
const WEAPON: Uuid = Uuid::from_u128(4);
const SOCKET: Uuid = Uuid::from_u128(5);
const ANCHOR: Uuid = Uuid::from_u128(6);
const GRIP: Uuid = Uuid::from_u128(7);
const SEQUENCE: Uuid = Uuid::from_u128(8);
const CONTACT: Uuid = Uuid::from_u128(9);
const ACTION: Uuid = Uuid::from_u128(10);
const TRAJECTORY: Uuid = Uuid::from_u128(11);
const A_OWNER: NodeId = NodeId(Uuid::from_u128(20));
const D_OWNER: NodeId = NodeId(Uuid::from_u128(21));
const A_BONE: NodeId = NodeId(Uuid::from_u128(22));
const D_BONE: NodeId = NodeId(Uuid::from_u128(23));
const PROP: NodeId = NodeId(Uuid::from_u128(24));

fn t(frames: i128) -> Rational {
    Rational::new(frames, 24).unwrap()
}
/// Authored **frame units** for action/contact/Draw durations and link
/// offsets. `fr(n)` is the same real time as `t(n)` at 24 fps.
fn fr(frames: i128) -> Rational {
    Rational::new(frames, 1).unwrap()
}
fn f(frame: i64) -> FramePos {
    FramePos::new(frame, Rational::zero()).unwrap()
}

fn pose(x: f64, y: f64, rotation: f64, depth: f64) -> WireLocalTransform {
    WireLocalTransform { x, y, rotation, depth }
}

fn node(parent: Option<NodeId>, x: f64, y: f64, rotation: f64) -> NodeData {
    NodeData {
        name: "fixture".to_owned(),
        parent,
        asset: None,
        properties: [
            ("translation_x".to_owned(), PropertyValue::Float(x)),
            ("translation_y".to_owned(), PropertyValue::Float(y)),
            ("rotation".to_owned(), PropertyValue::Float(rotation)),
        ]
        .map(|(name, value)| (name, PropertyTrack::new(Some(value))))
        .into(),
    }
}

fn document() -> ProjectDocument {
    let mut doc = ProjectDocument::new(FrameRate::new(24, 1).unwrap());
    doc.simulation.ticks_per_frame = 4;
    let mut scene = SceneData::new("combat replay");
    for (id, owner, bone, rig, x, y) in [
        (ATTACKER, A_OWNER, A_BONE, Uuid::from_u128(30), 10.0, 0.0),
        (DEFENDER, D_OWNER, D_BONE, Uuid::from_u128(31), 10.0, 3.0),
    ] {
        scene.nodes.insert(owner, node(None, x, y, 0.0));
        scene.nodes.insert(bone, node(Some(owner), 0.0, 0.0, 0.0));
        let mut binding = CharacterBinding {
            version: CHARACTER_SCHEMA_VERSION,
            rig_id: rig,
            root: bone,
            bones: [(
                bone,
                CharacterBone {
                    parent: None,
                    rest: BoneRest { x: 0.0, y: 0.0, rotation: 0.0, depth: 0.0 },
                    length: 1.0,
                    limit: WireJointLimit::Free,
                    deform: true,
                },
            )]
            .into(),
            sockets: BTreeMap::new(),
            bindings: BTreeMap::new(),
            chains: BTreeMap::new(),
            targets: BTreeMap::new(),
            contacts: BTreeMap::new(),
            pelvis_correction_limit_world: 0.0,
            skins: BTreeMap::new(),
            mechanic: None,
            face: None,
        };
        if id == ATTACKER {
            binding.sockets.insert(
                SOCKET,
                SocketSpec {
                    bone,
                    local: SocketLocal {
                        x: 0.0,
                        y: 1.0,
                        rotation: FRAC_PI_2,
                        scale_x: 1.0,
                        scale_y: 1.0,
                        depth: 0.25,
                    },
                    kind: WireSocketKind::Hand { is_left: false },
                },
            );
        }
        scene.characters.insert(owner, binding);
        scene
            .combat
            .participants
            .insert(id, WireParticipant { id, entity: owner, rig, root_override: None });
    }
    scene.nodes.insert(PROP, node(None, 30.0, 8.0, 179_f64.to_radians()));
    let collision = WireCapsule2 { point1: [0.0, 0.0], point2: [1.0, 0.0], radius: 0.5 };
    scene.combat.weapons.insert(
        WEAPON,
        WireWeapon {
            id: WEAPON,
            entity: PROP,
            owner: ATTACKER,
            anchors: vec![WireWeaponAnchor {
                socket: ANCHOR,
                offset: pose(1.0, 0.0, 0.0, 0.0),
            }],
            collision: vec![collision],
            trail: WireTrailSpec { max_points: 3, ..WireTrailSpec::default() },
            tip: [2.0, 0.0],
        },
    );
    scene
        .combat
        .body_capsules
        .insert(D_BONE, vec![WireCapsule2 { point2: [0.0, 0.0], ..collision }]);
    scene.combat.grips.insert(
        GRIP,
        WireGripDefinition {
            id: GRIP,
            weapon: WEAPON,
            anchor: ANCHOR,
            hand: SOCKET,
            offset: pose(3.0, 0.0, 0.0, 0.5),
            hand_pose: None,
            second_hand: None,
            second_anchor: None,
            blend: Rational::zero(),
        },
    );
    scene.combat.weapon_tracks.insert(
        WEAPON,
        WireWeaponTrack {
            weapon: WEAPON,
            state: WireAttachState::Attached { grip: GRIP },
            action: WireWeaponAction::Idle,
            override_pose: None,
            blend_start: None,
            blend_trajectory: None,
        },
    );
    scene.combat.sequences.insert(
        SEQUENCE,
        WireCombatSequence {
            id: SEQUENCE,
            participants: vec![DEFENDER, ATTACKER],
            actions: [(
                ACTION,
                WireActionRecord {
                    id: ACTION,
                    participant: ATTACKER,
                    weapon: WEAPON,
                    start: f(1),
                    duration: fr(4),
                    kind: WireWeaponAction::Ready,
                },
            )]
            .into(),
            contacts: [(
                CONTACT,
                WireContactMarker {
                    id: CONTACT,
                    at: f(2),
                    duration: fr(1),
                    attacker: WireAttackerPoint {
                        weapon: WEAPON,
                        bone: A_BONE.0,
                        position: [0.0, 0.0],
                    },
                    target: WireTargetPoint {
                        participant: DEFENDER,
                        bone: D_BONE.0,
                        position: [0.0, 0.0],
                    },
                    reaction: Some(WireReactionEvent {
                        target: D_BONE.0,
                        kind: WireReactionKind::Hit,
                        intensity: 0.5,
                        frame: f(2),
                        motion: Some(WireReactionMotion::BoneAngles {
                            offsets: [(D_BONE.0, 1.0)].into(),
                        }),
                        recovery: Some(t(2)),
                    }),
                    effect_cue: None,
                    audio_cue: None,
                },
            )]
            .into(),
            timing_links: Vec::new(),
            auto_resolve: false,
            correction_limits: None,
        },
    );
    doc.scenes.insert(SCENE, scene);
    doc
}

fn context(doc: ProjectDocument) -> SimulationContext {
    SimulationContext::build(doc, SCENE, 4, 32).unwrap()
}

fn run(ctx: &mut SimulationContext, tick: i64) -> SimState {
    let schedule = ctx.schedule.clone();
    let mut state = ctx.initial().unwrap();
    advance(
        &mut state,
        &schedule,
        ctx,
        tick as u64,
        Some(SimTick(tick)),
        SimulationMode::Replay,
    )
    .unwrap();
    state
}

fn close(value: f64, expected: f64) {
    assert!((value - expected).abs() < 1e-9, "{value} != {expected}");
}

fn bone(state: &SimState, owner: NodeId, id: NodeId) -> [f64; 6] {
    state
        .character
        .as_ref()
        .unwrap()
        .iter()
        .find(|f| f.owner == owner)
        .unwrap()
        .world_affines
        .iter()
        .find(|(bone, _)| *bone == id.0.as_u128())
        .unwrap()
        .1
}

#[test]
fn fixed_step_publishes_rotated_socket_offset_and_reaction_then_recovers() {
    let mut ctx = context(document());
    let mut state = run(&mut ctx, 7);
    let schedule = ctx.schedule.clone();
    let before = bone(&state, D_OWNER, D_BONE);
    assert!(state.combat.as_ref().unwrap().contacts.is_empty());
    step_once(&mut state, &schedule, &mut ctx).unwrap();
    let frame = anim_sim::extract_frame(&state).unwrap().combat.unwrap();
    assert_eq!(frame.participants[&ATTACKER], A_OWNER);
    assert_eq!(frame.participants[&DEFENDER], D_OWNER);
    assert_eq!(frame.actions, [ACTION]);
    assert_eq!(frame.contacts, [CONTACT]);
    assert_eq!(frame.reactions[0].participant, DEFENDER);
    let prop = &frame.props[0];
    close(prop.affine[0], FRAC_PI_2);
    close(prop.affine[3], 10.0);
    close(prop.affine[4], 3.0);
    close(prop.affine[5], 0.75);
    close(prop.tip[1], 5.0);
    let reacted = bone(&state, D_OWNER, D_BONE);
    close(reacted[0], 0.5);
    assert_eq!(
        &reacted[3..],
        &before[3..],
        "disabled correction must preserve roots despite overlap"
    );
    assert!(!frame.penetrations.is_empty());
    close(bone(&state, A_OWNER, A_BONE)[0], 0.0);

    let midway = run(&mut ctx, 16);
    let reaction = &midway.combat.as_ref().unwrap().reactions[0];
    assert!(reaction.recovering);
    close(bone(&midway, D_OWNER, D_BONE)[0], 0.25);
    let recovered = run(&mut ctx, 20);
    assert!(recovered.combat.as_ref().unwrap().reactions.is_empty());
    assert_eq!(bone(&recovered, D_OWNER, D_BONE), before);
}

#[test]
fn detached_trajectory_and_blend_start_use_real_pose_across_wrap() {
    let mut doc = document();
    let combat = &mut doc.scenes.get_mut(&SCENE).unwrap().combat;
    combat.grips.get_mut(&GRIP).unwrap().offset.rotation =
        (-179_f64).to_radians() - FRAC_PI_2;
    combat.trajectories.insert(
        TRAJECTORY,
        vec![
            WireTrajectoryKey {
                at: f(0),
                pose: pose(30.0, 6.0, 179_f64.to_radians(), 2.0),
                scale: [2.0; 2],
            },
            WireTrajectoryKey {
                at: f(2),
                pose: pose(38.0, 8.0, 179_f64.to_radians(), 4.0),
                scale: [2.0; 2],
            },
        ],
    );
    let track = combat.weapon_tracks.get_mut(&WEAPON).unwrap();
    track.state = WireAttachState::Detached { trajectory: Some(TRAJECTORY) };
    let detached = run(&mut context(doc.clone()), 4);
    let a = detached.combat.unwrap().props[0].affine;
    close(a[3], 34.0);
    close(a[4], 7.0);
    close(a[5], 3.0);
    let track =
        doc.scenes.get_mut(&SCENE).unwrap().combat.weapon_tracks.get_mut(&WEAPON).unwrap();
    track.state =
        WireAttachState::Blending { grip: GRIP, progress: Rational::new(1, 2).unwrap() };
    track.blend_start = Some(f(0));
    track.blend_trajectory = Some(TRAJECTORY);
    let blend = run(&mut context(doc), 4).combat.unwrap().props[0].affine;
    close(blend[0].abs(), PI);
    close(blend[1], 1.5);
    close(blend[5], 1.375);
    let attached_x = 10.0 + -(-179_f64).to_radians().cos();
    close(blend[3], (30.0 + attached_x) / 2.0);
}

#[test]
fn seek_checkpoint_and_warmup_agree_during_contact() {
    let mut doc = document();
    doc.scenes
        .get_mut(&SCENE)
        .unwrap()
        .combat
        .weapon_tracks
        .get_mut(&WEAPON)
        .unwrap()
        .state =
        WireAttachState::Blending { grip: GRIP, progress: Rational::new(1, 2).unwrap() };
    doc.scenes
        .get_mut(&SCENE)
        .unwrap()
        .combat
        .weapon_tracks
        .get_mut(&WEAPON)
        .unwrap()
        .blend_start = Some(f(0));
    let mut cached = context(doc.clone());
    let cold = run(&mut cached, 9);
    let hit = seek(&mut cached, SimTick(8), None).unwrap();
    let replay = seek(&mut cached, SimTick(9), None).unwrap();
    assert_eq!(cold, replay);
    assert_eq!(hit.combat.as_ref().unwrap().contacts, [CONTACT]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("combat.anim.json");
    anim_project::save_atomic(&doc, &path).unwrap();
    let reopened = anim_project::load_document(&path).unwrap();
    assert_eq!(reopened.scenes[&SCENE].combat, doc.scenes[&SCENE].combat);
    let mut fresh = context(reopened);
    let initial = fresh.initial().unwrap();
    let schedule = fresh.schedule.clone();
    assert_eq!(
        cold,
        anim_sim::prepare_export(&initial, &schedule, &mut fresh, Some(SimTick(9)))
            .unwrap()
    );
    let mut checkpoint = capture_checkpoint(&hit).unwrap();
    assert_eq!(restore_checkpoint(&checkpoint, hit.clock).unwrap(), hit);
    checkpoint.combat.as_mut().unwrap().props[0].trail[0].1[0] += 1.0;
    assert!(restore_checkpoint(&checkpoint, hit.clock).is_err());
}

#[test]
fn auto_correction_is_bounded_and_manual_root_is_pinned() {
    let mut doc = document();
    let seq =
        doc.scenes.get_mut(&SCENE).unwrap().combat.sequences.get_mut(&SEQUENCE).unwrap();
    seq.auto_resolve = true;
    seq.correction_limits =
        Some(WireCorrectionLimits { max_distance: 0.25, max_passes: 2 });
    let corrected = run(&mut context(doc.clone()), 8);
    let [_, _, _, x, y, _] = bone(&corrected, D_OWNER, D_BONE);
    close((x - 10.0).hypot(y - 3.0), 0.25);
    doc.scenes
        .get_mut(&SCENE)
        .unwrap()
        .combat
        .participants
        .get_mut(&DEFENDER)
        .unwrap()
        .root_override =
        Some(WireRootTransform { position: [10.0, 3.0], rotation: 0.0, depth: 0.0 });
    let pinned = run(&mut context(doc), 8);
    assert_eq!(&bone(&pinned, D_OWNER, D_BONE)[3..], &[10.0, 3.0, 0.0]);
}

#[test]
fn accepted_correction_does_not_accumulate_or_combine_with_automatic_correction() {
    let mut doc = document();
    let combat = &mut doc.scenes.get_mut(&SCENE).unwrap().combat;
    let seq = combat.sequences.get_mut(&SEQUENCE).unwrap();
    seq.auto_resolve = true;
    seq.correction_limits = Some(WireCorrectionLimits { max_distance: 0.5, max_passes: 2 });
    combat.correction_proposals.insert(
        CONTACT,
        WireRootCorrectionProposal {
            contact: CONTACT,
            delta: [0.125, 0.0],
            window: t(1),
            accepted: true,
        },
    );
    let mut ctx = context(doc);
    close(bone(&run(&mut ctx, 8), D_OWNER, D_BONE)[3], 10.125);
    close(bone(&run(&mut ctx, 9), D_OWNER, D_BONE)[3], 10.125);
    close(bone(&run(&mut ctx, 12), D_OWNER, D_BONE)[3], 10.0);
}

#[test]
fn authored_root_reactions_use_duration_and_return_to_the_original_pose() {
    let cases = [
        (
            WireReactionKind::Dodge,
            WireReactionMotion::Dodge { direction: [0.0, 2.0], distance: 2.0 },
            12,
        ),
        (
            WireReactionKind::Knockback,
            WireReactionMotion::Knockback { impulse: [0.0, 24.0], duration: t(2) },
            16,
        ),
    ];
    for (kind, motion, peak_tick) in cases {
        let mut doc = document();
        let reaction = doc
            .scenes
            .get_mut(&SCENE)
            .unwrap()
            .combat
            .sequences
            .get_mut(&SEQUENCE)
            .unwrap()
            .contacts
            .get_mut(&CONTACT)
            .unwrap()
            .reaction
            .as_mut()
            .unwrap();
        reaction.kind = kind;
        reaction.motion = Some(motion);
        let mut ctx = context(doc);
        close(bone(&run(&mut ctx, 8), D_OWNER, D_BONE)[4], 3.0);
        close(bone(&run(&mut ctx, peak_tick), D_OWNER, D_BONE)[4], 4.0);
        close(bone(&run(&mut ctx, peak_tick + 4), D_OWNER, D_BONE)[4], 3.5);
        close(bone(&run(&mut ctx, peak_tick + 8), D_OWNER, D_BONE)[4], 3.0);
    }
}

#[test]
fn explicit_prop_pose_overrides_attachment() {
    let mut doc = document();
    doc.scenes
        .get_mut(&SCENE)
        .unwrap()
        .combat
        .weapon_tracks
        .get_mut(&WEAPON)
        .unwrap()
        .override_pose = Some(pose(-7.0, 4.0, -0.5, 5.0));
    let frame = run(&mut context(doc), 8).combat.unwrap();
    assert_eq!(frame.props[0].affine, [-0.5, 1.0, 1.0, -7.0, 4.0, 5.0]);
}

#[test]
fn action_start_and_blend_follow_the_compiled_timing_link() {
    let mut doc = document();
    let combat = &mut doc.scenes.get_mut(&SCENE).unwrap().combat;
    let sequence = combat.sequences.get_mut(&SEQUENCE).unwrap();
    let lead = Uuid::from_u128(201);
    sequence.actions.insert(
        lead,
        WireActionRecord {
            id: lead,
            participant: ATTACKER,
            weapon: WEAPON,
            start: f(0),
            duration: fr(1),
            kind: WireWeaponAction::Idle,
        },
    );
    sequence.timing_links.push(WireTimingLink {
        source: lead,
        target: ACTION,
        offset: Rational::new(3, 2).unwrap(),
    });
    let draw = sequence.actions.get_mut(&ACTION).unwrap();
    draw.start = f(9);
    draw.kind = WireWeaponAction::Draw { duration: fr(1) };
    let mut ctx = context(doc);
    let beats = ctx.combat_beats().unwrap();
    let linked = FramePos::new(1, Rational::new(1, 2).unwrap()).unwrap();
    assert!(beats
        .iter()
        .any(|beat| beat.at == linked && beat.actor == A_OWNER && beat.target.is_none()));
    assert!(!beats.iter().any(|beat| beat.at == f(9) && beat.target.is_none()));
    assert!(beats.iter().any(|beat| beat.actor == A_OWNER && beat.target == Some(D_OWNER)));
    let before = run(&mut ctx, 5).combat.unwrap();
    assert!(before.actions.is_empty());
    close(before.props[0].affine[3], 10.0);
    let start = run(&mut ctx, 6).combat.unwrap();
    assert_eq!(start.actions, [ACTION]);
    close(start.props[0].affine[3], 30.0);
    close(run(&mut ctx, 8).combat.unwrap().props[0].affine[3], 20.0);
    close(run(&mut ctx, 10).combat.unwrap().props[0].affine[3], 10.0);
}

fn author_contact_effect(doc: &mut ProjectDocument, at: FramePos) -> NodeId {
    let scene = doc.scenes.get_mut(&SCENE).unwrap();
    let emitter = NodeId::from_u128(401);
    let definition = EventDefinitionId::from_u128(402);
    let mut effect = node(Some(PROP), 0.0, 0.0, 0.0);
    effect.properties.insert(
        anim_project::property::PROPERTY_EVENT_EMITTER.into(),
        PropertyTrack::new(Some(PropertyValue::Bool(true))),
    );
    scene.nodes.insert(emitter, effect);
    scene.emitters.insert(
        emitter,
        EmitterSettings {
            spawn_rate: 0.0,
            initial_speed: 0.0,
            lifetime_ticks: 64,
            size: 0.2,
        },
    );
    scene.events.insert(
        definition,
        anim_project::EventDefinition {
            name: "contact spark".into(),
            kind: anim_project::EventKind::Spawn,
            priority: 0,
            source: emitter,
            asset: None,
            times: vec![doc.frame_rate.time_of(at).unwrap(), t(5)],
            params: BTreeMap::new(),
        },
    );
    let sequence = scene.combat.sequences.get_mut(&SEQUENCE).unwrap();
    sequence.actions.get_mut(&ACTION).unwrap().start = f(0);
    let marker = sequence.contacts.get_mut(&CONTACT).unwrap();
    marker.at = at;
    marker.attacker.position = [2.0, 0.0];
    marker.effect_cue = Some(definition.0);
    marker.reaction = None;
    emitter
}

#[test]
fn contact_effect_arrives_once_on_ceiling_tick_using_the_posed_contact_point() {
    let mut doc = document();
    let emitter = author_contact_effect(
        &mut doc,
        FramePos::new(2, Rational::new(1, 8).unwrap()).unwrap(),
    );
    let mut ctx = context(doc.clone());
    assert_eq!(
        ctx.schedule.events.len(),
        2,
        "the explicit duplicate is replaced, the other time remains"
    );
    assert_eq!(ctx.schedule.events[0].tick, SimTick(9));
    assert_eq!(run(&mut ctx, 8).particles.len(), 0);
    let impact = run(&mut ctx, 9);
    assert_eq!(impact.particles.len(), 1);
    let particle = impact.particles[0];
    assert_eq!(particle.emitter, emitter);
    assert_eq!(particle.age_ticks, 0);
    assert_eq!(particle.position, [10.0, 5.0, -0.75]);
    let after = run(&mut ctx, 12);
    assert_eq!(after.next_ordinal[&emitter], 1);
    assert_eq!(after, seek(&mut ctx, SimTick(12), None).unwrap());
    let mut fresh = context(doc);
    let initial = fresh.initial().unwrap();
    let schedule = fresh.schedule.clone();
    let warmed =
        anim_sim::prepare_export(&initial, &schedule, &mut fresh, Some(SimTick(12)))
            .unwrap();
    assert_eq!(after, warmed);
    assert_eq!(run(&mut ctx, 21).next_ordinal[&emitter], 2);
}

#[test]
fn tick_zero_contact_effect_survives_checkpoint_without_retriggering() {
    let mut doc = document();
    let emitter = author_contact_effect(&mut doc, f(0));
    let mut ctx = context(doc);
    let initial = ctx.initial().unwrap();
    assert_eq!(initial.particles.len(), 1);
    let mut restored =
        restore_checkpoint(&capture_checkpoint(&initial).unwrap(), initial.clock).unwrap();
    let schedule = ctx.schedule.clone();
    step_once(&mut restored, &schedule, &mut ctx).unwrap();
    assert_eq!(restored.next_ordinal[&emitter], 1);
    assert_eq!(restored.particles[0].age_ticks, 1);
}

#[test]
fn prop_trail_clears_on_detach_or_authored_gap_and_ages_out_at_rest() {
    let mut doc = document();
    let scene = doc.scenes.get_mut(&SCENE).unwrap();
    let owner = scene.nodes.get_mut(&A_OWNER).unwrap();
    owner.properties.get_mut("translation_x").unwrap().keys = (0..=2)
        .map(|i| anim_project::PropertyKey {
            time: t(i),
            value: PropertyValue::Float(10.0 + i as f64),
            easing: anim_project::Easing::Linear,
        })
        .collect();
    let sequence = scene.combat.sequences.get_mut(&SEQUENCE).unwrap();
    sequence.contacts.clear();
    let action = sequence.actions.get_mut(&ACTION).unwrap();
    action.start = f(2);
    action.kind = WireWeaponAction::Drop;
    let mut standard = context(doc.clone());
    let prior = run(&mut standard, 7);
    assert_eq!(prior.combat.as_ref().unwrap().props[0].trail.len(), 3, "authored cap");
    let detached = run(&mut standard, 8);
    assert!(!detached.combat.as_ref().unwrap().props[0].attached);
    assert_eq!(detached.combat.as_ref().unwrap().props[0].trail.len(), 1);
    assert!(anim_sim::extract_frame(&detached).unwrap().prop_trails.is_empty());
    // Use a fresh run here to exercise the same expiry after a restored seek.
    let mut stopped = doc.clone();
    stopped
        .scenes
        .get_mut(&SCENE)
        .unwrap()
        .combat
        .sequences
        .get_mut(&SEQUENCE)
        .unwrap()
        .actions
        .get_mut(&ACTION)
        .unwrap()
        .duration = fr(10);
    assert!(run(&mut context(stopped), 40).combat.unwrap().props[0].trail.is_empty());

    let trail = &mut doc
        .scenes
        .get_mut(&SCENE)
        .unwrap()
        .combat
        .weapons
        .get_mut(&WEAPON)
        .unwrap()
        .trail;
    trail.clear_on_detach = false;
    assert_eq!(run(&mut context(doc.clone()), 8).combat.unwrap().props[0].trail.len(), 3);
    doc.scenes
        .get_mut(&SCENE)
        .unwrap()
        .combat
        .weapons
        .get_mut(&WEAPON)
        .unwrap()
        .trail
        .break_distance = Some(5.0);
    assert_eq!(run(&mut context(doc), 8).combat.unwrap().props[0].trail.len(), 1);
}

#[test]
fn checkpoint_hash_covers_trail_policy() {
    let mut doc = document();
    let trail = &mut doc
        .scenes
        .get_mut(&SCENE)
        .unwrap()
        .combat
        .weapons
        .get_mut(&WEAPON)
        .unwrap()
        .trail;
    trail.clear_on_detach = false;
    trail.break_distance = Some(5.0);
    let state = run(&mut context(doc), 8);
    let checkpoint = capture_checkpoint(&state).unwrap();
    let prop = checkpoint
        .combat
        .as_ref()
        .unwrap()
        .props
        .iter()
        .find(|prop| prop.weapon == WEAPON)
        .unwrap();
    assert!(!prop.trail_spec.unwrap().clear_on_detach);
    assert_eq!(prop.trail_spec.unwrap().break_distance, Some(5.0));

    let mut changed = checkpoint.clone();
    changed
        .combat
        .as_mut()
        .unwrap()
        .props
        .iter_mut()
        .find(|prop| prop.weapon == WEAPON)
        .unwrap()
        .trail_spec
        .as_mut()
        .unwrap()
        .clear_on_detach = true;
    assert!(matches!(
        anim_sim::checkpoint::verify_checkpoint(&changed),
        Err(anim_sim::SimError::CheckpointHashMismatch(_))
    ));

    let mut changed = checkpoint;
    changed
        .combat
        .as_mut()
        .unwrap()
        .props
        .iter_mut()
        .find(|prop| prop.weapon == WEAPON)
        .unwrap()
        .trail_spec
        .as_mut()
        .unwrap()
        .break_distance = Some(6.0);
    assert!(matches!(
        anim_sim::checkpoint::verify_checkpoint(&changed),
        Err(anim_sim::SimError::CheckpointHashMismatch(_))
    ));
}

#[test]
fn extracted_prop_trail_has_the_same_width_at_two_tick_rates() {
    let mut doc = document();
    let owner = doc.scenes.get_mut(&SCENE).unwrap().nodes.get_mut(&A_OWNER).unwrap();
    owner.properties.get_mut("translation_x").unwrap().keys = [(0, 10.0), (12, 13.0)]
        .into_iter()
        .map(|(frame, x)| anim_project::PropertyKey {
            time: t(frame),
            value: PropertyValue::Float(x),
            easing: anim_project::Easing::Linear,
        })
        .collect();
    let extract = |mut doc: ProjectDocument, ticks_per_frame| {
        doc.simulation.ticks_per_frame = ticks_per_frame;
        let state = run(&mut context(doc), i64::from(ticks_per_frame) * 2);
        anim_sim::extract_frame(&state).unwrap().prop_trails[&PROP].last().unwrap().width
    };
    let a = extract(doc.clone(), 4);
    let b = extract(doc, 8);
    close(a, 0.08);
    assert_eq!(a.to_bits(), b.to_bits());
}

#[test]
fn offhand_ik_reaches_prop_anchor_without_moving_dominant_socket() {
    let mut doc = document();
    let scene = doc.scenes.get_mut(&SCENE).unwrap();
    let shoulder = NodeId::from_u128(101);
    let elbow = NodeId::from_u128(102);
    let wrist = NodeId::from_u128(103);
    let offhand = Uuid::from_u128(104);
    let anchor = Uuid::from_u128(105);
    let chain = Uuid::from_u128(106);
    let rig = scene.characters.get_mut(&A_OWNER).unwrap();
    for (id, parent, x, y) in [
        (shoulder, A_BONE, 0.0, 2.0),
        (elbow, shoulder, 1.0, 0.0),
        (wrist, elbow, 1.0, 0.0),
    ] {
        scene.nodes.insert(id, node(Some(parent), x, y, 0.0));
        rig.bones.insert(
            id,
            CharacterBone {
                parent: Some(parent),
                rest: BoneRest { x, y, rotation: 0.0, depth: 0.0 },
                length: 1.0,
                limit: WireJointLimit::Free,
                deform: true,
            },
        );
    }
    rig.chains.insert(
        chain,
        IkChainSpec {
            bones: vec![shoulder, elbow],
            effector: wrist,
            solver: WireSolverKind::TwoBone { pole: WirePoleSource::AuthoredSign(1) },
            blend: 1.0,
        },
    );
    rig.sockets.insert(
        offhand,
        SocketSpec {
            bone: wrist,
            local: SocketLocal {
                x: 0.0,
                y: 0.0,
                rotation: 0.0,
                scale_x: 1.0,
                scale_y: 1.0,
                depth: 0.0,
            },
            kind: WireSocketKind::Hand { is_left: true },
        },
    );
    let g = scene.combat.grips.get_mut(&GRIP).unwrap();
    g.second_hand = Some(offhand);
    g.second_anchor = Some(anchor);
    scene
        .combat
        .weapons
        .get_mut(&WEAPON)
        .unwrap()
        .anchors
        .push(WireWeaponAnchor { socket: anchor, offset: pose(0.0, -1.0, 0.0, 0.0) });
    let state = run(&mut context(doc), 1);
    let frames = state.character.as_ref().unwrap();
    let pose = frames.iter().find(|f| f.owner == A_OWNER).unwrap();
    let socket = |id: Uuid| {
        pose.socket_translations.iter().find(|(s, _)| *s == id.as_u128()).unwrap().1
    };
    assert_eq!(socket(SOCKET), [10.0, 1.0]);
    close(socket(offhand)[0], 11.0);
    close(socket(offhand)[1], 3.0);
    close(state.combat.unwrap().props[0].affine[4], 3.0);
}
