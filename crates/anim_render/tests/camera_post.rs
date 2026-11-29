//! Pixel checks for authored optics on the production renderer.
use anim_core::camera_optics::{CameraFocus, CameraOptics, CameraPostQuality};
use anim_core::{AssetId, FramePos, FrameRate, NodeId, Rational, Revision, SceneId};
use anim_project::schema::skin::{
    SkinBindingV1, SkinBone, SkinInfluence, SkinVertex, WireMatrix3, SKIN_BINDING_VERSION,
};
use anim_project::schema::vfx::{PostEffectId, PostEffectKind, PostEffectRequest};
use anim_project::{ProjectDocument, SceneData};
use anim_render::draw_list::{extract_frame_with_camera, DrawItem};
use anim_render::graph::{MainPass, MAIN_PASS_SEQUENCE, MATERIAL_ORDERED_2D};
use anim_render::readback::unpad_rows;
use anim_render::skinning::{mesh_geometry, MeshKey};
use anim_render::{
    AlphaMode, CameraForward, CameraMatrices, CameraPostSample, HistoryInvalidation,
    InternalTarget, RenderConfig, RenderError, RenderFrame, RenderQuality, Renderer,
    RgbaImage,
};
use anim_scene::SceneEvaluator;
use anim_sim::{clock::SimulationClock, state::SimulationFrame, SimTick};
use glam::{Mat4, Vec3};
use std::collections::BTreeMap;

#[path = "support/gpu_device.rs"]
mod gpu_device;

const W: u32 = 144;
const H: u32 = 88;

fn projection() -> Mat4 {
    Mat4::orthographic_rh(-1.0, 1.0, -1.0, 1.0, -20.0, 20.0)
}

fn setup(device: &wgpu::Device, queue: &wgpu::Queue) -> Renderer {
    let mut renderer = anim_render::create_renderer(
        device,
        queue,
        &RenderConfig {
            extent: wgpu::Extent3d { width: W, height: H, depth_or_array_layers: 1 },
            quality: RenderQuality::Preview,
            output_format: wgpu::TextureFormat::Rgba8UnormSrgb,
        },
    )
    .unwrap();
    renderer.memory_mut().synthetic =
        Some(anim_render::memory::SyntheticBudget::new(512 << 20, 0));
    let pattern = |color: fn(u32) -> [u8; 4]| {
        let pixels = (0..8).flat_map(|_| (0..32).flat_map(color)).collect();
        RgbaImage::new(32, 8, pixels).unwrap()
    };
    let images = [
        (
            AssetId::from_u128(1),
            pattern(
                |x| if x / 2 % 2 == 0 { [220, 220, 220, 255] } else { [24, 24, 24, 255] },
            ),
        ),
        (
            AssetId::from_u128(2),
            pattern(|x| {
                if x < 2 {
                    [255, 255, 255, 0]
                } else if x < 16 {
                    [220, 24, 24, 255]
                } else {
                    [24, 24, 220, 255]
                }
            }),
        ),
        (AssetId::from_u128(3), pattern(|_| [255, 255, 255, 0])),
        (AssetId::from_u128(4), pattern(|_| [0, 0, 220, 255])),
        (AssetId::from_u128(5), pattern(|_| [220, 0, 0, 255])),
    ];
    renderer
        .set_atlas(device, queue, anim_render::texture::pack_atlas(&images).unwrap())
        .unwrap();
    renderer
}

fn card(id: u128, asset: u128, x: f32, y: f32, z: f32, sx: f32, sy: f32) -> DrawItem {
    let transform = Mat4::from_translation(Vec3::new(x, y, z))
        * Mat4::from_scale(Vec3::new(sx, sy, 1.0));
    DrawItem {
        entity: NodeId::from_u128(id),
        asset: Some(AssetId::from_u128(asset)),
        draw_index: 0,
        layer_order: id as i32,
        material_pass: MATERIAL_ORDERED_2D,
        view_depth: -z,
        current_transform: transform,
        previous_transform: transform,
        alpha_mode: AlphaMode::Straight,
        opacity: 1.0,
        tint: [1.0; 4],
        velocity_valid: false,
    }
}

fn frame(items: Vec<DrawItem>) -> RenderFrame {
    RenderFrame {
        scene_id: SceneId::from_u128(23),
        revision: Revision::FIRST,
        tick: SimTick(0),
        position: FramePos::zero(),
        camera_post: None,
        items,
        prop_trails: BTreeMap::new(),
        meshes: BTreeMap::new(),
        camera: CameraMatrices {
            current_view_proj: projection(),
            previous_view_proj: projection(),
        },
        camera_id: Some(NodeId::from_u128(90)),
        cut: false,
        character_rigs: BTreeMap::new(),
        cel_indices: BTreeMap::new(),
        topology_changed: false,
        quality: RenderQuality::Preview,
    }
}

fn optics(shutter: f64, focus: Option<CameraFocus>) -> CameraPostSample {
    CameraPostSample::from_view(
        Mat4::IDENTITY,
        CameraForward::NegativeZ,
        CameraOptics { shutter_degrees: Some(shutter), focus, motion_history_valid: true },
    )
}

fn internal(
    renderer: &Renderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    target: InternalTarget,
    bpp: u32,
) -> Vec<u8> {
    unpad_rows(&renderer.readback_internal(device, queue, target).unwrap(), bpp, W, H)
        .unwrap()
}

fn hdr_pixel(bytes: &[u8], x: u32, y: u32) -> [f32; 4] {
    let i = ((y * W + x) * 8) as usize;
    std::array::from_fn(|component| {
        let start = i + component * 2;
        half::f16::from_bits(u16::from_le_bytes(
            bytes[start..start + 2].try_into().unwrap(),
        ))
        .to_f32()
    })
}

fn depth_at(bytes: &[u8], x: u32, y: u32) -> f32 {
    let i = ((y * W + x) * 4) as usize;
    f32::from_le_bytes(bytes[i..i + 4].try_into().unwrap())
}

fn edge_contrast(bytes: &[u8], center: u32) -> f32 {
    (center - 9..center + 9)
        .map(|x| (hdr_pixel(bytes, x, 44)[0] - hdr_pixel(bytes, x + 1, 44)[0]).abs())
        .sum::<f32>()
        / 18.0
}

#[test]
fn rack_focus_changes_inner_edges_by_positive_eye_distance() {
    let (device, queue) = gpu_device::require_gpu("camera_focus");
    let mut renderer = setup(&device, &queue);
    let mut f = frame(vec![
        card(1, 1, -0.67, 0.0, -3.0, 0.24, 0.63),
        card(2, 1, 0.0, 0.0, -9.0, 0.24, 0.63),
        card(3, 1, 0.67, 0.0, 3.0, 0.24, 0.63),
        // Painter-top, fully transparent cover must leave the lower card's depth.
        card(4, 3, -0.67, 0.0, -1.0, 0.24, 0.63),
    ]);
    f.camera_post =
        Some(optics(0.0, Some(CameraFocus { distance: 3.0, aperture_gain: 0.0 })));
    let no_dof = renderer.render_scene(&device, &queue, &f).unwrap();
    assert!(!no_dof.main_pass_log.contains(&MainPass::CameraGeometry));
    let no_dof_pixels = no_dof.readback_output_unpadded(&device, &queue).unwrap();
    let sharp = internal(&renderer, &device, &queue, InternalTarget::SceneHdr, 8);
    for center in [24, 72, 120] {
        assert!(edge_contrast(&sharp, center) > 0.12);
    }

    let mut results = vec![];
    for distance in [3.0, 9.0] {
        f.camera_post =
            Some(optics(0.0, Some(CameraFocus { distance, aperture_gain: 12.0 })));
        let output = renderer.render_scene(&device, &queue, &f).unwrap();
        assert!(output.post_log.contains(&"post.camera_focus"));
        assert_eq!(
            output.post_log.iter().filter(|&&pass| pass == "post.tone_map").count(),
            1
        );
        let depths =
            internal(&renderer, &device, &queue, InternalTarget::CameraDistance, 4);
        assert_eq!([24, 72, 120].map(|x| depth_at(&depths, x, 44)), [3.0, 9.0, 0.0]);
        let image = internal(&renderer, &device, &queue, InternalTarget::SceneHdr, 8);
        let finished = output.readback_output_unpadded(&device, &queue).unwrap();
        results.push((image, finished));
    }
    let near = &results[0].0;
    let far = &results[1].0;
    assert_eq!(edge_contrast(near, 24), edge_contrast(&sharp, 24));
    assert_eq!(edge_contrast(far, 72), edge_contrast(&sharp, 72));
    assert!(
        edge_contrast(near, 72) < edge_contrast(&sharp, 72) * 0.65,
        "far card must blur when focused near"
    );
    assert!(
        edge_contrast(far, 24) < edge_contrast(&sharp, 24) * 0.65,
        "near card must blur when focused far"
    );
    assert_eq!(edge_contrast(near, 120), edge_contrast(&sharp, 120));
    assert_eq!(edge_contrast(far, 120), edge_contrast(&sharp, 120));
    assert_ne!(results[0].1, results[1].1, "rack focus must reach transferred pixels");

    // Full preview and export use the same optics and transfer path.
    f.quality = RenderQuality::Export;
    let exported = renderer.render_scene(&device, &queue, &f).unwrap();
    assert_eq!(exported.readback_output_unpadded(&device, &queue).unwrap(), results[1].1);
    // Equivalent authored +Z view, with an explicit projection Z flip.
    f.camera_post = anim_render::camera::CameraView {
        view: Mat4::from_scale(Vec3::new(1.0, 1.0, -1.0)),
        view_proj: projection(),
        close_up: false,
        perspective: false,
        optics: f.camera_post.map(|sample| sample.optics),
    }
    .camera_post();
    let authored = renderer.render_scene(&device, &queue, &f).unwrap();
    assert_eq!(authored.readback_output_unpadded(&device, &queue).unwrap(), results[1].1);
    f.quality = RenderQuality::PreviewWithEffects(CameraPostQuality::MotionOnly);
    let reduced = renderer.render_scene(&device, &queue, &f).unwrap();
    assert_eq!(reduced.readback_output_unpadded(&device, &queue).unwrap(), no_dof_pixels,);
    assert!(!reduced.post_log.contains(&"post.camera_focus"));
}

#[test]
fn two_shot_composites_each_view_after_its_own_focus_pass() {
    let (device, queue) = gpu_device::require_gpu("two_shot_focus");
    let mut renderer = setup(&device, &queue);
    let mut outgoing = frame(vec![card(1, 1, -0.67, 0.0, -3.0, 0.24, 0.63)]);
    let mut incoming = frame(vec![card(2, 1, 0.0, 0.0, -9.0, 0.24, 0.63)]);
    outgoing.camera_post =
        Some(optics(0.0, Some(CameraFocus { distance: 9.0, aperture_gain: 12.0 })));
    incoming.camera_post =
        Some(optics(0.0, Some(CameraFocus { distance: 3.0, aperture_gain: 12.0 })));
    let read_hdr = |renderer: &Renderer| {
        internal(renderer, &device, &queue, InternalTarget::SceneHdr, 8)
    };
    renderer.render_scene(&device, &queue, &outgoing).unwrap();
    let a = read_hdr(&renderer);
    renderer.render_scene(&device, &queue, &incoming).unwrap();
    let b = read_hdr(&renderer);
    let transition = |numerator| anim_render::SceneTransition {
        kind: anim_render::SceneTransitionKind::CrossFade,
        progress: Rational::new(numerator, 2).unwrap(),
    };
    for numerator in [0, 1, 2] {
        let recipe = anim_render::FrameRenderRecipe::two_shot(
            &outgoing,
            None,
            &incoming,
            None,
            transition(numerator),
        )
        .unwrap();
        let output = renderer.render_recipe(&device, &queue, &recipe).unwrap();
        assert_eq!(
            output.post_log.iter().filter(|&&pass| pass == "post.tone_map").count(),
            1
        );
        let image = read_hdr(&renderer);
        if numerator == 0 {
            assert_eq!(image, a, "outgoing endpoint");
        } else if numerator == 2 {
            assert_eq!(image, b, "incoming endpoint");
        } else {
            for y in 15..73 {
                for x in 12..84 {
                    let expected_a = hdr_pixel(&a, x, y);
                    let expected_b = hdr_pixel(&b, x, y);
                    let actual = hdr_pixel(&image, x, y);
                    for i in 0..4 {
                        let expected = (expected_a[i] + expected_b[i]) * 0.5;
                        assert!(
                            (actual[i] - expected).abs() <= 0.001,
                            "linear HDR mismatch at {x},{y} channel {i}: {} vs {expected}",
                            actual[i]
                        );
                    }
                }
            }
        }
    }
    for kind in [
        anim_render::SceneTransitionKind::WipeLinear,
        anim_render::SceneTransitionKind::WipeRadial,
        anim_render::SceneTransitionKind::WipeIris,
    ] {
        for (numerator, reference) in [(0, &a), (2, &b)] {
            let recipe = anim_render::FrameRenderRecipe::two_shot(
                &outgoing,
                None,
                &incoming,
                None,
                anim_render::SceneTransition { kind, ..transition(numerator) },
            )
            .unwrap();
            renderer.render_recipe(&device, &queue, &recipe).unwrap();
            assert_eq!(&read_hdr(&renderer), reference, "{kind:?} endpoint {numerator}");
        }
    }
    let replacement = vec![card(1, 5, -0.67, 0.0, -9.0, 0.24, 0.63)];
    let weight = Rational::new(1, 2).unwrap();
    let face =
        anim_render::FrameRenderRecipe::blend(&outgoing, replacement.clone(), weight)
            .unwrap();
    renderer.render_recipe(&device, &queue, &face).unwrap();
    let face_reference = read_hdr(&renderer);
    assert_ne!(face_reference, a);
    let nested = anim_render::FrameRenderRecipe::two_shot(
        &outgoing,
        Some((replacement, weight)),
        &incoming,
        None,
        transition(1),
    )
    .unwrap();
    renderer.render_recipe(&device, &queue, &nested).unwrap();
    let image = read_hdr(&renderer);
    for x in [22, 24, 26, 70, 72, 74] {
        let actual = hdr_pixel(&image, x, 44);
        let expected_a = hdr_pixel(&face_reference, x, 44);
        let expected_b = hdr_pixel(&b, x, 44);
        for i in 0..4 {
            let expected = (expected_a[i] + expected_b[i]) * 0.5;
            assert!((actual[i] - expected).abs() <= 0.001,
                "nested HDR mismatch at {x},44 channel {i}: {} vs {expected} ({expected_a:?}, {expected_b:?})", actual[i]);
        }
    }
}

#[test]
fn defocus_rejects_foreground_taps_at_a_depth_boundary() {
    let (device, queue) = gpu_device::require_gpu("camera_focus_depth_edge");
    let mut renderer = setup(&device, &queue);
    let mut f = frame(vec![
        card(1, 4, 0.0, 0.0, -9.0, 0.6, 0.5),
        card(2, 5, -0.3, 0.0, -3.0, 0.3, 0.5),
    ]);
    f.camera_post =
        Some(optics(0.0, Some(CameraFocus { distance: 3.0, aperture_gain: 16.0 })));
    renderer.render_scene(&device, &queue, &f).unwrap();
    let image = internal(&renderer, &device, &queue, InternalTarget::SceneHdr, 8);
    let boundary = hdr_pixel(&image, W / 2 + 1, H / 2);
    assert!(
        boundary[2] > 0.65 && boundary[0] < 0.005 && boundary[3] == 1.0,
        "{boundary:?}"
    );
}

fn binding() -> (SkinBindingV1, NodeId, NodeId) {
    let a = NodeId::from_u128(51);
    let b = NodeId::from_u128(52);
    let identity = WireMatrix3 { m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] };
    let vertices = [
        ([-0.48, -0.71], [0.0, 0.0]),
        ([0.48, -0.71], [1.0, 0.0]),
        ([-0.48, -0.29], [0.0, 1.0]),
        ([0.48, -0.29], [1.0, 1.0]),
    ]
    .map(|(bind, uv)| SkinVertex {
        bind,
        uv,
        influences: vec![
            SkinInfluence { bone: a, weight: 0.25 },
            SkinInfluence { bone: b, weight: 0.75 },
        ],
    })
    .to_vec();
    (
        SkinBindingV1 {
            version: SKIN_BINDING_VERSION,
            rest_owner: identity,
            rest_art: identity,
            bones: vec![
                SkinBone { bone: a, inverse_bind: identity },
                SkinBone { bone: b, inverse_bind: identity },
            ],
            vertices,
            triangles: vec![[0, 1, 2], [2, 1, 3]],
        },
        a,
        b,
    )
}

#[test]
fn shutter_pixels_follow_rigid_mesh_and_camera_history_and_clear_on_cut_or_seek() {
    let (device, queue) = gpu_device::require_gpu("camera_shutter");
    let mut renderer = setup(&device, &queue);
    let (binding, a, b) = binding();
    let bones = |x, y| {
        BTreeMap::from([
            (a, [0.0, 1.0, 1.0, x, 0.0, 0.0]),
            (b, [0.0, 1.0, 1.0, y, 0.0, 0.0]),
        ])
    };
    let authored_depths = BTreeMap::from([(a, 0.0), (b, 0.0)]);
    let mut rigid = card(11, 2, 0.0, 0.5, -3.0, 0.48, 0.21);
    let weighted = card(12, 2, 0.0, -0.5, -3.0, 0.48, 0.21);
    let key = MeshKey { entity: weighted.entity, draw_index: 0 };
    let prev_view = Mat4::from_translation(-Vec3::X * 0.125);
    let old_rigid = Mat4::from_translation(-Vec3::X * 0.25) * rigid.current_transform;
    let mut initial =
        frame(vec![DrawItem { current_transform: old_rigid, ..rigid }, weighted]);
    initial.camera.current_view_proj = projection() * prev_view;
    let old = mesh_geometry(
        &binding,
        None,
        &bones(0.125, 0.625),
        &authored_depths,
        None,
        -3.0,
        1.0,
    )
    .unwrap();
    let topology = old.topology_version;
    initial.meshes.insert(key, old);
    initial.camera_post = Some(optics(180.0, None));
    let first = renderer.render_scene(&device, &queue, &initial).unwrap();
    assert!(!first.post_log.contains(&"post.camera_shutter"));

    rigid.previous_transform =
        renderer.previous_frame_state().previous_node_transforms[&rigid.entity];
    rigid.velocity_valid = true;
    let mut current = frame(vec![rigid, DrawItem { velocity_valid: true, ..weighted }]);
    current.tick = SimTick(4);
    current.position = FramePos::from_f64(1.0);
    current.camera.previous_view_proj =
        renderer.previous_frame_state().history.previous_view_proj;
    let previous_mesh =
        renderer.previous_frame_state().previous_mesh(&current, key, topology, 4).unwrap();
    let skinned = mesh_geometry(
        &binding,
        None,
        &bones(0.0, 0.0),
        &authored_depths,
        Some(previous_mesh),
        -3.0,
        1.0,
    )
    .unwrap();
    current.meshes.insert(key, skinned);

    current.camera_post = Some(optics(0.0, None));
    let zero = renderer.render_scene(&device, &queue, &current).unwrap();
    assert!(!zero.post_log.contains(&"post.camera_shutter"));
    let sharp_output = zero.readback_output_unpadded(&device, &queue).unwrap();
    let sharp = internal(&renderer, &device, &queue, InternalTarget::SceneHdr, 8);

    current.camera_post = Some(optics(180.0, None));
    let half_shutter = renderer.render_scene(&device, &queue, &current).unwrap();
    assert!(half_shutter.post_log.contains(&"post.camera_shutter"));
    let blurred = internal(&renderer, &device, &queue, InternalTarget::SceneHdr, 8);
    let velocity = internal(&renderer, &device, &queue, InternalTarget::CameraVelocity, 8);
    for ((x, y), expected_dx) in [((76, 22), 0.1875), ((68, 66), -0.1875)] {
        let actual = hdr_pixel(&velocity, x, y);
        // RGBA16F stores the rasterized UV delta with half-float precision.
        assert!((actual[0] - expected_dx).abs() < 0.00025, "{actual:?}");
        assert_eq!(actual[1..], [0.0, 1.0, 0.0]);
    }
    assert!(
        hdr_pixel(&blurred, 76, 22)[0] > hdr_pixel(&sharp, 76, 22)[0] + 0.12,
        "rightward rigid motion must sample left"
    );
    assert!(
        hdr_pixel(&blurred, 68, 66)[2] > hdr_pixel(&sharp, 68, 66)[2] + 0.12,
        "leftward weighted motion must sample right"
    );
    assert_eq!(
        hdr_pixel(&blurred, 96, 22),
        hdr_pixel(&sharp, 96, 22),
        "180 degrees samples half the frame displacement"
    );
    assert!(
        blurred.chunks_exact(8).zip(sharp.chunks_exact(8)).all(|(a, b)| a[6..8] == b[6..8]),
        "blur altered destination alpha"
    );
    assert_ne!(
        half_shutter.readback_output_unpadded(&device, &queue).unwrap(),
        sharp_output
    );

    current.cut = true;
    let cut = renderer.render_scene(&device, &queue, &current).unwrap();
    assert!(!cut.post_log.contains(&"post.camera_shutter"));
    assert_eq!(cut.readback_output_unpadded(&device, &queue).unwrap(), sharp_output);
    current.cut = false;
    renderer.invalidate_history(&HistoryInvalidation::DiscontinuousSeek);
    let seek = renderer.render_scene(&device, &queue, &current).unwrap();
    assert!(!seek.post_log.contains(&"post.camera_shutter"));
    assert_eq!(seek.readback_output_unpadded(&device, &queue).unwrap(), sharp_output);
    current.quality = RenderQuality::PreviewWithEffects(CameraPostQuality::Disabled);
    let reduced = renderer.render_scene(&device, &queue, &current).unwrap();
    assert_eq!(reduced.readback_output_unpadded(&device, &queue).unwrap(), sharp_output);
}

#[test]
fn no_optics_use_pinned_profile_and_post_requests_use_exact_scene_position() {
    let (device, queue) = gpu_device::require_gpu("camera_post_timeline");
    let mut renderer = setup(&device, &queue);
    let fps = FrameRate::new(24, 1).unwrap();
    let clock = SimulationClock::new(fps, 4).unwrap();
    let scene = SceneId::from_u128(91);
    let mut doc = ProjectDocument::new(fps);
    doc.scenes.insert(scene, SceneData::new("one-frame post interval"));
    let one = FramePos::new(1, Rational::zero()).unwrap();
    let next = FramePos::new(2, Rational::zero()).unwrap();
    let exact_inside = FramePos::new(1, Rational::new(3, 4).unwrap()).unwrap();
    renderer.set_post_requests(&[PostEffectRequest {
        id: PostEffectId::from_u64(1),
        kind: PostEffectKind::MotionBlur,
        order: 0,
        span: (one, next),
        parameters: vec![180.0],
    }]);
    let extract = |at: FramePos, tick: SimTick, renderer: &Renderer| {
        let snapshot = SceneEvaluator::evaluate(&doc, scene, at).unwrap();
        let sim = SimulationFrame {
            tick,
            particles: vec![],
            bodies: vec![],
            characters: vec![],
            combat: None,
            prop_trails: BTreeMap::new(),
        };
        extract_frame_with_camera(
            &snapshot,
            &sim,
            renderer.previous_frame_state(),
            RenderQuality::Export,
            None,
            false,
        )
        .unwrap()
    };
    let at_four = extract(one, clock.frame_to_tick(1).unwrap(), &renderer);
    assert_eq!(at_four.position, one);
    assert_eq!(at_four.tick, SimTick(4));
    for active in [at_four, extract(exact_inside, SimTick(7), &renderer)] {
        assert!(matches!(
            renderer.render_scene(&device, &queue, &active),
            Err(RenderError::Unsupported(_))
        ));
    }
    let outside = extract(next, clock.frame_to_tick(2).unwrap(), &renderer);
    let sampled = FramePos::new(3, Rational::new(1, 4).unwrap()).unwrap();
    let snapshot = SceneEvaluator::evaluate(&doc, scene, sampled).unwrap();
    let camera = anim_render::camera::CameraView {
        view_proj: projection(),
        view: Mat4::IDENTITY,
        close_up: false,
        perspective: false,
        optics: Some(CameraOptics {
            shutter_degrees: Some(0.0),
            focus: Some(CameraFocus { distance: 3.0, aperture_gain: 12.0 }),
            motion_history_valid: false,
        }),
    };
    let sampled_sim = SimulationFrame {
        tick: SimTick(13),
        particles: vec![],
        bodies: vec![],
        characters: vec![],
        combat: None,
        prop_trails: BTreeMap::new(),
    };
    let camera_frame = extract_frame_with_camera(
        &snapshot,
        &sampled_sim,
        renderer.previous_frame_state(),
        RenderQuality::Preview,
        Some(&camera),
        false,
    )
    .unwrap();
    assert_eq!(camera_frame.position, sampled);
    assert_eq!(camera_frame.camera_post.unwrap().optics, camera.optics.unwrap());

    let output = renderer.render_scene(&device, &queue, &outside).unwrap();
    assert_eq!(output.main_pass_log, MAIN_PASS_SEQUENCE);
    assert!(output.post_log.contains(&"post.motion_blur"));
    assert!(!output.post_log.contains(&"post.camera_shutter"));
    assert!(renderer
        .readback_internal(&device, &queue, InternalTarget::CameraDistance)
        .is_err());
}
