//! Task 05 (blueprint): `solve_full_body` must resolve a bounded local/world
//! pose rather than return `Unsupported`. A state with no chains reduces to
//! rest FK; a malformed chain returns a typed refusal, never a panic.

use anim_character::schema::default_humanoid_rig;
use anim_character::types::RigDefinitionId;
use anim_character::{solve_full_body, CharError, CharResult, CharacterState};
use anim_core::{FramePos, Rational};

#[test]
fn solve_full_body_no_chains_yields_rest_fk() {
    let rig = default_humanoid_rig(RigDefinitionId::from_u128(1));
    let skeleton = anim_character::skeleton::Skeleton::from_rig(&rig).expect("skeleton");
    let state = CharacterState::new(skeleton);
    let at = FramePos::new(0, Rational::zero()).unwrap();

    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let r: CharResult<anim_character::ResolvedCharacter> = solve_full_body(&state, at);
        assert!(r.is_ok(), "solve_full_body with no chains must resolve, got {r:?}");
        r.unwrap()
    }));
    assert!(caught.is_ok(), "solve_full_body still panics");
    let resolved = caught.unwrap();

    assert_eq!(resolved.skeleton_id, rig.id);
    assert_eq!(resolved.frame, at);
    assert_eq!(resolved.world_pose.len(), skeleton_len(&rig));
    assert!(resolved.diagnostics.is_empty());
}

fn skeleton_len(rig: &anim_character::RigDefinition) -> usize {
    rig.bones.len()
}

#[test]
fn solve_full_body_bad_chain_weight_refuses_typed() {
    use anim_character::{IkChain, IkChainId, IkTarget, SolverKind};
    use glam::DVec2;

    let rig = default_humanoid_rig(RigDefinitionId::from_u128(1));
    let skeleton = anim_character::skeleton::Skeleton::from_rig(&rig).expect("skeleton");
    let mut state = CharacterState::new(skeleton);

    let chain_id = IkChainId::from_u128(0x77);
    let b1 = anim_character::BoneId::from_u128(7);
    let b2 = anim_character::BoneId::from_u128(8);
    let eff = anim_character::BoneId::from_u128(9);
    state.active_chains.insert(
        chain_id,
        IkChain {
            id: chain_id,
            bones: vec![b1, b2],
            effector: eff,
            solver: SolverKind::TwoBone { pole: anim_character::ik::two_bone::PoleSource::AuthoredSign(1) },
            blend: 1.0,
        },
    );
    state.targets.insert(
        chain_id,
        vec![IkTarget {
            chain: chain_id,
            position: DVec2::new(1.0, 1.0),
            orientation: 0.0,
            weight: -1.0, // invalid: negative weight
        }],
    );

    let at = FramePos::new(0, Rational::zero()).unwrap();
    let result = solve_full_body(&state, at);
    assert!(matches!(result, Err(CharError::NonFinite { .. })), "negative weight must refuse typed: {result:?}");

    // The caller's state is unchanged (transactional).
    assert_eq!(state.active_chains.len(), 1);
    assert_eq!(state.targets[&chain_id].len(), 1);
}
