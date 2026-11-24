//! Task 10 project-to-domain adapter parity.

use anim_combat::types::{ReactionMotion, WeaponAction};
use anim_combat::wire::load;
use anim_core::{EventDefinitionId, FramePos, NodeId, Rational};
use anim_project::schema::combat::*;
use uuid::Uuid;

fn rat(n: i128, d: i128) -> Rational {
    Rational::new(n, d).unwrap()
}

fn data() -> CombatData {
    let participant = Uuid::from_u128(1);
    let weapon = Uuid::from_u128(2);
    let anchor = Uuid::from_u128(3);
    let hand = Uuid::from_u128(4);
    let second_hand = Uuid::from_u128(5);
    let grip = Uuid::from_u128(6);
    let sequence = Uuid::from_u128(7);
    let action = Uuid::from_u128(8);
    let contact = Uuid::from_u128(9);
    let trajectory = Uuid::from_u128(10);
    let arc = Uuid::from_u128(11);
    let mut data = CombatData::new();
    data.participants.insert(
        participant,
        WireParticipant {
            id: participant,
            entity: NodeId::from_u128(20),
            rig: Uuid::from_u128(21),
            root_override: Some(WireRootTransform {
                position: [1.0, 2.0],
                rotation: 0.5,
                depth: 3.0,
            }),
        },
    );
    data.weapons.insert(
        weapon,
        WireWeapon {
            id: weapon,
            entity: NodeId::from_u128(22),
            owner: participant,
            anchors: vec![
                WireWeaponAnchor {
                    socket: anchor,
                    offset: WireLocalTransform {
                        x: 1.0,
                        y: 0.0,
                        rotation: 0.0,
                        depth: 0.0,
                    },
                },
                WireWeaponAnchor {
                    socket: Uuid::from_u128(12),
                    offset: WireLocalTransform {
                        x: 0.0,
                        y: 1.0,
                        rotation: 0.0,
                        depth: 0.0,
                    },
                },
            ],
            collision: vec![WireCapsule2 {
                point1: [0.0, 0.0],
                point2: [1.0, 0.0],
                radius: 0.25,
            }],
            trail: WireTrailSpec {
                enabled: true,
                width: 0.2,
                fade: 0.4,
                max_points: 8,
                clear_on_detach: false,
                break_distance: Some(2.0),
            },
            tip: [3.0, 4.0],
        },
    );
    data.grips.insert(
        grip,
        WireGripDefinition {
            id: grip,
            weapon,
            anchor,
            hand,
            offset: WireLocalTransform { x: 2.0, y: 3.0, rotation: 0.25, depth: 0.5 },
            hand_pose: Some(Uuid::from_u128(13)),
            second_hand: Some(second_hand),
            second_anchor: Some(Uuid::from_u128(12)),
            blend: rat(1, 2),
        },
    );
    data.arcs.insert(
        arc,
        vec![
            WireArcKey { at: FramePos::zero(), angle: 0.0 },
            WireArcKey { at: FramePos::from_f64(1.0), angle: 1.0 },
        ],
    );
    data.trajectories.insert(
        trajectory,
        vec![WireTrajectoryKey {
            at: FramePos::zero(),
            pose: WireLocalTransform { x: 5.0, y: 6.0, rotation: 0.0, depth: 0.0 },
            scale: [2.0, 3.0],
        }],
    );
    data.body_capsules.insert(
        NodeId::from_u128(23),
        vec![WireCapsule2 { point1: [0.0, 0.0], point2: [0.0, 1.0], radius: 0.5 }],
    );
    data.sequences.insert(
        sequence,
        WireCombatSequence {
            id: sequence,
            participants: vec![participant],
            actions: [(
                action,
                WireActionRecord {
                    id: action,
                    participant,
                    weapon,
                    start: FramePos::zero(),
                    duration: rat(2, 1),
                    kind: WireWeaponAction::Swing { arc },
                },
            )]
            .into(),
            contacts: [(
                contact,
                WireContactMarker {
                    id: contact,
                    at: FramePos::new(0, rat(1, 2)).unwrap(),
                    attacker: WireAttackerPoint {
                        weapon,
                        bone: Uuid::from_u128(24),
                        position: [1.0, 2.0],
                    },
                    target: WireTargetPoint {
                        participant,
                        bone: Uuid::from_u128(25),
                        position: [3.0, 4.0],
                    },
                    duration: rat(1, 2),
                    reaction: Some(WireReactionEvent {
                        target: Uuid::from_u128(25),
                        kind: WireReactionKind::Knockback,
                        intensity: 0.75,
                        frame: FramePos::from_f64(1.0),
                        motion: Some(WireReactionMotion::Knockback {
                            impulse: [7.0, 8.0],
                            duration: rat(3, 2),
                        }),
                        recovery: Some(rat(1, 4)),
                    }),
                    effect_cue: Some(Uuid::from_u128(26)),
                    audio_cue: Some(Uuid::from_u128(27)),
                },
            )]
            .into(),
            timing_links: Vec::new(),
            auto_resolve: true,
            correction_limits: Some(WireCorrectionLimits {
                max_distance: 1.5,
                max_passes: 3,
            }),
        },
    );
    data.weapon_tracks.insert(
        weapon,
        WireWeaponTrack {
            weapon,
            state: WireAttachState::Blending { grip, progress: rat(1, 4) },
            action: WireWeaponAction::Throw { trajectory },
            override_pose: Some(WireLocalTransform {
                x: 9.0,
                y: 10.0,
                rotation: 0.5,
                depth: 0.25,
            }),
            blend_start: Some(FramePos::from_f64(2.0)),
            blend_trajectory: Some(trajectory),
        },
    );
    data.correction_proposals.insert(
        contact,
        WireRootCorrectionProposal {
            contact,
            delta: [0.1, 0.2],
            window: rat(1, 1),
            accepted: true,
        },
    );
    data
}

#[test]
fn load_preserves_every_authored_operand_and_clears_runtime_flags() {
    let wire = data();
    let loaded = load(&wire).expect("load");
    let participant =
        loaded.participants[&anim_combat::types::ParticipantId(Uuid::from_u128(1))].clone();
    assert_eq!(participant.root_override.unwrap().position, glam::DVec2::new(1.0, 2.0));

    let weapon = loaded.weapons[&anim_combat::types::WeaponId(Uuid::from_u128(2))].clone();
    assert_eq!(weapon.owner, anim_combat::types::ParticipantId(Uuid::from_u128(1)));
    assert_eq!(weapon.tip, glam::DVec2::new(3.0, 4.0));
    assert!(!weapon.trail.clear_on_detach);
    assert_eq!(weapon.trail.break_distance, Some(2.0));

    let grip = loaded.grips[&anim_combat::types::GripId(Uuid::from_u128(6))].clone();
    assert_eq!(grip.second_hand, Some(anim_combat::SocketId(Uuid::from_u128(5))));
    assert_eq!(grip.second_anchor, Some(anim_combat::SocketId(Uuid::from_u128(12))));

    let sequence =
        loaded.sequences[&anim_combat::types::CombatSequenceId(Uuid::from_u128(7))].clone();
    let action =
        sequence.actions[&anim_combat::types::ActionId(Uuid::from_u128(8))].clone();
    assert!(!action.events_emitted);
    assert!(matches!(action.kind, WeaponAction::Swing { .. }));
    let contact =
        sequence.contacts[&anim_combat::types::ContactMarkerId(Uuid::from_u128(9))].clone();
    assert_eq!(contact.effect_cue, Some(EventDefinitionId(Uuid::from_u128(26))));
    assert_eq!(contact.audio_cue, Some(EventDefinitionId(Uuid::from_u128(27))));
    assert!(matches!(
        contact.reaction.unwrap().motion,
        Some(ReactionMotion::Knockback { .. })
    ));
    assert_eq!(sequence.correction_limits.unwrap().max_passes, 3);

    let track =
        loaded.weapon_tracks[&anim_combat::types::WeaponId(Uuid::from_u128(2))].clone();
    assert!(!track.events_emitted);
    assert!(track.blend_start.is_some());
    assert!(track.blend_trajectory.is_some());
    assert!(loaded.arcs.contains_key(&anim_combat::types::ArcId(Uuid::from_u128(11))));
    assert!(loaded
        .trajectories
        .contains_key(&anim_combat::types::TrajectoryId(Uuid::from_u128(10))));
    assert!(loaded.body_capsules.contains_key(&NodeId::from_u128(23)));
    let proposal = loaded.correction_proposals
        [&anim_combat::types::ContactMarkerId(Uuid::from_u128(9))]
        .clone();
    assert!(proposal.accepted);
}

#[test]
fn unsupported_versions_are_refused_by_the_adapter() {
    let mut wire = data();
    wire.version = COMBAT_SCHEMA_VERSION + 1;
    assert!(load(&wire).is_err());
}
