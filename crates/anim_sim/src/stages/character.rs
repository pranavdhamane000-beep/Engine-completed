//! Character stage (blueprint task 07): compile saved `CharacterBinding`
//! data into a runtime `anim_character::CharacterState` once per context,
//! solve it at canonical simulation ticks, and expose a thin `PartialEq`
//! packet (`CharacterFrame`) for checkpoint/hash/replay.
//!
//! The compiled skeleton is NOT part of the hashed state — only the thin
//! output packet is. No-rig documents produce `None` and therefore add zero
//! bytes to the checkpoint payload (legacy G4 digests unchanged).

use anim_character::motion::ContactLock;
use anim_character::types::{IkChainId, RigDefinitionId, SocketId};
use anim_character::{
    BoneId, CharacterState, IkChain, IkTarget, JointLimit, ResolvedCharacter,
    RigDefinition, SolverKind,
};
use anim_core::FramePos;
use anim_project::schema::character::{
    CharacterBinding, WireJointLimit, WirePoleSource, WireSolverKind,
};
use anim_project::SceneData;
use glam::DVec2;

/// Thin hashable/replayable packet for one solved character at one tick.
/// Matrix entries are row-major [f64; 3]; sockets/pins/diagnostics are
/// ordered by stable IDs. The compiled skeleton is deliberately absent.
#[derive(Debug, Clone, PartialEq)]
pub struct CharacterFrame {
    pub owner: anim_core::NodeId,
    pub local_rotations: Vec<(u128, f64, [f64; 2])>,
    pub world_translations: Vec<(u128, [f64; 2])>,
    /// Full solved world affine per bone: (id, [rotation, scale_x, scale_y, tx, ty, depth]).
    /// Row-major Mat3 is reconstructed with trs_matrix; used for rigid attachment.
    pub world_affines: Vec<(u128, [f64; 6])>,
    pub socket_translations: Vec<(u128, [f64; 2])>,
    pub pins: Vec<(u128, [f64; 2])>,
    pub diagnostic_count: usize,
}

impl CharacterFrame {
    fn from_resolved(owner: anim_core::NodeId, r: &ResolvedCharacter) -> Self {
        let mut local_rotations: Vec<(u128, f64, [f64; 2])> = r
            .pose
            .iter()
            .map(|(id, t)| (id.0.0.as_u128(), t.rotation, [t.translation.x, t.translation.y]))
            .collect();
        local_rotations.sort_by_key(|x| x.0);
        let mut world_translations: Vec<(u128, [f64; 2])> = r
            .world_pose
            .world
            .iter()
            .map(|(id, w)| (id.0.0.as_u128(), [w.translation.x, w.translation.y]))
            .collect();
        world_translations.sort_by_key(|x| x.0);
        let mut world_affines: Vec<(u128, [f64; 6])> = r
            .world_pose
            .world
            .iter()
            .map(|(id, w)| (id.0.0.as_u128(), [
                w.rotation, w.scale.x, w.scale.y, w.translation.x, w.translation.y, w.depth,
            ]))
            .collect();
        world_affines.sort_by_key(|x| x.0);
        let mut socket_translations: Vec<(u128, [f64; 2])> = r
            .sockets
            .iter()
            .map(|(id, w)| (id.0.as_u128(), [w.translation.x, w.translation.y]))
            .collect();
        socket_translations.sort_by_key(|x| x.0);
        let mut pins: Vec<(u128, [f64; 2])> = r
            .contacts
            .iter()
            .filter(|(_, c)| c.active)
            .map(|(id, c)| (id.0.0.as_u128(), [c.world_pin.x, c.world_pin.y]))
            .collect();
        pins.sort_by_key(|x| x.0);
        Self {
            owner,
            local_rotations,
            world_translations,
            world_affines,
            socket_translations,
            pins,
            diagnostic_count: r.diagnostics.len(),
        }
    }
}

/// A compiled, immutable character runtime. Built once from the saved
/// binding; never mutated by stepping or seeking.
pub struct CompiledCharacter {
    pub owner: anim_core::NodeId,
    pub state: CharacterState,
    pub root_motion_keys: Vec<(f64, [f64; 3])>, // (seconds, [x,y,rotation])
}

fn map_limit(l: &WireJointLimit) -> JointLimit {
    match l {
        WireJointLimit::Free => JointLimit::Free,
        WireJointLimit::Fixed => JointLimit::Fixed,
        WireJointLimit::Revolute { min, max } => JointLimit::Revolute { min: *min, max: *max },
        WireJointLimit::Ball { cone_half_angle } => JointLimit::Ball { cone_half_angle: *cone_half_angle },
    }
}

fn map_solver(s: &WireSolverKind) -> SolverKind {
    match s {
        WireSolverKind::TwoBone { pole } => SolverKind::TwoBone {
            pole: match pole {
                WirePoleSource::Fixed { x, y } => anim_character::ik::two_bone::PoleSource::Fixed(DVec2::new(*x, *y)),
                WirePoleSource::Bone(id) => anim_character::ik::two_bone::PoleSource::Bone(BoneId(*id)),
                WirePoleSource::AuthoredSign(sign) => anim_character::ik::two_bone::PoleSource::AuthoredSign(*sign),
            },
        },
        WireSolverKind::Fabrik { tolerance } => SolverKind::Fabrik { tolerance: *tolerance },
        WireSolverKind::Ccd { gain } => SolverKind::Ccd { gain: *gain },
        WireSolverKind::JacobianDls { lambda } => SolverKind::JacobianDls { lambda: *lambda },
    }
}

/// Compile one saved character binding into a runtime state. The `rig_id`
/// UUID is mapped to a deterministic RigDefinitionId from its bytes.
pub fn compile_character(owner: anim_core::NodeId, b: &CharacterBinding) -> Result<CompiledCharacter, String> {
    let mut state = CharacterState::new(anim_character::skeleton::Skeleton::from_rig(&RigDefinition {
        id: RigDefinitionId(b.rig_id),
        schema_version: anim_character::schema::RIG_SCHEMA_VERSION,
        name: format!("compiled-{owner}"),
        bones: Vec::new(),
        sockets: Vec::new(),
    }).map_err(|e| e.to_string())?);

    // Build the skeleton directly from the binding bones so we can preserve
    // the authored IDs and parent links.
    let mut bones = Vec::new();
    for (node, cb) in &b.bones {
        bones.push(anim_character::skeleton::Bone::new(
            BoneId(*node),
            cb.parent.map(BoneId),
            anim_character::pose::LocalTransform::new(
                cb.rest.x, cb.rest.y, cb.rest.rotation, 1.0, 1.0, cb.rest.depth,
            ),
            cb.length,
            map_limit(&cb.limit),
            cb.deform,
        ));
    }
    let rig = RigDefinition {
        id: RigDefinitionId(b.rig_id),
        schema_version: anim_character::schema::RIG_SCHEMA_VERSION,
        name: format!("compiled-{owner}"),
        bones,
        sockets: Vec::new(),
    };
    state.skeleton = anim_character::skeleton::Skeleton::from_rig(&rig).map_err(|e| e.to_string())?;

    // Chains and targets.
    for (cid, spec) in &b.chains {
        let chain_id = IkChainId(*cid);
        state.active_chains.insert(
            chain_id,
            IkChain {
                id: chain_id,
                bones: spec.bones.iter().copied().map(BoneId).collect(),
                effector: BoneId(spec.effector),
                solver: map_solver(&spec.solver),
                blend: spec.blend,
            },
        );
        if let Some(keys) = b.targets.get(cid) {
            let mut targets: Vec<IkTarget> = keys
                .iter()
                .map(|k| IkTarget {
                    chain: chain_id,
                    position: DVec2::new(k.x, k.y),
                    orientation: k.orientation,
                    weight: k.weight,
                })
                .collect();
            targets.sort_by(|a, z| {
                a.position.x.total_cmp(&z.position.x).then(a.position.y.total_cmp(&z.position.y))
            });
            state.targets.insert(chain_id, targets);
        }
    }

    // Contact locks from authored spans with explicit pins.
    for (effector, spans) in &b.contacts {
        for span in spans {
            if let Some(pin) = &span.pin {
                state.contact_locks.insert(
                    BoneId(*effector),
                    ContactLock {
                        active: true,
                        world_pin: DVec2::new(pin.x, pin.y),
                        release: anim_character::motion::LockRelease::Frame(span.start),
                        bone: BoneId(*effector),
                    },
                );
            }
        }
    }

    // Sockets.
    for (sid, spec) in &b.sockets {
        state.sockets.insert(
            SocketId(*sid),
            anim_character::socket::Socket::new(
                SocketId(*sid),
                BoneId(spec.bone),
                anim_character::pose::LocalTransform::new(
                    spec.local.x, spec.local.y, spec.local.rotation,
                    spec.local.scale_x, spec.local.scale_y, spec.local.depth,
                ),
                map_socket_kind(spec),
            ),
        );
    }

    // Root motion keys (explicit curve when authored) — seconds → [x,y,rot].
    let root_motion_keys = Vec::new();

    Ok(CompiledCharacter { owner, state, root_motion_keys })
}

fn map_socket_kind(spec: &anim_project::schema::character::SocketSpec) -> anim_character::socket::SocketKind {
    use anim_project::schema::character::WireSocketKind;
    match spec.kind {
        WireSocketKind::Hand { is_left } => anim_character::socket::SocketKind::Hand { is_left },
        WireSocketKind::Foot { is_left } => anim_character::socket::SocketKind::Foot { is_left },
        WireSocketKind::Face { .. } => anim_character::socket::SocketKind::Face { kind: anim_character::socket::FaceSocketKind::Head },
        WireSocketKind::Weapon { slot } => anim_character::socket::SocketKind::Weapon { slot },
        WireSocketKind::Custom(code) => anim_character::socket::SocketKind::Custom(code),
    }
}

/// Compile all characters in a scene. Sorted by owner NodeId for determinism.
pub fn compile_all(scene: &SceneData) -> Result<Vec<CompiledCharacter>, String> {
    let mut owners: Vec<_> = scene.characters.keys().copied().collect();
    owners.sort();
    owners
        .into_iter()
        .map(|owner| compile_character(owner, &scene.characters[&owner]))
        .collect()
}

/// Solve one compiled character at the exact frame position; return the
/// thin packet. The solve reads only immutable compiled state, so cold
/// forward, warm-up and seek all produce identical bytes.
pub fn solve_frame(c: &CompiledCharacter, at: FramePos) -> Result<CharacterFrame, String> {
    let r = anim_character::solve_full_body(&c.state, at).map_err(|e| e.to_string())?;
    Ok(CharacterFrame::from_resolved(c.owner, &r))
}
