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
    CharacterBinding, IkTargetKey, WireJointLimit, WirePoleSource, WireSocketKind,
    WireSolverKind,
};
use anim_project::SceneData;
use glam::DVec2;
use std::collections::BTreeMap;
use uuid::Uuid;

/// Thin hashable/replayable packet for one solved character at one tick.
/// Matrix entries are row-major [f64; 3]; sockets/pins/diagnostics are
/// ordered by stable IDs. The compiled skeleton is deliberately absent.
#[derive(Debug, Clone, PartialEq)]
pub struct CharacterFrame {
    pub owner: anim_core::NodeId,
    /// Present only for multi-rig actors; legacy frames retain zero added bytes.
    pub rig_id: Option<Uuid>,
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
    pub(super) fn from_resolved(
        owner: anim_core::NodeId,
        rig_id: Option<Uuid>,
        r: &ResolvedCharacter,
    ) -> Self {
        let mut local_rotations: Vec<(u128, f64, [f64; 2])> = r
            .pose
            .iter()
            .map(|(id, t)| {
                (id.0 .0.as_u128(), t.rotation, [t.translation.x, t.translation.y])
            })
            .collect();
        local_rotations.sort_by_key(|x| x.0);
        let mut world_translations: Vec<(u128, [f64; 2])> = r
            .world_pose
            .world
            .iter()
            .map(|(id, w)| (id.0 .0.as_u128(), [w.translation.x, w.translation.y]))
            .collect();
        world_translations.sort_by_key(|x| x.0);
        let mut world_affines: Vec<(u128, [f64; 6])> = r
            .world_pose
            .world
            .iter()
            .map(|(id, w)| {
                (
                    id.0 .0.as_u128(),
                    [
                        w.rotation,
                        w.scale.x,
                        w.scale.y,
                        w.translation.x,
                        w.translation.y,
                        w.depth,
                    ],
                )
            })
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
            .map(|(id, c)| (id.0 .0.as_u128(), [c.world_pin.x, c.world_pin.y]))
            .collect();
        pins.sort_by_key(|x| x.0);
        Self {
            owner,
            rig_id,
            local_rotations,
            world_translations,
            world_affines,
            socket_translations,
            pins,
            diagnostic_count: r.diagnostics.len(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct CompiledContact {
    pub start: FramePos,
    pub end: FramePos,
    pub plane: anim_character::motion::GroundPlane,
    pub sole_offset: DVec2,
    pub pin: Option<DVec2>,
    pub orientation: f64,
}

/// A compiled, immutable character runtime. Built once from the saved
/// binding; never mutated by stepping or seeking.
pub struct CompiledCharacter {
    pub owner: anim_core::NodeId,
    pub rig_id: Uuid,
    pub state: CharacterState,
    pub variants: BTreeMap<Uuid, Box<CompiledCharacter>>,
    /// Maps BoneId -> scene pivot NodeId (from binding.bones keys).
    pub bone_to_pivot: BTreeMap<BoneId, anim_core::NodeId>,
    pub target_keys: BTreeMap<IkChainId, Vec<IkTargetKey>>,
    pub contacts: BTreeMap<BoneId, Vec<CompiledContact>>,
    pub root_motion_keys: Vec<(f64, [f64; 3])>, // (seconds, [x,y,rotation])
}

impl CompiledCharacter {
    pub fn selected_rig_id(
        &self,
        snapshot: &anim_scene::snapshot::SceneSnapshot,
    ) -> Option<Uuid> {
        snapshot.character_rigs.get(&self.owner).map(|rig| Uuid::from_u128(*rig))
    }

    pub fn active_for_snapshot(
        &self,
        snapshot: &anim_scene::snapshot::SceneSnapshot,
    ) -> Result<&Self, String> {
        let Some(rig_id) = self.selected_rig_id(snapshot) else {
            return Ok(self);
        };
        if rig_id == self.rig_id {
            return Ok(self);
        }
        self.variants
            .get(&rig_id)
            .map(|variant| variant.as_ref())
            .ok_or_else(|| format!("character {} has no compiled rig {rig_id}", self.owner))
    }
}

fn map_limit(l: &WireJointLimit) -> JointLimit {
    match l {
        WireJointLimit::Free => JointLimit::Free,
        WireJointLimit::Fixed => JointLimit::Fixed,
        WireJointLimit::Revolute { min, max } => {
            JointLimit::Revolute { min: *min, max: *max }
        }
        WireJointLimit::Ball { cone_half_angle } => {
            JointLimit::Ball { cone_half_angle: *cone_half_angle }
        }
    }
}

fn map_solver(s: &WireSolverKind) -> SolverKind {
    match s {
        WireSolverKind::TwoBone { pole } => SolverKind::TwoBone {
            pole: match pole {
                WirePoleSource::Fixed { x, y } => {
                    anim_character::ik::two_bone::PoleSource::Fixed(DVec2::new(*x, *y))
                }
                WirePoleSource::Bone(id) => {
                    anim_character::ik::two_bone::PoleSource::Bone(BoneId(*id))
                }
                WirePoleSource::AuthoredSign(sign) => {
                    anim_character::ik::two_bone::PoleSource::AuthoredSign(*sign)
                }
            },
        },
        WireSolverKind::Fabrik { tolerance } => {
            SolverKind::Fabrik { tolerance: *tolerance }
        }
        WireSolverKind::Ccd { gain } => SolverKind::Ccd { gain: *gain },
        WireSolverKind::JacobianDls { lambda } => {
            SolverKind::JacobianDls { lambda: *lambda }
        }
    }
}

/// Compile one saved character binding into a runtime state. The `rig_id`
/// UUID is mapped to a deterministic RigDefinitionId from its bytes.
pub fn compile_character(
    owner: anim_core::NodeId,
    b: &CharacterBinding,
) -> Result<CompiledCharacter, String> {
    let mut state = CharacterState::new(
        anim_character::skeleton::Skeleton::from_rig(&RigDefinition {
            id: RigDefinitionId(b.rig_id),
            schema_version: anim_character::schema::RIG_SCHEMA_VERSION,
            name: format!("compiled-{owner}"),
            bones: Vec::new(),
            sockets: Vec::new(),
        })
        .map_err(|e| e.to_string())?,
    );

    // Build the skeleton directly from the binding bones so we can preserve
    // the authored IDs and parent links.
    let mut bones = Vec::new();
    for (node, cb) in &b.bones {
        bones.push(anim_character::skeleton::Bone::new(
            BoneId(*node),
            cb.parent.map(BoneId),
            anim_character::pose::LocalTransform::new(
                cb.rest.x,
                cb.rest.y,
                cb.rest.rotation,
                1.0,
                1.0,
                cb.rest.depth,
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
    state.skeleton =
        anim_character::skeleton::Skeleton::from_rig(&rig).map_err(|e| e.to_string())?;
    state.pelvis_correction_limit_world = b.pelvis_correction_limit_world;

    // Chains and frame-keyed targets. Runtime targets are sampled per solve;
    // storing every key as simultaneous targets would average the whole track.
    let mut target_keys = BTreeMap::new();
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
            target_keys.insert(chain_id, keys.clone());
        }
    }

    // Contact spans become immutable schedules. Pins are acquired from the
    // authored start-frame pose when the simulation context is prepared.
    let mut contacts = BTreeMap::new();
    for (effector, spans) in &b.contacts {
        let bone = BoneId(*effector);
        let socket = b
            .sockets
            .values()
            .find(|socket| {
                socket.bone == *effector
                    && matches!(socket.kind, WireSocketKind::Foot { .. })
            })
            .ok_or_else(|| format!("contact effector {effector} has no foot socket"))?;
        let mut compiled = Vec::with_capacity(spans.len());
        for span in spans {
            let plane = anim_character::motion::GroundPlane::new(
                DVec2::new(span.normal_x, span.normal_y),
                span.plane_distance,
            )
            .map_err(|e| e.to_string())?;
            let sole_offset =
                span.pin.map_or(DVec2::new(socket.local.x, socket.local.y), |pin| {
                    DVec2::new(pin.x, pin.y)
                });
            compiled.push(CompiledContact {
                start: span.start,
                end: span.end,
                plane,
                sole_offset,
                pin: None,
                orientation: 0.0,
            });
        }
        contacts.insert(bone, compiled);
    }

    // Sockets.
    for (sid, spec) in &b.sockets {
        state.sockets.insert(
            SocketId(*sid),
            anim_character::socket::Socket::new(
                SocketId(*sid),
                BoneId(spec.bone),
                anim_character::pose::LocalTransform::new(
                    spec.local.x,
                    spec.local.y,
                    spec.local.rotation,
                    spec.local.scale_x,
                    spec.local.scale_y,
                    spec.local.depth,
                ),
                map_socket_kind(spec),
            ),
        );
    }

    // Root motion keys (explicit curve when authored) — seconds → [x,y,rot].
    let root_motion_keys = Vec::new();

    // Build bone_to_pivot map from binding.bones keys (BoneId == pivot NodeId).
    let mut bone_to_pivot = BTreeMap::new();
    for pivot_node in b.bones.keys() {
        bone_to_pivot.insert(BoneId(*pivot_node), *pivot_node);
    }

    Ok(CompiledCharacter {
        owner,
        rig_id: b.rig_id,
        state,
        variants: BTreeMap::new(),
        bone_to_pivot,
        target_keys,
        contacts,
        root_motion_keys,
    })
}

fn map_socket_kind(
    spec: &anim_project::schema::character::SocketSpec,
) -> anim_character::socket::SocketKind {
    use anim_project::schema::character::WireSocketKind;
    match spec.kind {
        WireSocketKind::Hand { is_left } => {
            anim_character::socket::SocketKind::Hand { is_left }
        }
        WireSocketKind::Foot { is_left } => {
            anim_character::socket::SocketKind::Foot { is_left }
        }
        WireSocketKind::Face { .. } => anim_character::socket::SocketKind::Face {
            kind: anim_character::socket::FaceSocketKind::Head,
        },
        WireSocketKind::Weapon { slot } => {
            anim_character::socket::SocketKind::Weapon { slot }
        }
        WireSocketKind::Custom(code) => anim_character::socket::SocketKind::Custom(code),
    }
}

/// Compile all characters in a scene. Sorted by owner NodeId for determinism.
pub fn compile_all(
    scene: &SceneData,
    frame_rate: anim_core::FrameRate,
) -> Result<Vec<CompiledCharacter>, String> {
    if !scene.character_variants.is_empty() {
        anim_project::schema::character_variant::validate_character_variants(scene)
            .map_err(|error| error.to_string())?;
    }
    let mut owners: Vec<_> = scene.characters.keys().copied().collect();
    owners.sort();
    owners
        .into_iter()
        .map(|owner| {
            let mut default = compile_character(owner, &scene.characters[&owner])?;
            let default_rig_id = default.rig_id;
            if let Some(variants) = scene.character_variants.get(&owner) {
                for (rig_id, binding) in variants {
                    let mut compiled = compile_character(owner, binding)?;
                    restrict_contacts_to_active_intervals(
                        &mut compiled,
                        scene,
                        frame_rate,
                        owner,
                        *rig_id,
                    )?;
                    default.variants.insert(*rig_id, Box::new(compiled));
                }
                restrict_contacts_to_active_intervals(
                    &mut default,
                    scene,
                    frame_rate,
                    owner,
                    default_rig_id,
                )?;
            }
            Ok(default)
        })
        .collect()
}

fn restrict_contacts_to_active_intervals(
    character: &mut CompiledCharacter,
    scene: &SceneData,
    frame_rate: anim_core::FrameRate,
    owner: anim_core::NodeId,
    rig_id: Uuid,
) -> Result<(), String> {
    let intervals = anim_project::schema::character_variant::active_rig_intervals(
        scene, frame_rate, owner,
    )
    .map_err(|error| error.to_string())?;
    for contacts in character.contacts.values_mut() {
        let authored = contacts.clone();
        contacts.clear();
        for interval in intervals.iter().filter(|interval| interval.rig_id == rig_id) {
            for contact in &authored {
                let start = match (interval.start, Some(contact.start)) {
                    (Some(start), Some(contact_start)) => Some(start.max(contact_start)),
                    (Some(start), None) => Some(start),
                    (None, Some(contact_start)) => Some(contact_start),
                    (None, None) => None,
                }
                .ok_or_else(|| "contact interval has no start".to_string())?;
                let end = match (interval.end, Some(contact.end)) {
                    (Some(end), Some(contact_end)) => Some(end.min(contact_end)),
                    (Some(end), None) => Some(end),
                    (None, Some(contact_end)) => Some(contact_end),
                    (None, None) => None,
                }
                .ok_or_else(|| "contact interval has no end".to_string())?;
                if start < end {
                    let mut clipped = contact.clone();
                    clipped.start = start;
                    clipped.end = end;
                    contacts.push(clipped);
                }
            }
        }
        contacts.sort_by_key(|contact| (contact.start, contact.end));
    }
    Ok(())
}

/// Solve one compiled character at the exact frame position; return the
/// thin packet. The solve reads only immutable compiled state, so cold
/// forward, warm-up and seek all produce identical bytes.
///
/// This function evaluates the scene snapshot to get the authored world
/// transforms, seeds the character's local pose from them (per Task 07
/// contract: Local control = inverse(rest) × inverse(parentWorld) × pivotWorld),
/// then runs the full-body solve.
pub fn solve_frame(
    c: &CompiledCharacter,
    at: FramePos,
    snapshot: &anim_scene::snapshot::SceneSnapshot,
) -> Result<CharacterFrame, String> {
    let rig_id = c.selected_rig_id(snapshot);
    let active = c.active_for_snapshot(snapshot)?;
    let state = seed_active_frame(active, snapshot)?;
    let resolved =
        anim_character::solve_full_body(&state, at).map_err(|e| e.to_string())?;
    Ok(CharacterFrame::from_resolved(c.owner, rig_id, &resolved))
}

pub(super) fn seed_frame(
    c: &CompiledCharacter,
    snapshot: &anim_scene::snapshot::SceneSnapshot,
) -> Result<CharacterState, String> {
    seed_active_frame(c.active_for_snapshot(snapshot)?, snapshot)
}

fn seed_active_frame(
    c: &CompiledCharacter,
    snapshot: &anim_scene::snapshot::SceneSnapshot,
) -> Result<CharacterState, String> {
    use anim_character::pose::{matrix_to_world_transform_with_depth, WorldTransform};

    // Extract authored world transforms for each bone's pivot node.
    let mut authored_world: BTreeMap<BoneId, WorldTransform> = BTreeMap::new();
    for (&bone_id, &pivot_node) in &c.bone_to_pivot {
        // Find the node in the snapshot.
        let node =
            snapshot.nodes.iter().find(|n| n.id == pivot_node).ok_or_else(|| {
                format!("pivot node {} not found in snapshot", pivot_node)
            })?;
        let wt = matrix_to_world_transform_with_depth(
            &node.world_transform,
            node.physical_depth.unwrap_or(node.z),
        );
        authored_world.insert(bone_id, wt);
    }

    // Get owner world transform.
    let owner_node = snapshot
        .nodes
        .iter()
        .find(|n| n.id == c.owner)
        .ok_or_else(|| format!("owner node {} not found in snapshot", c.owner))?;
    let owner_world = matrix_to_world_transform_with_depth(
        &owner_node.world_transform,
        owner_node.physical_depth.unwrap_or(owner_node.z),
    );

    // Clone state and seed from authored worlds.
    let mut seeded_state = c.state.clone();
    seeded_state
        .seed_from_worlds(&authored_world, owner_world)
        .map_err(|e| e.to_string())?;
    sample_targets(c, &mut seeded_state, snapshot)?;
    apply_contact_schedule(c, &mut seeded_state, snapshot.position)?;
    Ok(seeded_state)
}

fn sample_targets(
    c: &CompiledCharacter,
    state: &mut CharacterState,
    snapshot: &anim_scene::snapshot::SceneSnapshot,
) -> Result<(), String> {
    state.targets.clear();
    for (chain_id, keys) in &c.target_keys {
        let Some(key) = keys.iter().rev().find(|key| key.at <= snapshot.position) else {
            continue;
        };
        let mut position = DVec2::new(key.x, key.y);
        if let Some(node_id) = key.node {
            let node =
                snapshot.nodes.iter().find(|node| node.id == node_id).ok_or_else(|| {
                    format!("target node {node_id} missing from snapshot")
                })?;
            let world = anim_character::pose::matrix_to_world_transform_with_depth(
                &node.world_transform,
                node.physical_depth.unwrap_or(node.z),
            );
            let (sin, cos) = world.rotation.sin_cos();
            position = world.translation
                + DVec2::new(
                    cos * position.x - sin * position.y,
                    sin * position.x + cos * position.y,
                );
        }
        state.targets.insert(
            *chain_id,
            vec![IkTarget {
                chain: *chain_id,
                position,
                orientation: key.orientation,
                weight: key.weight,
            }],
        );
    }
    Ok(())
}

fn apply_contact_schedule(
    c: &CompiledCharacter,
    state: &mut CharacterState,
    at: FramePos,
) -> Result<(), String> {
    state.contact_locks.clear();
    for (bone, contacts) in &c.contacts {
        for contact in
            contacts.iter().filter(|contact| contact.start <= at && at < contact.end)
        {
            let pin = contact
                .pin
                .ok_or_else(|| format!("contact pin for bone {bone} was not prepared"))?;
            state.contact_locks.insert(
                *bone,
                ContactLock {
                    active: true,
                    world_pin: pin,
                    sole_offset: contact.sole_offset,
                    orientation: contact.orientation,
                    release: anim_character::motion::LockRelease::Frame(contact.end),
                    bone: *bone,
                },
            );
        }
    }
    Ok(())
}

pub(crate) fn prepare_contacts(
    characters: &mut [CompiledCharacter],
    document: &anim_project::ProjectDocument,
    scene: anim_core::SceneId,
) -> Result<(), String> {
    for character in characters {
        prepare_compiled_contacts(character, document, scene)?;
        for variant in character.variants.values_mut() {
            prepare_compiled_contacts(variant, document, scene)?;
        }
    }
    Ok(())
}

fn prepare_compiled_contacts(
    character: &mut CompiledCharacter,
    document: &anim_project::ProjectDocument,
    scene: anim_core::SceneId,
) -> Result<(), String> {
    let pending: Vec<_> = character
        .contacts
        .iter()
        .flat_map(|(bone, contacts)| {
            contacts
                .iter()
                .filter(|contact| contact.pin.is_none())
                .map(move |contact| (*bone, contact.clone()))
        })
        .collect();
    for (bone, contact) in pending {
        let snapshot = anim_scene::SceneEvaluator::evaluate(document, scene, contact.start)
            .map_err(|e| e.to_string())?;
        let mut authored = seed_authored_frame(character, &snapshot)?;
        authored.active_chains.clear();
        authored.targets.clear();
        authored.contact_locks.clear();
        let resolved = anim_character::solve_full_body(&authored, contact.start)
            .map_err(|e| e.to_string())?;
        let socket_id = character
            .state
            .sockets
            .iter()
            .find(|(_, socket)| socket.bone == bone)
            .map(|(id, _)| *id)
            .ok_or_else(|| format!("contact bone {bone} has no socket"))?;
        let socket = resolved
            .sockets
            .get(&socket_id)
            .ok_or_else(|| format!("contact bone {bone} has no resolved socket"))?;
        let acquired = anim_character::motion::GroundContact::acquire(
            bone,
            resolved
                .world_pose
                .get(bone)
                .ok_or_else(|| format!("contact bone {bone} missing"))?
                .translation,
            socket.rotation,
            contact.sole_offset,
            contact.plane,
            anim_character::motion::LockRelease::Frame(contact.end),
        )
        .map_err(|e| e.to_string())?;
        let target = character
            .contacts
            .get_mut(&bone)
            .expect("contact bone")
            .iter_mut()
            .find(|entry| entry.start == contact.start && entry.end == contact.end)
            .expect("pending contact");
        target.pin = Some(acquired.pin);
        target.orientation = acquired.orientation;
    }
    Ok(())
}

fn seed_authored_frame(
    c: &CompiledCharacter,
    snapshot: &anim_scene::snapshot::SceneSnapshot,
) -> Result<CharacterState, String> {
    use anim_character::pose::matrix_to_world_transform_with_depth;
    let mut authored_world = BTreeMap::new();
    for (&bone_id, &pivot_node) in &c.bone_to_pivot {
        let node = snapshot
            .nodes
            .iter()
            .find(|node| node.id == pivot_node)
            .ok_or_else(|| format!("pivot node {pivot_node} missing from snapshot"))?;
        authored_world.insert(
            bone_id,
            matrix_to_world_transform_with_depth(
                &node.world_transform,
                node.physical_depth.unwrap_or(node.z),
            ),
        );
    }
    let owner_node = snapshot
        .nodes
        .iter()
        .find(|node| node.id == c.owner)
        .ok_or_else(|| format!("owner node {} missing from snapshot", c.owner))?;
    let owner_world = matrix_to_world_transform_with_depth(
        &owner_node.world_transform,
        owner_node.physical_depth.unwrap_or(owner_node.z),
    );
    let mut state = c.state.clone();
    state.seed_from_worlds(&authored_world, owner_world).map_err(|e| e.to_string())?;
    Ok(state)
}
