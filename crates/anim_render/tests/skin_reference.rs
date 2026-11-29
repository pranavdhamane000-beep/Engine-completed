//! Independent numerical reference for weighted character skinning (Task 15).

use anim_core::NodeId;
use anim_project::schema::deformation::{
    FfdControlV1, FfdLatticeV1, MorphTargetV1, SkinDeformationV1, SKIN_DEFORMATION_VERSION,
};
use anim_project::schema::skin::{
    SkinBindingV1, SkinBone, SkinInfluence, SkinVertex, WireMatrix3, SKIN_BINDING_VERSION,
};
use anim_render::skinning::{mesh_geometry, skin_mesh, MeshHistoryEntry, MeshKey};
use anim_render::{CameraMatrices, PreviousFrameState, RenderFrame, RenderQuality};
use anim_scene::deformation::ResolvedSkinDeformation;
use std::collections::BTreeMap;

fn identity() -> WireMatrix3 {
    WireMatrix3 { m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] }
}

fn translation(x: f64, y: f64) -> WireMatrix3 {
    WireMatrix3 { m: [[1.0, 0.0, x], [0.0, 1.0, y], [0.0, 0.0, 1.0]] }
}

fn vertex(influences: Vec<SkinInfluence>) -> SkinVertex {
    SkinVertex { bind: [0.0, 0.0], uv: [0.25, 0.75], influences }
}

fn skin(bones: Vec<SkinBone>, vertices: Vec<SkinVertex>) -> SkinBindingV1 {
    SkinBindingV1 {
        version: SKIN_BINDING_VERSION,
        rest_owner: identity(),
        rest_art: identity(),
        bones,
        vertices,
        triangles: vec![[0, 1, 2]],
    }
}

fn close(actual: [f64; 2], expected: [f64; 2]) {
    assert!((actual[0] - expected[0]).abs() < 1e-9, "{actual:?} != {expected:?}");
    assert!((actual[1] - expected[1]).abs() < 1e-9, "{actual:?} != {expected:?}");
}

fn authored_depths(solved: &BTreeMap<NodeId, [f64; 6]>) -> BTreeMap<NodeId, f64> {
    solved.iter().map(|(&bone, affine)| (bone, affine[5])).collect()
}

#[test]
fn weighted_translation_matches_hand_computed_reference() {
    let a = NodeId::from_u128(1);
    let b = NodeId::from_u128(2);
    let binding = skin(
        vec![
            SkinBone { bone: a, inverse_bind: identity() },
            SkinBone { bone: b, inverse_bind: identity() },
        ],
        vec![
            vertex(vec![
                SkinInfluence { bone: a, weight: 0.25 },
                SkinInfluence { bone: b, weight: 0.75 },
            ]),
            SkinVertex {
                bind: [1.0, 0.0],
                uv: [1.0, 0.0],
                influences: vec![SkinInfluence { bone: a, weight: 1.0 }],
            },
            SkinVertex {
                bind: [0.0, 1.0],
                uv: [0.0, 1.0],
                influences: vec![SkinInfluence { bone: b, weight: 1.0 }],
            },
        ],
    );
    let solved = BTreeMap::from([
        (a, [0.0, 1.0, 1.0, 2.0, 0.0, 0.0]),
        (b, [0.0, 1.0, 1.0, 0.0, 4.0, 0.0]),
    ]);
    let output = skin_mesh(&binding, None, &solved, &authored_depths(&solved)).unwrap();
    close(output.positions[0], [0.5, 3.0]);
    assert_eq!(output.uvs[0], [0.25, 0.75]);
    assert_eq!(output.indices, vec![0, 1, 2]);
}

#[test]
fn ninety_degree_rotation_around_off_center_pivot_is_exact() {
    let bone = NodeId::from_u128(3);
    let binding = skin(
        vec![SkinBone { bone, inverse_bind: identity() }],
        vec![
            SkinVertex {
                bind: [1.0, 0.0],
                uv: [0.0, 0.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
            SkinVertex {
                bind: [0.0, 0.0],
                uv: [1.0, 0.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
            SkinVertex {
                bind: [0.0, 1.0],
                uv: [0.0, 1.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
        ],
    );
    let solved =
        BTreeMap::from([(bone, [std::f64::consts::FRAC_PI_2, 1.0, 1.0, 1.0, 2.0, 0.0])]);
    close(
        skin_mesh(&binding, None, &solved, &authored_depths(&solved)).unwrap().positions[0],
        [1.0, 3.0],
    );
}

#[test]
fn at_rest_output_equals_rest_art_transform() {
    let bone = NodeId::from_u128(4);
    let rest_art = translation(5.0, 6.0);
    let mut binding = skin(
        vec![SkinBone { bone, inverse_bind: rest_art }],
        vec![
            SkinVertex {
                bind: [1.0, 2.0],
                uv: [0.0, 0.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
            SkinVertex {
                bind: [0.0, 0.0],
                uv: [1.0, 0.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
            SkinVertex {
                bind: [0.0, 1.0],
                uv: [0.0, 1.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
        ],
    );
    binding.rest_art = rest_art;
    let solved = BTreeMap::from([(bone, [0.0, 1.0, 1.0, 0.0, 0.0, 0.0])]);
    close(
        skin_mesh(&binding, None, &solved, &authored_depths(&solved)).unwrap().positions[0],
        [6.0, 8.0],
    );
}

#[test]
fn one_bone_weight_one_matches_rigid_without_second_art_transform() {
    let bone = NodeId::from_u128(5);
    let binding = skin(
        vec![SkinBone { bone, inverse_bind: translation(-2.0, 3.0) }],
        vec![
            SkinVertex {
                bind: [1.0, 1.0],
                uv: [0.0, 0.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
            SkinVertex {
                bind: [0.0, 0.0],
                uv: [1.0, 0.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
            SkinVertex {
                bind: [0.0, 1.0],
                uv: [0.0, 1.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
        ],
    );
    let solved = BTreeMap::from([(bone, [0.0, 1.0, 1.0, 10.0, 20.0, 0.0])]);
    close(
        skin_mesh(&binding, None, &solved, &authored_depths(&solved)).unwrap().positions[0],
        [9.0, 24.0],
    );
}

#[test]
fn omitting_inverse_bind_or_applying_art_twice_changes_the_oracle() {
    let bone = NodeId::from_u128(6);
    let mut binding = skin(
        vec![SkinBone { bone, inverse_bind: translation(-2.0, 0.0) }],
        vec![
            SkinVertex {
                bind: [1.0, 0.0],
                uv: [0.0, 0.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
            SkinVertex {
                bind: [0.0, 0.0],
                uv: [1.0, 0.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
            SkinVertex {
                bind: [0.0, 1.0],
                uv: [0.0, 1.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
        ],
    );
    let solved = BTreeMap::from([(bone, [0.0, 1.0, 1.0, 10.0, 0.0, 0.0])]);
    let correct =
        skin_mesh(&binding, None, &solved, &authored_depths(&solved)).unwrap().positions[0];
    close(correct, [9.0, 0.0]);
    binding.bones[0].inverse_bind = identity();
    let omitted =
        skin_mesh(&binding, None, &solved, &authored_depths(&solved)).unwrap().positions[0];
    assert_ne!(omitted, correct);
    binding.bones[0].inverse_bind = translation(-2.0, 0.0);
    let once =
        skin_mesh(&binding, None, &solved, &authored_depths(&solved)).unwrap().positions[0];
    let twice = [once[0] + 5.0, once[1] + 7.0];
    assert_ne!(twice, correct);
}

#[test]
fn cpu_oracle_refuses_weight_sum_outside_schema_tolerance() {
    let a = NodeId::from_u128(70);
    let b = NodeId::from_u128(71);
    let binding = skin(
        vec![
            SkinBone { bone: a, inverse_bind: identity() },
            SkinBone { bone: b, inverse_bind: identity() },
        ],
        vec![
            vertex(vec![
                SkinInfluence { bone: a, weight: 0.25 },
                SkinInfluence { bone: b, weight: 0.50 },
            ]),
            SkinVertex {
                bind: [1.0, 0.0],
                uv: [1.0, 0.0],
                influences: vec![SkinInfluence { bone: a, weight: 1.0 }],
            },
            SkinVertex {
                bind: [0.0, 1.0],
                uv: [0.0, 1.0],
                influences: vec![SkinInfluence { bone: b, weight: 1.0 }],
            },
        ],
    );
    let solved = BTreeMap::from([
        (a, [0.0, 1.0, 1.0, 2.0, 0.0, 0.0]),
        (b, [0.0, 1.0, 1.0, 0.0, 4.0, 0.0]),
    ]);
    let error = skin_mesh(&binding, None, &solved, &authored_depths(&solved))
        .expect_err("invalid weight sum must be refused");
    assert!(error.to_string().contains("weight sum"), "{error}");
}

#[test]
fn mesh_depth_uses_art_layer_plus_weighted_authored_bone_delta() {
    let a = NodeId::from_u128(72);
    let b = NodeId::from_u128(73);
    let binding = skin(
        vec![
            SkinBone { bone: a, inverse_bind: identity() },
            SkinBone { bone: b, inverse_bind: identity() },
        ],
        vec![
            vertex(vec![
                SkinInfluence { bone: a, weight: 0.25 },
                SkinInfluence { bone: b, weight: 0.75 },
            ]),
            SkinVertex {
                bind: [1.0, 0.0],
                uv: [1.0, 0.0],
                influences: vec![SkinInfluence { bone: a, weight: 1.0 }],
            },
            SkinVertex {
                bind: [0.0, 1.0],
                uv: [0.0, 1.0],
                influences: vec![SkinInfluence { bone: b, weight: 1.0 }],
            },
        ],
    );
    let solved = BTreeMap::from([
        (a, [0.0, 1.0, 1.0, 2.0, 0.0, 2.0]),
        (b, [0.0, 1.0, 1.0, 0.0, 4.0, 6.0]),
    ]);
    let authored_depths = BTreeMap::from([(a, 1.0), (b, 2.0)]);
    let cpu = skin_mesh(&binding, None, &solved, &authored_depths).unwrap();
    assert_eq!(cpu.depths[0], 3.25);
    let geometry =
        mesh_geometry(&binding, None, &solved, &authored_depths, None, -10.0, 1.0).unwrap();
    assert_eq!(geometry.vertices[0].current[2], -13.25);
    assert_eq!(geometry.vertices[1].current[2], -11.0);
    assert_eq!(geometry.vertices[2].current[2], -14.0);
}

#[test]
fn accepted_weight_tolerance_normalizes_once_in_canonical_order() {
    let a = NodeId::from_u128(7);
    let b = NodeId::from_u128(8);
    let binding = skin(
        vec![
            SkinBone { bone: a, inverse_bind: identity() },
            SkinBone { bone: b, inverse_bind: identity() },
        ],
        vec![
            vertex(vec![
                SkinInfluence { bone: a, weight: 0.25 },
                SkinInfluence { bone: b, weight: 0.7500005 },
            ]),
            SkinVertex {
                bind: [1.0, 0.0],
                uv: [1.0, 0.0],
                influences: vec![SkinInfluence { bone: a, weight: 1.0 }],
            },
            SkinVertex {
                bind: [0.0, 1.0],
                uv: [0.0, 1.0],
                influences: vec![SkinInfluence { bone: b, weight: 1.0 }],
            },
        ],
    );
    let solved = BTreeMap::from([
        (a, [0.0, 1.0, 1.0, 2.0, 0.0, 0.0]),
        (b, [0.0, 1.0, 1.0, 0.0, 4.0, 0.0]),
    ]);
    let output = skin_mesh(&binding, None, &solved, &authored_depths(&solved)).unwrap();
    let expected_y = 4.0 * 0.7500005 / 1.0000005;
    close(output.positions[0], [2.0 * 0.25 / 1.0000005, expected_y]);
}

fn frame_with_mesh(key: MeshKey, mesh: anim_render::skinning::MeshGeometry) -> RenderFrame {
    use anim_render::{draw_list::DrawItem, graph::MATERIAL_ORDERED_2D, AlphaMode};
    use glam::Mat4;

    RenderFrame {
        scene_id: anim_core::SceneId::from_u128(1),
        revision: anim_core::Revision::FIRST,
        tick: anim_sim::SimTick(1),
        position: anim_core::FramePos::zero(),
        camera_post: None,
        items: vec![DrawItem {
            entity: key.entity,
            draw_index: key.draw_index,
            layer_order: 0,
            material_pass: MATERIAL_ORDERED_2D,
            view_depth: 0.0,
            current_transform: Mat4::IDENTITY,
            previous_transform: Mat4::IDENTITY,
            alpha_mode: AlphaMode::Straight,
            opacity: 1.0,
            tint: [1.0; 4],
            velocity_valid: false,
            asset: None,
        }],
        prop_trails: BTreeMap::new(),
        meshes: BTreeMap::from([(key, mesh)]),
        camera: CameraMatrices::eval2d(None, 16.0 / 9.0).unwrap(),
        camera_id: None,
        cut: false,
        character_rigs: BTreeMap::new(),
        cel_indices: BTreeMap::new(),
        topology_changed: false,
        quality: RenderQuality::Preview,
    }
}

#[test]
fn submitted_mesh_history_survives_failed_topology_and_is_cleared_on_invalidation() {
    let key = MeshKey { entity: NodeId::from_u128(90), draw_index: 0 };
    let bone = NodeId::from_u128(91);
    let binding = skin(
        vec![SkinBone { bone, inverse_bind: identity() }],
        vec![
            SkinVertex {
                bind: [0.0, 0.0],
                uv: [0.0, 0.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
            SkinVertex {
                bind: [1.0, 0.0],
                uv: [1.0, 0.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
            SkinVertex {
                bind: [0.0, 1.0],
                uv: [0.0, 1.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
        ],
    );
    let solved = BTreeMap::from([(bone, [0.0, 1.0, 1.0, 0.0, 0.0, 0.0])]);
    let first =
        mesh_geometry(&binding, None, &solved, &authored_depths(&solved), None, 0.0, 0.0)
            .unwrap();
    let first_frame = frame_with_mesh(key, first.clone());
    let mut previous = PreviousFrameState::fresh();
    previous.record_successful_submission(&first_frame, 1);
    let valid = |state: &PreviousFrameState, frame: &RenderFrame| {
        state.previous_mesh(frame, key, first.topology_version, 3).is_some()
    };
    assert_eq!(
        previous
            .previous_mesh(&first_frame, key, first.topology_version, 3)
            .unwrap()
            .previous_positions[0],
        first.vertices[0].current
    );

    let moved = BTreeMap::from([(bone, [0.0, 1.0, 1.0, 2.0, 0.0, 0.0])]);
    let second = mesh_geometry(
        &binding,
        None,
        &moved,
        &authored_depths(&moved),
        previous.previous_mesh(&first_frame, key, first.topology_version, 3),
        0.0,
        0.0,
    )
    .unwrap();
    assert_eq!(second.vertices[0].previous, first.vertices[0].current);
    assert_ne!(second.vertices[0].current, second.vertices[0].previous);

    let mut changed = binding.clone();
    changed.triangles[0] = [0, 2, 1];
    let changed = mesh_geometry(
        &changed,
        None,
        &moved,
        &authored_depths(&moved),
        previous.previous_mesh(&first_frame, key, first.topology_version, 3),
        0.0,
        0.0,
    )
    .unwrap();
    assert_ne!(changed.topology_version, first.topology_version);
    assert!(previous
        .previous_mesh(&first_frame, key, changed.topology_version, 3)
        .is_none());
    assert_eq!(changed.vertices[0].previous, changed.vertices[0].current);
    assert!(
        valid(&previous, &first_frame),
        "failed/new topology must not destroy submitted history"
    );

    let mut other_frame = first_frame.clone();
    other_frame.scene_id = anim_core::SceneId::from_u128(2);
    assert!(!valid(&previous, &other_frame), "scene changed");
    other_frame = first_frame.clone();
    other_frame.revision = first_frame.revision.checked_add(1).unwrap();
    assert!(!valid(&previous, &other_frame), "revision changed");
    other_frame = first_frame.clone();
    other_frame.cut = true;
    assert!(!valid(&previous, &other_frame), "camera cut");
    let mut other_generation = previous.clone();
    other_generation.history.target_generation += 1;
    assert!(!valid(&other_generation, &first_frame), "target generation changed");
    let mut hidden = first_frame.clone();
    hidden.items.clear(); // geometry may still be present after culling the draw
    previous.record_successful_submission(&hidden, 1);
    assert!(!valid(&previous, &first_frame), "culled mesh history leaked");
}

#[test]
fn morph_target_moves_bind_positions_before_skinning_and_preserves_uvs() {
    let bone = NodeId::from_u128(100);
    let binding = skin(
        vec![SkinBone { bone, inverse_bind: identity() }],
        vec![
            SkinVertex {
                bind: [0.0, 0.0],
                uv: [0.0, 0.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
            SkinVertex {
                bind: [1.0, 0.0],
                uv: [1.0, 0.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
            SkinVertex {
                bind: [0.0, 1.0],
                uv: [0.0, 1.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
        ],
    );
    let spec = SkinDeformationV1 {
        version: SKIN_DEFORMATION_VERSION,
        morphs: vec![MorphTargetV1 {
            name: "shift".into(),
            weight: anim_project::PropertyTrack::new(Some(
                anim_project::PropertyValue::Float(1.0),
            )),
            deltas: vec![[0.5, -0.25]; 3],
        }],
        ffd_lattices: Vec::new(),
    };
    let resolved =
        ResolvedSkinDeformation { morph_weights: vec![1.0], ffd_offsets: Vec::new() };
    let solved = BTreeMap::from([(bone, [0.0, 1.0, 1.0, 0.0, 0.0, 0.0])]);
    let output =
        skin_mesh(&binding, Some((&spec, &resolved)), &solved, &authored_depths(&solved))
            .unwrap();
    close(output.positions[0], [0.5, -0.25]);
    close(output.positions[1], [1.5, -0.25]);
    assert_eq!(output.uvs, vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]);
}

#[test]
fn ffd_offsets_are_bilinear_in_art_local_space() {
    let bone = NodeId::from_u128(101);
    let binding = skin(
        vec![SkinBone { bone, inverse_bind: identity() }],
        vec![
            SkinVertex {
                bind: [0.0, 0.0],
                uv: [0.0, 0.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
            SkinVertex {
                bind: [1.0, 0.0],
                uv: [1.0, 0.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
            SkinVertex {
                bind: [0.0, 1.0],
                uv: [0.0, 1.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
        ],
    );
    let control = |x, y| FfdControlV1 {
        x: anim_project::PropertyTrack::new(Some(anim_project::PropertyValue::Float(x))),
        y: anim_project::PropertyTrack::new(Some(anim_project::PropertyValue::Float(y))),
    };
    let spec = SkinDeformationV1 {
        version: SKIN_DEFORMATION_VERSION,
        morphs: Vec::new(),
        ffd_lattices: vec![FfdLatticeV1 {
            name: "bend".into(),
            bounds: [0.0, 0.0, 1.0, 1.0],
            grid: [2, 2],
            controls: vec![
                control(0.25, 0.25),
                control(0.0, 0.0),
                control(0.0, 0.0),
                control(0.0, 0.0),
            ],
        }],
    };
    let resolved = ResolvedSkinDeformation {
        morph_weights: Vec::new(),
        ffd_offsets: vec![vec![[0.25, 0.25], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0]]],
    };
    let solved = BTreeMap::from([(bone, [0.0, 1.0, 1.0, 0.0, 0.0, 0.0])]);
    let output =
        skin_mesh(&binding, Some((&spec, &resolved)), &solved, &authored_depths(&solved))
            .unwrap();
    close(output.positions[0], [0.25, 0.25]);
    close(output.positions[1], [1.0, 0.0]);
    close(output.positions[2], [0.0, 1.0]);
}

#[test]
fn deformation_that_flips_a_triangle_is_refused() {
    let bone = NodeId::from_u128(103);
    let binding = skin(
        vec![SkinBone { bone, inverse_bind: identity() }],
        vec![
            SkinVertex {
                bind: [0.0, 0.0],
                uv: [0.0, 0.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
            SkinVertex {
                bind: [1.0, 0.0],
                uv: [1.0, 0.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
            SkinVertex {
                bind: [0.0, 1.0],
                uv: [0.0, 1.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
        ],
    );
    let spec = SkinDeformationV1 {
        version: SKIN_DEFORMATION_VERSION,
        morphs: vec![MorphTargetV1 {
            name: "flip".into(),
            weight: anim_project::PropertyTrack::new(Some(
                anim_project::PropertyValue::Float(1.0),
            )),
            deltas: vec![[2.0, 2.0], [0.0, 0.0], [0.0, 0.0]],
        }],
        ffd_lattices: Vec::new(),
    };
    let resolved =
        ResolvedSkinDeformation { morph_weights: vec![1.0], ffd_offsets: Vec::new() };
    let solved = BTreeMap::from([(bone, [0.0, 1.0, 1.0, 0.0, 0.0, 0.0])]);
    let error =
        skin_mesh(&binding, Some((&spec, &resolved)), &solved, &authored_depths(&solved))
            .unwrap_err();
    assert!(error.to_string().contains("flips triangle"));
}

#[test]
fn animated_deformation_reuses_mesh_history_for_exact_previous_positions() {
    let bone = NodeId::from_u128(102);
    let binding = skin(
        vec![SkinBone { bone, inverse_bind: identity() }],
        vec![
            SkinVertex {
                bind: [0.0, 0.0],
                uv: [0.0, 0.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
            SkinVertex {
                bind: [1.0, 0.0],
                uv: [1.0, 0.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
            SkinVertex {
                bind: [0.0, 1.0],
                uv: [0.0, 1.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
        ],
    );
    let spec = SkinDeformationV1 {
        version: SKIN_DEFORMATION_VERSION,
        morphs: vec![MorphTargetV1 {
            name: "shift".into(),
            weight: anim_project::PropertyTrack::new(Some(
                anim_project::PropertyValue::Float(0.0),
            )),
            deltas: vec![[1.0, 0.0]; 3],
        }],
        ffd_lattices: Vec::new(),
    };
    let neutral =
        ResolvedSkinDeformation { morph_weights: vec![0.0], ffd_offsets: Vec::new() };
    let moved =
        ResolvedSkinDeformation { morph_weights: vec![1.0], ffd_offsets: Vec::new() };
    let solved = BTreeMap::from([(bone, [0.0, 1.0, 1.0, 0.0, 0.0, 0.0])]);
    let first = mesh_geometry(
        &binding,
        Some((&spec, &neutral)),
        &solved,
        &authored_depths(&solved),
        None,
        0.0,
        0.0,
    )
    .unwrap();
    let history = MeshHistoryEntry {
        topology_version: first.topology_version,
        previous_positions: first.vertices.iter().map(|vertex| vertex.current).collect(),
    };
    let second = mesh_geometry(
        &binding,
        Some((&spec, &moved)),
        &solved,
        &authored_depths(&solved),
        Some(&history),
        0.0,
        0.0,
    )
    .unwrap();
    assert_eq!(second.vertices[0].previous, first.vertices[0].current);
    assert_ne!(second.vertices[0].current, second.vertices[0].previous);
    assert_eq!(second.topology_version, first.topology_version);
}

#[test]
fn topology_version_invalidates_history_when_vertex_data_changes() {
    let bone = NodeId::from_u128(93);
    let binding = skin(
        vec![SkinBone { bone, inverse_bind: identity() }],
        vec![
            SkinVertex {
                bind: [0.0, 0.0],
                uv: [0.0, 0.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
            SkinVertex {
                bind: [1.0, 0.0],
                uv: [1.0, 0.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
            SkinVertex {
                bind: [0.0, 1.0],
                uv: [0.0, 1.0],
                influences: vec![SkinInfluence { bone, weight: 1.0 }],
            },
        ],
    );
    let mut changed = binding.clone();
    changed.vertices[0].bind[0] = 0.25;
    assert_ne!(
        anim_render::skinning::topology_version(&binding),
        anim_render::skinning::topology_version(&changed)
    );
}

#[test]
fn mesh_packer_rejects_bad_indices_and_tiny_buffer_limits_before_allocation() {
    let key = MeshKey { entity: NodeId::from_u128(92), draw_index: 0 };
    let mesh = anim_render::skinning::MeshGeometry {
        vertices: vec![
            anim_render::skinning::MeshVertex {
                current: [0.0, 0.0, 0.0],
                previous: [0.0, 0.0, 0.0],
                uv: [0.0, 0.0],
            },
            anim_render::skinning::MeshVertex {
                current: [1.0, 0.0, 0.0],
                previous: [1.0, 0.0, 0.0],
                uv: [1.0, 0.0],
            },
            anim_render::skinning::MeshVertex {
                current: [0.0, 1.0, 0.0],
                previous: [0.0, 1.0, 0.0],
                uv: [0.0, 1.0],
            },
        ],
        indices: vec![0, 1, 2],
        topology_version: 1,
    };
    let frame = frame_with_mesh(key, mesh.clone());
    assert!(anim_render::skinning::PackedMeshes::build(&frame, 1).is_err());
    let mut invalid = frame;
    invalid.meshes.get_mut(&key).unwrap().indices[0] = 9;
    assert!(anim_render::skinning::PackedMeshes::build(&invalid, 4096).is_err());
}
