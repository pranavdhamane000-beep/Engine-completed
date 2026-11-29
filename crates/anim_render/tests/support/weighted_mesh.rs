use super::gpu_device;
use anim_core::{AssetId, FramePos, FrameRate, NodeId, Rational, SceneId};
use anim_project::schema::{character::*, deformation::*, skin::*};
use anim_project::{
    Easing, NodeData, ProjectDocument, PropertyKey, PropertyTrack, PropertyValue, SceneData,
};
use anim_render::draw_list::extract_project_frame;
use anim_render::memory::{resource::MemoryPolicy, SyntheticBudget};
use anim_render::skinning::{MeshKey, MeshVertex};
use anim_render::{
    HistoryInvalidation, RenderConfig, RenderError, RenderFrame, RenderQuality, Renderer,
};
use anim_sim::{SimState, SimTick, SimulationContext, SimulationMode};
use std::collections::BTreeMap;

const BUDGET: u64 = 512 * 1024 * 1024;

fn number(value: f64) -> PropertyTrack {
    PropertyTrack::new(Some(PropertyValue::Float(value)))
}

struct Rig {
    context: SimulationContext,
    state: SimState,
    owner: NodeId,
    red: NodeId,
}

impl Rig {
    fn new() -> Self {
        let [owner, fixed, moving, red, blue] = [21, 22, 23, 24, 25].map(NodeId::from_u128);
        let mut doc = ProjectDocument::new(FrameRate::new(24, 1).unwrap());
        doc.simulation.ticks_per_frame = 1;
        let mut scene = SceneData::new("two translucent skins");
        let pivot = |name: &str, parent| NodeData {
            name: name.into(),
            parent,
            asset: None,
            properties: BTreeMap::new(),
        };
        scene.nodes.insert(owner, pivot("owner", None));
        scene.nodes.insert(fixed, pivot("fixed bone", Some(owner)));
        let mut node = pivot("moving bone", Some(fixed));
        node.properties.insert(
            "translation_x".into(),
            PropertyTrack {
                default: None,
                keys: [(0, 0.0), (2, 1.0), (119, 2.0)]
                    .into_iter()
                    .map(|(tick, x)| PropertyKey {
                        time: Rational::new(tick, 24).unwrap(),
                        value: PropertyValue::Float(x),
                        easing: Easing::Linear,
                    })
                    .collect(),
            },
        );
        scene.nodes.insert(moving, node);
        let matrix =
            |x| WireMatrix3 { m: [[1.0, 0.0, x], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] };
        let mut skins = BTreeMap::new();
        for (id, asset, x, z) in [(red, 1, -0.5, 1.0), (blue, 2, 0.5, 2.0)] {
            let asset_id = AssetId::from_u128(asset);
            doc.assets
                .insert(
                    anim_assets::AssetManifestEntry::new(
                        asset_id,
                        anim_assets::ContentHash([asset as u8; 32]),
                        4,
                        anim_assets::AssetKind::Image,
                        1,
                        vec![],
                        format!("layer-{asset}.png"),
                    )
                    .unwrap(),
                )
                .unwrap();
            scene.nodes.insert(
                id,
                NodeData {
                    name: format!("skin {asset}"),
                    parent: Some(fixed),
                    asset: Some(asset_id),
                    properties: [
                        ("translation_x".into(), number(x)),
                        ("opacity".into(), number(0.5)),
                        ("z".into(), number(z)),
                    ]
                    .into(),
                },
            );
            let vertices =
                [[-1.0, -1.0], [1.0, -1.0], [-1.0, 1.0], [1.0, 1.0]].map(|[vx, vy]| {
                    let influences = if vx < 0.0 {
                        vec![SkinInfluence { bone: fixed, weight: 1.0 }]
                    } else {
                        vec![
                            SkinInfluence { bone: fixed, weight: 0.5 },
                            SkinInfluence { bone: moving, weight: 0.5 },
                        ]
                    };
                    SkinVertex {
                        bind: [vx, vy],
                        uv: [(vx + 1.0) / 2.0, (vy + 1.0) / 2.0],
                        influences,
                    }
                });
            skins.insert(
                id,
                SkinBindingV1 {
                    version: SKIN_BINDING_VERSION,
                    rest_owner: matrix(0.0),
                    rest_art: matrix(x),
                    bones: [fixed, moving]
                        .into_iter()
                        .map(|bone| SkinBone { bone, inverse_bind: matrix(x) })
                        .collect(),
                    vertices: vertices.into(),
                    triangles: vec![[0, 1, 2], [2, 1, 3]],
                },
            );
        }
        let bone = |parent| CharacterBone {
            parent,
            rest: BoneRest { x: 0.0, y: 0.0, rotation: 0.0, depth: 0.0 },
            length: 1.0,
            limit: WireJointLimit::Free,
            deform: true,
        };
        scene.characters.insert(
            owner,
            CharacterBinding {
                version: CHARACTER_SCHEMA_VERSION,
                rig_id: owner.0,
                root: fixed,
                bones: [(fixed, bone(None)), (moving, bone(Some(fixed)))].into(),
                bindings: [red, blue].map(|art| (art, ArtBinding { bone: fixed })).into(),
                sockets: Default::default(),
                chains: Default::default(),
                targets: Default::default(),
                contacts: Default::default(),
                pelvis_correction_limit_world: 0.0,
                skins,
                mechanic: None,
                face: None,
            },
        );
        let scene_id = SceneId::from_u128(26);
        doc.scenes.insert(scene_id, scene);
        anim_project::canonical_json(&doc).expect("valid weighted project");
        let mut context = SimulationContext::build(doc, scene_id, 8, 8).unwrap();
        let state = context.initial().unwrap();
        Self { context, state, owner, red }
    }

    fn advance(&mut self) {
        let schedule = self.context.schedule.clone();
        anim_sim::advance(
            &mut self.state,
            &schedule,
            &mut self.context,
            1,
            None,
            SimulationMode::Export,
        )
        .unwrap();
    }

    fn frame(&self, renderer: &Renderer, cut: bool) -> RenderFrame {
        let document = &self.context.document;
        let id = self.context.scene;
        let at = FramePos::new(self.state.tick.0, Rational::zero()).unwrap();
        let snapshot = anim_scene::SceneEvaluator::evaluate(document, id, at).unwrap();
        extract_project_frame(
            &document.scenes[&id],
            &snapshot,
            &anim_sim::extract_frame(&self.state).unwrap(),
            renderer.previous_frame_state(),
            RenderQuality::Export,
            None,
            cut,
        )
        .unwrap()
    }
}

fn renderer(device: &wgpu::Device, queue: &wgpu::Queue) -> Renderer {
    let config = RenderConfig {
        extent: wgpu::Extent3d { width: 64, height: 64, depth_or_array_layers: 1 },
        output_format: wgpu::TextureFormat::Rgba8UnormSrgb,
        quality: RenderQuality::Export,
    };
    let mut renderer = anim_render::create_renderer(device, queue, &config).unwrap();
    renderer.memory_mut().synthetic = Some(SyntheticBudget::new(BUDGET, 0));
    let images = [(1, [255, 0, 0, 255]), (2, [0, 0, 255, 255])].map(|(id, rgba)| {
        (AssetId::from_u128(id), anim_render::RgbaImage::new(1, 1, rgba.to_vec()).unwrap())
    });
    renderer
        .set_atlas(device, queue, anim_render::texture::pack_atlas(&images).unwrap())
        .unwrap();
    renderer
}

fn pixels(
    renderer: &mut Renderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    frame: &RenderFrame,
) -> Vec<u8> {
    renderer
        .render_scene(device, queue, frame)
        .unwrap()
        .readback_output_unpadded(device, queue)
        .unwrap()
}

fn assert_fresh(frame: &RenderFrame) {
    assert_eq!(frame.meshes.len(), 2);
    assert!(frame
        .meshes
        .values()
        .flat_map(|mesh| &mesh.vertices)
        .all(|vertex| vertex.previous == vertex.current));
}

fn subdivide(frame: &mut RenderFrame) {
    for mesh in frame.meshes.values_mut() {
        let mut indices = Vec::new();
        for triangle in mesh.indices.chunks_exact(3) {
            let [a, b, c] = [triangle[0], triangle[1], triangle[2]];
            let [va, vb, vc] = [a, b, c].map(|id| mesh.vertices[id as usize]);
            let average = |a, b, c| (a + b + c) / 3.0;
            let center = mesh.vertices.len() as u32;
            mesh.vertices.push(MeshVertex {
                current: std::array::from_fn(|i| {
                    average(va.current[i], vb.current[i], vc.current[i])
                }),
                previous: std::array::from_fn(|i| {
                    average(va.previous[i], vb.previous[i], vc.previous[i])
                }),
                uv: std::array::from_fn(|i| average(va.uv[i], vb.uv[i], vc.uv[i])),
            });
            indices.extend([a, b, center, b, c, center, c, a, center]);
        }
        mesh.indices = indices;
        mesh.topology_version ^= 1;
    }
}

#[test]
fn weighted_mesh_gpu_recovers_from_growth_refusal_seek_and_resize() {
    let (device, queue) = gpu_device::require_gpu("weighted mesh history");
    let mut rig = Rig::new();
    let mut gpu = renderer(&device, &queue);
    let a = rig.frame(&gpu, false);
    assert_fresh(&a);
    let displayed = gpu.render_scene(&device, &queue, &a).unwrap();
    let a_pixels = displayed.readback_output_unpadded(&device, &queue).unwrap();
    let mesh_records = |r: &Renderer| {
        r.memory()
            .records()
            .into_iter()
            .filter(|(_, record)| record.label == "weighted_skin_buffers")
            .map(|(id, record)| (id, record.bytes))
            .collect::<Vec<_>>()
    };
    let initial = mesh_records(&gpu);
    assert_eq!(initial.len(), 1);
    assert_eq!(initial[0].1, 320);
    let fixed_bytes = gpu.memory().metrics().registry_resident_bytes - initial[0].1;

    rig.advance();
    let mut b = rig.frame(&gpu, false);
    subdivide(&mut b);
    // The replacement needs 768 bytes. This target fits that pair alone,
    // but not while the 320-byte old pair is still live.
    let budget = MemoryPolicy::default().safety_reserve_bytes + fixed_bytes + 768;
    gpu.memory_mut().synthetic = Some(SyntheticBudget::new(budget, 0));
    let err = gpu.render_scene(&device, &queue, &b).err().expect("growth must be refused");
    assert!(matches!(err, RenderError::OutOfMemory(_)), "{err}");
    assert!(err.to_string().contains("requested 768 bytes"), "{err}");
    assert_eq!(gpu.memory().submitted_high(), 1);
    assert_eq!(mesh_records(&gpu), initial);
    assert_eq!(displayed.readback_output_unpadded(&device, &queue).unwrap(), a_pixels);
    drop(displayed);

    gpu.memory_mut().synthetic = Some(SyntheticBudget::new(BUDGET, 0));
    rig.advance();
    let c = rig.frame(&gpu, false);
    let key = MeshKey { entity: rig.red, draw_index: 0 };
    assert_eq!(c.meshes[&key].vertices[1].previous, a.meshes[&key].vertices[1].current);
    assert_ne!(c.meshes[&key].vertices[1].previous, c.meshes[&key].vertices[1].current);
    let mut clean = renderer(&device, &queue);
    let reference = rig.frame(&clean, false);
    let c_pixels = pixels(&mut gpu, &device, &queue, &c);
    assert_ne!(c_pixels, a_pixels);
    assert_eq!(c_pixels, pixels(&mut clean, &device, &queue, &reference));

    rig.state = anim_sim::seek(&mut rig.context, SimTick(0), None).unwrap();
    gpu.invalidate_history(&HistoryInvalidation::DiscontinuousSeek);
    let allocations = gpu.memory().metrics().counters.allocations_granted;
    for tick in 0..120 {
        let frame = rig.frame(&gpu, false);
        assert_eq!(frame.tick, SimTick(tick));
        if tick == 0 {
            assert_fresh(&frame);
            assert_eq!(pixels(&mut gpu, &device, &queue, &frame), a_pixels);
        } else {
            gpu.render_scene(&device, &queue, &frame).unwrap();
        }
        assert_eq!(mesh_records(&gpu), initial, "mesh allocation changed at frame {tick}");
        if tick < 119 {
            rig.advance();
        }
    }
    assert_eq!(gpu.memory().metrics().counters.allocations_granted, allocations);
    eprintln!(
        "weighted mesh buffers: {} bytes for 120 frames, no new allocations",
        initial[0].1
    );

    let mut grown = rig.frame(&gpu, false);
    subdivide(&mut grown);
    gpu.render_scene(&device, &queue, &grown).unwrap();
    let grown_pair = mesh_records(&gpu);
    assert_eq!(grown_pair.len(), 1, "retired buffers remained registered");
    assert_eq!(grown_pair[0].1, 768);
    assert_ne!(grown_pair[0].0, initial[0].0);

    // Compare the resized, seeked output with a freshly created renderer at
    // the same dimensions, including previously clear pixels.
    rig.state = anim_sim::seek(&mut rig.context, SimTick(38), None).unwrap();
    let extent = wgpu::Extent3d { width: 96, height: 64, depth_or_array_layers: 1 };
    let records_before_resize = gpu.memory().records().len();
    gpu.resize(&device, extent).unwrap();
    assert_eq!(gpu.memory().records().len(), records_before_resize);
    assert_eq!(mesh_records(&gpu), grown_pair);
    let resized = rig.frame(&gpu, false);
    assert_fresh(&resized);
    assert!(gpu
        .previous_frame_state()
        .previous_mesh(&resized, key, resized.meshes[&key].topology_version, 4)
        .is_none());
    let mut recreated = renderer(&device, &queue);
    recreated.resize(&device, extent).unwrap();
    let reference = rig.frame(&recreated, false);
    assert_fresh(&reference);
    assert_eq!(
        pixels(&mut gpu, &device, &queue, &resized),
        pixels(&mut recreated, &device, &queue, &reference)
    );
}

#[test]
fn gpu_morph_deformation_moves_vertices_preserves_uvs_and_uses_previous_geometry() {
    let (device, queue) = gpu_device::require_gpu("weighted mesh deformation");
    let mut rig = Rig::new();
    let mut gpu = renderer(&device, &queue);
    let scene = rig.context.document.scenes.get_mut(&rig.context.scene).unwrap();
    let skin = scene.characters[&rig.owner].skins[&rig.red].clone();
    scene.skin_deformations.insert(
        rig.red,
        SkinDeformationV1 {
            version: SKIN_DEFORMATION_VERSION,
            morphs: vec![MorphTargetV1 {
                name: "squash".into(),
                weight: PropertyTrack {
                    default: Some(PropertyValue::Float(0.0)),
                    keys: vec![
                        PropertyKey {
                            time: Rational::zero(),
                            value: PropertyValue::Float(0.0),
                            easing: Easing::Step,
                        },
                        PropertyKey {
                            time: Rational::new(1, 24).unwrap(),
                            value: PropertyValue::Float(1.0),
                            easing: Easing::Step,
                        },
                    ],
                },
                deltas: skin.vertices.iter().map(|_| [0.5, 0.0]).collect(),
            }],
            ffd_lattices: Vec::new(),
        },
    );

    let first = rig.frame(&gpu, false);
    let first_pixels = pixels(&mut gpu, &device, &queue, &first);
    let key = MeshKey { entity: rig.red, draw_index: 0 };
    let first_mesh = &first.meshes[&key];
    rig.advance();
    {
        let scene = rig.context.document.scenes.get_mut(&rig.context.scene).unwrap();
        scene.skin_deformations.get_mut(&rig.red).unwrap().morphs[0].weight.keys[1].value =
            PropertyValue::Float(0.0);
    }
    let neutral = rig.frame(&gpu, false);
    {
        let scene = rig.context.document.scenes.get_mut(&rig.context.scene).unwrap();
        scene.skin_deformations.get_mut(&rig.red).unwrap().morphs[0].weight.keys[1].value =
            PropertyValue::Float(1.0);
    }
    let second = rig.frame(&gpu, false);
    let neutral_mesh = &neutral.meshes[&key];
    let second_mesh = &second.meshes[&key];
    assert_eq!(first_mesh.vertices.len(), second_mesh.vertices.len());
    for ((before, baseline), after) in first_mesh
        .vertices
        .iter()
        .zip(neutral_mesh.vertices.iter())
        .zip(second_mesh.vertices.iter())
    {
        assert!((after.current[0] - baseline.current[0] - 0.5).abs() < 1e-5);
        assert_eq!(after.previous, before.current);
        assert_eq!(after.uv, before.uv);
    }
    let second_pixels = pixels(&mut gpu, &device, &queue, &second);
    assert_ne!(first_pixels, second_pixels);
}

#[test]
fn weighted_mesh_gpu_updates_indices_and_translucent_layer_order() {
    let (device, queue) = gpu_device::require_gpu("weighted mesh layer order");
    let mut gpu = renderer(&device, &queue);
    let baseline_allocations = gpu.memory().metrics().counters.allocations_granted;
    let mut rig = Rig::new();
    let first = rig.frame(&gpu, false);
    let original = pixels(&mut gpu, &device, &queue, &first);
    let sample = (32 * 64 + 32) * 4;
    let blue_on_top = &original[sample..sample + 4];
    assert!(blue_on_top[2] > blue_on_top[0] && blue_on_top[3].abs_diff(191) <= 1);

    let scene = rig.context.document.scenes.get_mut(&rig.context.scene).unwrap();
    scene.nodes.get_mut(&rig.red).unwrap().properties.insert("z".into(), number(3.0));
    let reversed = rig.frame(&gpu, true);
    assert!(reversed.cut);
    assert_fresh(&reversed);
    let reversed_pixels = pixels(&mut gpu, &device, &queue, &reversed);
    let red_on_top = &reversed_pixels[sample..sample + 4];
    assert!(red_on_top[0] > red_on_top[2], "{red_on_top:?}");
    assert_eq!(red_on_top[3], blue_on_top[3]);

    let binding = rig
        .context
        .document
        .scenes
        .get_mut(&rig.context.scene)
        .unwrap()
        .characters
        .get_mut(&rig.owner)
        .unwrap();
    binding.skins.get_mut(&rig.red).unwrap().triangles[1] = [0, 3, 2];
    let edited = rig.frame(&gpu, false);
    let key = MeshKey { entity: rig.red, draw_index: 0 };
    assert_eq!(edited.meshes[&key].vertices.len(), reversed.meshes[&key].vertices.len());
    assert_ne!(
        edited.meshes[&key].topology_version,
        reversed.meshes[&key].topology_version
    );
    let edited_pixels = pixels(&mut gpu, &device, &queue, &edited);
    assert_ne!(
        edited_pixels, reversed_pixels,
        "index changes must change the rendered coverage"
    );
    let mut clean = renderer(&device, &queue);
    let reference = rig.frame(&clean, false);
    assert_eq!(edited_pixels, pixels(&mut clean, &device, &queue, &reference));
    assert_eq!(
        gpu.memory().metrics().counters.allocations_granted,
        baseline_allocations + 1
    );
}
