//! Concrete pass implementations and shared pipeline plumbing (§15.3).
//!
//! Bind model:
//!   group 0 (scene passes): CameraBlock uniform
//!   group 1 (scene passes): instance array (storage read)
//!   group 0 (post/output): PostParams / OutputParams uniform
//!   group 1 (post/output): input texture A
//!   group 2 (post/output): input texture B (only blur/combine passes)
//!
//! All pass modules share the CORS quad (const in WGSL) — NO vertex
//! buffers are used; instance slots select draws via `instance_index`.

pub(crate) mod opaque;
pub(crate) mod ordered_2d;
pub(crate) mod output;
pub(crate) mod particles;
pub(crate) mod post;
pub(crate) mod post_chain;
pub(crate) mod secondary;
pub(crate) mod stylized;
pub(crate) mod transparent;

use crate::device::wgsl_source::{composed_shader_source, MainShader};
use crate::draw_list::DrawItem;
use crate::error::{RenderError, RenderResult};
use crate::graph::MainPass;
use crate::instance::InstanceData;
use wgpu::util::DeviceExt as _;

/// Shared transparent clear color for every HDR attachment.
pub(crate) const CLEAR_TRANSPARENT: wgpu::Color =
    wgpu::Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };

/// Depth state used by the blended 2D passes (test-only, LessEqual).
fn depth_test_state() -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: crate::targets::format::DEPTH,
        depth_write_enabled: false,
        // Coplanar 2D content must BOTH draw (ties resolved by the
        // stable sort + draw order) — LessEqual is the painter rule.
        depth_compare: wgpu::CompareFunction::LessEqual,
        stencil: Default::default(),
        bias: Default::default(),
    }
}

// The five MAIN-pass shader sources are NOT raw file text anymore: they
// are composed through `device::wgsl_source::composed_shader_source`
// (generated layout blocks substituted over the files' mirrored copies,
// plus the GENERATED ALPHA_KIND header where applicable — ADR-0023).

// ---- bind group layouts ----

fn bgl_camera(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("anim_render.bgl.camera"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                // See the instances note: derived from the Rust CameraBlock the
                // renderer writes, which is the same type the generated WGSL
                // block is emitted from.
                min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<
                    crate::device::CameraBlock,
                >() as u64),
            },
            count: None,
        }],
    })
}

fn bgl_instances(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("anim_render.bgl.instances"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                // DERIVED, not literal. This was `new(160)` while the instance
                // struct was 176 bytes, and the WGSL layout oracle did not catch
                // it: that oracle compares struct member offsets between the
                // Rust type and the shader mirror, and neither of them mentions
                // this number. The only thing that noticed was pipeline
                // creation on a real adapter. One element of an unbound array is
                // what wgpu uses to size-check a storage binding, so the
                // minimum has to be the Rust struct's size, from the Rust
                // struct.
                min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<
                    crate::instance::InstanceData,
                >() as u64),
            },
            count: None,
        }],
    })
}

// Post/output uniform (fragment stage only).
fn bgl_params(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("anim_render.bgl.params"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: wgpu::BufferSize::new(16),
            },
            count: None,
        }],
    })
}

/// The artwork atlas binding (group 2 of the scene pipelines): one filtered
/// RGBA texture plus one sampler. Declared for every scene pass even though only
/// `ordered_2d.wgsl` samples it today, because all three share `scene_layout` -
/// a per-pass layout would let one pass silently be the only one that can ever
/// draw artwork. Particles and sim bodies carry no asset (see
/// `draw_list::extract_frame`), so for them the binding is simply unused.
fn bgl_atlas(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("anim_render.bgl.atlas"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering),
                count: None,
            },
        ],
    })
}

fn bgl_texture(device: &wgpu::Device, label: &'static str) -> wgpu::BindGroupLayout {
    bgl_loaded_texture(device, label, true)
}

fn bgl_loaded_texture(
    device: &wgpu::Device,
    label: &'static str,
    filterable: bool,
) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(label),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        }],
    })
}

/// All pipelines pinned to the §15.6 target formats.
pub(crate) struct Pipelines {
    pub scene: ScenePipelines,
    pub scene_blend: wgpu::RenderPipeline,
    pub camera_geometry: CameraGeometryPipelines,
    pub post: PostPipelines,
    pub output: OutputPipeline,
}

pub(crate) struct ScenePipelines {
    /// Opaque (+ alpha-test) forward MRT: blend REPLACE, depth WRITE,
    /// compare Less.
    pub(crate) opaque: wgpu::RenderPipeline,
    /// Ordered 2D: blend over, depth test (LessEqual) NO write.
    pub ordered_2d: wgpu::RenderPipeline,
    pub ordered_mesh: wgpu::RenderPipeline,
    pub prop_ribbon: wgpu::RenderPipeline,
    /// Transparent over: One / OneMinusSrcAlpha, depth test no write.
    pub transparent_over: wgpu::RenderPipeline,
    /// Transparent additive: One / One, depth test no write.
    pub transparent_add: wgpu::RenderPipeline,

    pub camera_layout: wgpu::BindGroupLayout,
    pub instances_layout: wgpu::BindGroupLayout,
    /// Group 2 of the scene pipelines: the artwork atlas + sampler
    /// (WP23 Slice E0). The renderer builds one bind group from it and reuses
    /// it for every frame, replacing only when `set_atlas` uploads new artwork.
    pub(crate) atlas_layout: wgpu::BindGroupLayout,
    #[allow(dead_code)] // kept for WP07 instrumentation (derived bind groups)
    scene_layout: wgpu::PipelineLayout,
}

impl ScenePipelines {
    /// Layout accessor (kept for WP07 instrumentation that needs to
    /// re-create derived bind group layouts).
    #[allow(dead_code)]
    pub(crate) fn layout(&self) -> &wgpu::PipelineLayout {
        &self.scene_layout
    }
}

pub(crate) struct CameraGeometryPipelines {
    pub uniform_layout: wgpu::BindGroupLayout,
    pub opaque: wgpu::RenderPipeline,
    pub ordered: wgpu::RenderPipeline,
    pub mesh: wgpu::RenderPipeline,
    pub ribbon: wgpu::RenderPipeline,
}

pub(crate) struct PostPipelines {
    pub camera_focus: wgpu::RenderPipeline,
    pub camera_shutter: wgpu::RenderPipeline,
    pub camera_distance_layout: wgpu::BindGroupLayout,
    /// Scene HDR + velocity → post buffer.
    pub motion_blur: wgpu::RenderPipeline,
    /// Bloom bright+H layer → post buffer.
    pub bloom_bright: wgpu::RenderPipeline,
    /// Bloom vertical completion → post buffer.
    pub bloom_v: wgpu::RenderPipeline,
    /// base + bloom → post buffer (BOTH textures).
    pub bloom_combine: wgpu::RenderPipeline,
    /// Reinhard tone map (exactly once).
    pub tone_map: wgpu::RenderPipeline,
    /// Display-referred grade.
    pub grade: wgpu::RenderPipeline,

    pub params_layout: wgpu::BindGroupLayout,
    pub tex_layout: wgpu::BindGroupLayout,
    #[allow(dead_code)] // reserved for WP07+ instrumentation / derived layouts
    pub single_layout: wgpu::PipelineLayout,
    #[allow(dead_code)] // reserved for WP07+ instrumentation / derived layouts
    pub pair_layout: wgpu::PipelineLayout,
}

pub(crate) struct OutputPipeline {
    /// Final transfer into the configured output target.
    pub transfer: wgpu::RenderPipeline,
    pub params_layout: wgpu::BindGroupLayout,
    pub tex_layout: wgpu::BindGroupLayout,
    #[allow(dead_code)] // reserved for WP07+ instrumentation / derived layouts
    pub layout: wgpu::PipelineLayout,
}

/// Owned-source variant: every MAIN-pass shader now receives COMPOSED
/// source — the generated layout blocks substituted over the files'
/// mirrored copies (device::wgsl_source, ADR-0023), with the GENERATED
/// ALPHA_KIND table header prepended for the alpha-decoding shaders.
fn module_owned(
    device: &wgpu::Device,
    label: &'static str,
    src: String,
) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Owned(src)),
    })
}

fn pipeline(
    device: &wgpu::Device,
    label: &'static str,
    vs_entry: (&wgpu::ShaderModule, &'static str),
    fs_entry: (&wgpu::ShaderModule, &'static str),
    layout: &wgpu::PipelineLayout,
    targets: &[wgpu::ColorTargetState],
    depth: Option<wgpu::DepthStencilState>,
) -> wgpu::RenderPipeline {
    let owned_targets: Vec<Option<wgpu::ColorTargetState>> =
        targets.iter().map(|t| Some(t.clone())).collect();
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: vs_entry.0,
            entry_point: Some(vs_entry.1),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleStrip,
            ..Default::default()
        },
        depth_stencil: depth,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: fs_entry.0,
            entry_point: Some(fs_entry.1),
            compilation_options: Default::default(),
            targets: &owned_targets,
        }),
        multiview: None,
        cache: None,
    })
}

#[derive(Clone, Copy)]
enum IndexedKind {
    Mesh,
    Ribbon,
}

fn indexed_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    targets: &[wgpu::ColorTargetState],
    kind: IndexedKind,
    geometry: bool,
) -> wgpu::RenderPipeline {
    use crate::{skinning::MeshVertex, trail::TrailVertex};
    let (label, vertex, stride, attributes) = match (kind, geometry) {
        (IndexedKind::Mesh, false) => (
            "anim_render.pipeline.ordered_mesh",
            "vs_mesh",
            std::mem::size_of::<MeshVertex>(),
            MeshVertex::ATTRIBUTES.as_slice(),
        ),
        (IndexedKind::Mesh, true) => (
            "anim_render.pipeline.geometry_mesh",
            "vs_mesh_geometry",
            std::mem::size_of::<MeshVertex>(),
            MeshVertex::ATTRIBUTES.as_slice(),
        ),
        (IndexedKind::Ribbon, false) => (
            "anim_render.pipeline.prop_ribbon",
            "vs_ribbon",
            std::mem::size_of::<TrailVertex>(),
            TrailVertex::ATTRIBUTES.as_slice(),
        ),
        (IndexedKind::Ribbon, true) => (
            "anim_render.pipeline.geometry_ribbon",
            "vs_ribbon_geometry",
            std::mem::size_of::<TrailVertex>(),
            TrailVertex::ATTRIBUTES.as_slice(),
        ),
    };
    let targets = targets.iter().cloned().map(Some).collect::<Vec<_>>();
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(vertex),
            compilation_options: Default::default(),
            buffers: &[wgpu::VertexBufferLayout {
                array_stride: stride as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes,
            }],
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            ..Default::default()
        },
        depth_stencil: Some(depth_test_state()),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(if geometry { "fs_geometry" } else { "fs_main" }),
            compilation_options: Default::default(),
            targets: &targets,
        }),
        multiview: None,
        cache: None,
    })
}

impl Pipelines {
    /// Build every pipeline for the pinned §15.6 formats.
    pub fn build(device: &wgpu::Device, output_format: wgpu::TextureFormat) -> Self {
        let camera_layout = bgl_camera(device);
        let instances_layout = bgl_instances(device);
        let atlas_layout = bgl_atlas(device);
        let params_layout = bgl_params(device);
        let tex_layout = bgl_texture(device, "anim_render.bgl.tex");
        let scene_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("anim_render.layout.scene"),
            bind_group_layouts: &[&camera_layout, &instances_layout, &atlas_layout],
            push_constant_ranges: &[],
        });
        // Single-texture post passes: [params, input].
        let single_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("anim_render.layout.post_single"),
                bind_group_layouts: &[&params_layout, &tex_layout],
                push_constant_ranges: &[],
            });
        // Two-texture post passes (WGSL groups 1 and 2): [params, a, b].
        let pair_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("anim_render.layout.post_pair"),
            bind_group_layouts: &[&params_layout, &tex_layout, &tex_layout],
            push_constant_ranges: &[],
        });

        // All five MAIN-pass shader modules receive COMPOSED source
        // (device::wgsl_source::composed_shader_source): the generated
        // layout blocks are substituted over the files' mirrored copies
        // and the GENERATED ALPHA_KIND header is prepended for the three
        // alpha-decoding shaders (ADR-0023). The hand-typed file text can
        // never reach the GPU.
        let scene_mod = module_owned(
            device,
            "anim_render.shader.scene",
            composed_shader_source(MainShader::Scene),
        );
        let ordered_mod = module_owned(
            device,
            "anim_render.shader.ordered_2d",
            composed_shader_source(MainShader::Ordered2D),
        );
        let transparent_mod = module_owned(
            device,
            "anim_render.shader.transparent",
            composed_shader_source(MainShader::Transparent),
        );
        let face_mod = module_owned(
            device,
            "anim_render.shader.face",
            composed_shader_source(MainShader::Face),
        );
        let post_mod = module_owned(
            device,
            "anim_render.shader.post",
            composed_shader_source(MainShader::Post),
        );
        let output_mod = module_owned(
            device,
            "anim_render.shader.output",
            composed_shader_source(MainShader::Output),
        );

        let hdr = crate::targets::format::SCENE_HDR;
        let no_blend: Option<wgpu::BlendState> = None;
        let blend_over =
            Some(crate::alpha::blend_state(crate::alpha::AlphaMode::Premultiplied));
        let blend_add =
            Some(crate::alpha::blend_state(crate::alpha::AlphaMode::AdditivePremultiplied));

        let depth_write = wgpu::DepthStencilState {
            format: crate::targets::format::DEPTH,
            depth_write_enabled: true,
            depth_compare: crate::targets::format::DEPTH_COMPARE,
            stencil: Default::default(),
            bias: Default::default(),
        };

        let opaque = pipeline(
            device,
            "anim_render.pipeline.opaque_mrt",
            (&scene_mod, "vs_main"),
            (&scene_mod, "fs_main"),
            &scene_layout,
            &[
                wgpu::ColorTargetState {
                    format: hdr,
                    blend: no_blend,
                    write_mask: wgpu::ColorWrites::ALL,
                },
                wgpu::ColorTargetState {
                    format: crate::targets::format::NORMAL,
                    blend: no_blend,
                    write_mask: wgpu::ColorWrites::ALL,
                },
                wgpu::ColorTargetState {
                    format: crate::targets::format::VELOCITY,
                    blend: no_blend,
                    write_mask: wgpu::ColorWrites::ALL,
                },
            ],
            Some(depth_write),
        );

        let target_hdr = wgpu::ColorTargetState {
            format: hdr,
            blend: blend_over,
            write_mask: wgpu::ColorWrites::ALL,
        };

        let ordered_2d = pipeline(
            device,
            "anim_render.pipeline.ordered_2d",
            (&ordered_mod, "vs_main"),
            (&ordered_mod, "fs_main"),
            &scene_layout,
            std::slice::from_ref(&target_hdr),
            Some(depth_test_state()),
        );
        let ordered_mesh = indexed_pipeline(
            device,
            &ordered_mod,
            &scene_layout,
            std::slice::from_ref(&target_hdr),
            IndexedKind::Mesh,
            false,
        );
        let prop_ribbon = indexed_pipeline(
            device,
            &ordered_mod,
            &scene_layout,
            std::slice::from_ref(&target_hdr),
            IndexedKind::Ribbon,
            false,
        );
        let geometry_uniform_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("anim_render.bgl.camera_geometry"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<
                            crate::device::CameraGeometryBytes,
                        >()
                            as u64),
                    },
                    count: None,
                }],
            });
        let geometry_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("anim_render.layout.camera_geometry"),
                bind_group_layouts: &[
                    &camera_layout,
                    &instances_layout,
                    &atlas_layout,
                    &geometry_uniform_layout,
                ],
                push_constant_ranges: &[],
            });
        let geometry_targets =
            [crate::targets::format::CAMERA_DISTANCE, crate::targets::format::VELOCITY]
                .map(|format| wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                });
        let mut opaque_depth = depth_test_state();
        opaque_depth.depth_compare = wgpu::CompareFunction::Equal;
        let camera_geometry = CameraGeometryPipelines {
            uniform_layout: geometry_uniform_layout,
            opaque: pipeline(
                device,
                "anim_render.pipeline.geometry_opaque",
                (&ordered_mod, "vs_geometry"),
                (&ordered_mod, "fs_opaque_geometry"),
                &geometry_layout,
                &geometry_targets,
                Some(opaque_depth),
            ),
            ordered: pipeline(
                device,
                "anim_render.pipeline.geometry_ordered",
                (&ordered_mod, "vs_geometry"),
                (&ordered_mod, "fs_geometry"),
                &geometry_layout,
                &geometry_targets,
                Some(depth_test_state()),
            ),
            mesh: indexed_pipeline(
                device,
                &ordered_mod,
                &geometry_layout,
                &geometry_targets,
                IndexedKind::Mesh,
                true,
            ),
            ribbon: indexed_pipeline(
                device,
                &ordered_mod,
                &geometry_layout,
                &geometry_targets,
                IndexedKind::Ribbon,
                true,
            ),
        };

        let transparent_over = pipeline(
            device,
            "anim_render.pipeline.transparent_over",
            (&transparent_mod, "vs_main"),
            (&transparent_mod, "fs_main"),
            &scene_layout,
            std::slice::from_ref(&target_hdr),
            Some(depth_test_state()),
        );

        let transparent_add = pipeline(
            device,
            "anim_render.pipeline.transparent_add",
            (&transparent_mod, "vs_main"),
            (&transparent_mod, "fs_main"),
            &scene_layout,
            // NOTE: additive blend on the alpha channel differs from
            // `blend_add.alpha`? NO — blend_state maps the SAME factors
            // for color AND alpha (documented alpha-exactness rule).
            &[wgpu::ColorTargetState {
                format: hdr,
                blend: blend_add,
                write_mask: wgpu::ColorWrites::ALL,
            }],
            Some(depth_test_state()),
        );

        let mk_post = |label: &'static str, fs: &'static str, uses_pair: bool| {
            pipeline(
                device,
                label,
                (&post_mod, "vs_fullscreen"),
                (&post_mod, fs),
                if uses_pair { &pair_layout } else { &single_layout },
                &[wgpu::ColorTargetState {
                    format: crate::targets::format::POST_HDR,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                }],
                None,
            )
        };

        let camera_distance_layout =
            bgl_loaded_texture(device, "anim_render.bgl.camera_distance", false);
        let focus_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("anim_render.layout.focus"),
            bind_group_layouts: &[&params_layout, &tex_layout, &camera_distance_layout],
            push_constant_ranges: &[],
        });
        let post = PostPipelines {
            camera_focus: pipeline(
                device,
                "anim_render.pipeline.post.camera_focus",
                (&post_mod, "vs_fullscreen"),
                (&post_mod, "fs_camera_focus"),
                &focus_layout,
                &[wgpu::ColorTargetState {
                    format: crate::targets::format::POST_HDR,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                }],
                None,
            ),
            camera_shutter: mk_post(
                "anim_render.pipeline.post.camera_shutter",
                "fs_camera_shutter",
                true,
            ),
            camera_distance_layout,
            motion_blur: mk_post(
                "anim_render.pipeline.post.motion_blur",
                "fs_motion_blur",
                true,
            ),
            bloom_bright: mk_post(
                "anim_render.pipeline.post.bloom_bright",
                "fs_bloom_bright",
                false,
            ),
            bloom_v: mk_post("anim_render.pipeline.post.bloom_v", "fs_bloom_v", false),
            bloom_combine: mk_post(
                "anim_render.pipeline.post.bloom_combine",
                "fs_bloom_combine",
                true,
            ),
            tone_map: mk_post("anim_render.pipeline.post.tone_map", "fs_tone_map", false),
            grade: mk_post("anim_render.pipeline.post.grade", "fs_grade", false),
            params_layout: params_layout.clone(),
            tex_layout: tex_layout.clone(),
            single_layout,
            pair_layout,
        };

        // Output layout built while the layouts are still alive (the
        // post struct consumed clones above).
        let output_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("anim_render.layout.output"),
                bind_group_layouts: &[&params_layout, &tex_layout],
                push_constant_ranges: &[],
            });
        let transfer = pipeline(
            device,
            "anim_render.pipeline.output.transfer",
            (&output_mod, "vs_main"),
            (&output_mod, "fs_main"),
            &output_layout,
            &[wgpu::ColorTargetState {
                format: output_format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            }],
            None,
        );
        let output =
            OutputPipeline { transfer, params_layout, tex_layout, layout: output_layout };

        let scene_blend = pipeline(
            device,
            "anim_render.pipeline.scene_blend",
            (&face_mod, "vs_fullscreen"),
            (&face_mod, "fs_mix"),
            &post.pair_layout,
            &[wgpu::ColorTargetState {
                format: hdr,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            }],
            None,
        );
        Self {
            scene: ScenePipelines {
                opaque,
                ordered_2d,
                ordered_mesh,
                prop_ribbon,
                transparent_over,
                transparent_add,
                camera_layout,
                instances_layout,
                atlas_layout,
                scene_layout,
            },
            scene_blend,
            camera_geometry,
            post,
            output,
        }
    }
}

// ---- pass run context ----

/// Stable per-target views (recreated at resize; cached thereafter).
pub(crate) struct TargetViews {
    pub scene_hdr: wgpu::TextureView,
    pub depth: wgpu::TextureView,
    pub normal: wgpu::TextureView,
    pub velocity: wgpu::TextureView,
    pub post: [wgpu::TextureView; 2],
    pub output: wgpu::TextureView,
}

impl TargetViews {
    pub fn from_textures(
        targets: &crate::targets::RenderTargets,
        output: &wgpu::Texture,
    ) -> Self {
        Self {
            scene_hdr: targets.scene_hdr.create_view(&Default::default()),
            depth: targets.depth.create_view(&Default::default()),
            normal: targets.normal.create_view(&Default::default()),
            velocity: targets.velocity.create_view(&Default::default()),
            post: [
                targets.post_hdr[0].create_view(&Default::default()),
                targets.post_hdr[1].create_view(&Default::default()),
            ],
            output: output.create_view(&Default::default()),
        }
    }

    pub fn scene<'a>(&'a self, color: &'a wgpu::TextureView) -> SceneViews<'a> {
        SceneViews {
            scene_hdr: color,
            depth: &self.depth,
            normal: &self.normal,
            velocity: &self.velocity,
        }
    }
}

/// Explicit attachments for one branch of scene drawing. Branches render
/// to different colors and use the same auxiliary attachments in sequence.
pub(crate) struct SceneViews<'a> {
    pub scene_hdr: &'a wgpu::TextureView,
    pub depth: &'a wgpu::TextureView,
    pub normal: &'a wgpu::TextureView,
    pub velocity: &'a wgpu::TextureView,
}

/// Everything one pass needs; per-frame values are stale-free because
/// render_scene rebuilds per-frame bind groups before calling.
pub(crate) struct PassContext<'a> {
    #[allow(dead_code)] // passes take the device for future inline allocations
    pub device: &'a wgpu::Device,
    pub pipeline_info: &'a Pipelines,
    pub camera_bg: &'a wgpu::BindGroup,
    pub instance_bg: &'a wgpu::BindGroup,
    /// The artwork atlas bind group (group 2). Always present: an empty 1x1
    /// transparent atlas is created at renderer init so the layout is satisfied
    /// whether or not the project has artwork, which keeps "no artwork" a data
    /// condition rather than a pipeline-shape condition.
    pub atlas_bg: &'a wgpu::BindGroup,
    pub views: SceneViews<'a>,
    /// ALL frame items (sorted); passes filter by material_pass.
    pub items: &'a [DrawItem],
    /// Parallel instances (same order as items; slot == index).
    #[allow(dead_code)] // kept in lock-step with items for WP07 diagnostics
    pub instances: &'a [InstanceData],
    pub trails: Option<(&'a crate::trail::GpuTrailBuffers, &'a crate::trail::PackedTrails)>,
    pub meshes:
        Option<(&'a crate::skinning::GpuMeshBuffers, &'a crate::skinning::PackedMeshes)>,
    /// Executed MAIN pass log (G5 command-log verification).
    pub pass_log: &'a mut Vec<MainPass>,
}

/// Which pipeline handles an item in a given pass.
pub(crate) fn pipeline_for<'a>(
    ctx_info: &'a Pipelines,
    item: &DrawItem,
) -> RenderResult<&'a wgpu::RenderPipeline> {
    use crate::alpha::AlphaMode;
    use crate::graph::{MATERIAL_OPAQUE_MRT, MATERIAL_ORDERED_2D, MATERIAL_TRANSPARENT};
    match item.material_pass {
        MATERIAL_OPAQUE_MRT => match item.alpha_mode {
            AlphaMode::Opaque | AlphaMode::AlphaTest { .. } => Ok(&ctx_info.scene.opaque),
            other => Err(RenderError::InvalidSnapshot(format!(
                "opaque MRT item with unsupported alpha mode {other:?}"
            ))),
        },
        MATERIAL_ORDERED_2D => match item.alpha_mode {
            AlphaMode::Straight | AlphaMode::Premultiplied => {
                Ok(&ctx_info.scene.ordered_2d)
            }
            other => Err(RenderError::InvalidSnapshot(format!(
                "ordered-2D item with unsupported alpha mode {other:?}"
            ))),
        },
        MATERIAL_TRANSPARENT => match item.alpha_mode {
            AlphaMode::AdditivePremultiplied => Ok(&ctx_info.scene.transparent_add),
            AlphaMode::Straight | AlphaMode::Premultiplied => {
                Ok(&ctx_info.scene.transparent_over)
            }
            other => Err(RenderError::InvalidSnapshot(format!(
                "transparent item with unsupported alpha mode {other:?}"
            ))),
        },
        other => Err(RenderError::InvalidGraph(format!(
            "unknown material pass selector {other}"
        ))),
    }
}

/// Indexed quad draw for item slot `slot` with the current pipeline.
pub(crate) fn draw_item_slot(pass: &mut wgpu::RenderPass<'_>, slot: usize) {
    use crate::instance::QUAD_VERTEX_COUNT;
    let s = slot as u32;
    pass.draw(0..QUAD_VERTEX_COUNT, s..s + 1);
}

// ---- small uniform helpers ----

/// Create a small uniform buffer initialized with `bytes` (16-byte).
pub(crate) fn tiny_uniform(
    device: &wgpu::Device,
    bytes: [u8; 16],
    label: &'static str,
) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents: &bytes,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    })
}
