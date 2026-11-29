//! Pixel and history checks for two-branch face compositing.
use anim_core::{AssetId, FramePos, NodeId, Rational, Revision, SceneId};
use anim_project::schema::face_data::FacePartBinding;
use anim_project::schema::face_override::{
    CelRef, DeformMask, FaceCelBlend, FaceCelLayer, OverrideId,
};
use anim_render::draw_list::DrawItem;
use anim_render::face_draw::face_render_recipe;
use anim_render::graph::{MainPass, MATERIAL_OPAQUE_MRT, MATERIAL_ORDERED_2D};
use anim_render::readback::unpad_rows;
use anim_render::{
    AlphaMode, CameraMatrices, InternalTarget, RenderConfig, RenderFrame, RenderQuality,
    Renderer, RgbaImage,
};
use anim_scene::face_state::PublishedCelOverride;
use glam::{Mat4, Vec3};

#[path = "support/gpu_device.rs"]
mod gpu_device;

const SIZE: u32 = 64;

fn fraction(n: i128, d: i128) -> Rational {
    Rational::new(n, d).unwrap()
}

fn extent(size: u32) -> wgpu::Extent3d {
    wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 1 }
}

fn renderer(device: &wgpu::Device, queue: &wgpu::Queue) -> Renderer {
    let config = RenderConfig {
        extent: extent(SIZE),
        quality: RenderQuality::Preview,
        output_format: wgpu::TextureFormat::Rgba8UnormSrgb,
    };
    let mut renderer = anim_render::create_renderer(device, queue, &config).unwrap();
    renderer.memory_mut().synthetic =
        Some(anim_render::memory::SyntheticBudget::new(512 * 1024 * 1024, 0));
    let images = [
        (1, [255, 0, 0, 255]),
        (2, [0, 0, 255, 255]),
        (3, [0, 255, 0, 255]),
        (4, [255, 255, 0, 255]),
        (5, [0, 0, 0, 0]),
    ]
    .map(|(id, color)| {
        (AssetId::from_u128(id), RgbaImage::new(2, 2, color.repeat(4)).unwrap())
    });
    renderer
        .set_atlas(device, queue, anim_render::texture::pack_atlas(&images).unwrap())
        .unwrap();
    renderer
}

fn item(id: u128, asset: u128, [x, y, w, h]: [f32; 4], opacity: f32) -> DrawItem {
    let current = Mat4::from_translation(Vec3::new(x, y, 0.25))
        * Mat4::from_scale(Vec3::new(w, h, 1.0));
    DrawItem {
        entity: NodeId::from_u128(id),
        draw_index: 0,
        layer_order: id as i32,
        material_pass: MATERIAL_ORDERED_2D,
        view_depth: 0.0,
        current_transform: current,
        previous_transform: current,
        alpha_mode: AlphaMode::Straight,
        opacity,
        tint: [1.0, 1.0, 1.0, opacity],
        velocity_valid: false,
        asset: Some(AssetId::from_u128(asset)),
    }
}

fn frame(items: Vec<DrawItem>) -> RenderFrame {
    RenderFrame {
        scene_id: SceneId::from_u128(7),
        revision: Revision::FIRST,
        tick: anim_sim::SimTick(0),
        position: anim_core::FramePos::zero(),
        camera_post: None,
        items,
        prop_trails: Default::default(),
        meshes: Default::default(),
        camera: CameraMatrices {
            current_view_proj: Mat4::IDENTITY,
            previous_view_proj: Mat4::IDENTITY,
        },
        camera_id: None,
        cut: false,
        character_rigs: Default::default(),
        cel_indices: Default::default(),
        topology_changed: false,
        quality: RenderQuality::Preview,
    }
}

fn cel(target: u128, weight: Rational) -> PublishedCelOverride {
    PublishedCelOverride {
        at: FramePos::zero(),
        target: NodeId::from_u128(target),
        record: OverrideId(7),
        cel: CelRef("blue".into()),
        asset: AssetId::from_u128(2),
        layer: FaceCelLayer::Full,
        blend: FaceCelBlend::CrossFade { frames: fraction(2, 1) },
        weight,
        cull_mask: DeformMask::ALL,
    }
}

fn target_pixel(
    renderer: &Renderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    target: InternalTarget,
    [x, y]: [usize; 2],
) -> [f32; 4] {
    let extent = renderer.extent();
    let padded = renderer.readback_internal(device, queue, target).unwrap();
    let rgba = unpad_rows(&padded, 8, extent.width, extent.height).unwrap();
    let start = (y * extent.width as usize + x) * 8;
    std::array::from_fn(|i| {
        half::f16::from_le_bytes(rgba[start + 2 * i..start + 2 * i + 2].try_into().unwrap())
            .to_f32()
    })
}

fn close(actual: [f32; 4], expected: [f32; 4]) {
    assert!(
        actual.into_iter().zip(expected).all(|(a, b)| (a - b).abs() < 0.002),
        "{actual:?} != {expected:?}"
    );
}

#[test]
fn full_face_fade_uses_linear_hdr_and_reuses_its_two_targets() {
    let (device, queue) = gpu_device::require_gpu("full face fade");
    let mut gpu = renderer(&device, &queue);
    let frame = frame(vec![item(1, 1, [0.0, 0.0, 1.0, 1.0], 1.0)]);
    let budget_records = |gpu: &Renderer| {
        gpu.memory()
            .records()
            .into_iter()
            .filter(|(_, record)| record.label == "scene_blend_hdr")
            .map(|(id, record)| (id, record.bytes))
            .collect::<Vec<_>>()
    };
    let draw = |gpu: &mut Renderer, weight| {
        let recipe = face_render_recipe(&frame, &cel(1, weight), &[]).unwrap();
        gpu.render_recipe(&device, &queue, &recipe).unwrap()
    };
    for (weight, expected) in
        [(fraction(0, 1), [1.0, 0.0, 0.0, 1.0]), (fraction(1, 1), [0.0, 0.0, 1.0, 1.0])]
    {
        let rendered = draw(&mut gpu, weight);
        assert!(!rendered.main_pass_log.contains(&MainPass::SceneBlend));
        assert!(budget_records(&gpu).is_empty(), "endpoints need no temporary textures");
        close(
            target_pixel(&gpu, &device, &queue, InternalTarget::SceneHdr, [32, 32]),
            expected,
        );
    }

    gpu.memory_mut().synthetic.as_mut().unwrap().fail_next_allocations = 1;
    let refused = face_render_recipe(&frame, &cel(1, fraction(1, 2)), &[]).unwrap();
    let error =
        gpu.render_recipe(&device, &queue, &refused).err().expect("target budget refusal");
    assert!(matches!(error, anim_render::RenderError::OutOfMemory(_)));
    assert_eq!(gpu.memory().submitted_high(), 2);
    assert!(budget_records(&gpu).is_empty());

    let rendered = draw(&mut gpu, fraction(1, 2));
    close(
        target_pixel(&gpu, &device, &queue, InternalTarget::SceneHdr, [32, 32]),
        [0.5, 0.0, 0.5, 1.0],
    );
    assert_eq!(
        rendered.main_pass_log.iter().filter(|p| **p == MainPass::SceneBlend).count(),
        1
    );
    assert_eq!(rendered.post_log.iter().filter(|p| **p == "post.tone_map").count(), 1);
    let bytes = rendered.readback_output_unpadded(&device, &queue).unwrap();
    let pixel = &bytes[(32 * 64 + 32) * 4..][..4];
    // Reinhard(0.5)=1/3, and the sRGB encoding of 1/3 is about 156/255.
    assert!(
        pixel.iter().zip([156, 0, 156, 255]).all(|(a, b)| a.abs_diff(b) <= 1),
        "{pixel:?}"
    );
    let first = budget_records(&gpu);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].1, 2 * 8 * 64 * 64);
    draw(&mut gpu, fraction(3, 4));
    assert_eq!(budget_records(&gpu), first);

    gpu.resize(&device, extent(96)).unwrap();
    assert!(budget_records(&gpu).is_empty());
    draw(&mut gpu, fraction(1, 2));
    assert_eq!(budget_records(&gpu)[0].1, 2 * 8 * 96 * 96);
    close(
        target_pixel(&gpu, &device, &queue, InternalTarget::SceneHdr, [48, 48]),
        [0.5, 0.0, 0.5, 1.0],
    );
}

#[test]
fn masked_face_fade_blends_two_premultiplied_scenes_with_the_foreground_in_place() {
    let (device, queue) = gpu_device::require_gpu("masked face fade");
    let mut gpu = renderer(&device, &queue);
    let mouth = [0.0, -0.45, 0.65, 0.2];
    let mut frame = frame(vec![
        item(1, 1, mouth, 0.5),
        item(2, 1, mouth, 0.5),
        item(3, 5, mouth, 0.5), // overlay geometry, originally transparent
        item(4, 3, [0.3, -0.45, 0.2, 0.2], 0.5), // translucent foreground
        item(5, 4, [-0.35, 0.45, 0.2, 0.2], 1.0), // unmasked eye
    ]);
    // The eye's mesh is narrower than its quad, and removing two mouth
    // draws changes the eye's instance slot in the replacement branch.
    use anim_render::skinning::{MeshGeometry, MeshKey, MeshVertex};
    let eye = MeshKey { entity: NodeId::from_u128(5), draw_index: 0 };
    let vertices = [
        ([-0.44, 0.36, 0.25], [0.0, 0.0]),
        ([-0.26, 0.36, 0.25], [1.0, 0.0]),
        ([-0.44, 0.54, 0.25], [0.0, 1.0]),
        ([-0.26, 0.54, 0.25], [1.0, 1.0]),
    ]
    .map(|(current, uv)| MeshVertex { current, previous: current, uv });
    frame.meshes.insert(
        eye,
        MeshGeometry {
            vertices: vertices.into(),
            indices: vec![0, 1, 2, 2, 1, 3],
            topology_version: 1,
        },
    );
    let parts = [1, 2, 5].map(|id| FacePartBinding {
        node: NodeId::from_u128(id),
        mask_bit: if id == 5 { 2 } else { id as u8 - 1 },
        zone: Default::default(),
    });
    let mut fade = cel(3, fraction(1, 2));
    fade.cull_mask = DeformMask(0b011);
    fade.layer = FaceCelLayer::Mouth;
    let recipe = face_render_recipe(&frame, &fade, &parts).unwrap();
    gpu.render_recipe(&device, &queue, &recipe).unwrap();
    // Two half-alpha red layers give .75 red and alpha. The replacement
    // is half-alpha blue. Mix those premultiplied endpoints component-wise.
    // SceneHdr readback is after the existing motion pass's base copy,
    // whose fullscreen UV convention flips the scene rows.
    let get = |[x, y]: [usize; 2]| {
        target_pixel(
            &gpu,
            &device,
            &queue,
            InternalTarget::SceneHdr,
            [x, SIZE as usize - 1 - y],
        )
    };
    close(get([22, 46]), [0.375, 0.0, 0.25, 0.625]);
    close(get([12, 46]), [0.375, 0.0, 0.25, 0.625]); // inside atlas edge, no neighbor color
    close(get([41, 46]), [0.1875, 0.5, 0.125, 0.8125]);
    close(get([21, 17]), [1.0, 1.0, 0.0, 1.0]);
    close(get([16, 17]), [0.0; 4]); // neither branch may substitute the eye quad
    close(get([1, 1]), [0.0; 4]);
}

#[test]
fn face_fade_auxiliaries_follow_exact_dominance_and_reset_only_divergent_velocity() {
    let (device, queue) = gpu_device::require_gpu("face fade auxiliary ownership");
    let mut gpu = renderer(&device, &queue);
    let opaque = |mut draw: DrawItem| {
        draw.material_pass = MATERIAL_OPAQUE_MRT;
        draw.alpha_mode = AlphaMode::Opaque;
        draw.velocity_valid = true;
        draw.previous_transform.w_axis.x -= 0.1;
        draw
    };
    let left = [-0.4, 0.0, 0.25, 0.3];
    let frame = frame(vec![
        opaque(item(1, 1, left, 1.0)),
        item(2, 5, left, 1.0),
        opaque(item(3, 4, [0.4, 0.0, 0.25, 0.3], 1.0)),
    ]);
    let parts = [FacePartBinding {
        node: NodeId::from_u128(1),
        mask_bit: 0,
        zone: Default::default(),
    }];
    let draw = |gpu: &mut Renderer, weight| {
        let mut fade = cel(2, weight);
        fade.layer = FaceCelLayer::Mouth;
        fade.cull_mask = DeformMask(1);
        let recipe = face_render_recipe(&frame, &fade, &parts).unwrap();
        gpu.render_recipe(&device, &queue, &recipe).unwrap();
    };
    let aux =
        |gpu: &Renderer, x, target| target_pixel(gpu, &device, &queue, target, [x, 32]);
    let depth = |gpu: &Renderer, x: usize| {
        let padded = gpu.readback_internal(&device, &queue, InternalTarget::Depth).unwrap();
        let bytes = unpad_rows(&padded, 4, 64, 64).unwrap();
        let at = (32 * 64 + x) * 4;
        f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
    };

    draw(&mut gpu, fraction(1, 2));
    assert_eq!(aux(&gpu, 19, InternalTarget::Normal)[3], 1.0);
    assert_eq!(aux(&gpu, 19, InternalTarget::Velocity)[2], 1.0);
    assert_eq!(depth(&gpu, 19), 0.25);
    // This rounds to .5 in f32 but is above the exact midpoint.
    draw(&mut gpu, fraction(500_000_001, 1_000_000_000));
    assert_eq!(aux(&gpu, 19, InternalTarget::Normal)[3], 0.0);
    assert_eq!(depth(&gpu, 19), 1.0);
    assert!(!gpu
        .previous_frame_state()
        .previous_node_transforms
        .contains_key(&NodeId::from_u128(1)));

    draw(&mut gpu, fraction(1, 2));
    assert_eq!(aux(&gpu, 19, InternalTarget::Normal)[3], 1.0);
    assert_eq!(depth(&gpu, 19), 0.25);
    assert_eq!(aux(&gpu, 19, InternalTarget::Velocity)[2], 0.0);
    assert_eq!(aux(&gpu, 45, InternalTarget::Velocity)[2], 1.0);

    draw(&mut gpu, fraction(1, 2));
    assert_eq!(aux(&gpu, 19, InternalTarget::Velocity)[2], 1.0);
}
