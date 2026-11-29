use anim_core::{AssetId, FramePos, NodeId, Rational, Revision, SceneId};
use anim_project::schema::face_override::{
    CelRef, DeformMask, FaceCelBlend, FaceCelLayer, OverrideId,
};
use anim_render::draw_list::DrawItem;
use anim_render::graph::MATERIAL_ORDERED_2D;
use anim_render::readback::unpad_rows;
use anim_render::{
    Atlas, AtlasLocation, AtlasSet, CameraMatrices, FrameRenderRecipe, InternalTarget,
    RenderConfig, RenderFrame, RenderQuality, RgbaImage, SceneTransition,
    SceneTransitionKind, SyntheticBudget,
};
use anim_scene::face_state::PublishedCelOverride;
use glam::{Mat4, Vec3};
use std::collections::BTreeMap;

#[path = "support/gpu_device.rs"]
mod gpu_device;

const RED: u128 = 1;
const BLUE: u128 = 2;

fn page(asset: u128, rgba: [u8; 4]) -> Atlas {
    anim_render::texture::pack_atlas(&[(
        AssetId::from_u128(asset),
        RgbaImage::new(2, 2, rgba.repeat(4)).unwrap(),
    )])
    .unwrap()
}

fn atlas_set() -> AtlasSet {
    let red = page(RED, [255, 0, 0, 255]);
    let blue = page(BLUE, [0, 0, 255, 255]);
    let locations = BTreeMap::from([
        (AssetId::from_u128(RED), AtlasLocation { page: 0, uv: red.entries[0].uv }),
        (AssetId::from_u128(BLUE), AtlasLocation { page: 1, uv: blue.entries[0].uv }),
    ]);
    AtlasSet { pages: vec![red, blue], locations }
}

fn item(id: u128, asset: u128, layer: i32) -> DrawItem {
    let transform = Mat4::from_translation(Vec3::new(0.0, 0.0, 0.0))
        * Mat4::from_scale(Vec3::new(0.5, 0.5, 1.0));
    DrawItem {
        entity: NodeId::from_u128(id),
        draw_index: 0,
        layer_order: layer,
        material_pass: MATERIAL_ORDERED_2D,
        view_depth: 0.0,
        current_transform: transform,
        previous_transform: transform,
        alpha_mode: anim_render::AlphaMode::Straight,
        opacity: 1.0,
        tint: [1.0; 4],
        velocity_valid: false,
        asset: Some(AssetId::from_u128(asset)),
    }
}

fn frame(items: Vec<DrawItem>) -> RenderFrame {
    RenderFrame {
        scene_id: SceneId::from_u128(7),
        revision: Revision::FIRST,
        tick: anim_sim::SimTick(0),
        position: FramePos::zero(),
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

fn center_pixel(
    renderer: &anim_render::Renderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
) -> [f32; 4] {
    let extent = renderer.extent();
    let padded =
        renderer.readback_internal(device, queue, InternalTarget::SceneHdr).unwrap();
    let rgba = unpad_rows(&padded, 8, extent.width, extent.height).unwrap();
    let x = extent.width as usize / 2;
    let y = extent.height as usize / 2;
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
fn interleaved_atlas_pages_preserve_painter_order_and_memory_accounting() {
    let (device, queue) = gpu_device::require_gpu("atlas_paging");
    let mut renderer = anim_render::create_renderer(
        &device,
        &queue,
        &RenderConfig {
            extent: wgpu::Extent3d { width: 64, height: 64, depth_or_array_layers: 1 },
            quality: RenderQuality::Preview,
            output_format: wgpu::TextureFormat::Rgba8UnormSrgb,
        },
    )
    .unwrap();
    renderer.memory_mut().synthetic = Some(SyntheticBudget::new(512 << 20, 0));
    let baseline = renderer.memory().metrics().registry_resident_bytes;
    let atlas = atlas_set();
    let atlas_bytes = atlas.byte_size() as u64;
    renderer.set_atlas_set(&device, &queue, atlas.clone()).unwrap();
    assert_eq!(renderer.memory().metrics().registry_resident_bytes, baseline + atlas_bytes);

    renderer
        .render_scene(&device, &queue, &frame(vec![item(1, RED, 0), item(2, BLUE, 1)]))
        .unwrap();
    close(center_pixel(&renderer, &device, &queue), [0.0, 0.0, 1.0, 1.0]);

    renderer
        .render_scene(
            &device,
            &queue,
            &frame(vec![item(1, RED, 0), item(2, BLUE, 1), item(3, RED, 2)]),
        )
        .unwrap();
    close(center_pixel(&renderer, &device, &queue), [1.0, 0.0, 0.0, 1.0]);

    renderer.set_atlas_set(&device, &queue, atlas.clone()).unwrap();
    assert_eq!(renderer.memory().metrics().registry_resident_bytes, baseline + atlas_bytes);

    let mut invalid = atlas;
    invalid.locations.insert(
        AssetId::from_u128(BLUE),
        AtlasLocation { page: 9, uv: [0.0, 0.0, 1.0, 1.0] },
    );
    assert!(renderer.set_atlas_set(&device, &queue, invalid).is_err());
    assert_eq!(renderer.memory().metrics().registry_resident_bytes, baseline + atlas_bytes);
    renderer
        .render_scene(&device, &queue, &frame(vec![item(1, RED, 0), item(2, BLUE, 1)]))
        .unwrap();
    close(center_pixel(&renderer, &device, &queue), [0.0, 0.0, 1.0, 1.0]);

    let base = frame(vec![item(1, RED, 0)]);
    let face = PublishedCelOverride {
        at: FramePos::zero(),
        target: NodeId::from_u128(1),
        record: OverrideId::from_u64(1),
        cel: CelRef("blue".into()),
        asset: AssetId::from_u128(BLUE),
        layer: FaceCelLayer::Full,
        blend: FaceCelBlend::CrossFade { frames: Rational::new(2, 1).unwrap() },
        weight: Rational::new(1, 2).unwrap(),
        cull_mask: DeformMask::ALL,
    };
    let face_recipe =
        anim_render::face_draw::face_render_recipe(&base, &face, &[]).unwrap();
    renderer.render_recipe(&device, &queue, &face_recipe).unwrap();
    close(center_pixel(&renderer, &device, &queue), [0.5, 0.0, 0.5, 1.0]);

    let incoming = frame(vec![item(2, BLUE, 0)]);
    let transition = FrameRenderRecipe::two_shot(
        &base,
        None,
        &incoming,
        None,
        SceneTransition {
            kind: SceneTransitionKind::CrossFade,
            progress: Rational::new(1, 2).unwrap(),
        },
    )
    .unwrap();
    renderer.render_recipe(&device, &queue, &transition).unwrap();
    close(center_pixel(&renderer, &device, &queue), [0.5, 0.0, 0.5, 1.0]);

    let before_clear = renderer.memory().metrics().registry_resident_bytes;
    renderer.clear_atlas(&device, &queue).unwrap();
    assert_eq!(
        renderer.memory().metrics().registry_resident_bytes,
        before_clear - atlas_bytes
    );
}
