//! Renderer device/session (§15.8, §15.9): target lifecycle, per-frame
//! orchestration of the pinned `MAIN_PASS_SEQUENCE`, and the
//! `create_renderer` / `resize` / `render_scene` surface consumed by
//! anim_app and anim_export.
//!
//! D-11: NO automatic device/adapter selection — `create_renderer`
//! receives caller-provided `Device` + `Queue` and only validates the
//! §15.6 REQUIRED formats (typed `MissingRequiredFormat`, never a
//! silent reformat).
//!
//! History: the renderer owns a `PreviousFrameState` that callers seed
//! (`history_mut`) and read (`previous_frame_state`) for pure
//! `extract_frame` calls; `render_scene` commits it after every
//! successful submission.

use crate::camera::HistoryInvalidation;
use crate::draw_list::{PreviousFrameState, RenderFrame};
use crate::error::{RenderError, RenderResult};
use crate::instance::{InstanceData, QUAD_VERTICES};
use crate::memory::{MemoryError, MemoryManager};
use crate::passes::opaque;
use crate::passes::ordered_2d;
use crate::passes::output;
use crate::passes::post::{self, PostBinds, PostTextures};
use crate::passes::transparent;
use crate::passes::{PassContext, Pipelines, TargetViews};
use crate::targets::{self, RenderTargets};
use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt as _;

/// Camera uniform: the 128-byte `{ current, previous }` block scene.wgsl
/// declares. ordered_2d.wgsl (`CameraBlock2D`) and transparent.wgsl
/// (`CameraBlockT`) declare the 64-byte single-matrix PREFIX of the same block
/// and bind the same buffer, which is legal and reads `current` correctly.
///
/// These are `pub` so `tests/wgsl_layout.rs` can assert `size_of`/`offset_of`
/// against the naga-parsed WGSL structs. Before that test, "128 bytes" was a
/// comment and nothing verified it — and the comment in four other shaders was
/// wrong (WP22 Tier 3, ADR-0023).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraBlock {
    pub current: [[f32; 4]; 4],
    pub previous: [[f32; 4]; 4],
}

unsafe impl Pod for CameraBlock {}
unsafe impl Zeroable for CameraBlock {}

/// WGSL `PostParams` twin: 16 bytes, four f32 at 0/4/8/12 (asserted against the
/// parsed post.wgsl in `tests/wgsl_layout.rs`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PostParamsBytes {
    pub p0: f32,
    pub p1: f32,
    pub p2: f32,
    pub p3: f32,
}

unsafe impl Pod for PostParamsBytes {}
unsafe impl Zeroable for PostParamsBytes {}

/// WGSL `OutputParams` twin: 16 bytes (asserted as above).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutputParamsBytes {
    pub transfer_manual: f32,
    pub pad_y: f32,
    pub pad_z: f32,
    pub pad_w: f32,
}

unsafe impl Pod for OutputParamsBytes {}
unsafe impl Zeroable for OutputParamsBytes {}

/// WGSL source composition for the five MAIN-pass shader modules
/// (WP22 Tier 3, ADR-0023).
///
/// Two guarantees, by construction:
///   1. every uniform-block and corner-table definition the GPU sees is
///      GENERATED text produced from the Rust types (offsets measured via
///      `offset_of!`/`size_of!` — see `instance::wgsl_gen`), never the
///      hand-typed copies in the shader files;
///   2. the hand-typed copies remain in the files ONLY as pinned mirrors.
///      The frozen layout oracle (`tests/wgsl_layout.rs`) parses the FILE
///      text, so the files must keep parseable blocks; [`compose`]
///      substitutes the generated text over them at module creation. A
///      missing/renamed mirror fails the build LOUDLY; a drifted mirror
///      fails the frozen oracle and still cannot reach the GPU.
pub mod wgsl_source {
    use super::{CameraBlock, OutputParamsBytes, PostParamsBytes};
    use crate::instance::wgsl_gen::{emit_struct, WgslMember, WgslTy};
    use crate::instance::{alpha_kind, wgsl_corner_table, wgsl_instance_block};

    /// Raw shader files (the mirrored blocks live in these).
    pub const SCENE: &str = include_str!("shaders/scene.wgsl");
    pub const ORDERED_2D: &str = include_str!("shaders/ordered_2d.wgsl");
    pub const TRANSPARENT: &str = include_str!("shaders/transparent.wgsl");
    pub const POST: &str = include_str!("shaders/post.wgsl");
    pub const OUTPUT: &str = include_str!("shaders/output.wgsl");

    /// Which MAIN-pass shader module to compose.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum MainShader {
        Scene,
        Ordered2D,
        Transparent,
        Post,
        Output,
    }

    /// One generated block to substitute over the shader file's mirrored
    /// hand-typed copy.
    #[derive(Debug, Clone)]
    pub struct GeneratedBlock {
        /// WGSL identifier being replaced (`"CameraBlock"`, `"CORNERS"`).
        pub name: &'static str,
        /// `true`: struct block (`struct NAME {` … first `};`).
        /// `false`: const array (`const NAME:` … first `);`).
        pub is_struct: bool,
        /// Full replacement text, INCLUDING the GENERATED provenance comment.
        pub text: String,
    }

    /// Substitute every generated block over its mirrored copy in `src`.
    ///
    /// Pub for the layout tests: this is the same substitution module
    /// creation performs, exposed so tests can prove (a) it replaces
    /// rather than passes through, and (b) it fails LOUDLY when a mirror
    /// block is missing, renamed or unclosed.
    pub fn compose(label: &str, src: &str, blocks: &[GeneratedBlock]) -> String {
        let mut text = src.to_string();
        for block in blocks {
            let anchor = if block.is_struct {
                format!("struct {}", block.name)
            } else {
                format!("const {}:", block.name)
            };
            let closer = if block.is_struct { "};" } else { ");" };
            let start = text.find(&anchor).unwrap_or_else(|| {
                panic!(
                    "{label}: WGSL block `{}` not found - module creation cannot \
                     substitute the generated layout text (ADR-0023). The mirrored \
                     block was renamed, moved or deleted; the build must fail \
                     loudly rather than consume an ungenerated layout.",
                    block.name
                )
            });
            let end = start
                + text[start..].find(closer).unwrap_or_else(|| {
                    panic!(
                        "{label}: WGSL block `{}` has no closing `{closer}` - the \
                         mirrored block is truncated and the build must fail \
                         loudly rather than consume an ungenerated layout",
                        block.name
                    )
                })
                + closer.len();
            text.replace_range(start..end, &block.text);
        }
        // Substitution proof: every generated block MUST be present in the
        // composed source. The generated text carries a GENERATED provenance
        // comment the hand-typed mirror does not have, so a pass-through
        // (replace found nothing and left the mirror in place) cannot pass
        // silently.
        for block in blocks {
            assert!(
                text.contains(block.text.as_str()),
                "{label}: generated block `{}` is absent from the composed shader \
                 source - substitution did not run; compose must never hand the \
                 mirrored hand-typed text to the GPU",
                block.name
            );
        }
        text
    }

    /// The 128-byte camera uniform text, from `CameraBlock`'s MEASURED
    /// layout.
    pub fn camera_block() -> String {
        emit_struct(
            "CameraBlock",
            "device::CameraBlock",
            std::mem::size_of::<CameraBlock>(),
            &[
                WgslMember {
                    name: "current",
                    ty: WgslTy::Mat4x4F32,
                    rust_offset: std::mem::offset_of!(CameraBlock, current),
                    doc: Some("column-major current view-projection"),
                },
                WgslMember {
                    name: "previous",
                    ty: WgslTy::Mat4x4F32,
                    rust_offset: std::mem::offset_of!(CameraBlock, previous),
                    doc: Some("column-major previous view-projection (velocity)"),
                },
            ],
        )
    }

    /// The 64-byte single-matrix PREFIX text: ordered_2d.wgsl
    /// `CameraBlock2D` and transparent.wgsl `CameraBlockT`. Both bind the
    /// SAME 128-byte buffer as the scene pass and read `current` only —
    /// legal as a prefix, and ONLY while `current` stays at offset 0,
    /// which is asserted HERE, at generation time.
    fn camera_block_prefix(struct_name: &str) -> String {
        assert_eq!(
            std::mem::offset_of!(CameraBlock, current),
            0,
            "{struct_name} is the 64-byte prefix of CameraBlock - that \
             relationship requires `current` to stay first"
        );
        assert!(
            std::mem::size_of::<CameraBlock>() >= 64,
            "{struct_name} reads the first 64 bytes of CameraBlock"
        );
        emit_struct(
            struct_name,
            "device::CameraBlock (64-byte `current` prefix view)",
            64,
            &[WgslMember {
                name: "current",
                ty: WgslTy::Mat4x4F32,
                rust_offset: std::mem::offset_of!(CameraBlock, current),
                doc: Some(
                    "column-major current view-projection (the same 128-byte \
                     buffer is bound; this view reads the prefix)",
                ),
            }],
        )
    }

    /// ordered_2d.wgsl `CameraBlock2D` text.
    pub fn camera_block_2d() -> String {
        camera_block_prefix("CameraBlock2D")
    }

    /// transparent.wgsl `CameraBlockT` text.
    pub fn camera_block_t() -> String {
        camera_block_prefix("CameraBlockT")
    }

    /// post.wgsl `PostParams` text from `PostParamsBytes`' measured layout.
    pub fn post_params() -> String {
        emit_struct(
            "PostParams",
            "device::PostParamsBytes",
            std::mem::size_of::<PostParamsBytes>(),
            &[
                WgslMember {
                    name: "p0",
                    ty: WgslTy::ScalarF32,
                    rust_offset: std::mem::offset_of!(PostParamsBytes, p0),
                    doc: Some("step-specific parameter"),
                },
                WgslMember {
                    name: "p1",
                    ty: WgslTy::ScalarF32,
                    rust_offset: std::mem::offset_of!(PostParamsBytes, p1),
                    doc: None,
                },
                WgslMember {
                    name: "p2",
                    ty: WgslTy::ScalarF32,
                    rust_offset: std::mem::offset_of!(PostParamsBytes, p2),
                    doc: None,
                },
                WgslMember {
                    name: "p3",
                    ty: WgslTy::ScalarF32,
                    rust_offset: std::mem::offset_of!(PostParamsBytes, p3),
                    doc: None,
                },
            ],
        )
    }

    /// output.wgsl `OutputParams` text from `OutputParamsBytes`.
    pub fn output_params() -> String {
        emit_struct(
            "OutputParams",
            "device::OutputParamsBytes",
            std::mem::size_of::<OutputParamsBytes>(),
            &[
                WgslMember {
                    name: "transfer_manual",
                    ty: WgslTy::ScalarF32,
                    rust_offset: std::mem::offset_of!(OutputParamsBytes, transfer_manual),
                    doc: Some(
                        "0.0: target is sRGB-aware (hardware encodes); 1.0: manual encode",
                    ),
                },
                WgslMember {
                    name: "pad_y",
                    ty: WgslTy::ScalarF32,
                    rust_offset: std::mem::offset_of!(OutputParamsBytes, pad_y),
                    doc: None,
                },
                WgslMember {
                    name: "pad_z",
                    ty: WgslTy::ScalarF32,
                    rust_offset: std::mem::offset_of!(OutputParamsBytes, pad_z),
                    doc: None,
                },
                WgslMember {
                    name: "pad_w",
                    ty: WgslTy::ScalarF32,
                    rust_offset: std::mem::offset_of!(OutputParamsBytes, pad_w),
                    doc: None,
                },
            ],
        )
    }

    /// The EXACT text handed to `create_shader_module` for one MAIN-pass
    /// shader: the generated layout blocks substituted over the file's
    /// mirrored copies, with the GENERATED ALPHA_KIND header prepended for
    /// the three alpha-decoding shaders. This is the same construction
    /// `passes::Pipelines::build` consumes — pub so the layout tests parse
    /// the REAL consumed text rather than a copy of it.
    pub fn composed_shader_source(shader: MainShader) -> String {
        let (label, src, blocks, alpha_header): (
            &'static str,
            &str,
            Vec<GeneratedBlock>,
            bool,
        ) = match shader {
            MainShader::Scene => (
                "anim_render.shader.scene",
                SCENE,
                vec![
                    GeneratedBlock {
                        name: "CameraBlock",
                        is_struct: true,
                        text: camera_block(),
                    },
                    GeneratedBlock {
                        name: "Instance",
                        is_struct: true,
                        text: wgsl_instance_block("Instance"),
                    },
                    GeneratedBlock {
                        name: "CORNERS",
                        is_struct: false,
                        text: wgsl_corner_table("CORNERS"),
                    },
                ],
                true,
            ),
            MainShader::Ordered2D => (
                "anim_render.shader.ordered_2d",
                ORDERED_2D,
                vec![
                    GeneratedBlock {
                        name: "CameraBlock2D",
                        is_struct: true,
                        text: camera_block_2d(),
                    },
                    GeneratedBlock {
                        name: "Instance2D",
                        is_struct: true,
                        text: wgsl_instance_block("Instance2D"),
                    },
                    GeneratedBlock {
                        name: "CORNERS2D",
                        is_struct: false,
                        text: wgsl_corner_table("CORNERS2D"),
                    },
                ],
                true,
            ),
            MainShader::Transparent => (
                "anim_render.shader.transparent",
                TRANSPARENT,
                vec![
                    GeneratedBlock {
                        name: "CameraBlockT",
                        is_struct: true,
                        text: camera_block_t(),
                    },
                    GeneratedBlock {
                        name: "InstanceT",
                        is_struct: true,
                        text: wgsl_instance_block("InstanceT"),
                    },
                    GeneratedBlock {
                        name: "CORNERS_T",
                        is_struct: false,
                        text: wgsl_corner_table("CORNERS_T"),
                    },
                ],
                true,
            ),
            MainShader::Post => (
                "anim_render.shader.post",
                POST,
                vec![
                    GeneratedBlock {
                        name: "PostParams",
                        is_struct: true,
                        text: post_params(),
                    },
                    GeneratedBlock {
                        name: "FS_CORNERS",
                        is_struct: false,
                        text: wgsl_corner_table("FS_CORNERS"),
                    },
                ],
                false,
            ),
            MainShader::Output => (
                "anim_render.shader.output",
                OUTPUT,
                vec![
                    GeneratedBlock {
                        name: "OutputParams",
                        is_struct: true,
                        text: output_params(),
                    },
                    GeneratedBlock {
                        name: "OUT_CORNERS",
                        is_struct: false,
                        text: wgsl_corner_table("OUT_CORNERS"),
                    },
                ],
                false,
            ),
        };
        let composed = compose(label, src, &blocks);
        if alpha_header {
            format!("{}\n{composed}", alpha_kind::wgsl_consts())
        } else {
            composed
        }
    }
}

/// One small constant uniform + its group-0 bind group.
struct ParamsUniform {
    buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

impl ParamsUniform {
    fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        label: &'static str,
    ) -> Self {
        let buffer = crate::passes::tiny_uniform(
            device,
            bytemuck::bytes_of(&PostParamsBytes { p0: 0.0, p1: 0.0, p2: 0.0, p3: 0.0 })
                .try_into()
                .expect("16-byte params"),
            label,
        );
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        Self { buffer, bind_group }
    }

    fn write<P: Pod>(&self, queue: &wgpu::Queue, params: P) {
        queue.write_buffer(&self.buffer, 0, bytemuck::bytes_of(&params));
    }
}

/// Result of one successful `render_scene` (§15.9).
pub struct RenderedScene {
    /// Output target texture (caller decides surface presentation or
    /// further export handling — §15.10).
    pub texture: wgpu::Texture,
    pub format: wgpu::TextureFormat,
    pub extent: wgpu::Extent3d,
    /// Target generation of the targets rendered against.
    pub generation: u64,
    /// Executed main passes, in order (G5 command-log verification).
    pub main_pass_log: Vec<crate::graph::MainPass>,
    /// Executed post sub-pass names, in order.
    pub post_log: Vec<&'static str>,
}

impl RenderedScene {
    /// PADDED readback of the output texture (typically Rgba8*).
    pub fn readback_output(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> RenderResult<Vec<u8>> {
        crate::readback::download_texture(
            device,
            queue,
            &self.texture,
            "anim_render.readback.output",
        )
    }

    /// PADDED readback of a raw HDR target (used by the G5 goldens:
    /// linear decode and HDR-before-tone-map verification).
    pub fn readback_source(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> RenderResult<Vec<u8>> {
        crate::readback::download_texture(
            device,
            queue,
            &self.texture,
            "anim_render.readback.texture",
        )
    }

    /// Tight (unpadded) output bytes in `format`'s native byte order.
    pub fn readback_output_unpadded(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> RenderResult<Vec<u8>> {
        let padded = self.readback_output(device, queue)?;
        let bpp = crate::readback::block_bytes(self.format)?;
        crate::readback::unpad_rows(&padded, bpp, self.extent.width, self.extent.height)
    }
}

/// The WP06 renderer session. Targets and pipelines are owned here;
/// the `Device`/`Queue` are borrowed per call (D-11).
pub struct Renderer {
    /// GPU memory manager (§16 WP07): tracks residency, budgets, serials.
    memory: MemoryManager,
    targets: RenderTargets,
    output: wgpu::Texture,
    output_format: wgpu::TextureFormat,
    generation: u64,
    /// Bookkeeping the caller seeds/reads for pure extraction.
    pub(crate) frame_state: PreviousFrameState,

    pipelines: Pipelines,
    camera_buffer: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    quad: wgpu::Buffer,
    trail_buffers: Option<crate::trail::GpuTrailBuffers>,
    mesh_buffers: Option<crate::skinning::GpuMeshBuffers>,
    // post chain params (constant-sized uniforms, rewritten per frame)
    params_motion: ParamsUniform,
    params_bloom_bright: ParamsUniform,
    params_bloom_v: ParamsUniform,
    params_bloom_combine: ParamsUniform,
    params_tone: ParamsUniform,
    params_grade: ParamsUniform,
    params_output: ParamsUniform,
    /// The AUTHORED WP14 post-effect requests the caller supplied for
    /// this renderer's scene (ADR-0022 item 19: render_scene resolves
    /// pass enabling + the Export quality contract from these instead
    /// of a hardcoded default; empty means exactly the pinned §15.7
    /// profile, which is why the shipped G5 goldens are unchanged).
    post_requests: Vec<anim_project::schema::vfx::PostEffectRequest>,

    /// Artwork atlas (WP23 Slice E0). Before these five fields existed the
    /// renderer had no texture to bind: artwork was decoded by `anim_assets` and
    /// then dropped, and every item drew a flat tint. The default is a 1x1
    /// fully transparent texture, so the scene pipeline's group 2 is always
    /// satisfiable and "this project has no artwork" stays a data condition
    /// instead of becoming a second pipeline shape.
    atlas_texture: wgpu::Texture,
    atlas_view: wgpu::TextureView,
    atlas_sampler: wgpu::Sampler,
    atlas_bind_group: wgpu::BindGroup,
    /// The atlas currently uploaded, or `None` while the 1x1 fallback is bound.
    /// Held as the packer's own result so the lookup is `Atlas::uv_for` - one
    /// table, one owner - instead of a second rectangle list maintained here,
    /// which would be a second place for the artwork layout to be wrong.
    /// Keeping the CPU pixels alive next to the GPU copy is accepted for now and
    /// is part of ADR-0027 residual 1 (atlas bytes are outside §16 accounting).
    atlas: Option<std::sync::Arc<crate::texture::Atlas>>,
}

/// The 1x1 transparent fallback atlas.
///
/// Sampling it can only return zeros, so an item that points at it without a
/// real rectangle is indistinguishable from a fully transparent sprite - which
/// is a visible bug, not a silent one. The fallback exists only so pipelines can
/// be built before any project is known.
fn create_fallback_atlas(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
) -> RenderResult<(wgpu::Texture, wgpu::TextureView, wgpu::Sampler, wgpu::BindGroup)> {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("anim_render.atlas.fallback"),
        size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    // One transparent texel. Written through the queue so a fallback atlas and a
    // real artwork atlas reach the GPU by the same route.
    queue.write_texture(
        texture.as_image_copy(),
        &[0u8; 4],
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4),
            rows_per_image: Some(1),
        },
        wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
    );
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("anim_render.atlas.sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Nearest,
        min_filter: wgpu::FilterMode::Nearest,
        mipmap_filter: wgpu::FilterMode::Nearest,
        ..Default::default()
    });
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("anim_render.atlas.bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
        ],
    });
    Ok((texture, view, sampler, bind_group))
}

// A 1-row copy is the only case where `bytes_per_row` may skip the 256-byte
// alignment; the fallback atlas is exactly one row, and real atlases pad their
// rows in `Renderer::set_atlas` instead of relying on that exception. A plain
// comment, not a doc comment: a dangling doc comment documents whatever follows
// it, and this crate's `#![deny(clippy::all)]` refuses the shape outright.

/// Validate that a format is attachable (typed — §15.11). wgpu 27 has
/// no device-side feature query, so this performs a tiny probe texture
/// creation inside a validation error scope and fails TYPED on any
/// validation error — never silently reformats.
fn require_attachable(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> RenderResult<()> {
    device.push_error_scope(wgpu::ErrorFilter::Validation);
    let probe = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("anim_render.format_probe"),
        size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    });
    drop(probe);
    let _ = device.poll(wgpu::PollType::Poll);
    let caught = pollster::block_on(device.pop_error_scope());
    match caught {
        Some(e) => Err(RenderError::MissingRequiredFormat(format!(
            "format {format:?} unsupported for usage {usage:?}: {e}"
        ))),
        None => Ok(()),
    }
}

/// Internal frame targets selectable for the G5 diagnostic readback.
/// Exposed deliberately (spec §15.11 LOUD diagnostics); NOT a rendering
/// API — the render path never depends on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InternalTarget {
    /// Linear scene-referred HDR after the (velocity-null = identity)
    /// motion-blur copy — the PRE-tone-map stack anchor for goldens.
    SceneHdr,
    /// View-space normal xyz + validity w.
    Normal,
    /// Screen-space velocity xy + validity z (reserved w = 0).
    Velocity,
    /// Post ping-pong slot 0 (post-grade state ends in slot 1 for the
    /// default chain).
    Post0,
    /// Post ping-pong slot 1 (graded result for the default chain).
    Post1,
}

impl Renderer {
    /// D-11 factory: validate REQUIRED formats against the CALLER'S
    /// device, build pipelines and allocate the pinned target set.
    pub fn create(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        config: &crate::RenderConfig,
    ) -> RenderResult<Self> {
        // Pinned internal formats must all be attachable (+ sampleable
        // for the HDR ones the post chain reads back).
        for format in targets::format::REQUIRED {
            require_attachable(
                device,
                *format,
                wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
            )?;
        }
        // Output format explicitly configured by the caller.
        require_attachable(
            device,
            config.output_format,
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
        )?;

        let pipelines = Pipelines::build(device, config.output_format);
        let targets = RenderTargets::create(device, config.extent)?;
        let output = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("anim_render.output"),
            size: config.extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: config.output_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });

        let camera_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("anim_render.camera"),
            size: std::mem::size_of::<CameraBlock>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("anim_render.camera.bg"),
            layout: &pipelines.scene.camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buffer.as_entire_binding(),
            }],
        });

        let quad = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("anim_render.quad"),
            contents: bytemuck::cast_slice(QUAD_VERTICES),
            usage: wgpu::BufferUsages::VERTEX,
        });

        // Placeholder instance buffer for registration (real one per-frame).
        let instance_buffer =
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("anim_render.instances.placeholder"),
                contents: bytemuck::bytes_of(&<InstanceData as Zeroable>::zeroed()),
                usage: wgpu::BufferUsages::STORAGE,
            });

        // Memory manager: starts with defaults; caller may inject
        // policy/telemetry via memory mutator methods after creation.
        let mut memory = MemoryManager::new();
        register_renderer_resources(
            &mut memory,
            &targets,
            &output,
            &camera_buffer,
            &instance_buffer,
        )
        .map_err(|e| e.to_render_error())?;

        let params_motion = ParamsUniform::new(
            device,
            &pipelines.post.params_layout,
            "anim_render.params.motion",
        );
        let params_bloom_bright = ParamsUniform::new(
            device,
            &pipelines.post.params_layout,
            "anim_render.params.bloom_bright",
        );
        let params_bloom_v = ParamsUniform::new(
            device,
            &pipelines.post.params_layout,
            "anim_render.params.bloom_v",
        );
        let params_bloom_combine = ParamsUniform::new(
            device,
            &pipelines.post.params_layout,
            "anim_render.params.bloom_combine",
        );
        let params_tone = ParamsUniform::new(
            device,
            &pipelines.post.params_layout,
            "anim_render.params.tone",
        );
        let params_grade = ParamsUniform::new(
            device,
            &pipelines.post.params_layout,
            "anim_render.params.grade",
        );
        let params_output = ParamsUniform::new(
            device,
            &pipelines.output.params_layout,
            "anim_render.params.output",
        );

        let atlas = create_fallback_atlas(device, queue, &pipelines.scene.atlas_layout)?;
        Ok(Self {
            memory,
            targets,
            output,
            output_format: config.output_format,
            generation: 0,
            frame_state: PreviousFrameState::fresh(),
            pipelines,
            camera_buffer,
            camera_bind_group,
            atlas_texture: atlas.0,
            atlas_view: atlas.1,
            atlas_sampler: atlas.2,
            atlas_bind_group: atlas.3,
            atlas: None,
            quad,
            trail_buffers: None,
            mesh_buffers: None,
            params_motion,
            params_bloom_bright,
            params_bloom_v,
            params_bloom_combine,
            params_tone,
            params_grade,
            params_output,
            post_requests: Vec::new(),
        })
    }

    /// Supply the scene's authored post-effect requests (spec §29 /
    /// WP14 data). render_scene reads them EVERY frame through
    /// resolve_render_post_settings: malformed chains and authored
    /// numeric parameters fail typed BEFORE submission, and Export
    /// frames are held to the fixed profile (§15.8). Passing an
    /// empty slice restores the pinned default chain.
    pub fn set_post_requests(
        &mut self,
        requests: &[anim_project::schema::vfx::PostEffectRequest],
    ) {
        self.post_requests = requests.to_vec();
    }

    /// The currently supplied authored requests (diagnostics/tests).
    pub fn post_requests(&self) -> &[anim_project::schema::vfx::PostEffectRequest] {
        &self.post_requests
    }

    pub fn output_format(&self) -> wgpu::TextureFormat {
        self.output_format
    }

    /// Immutable metrics copy for diagnostics / budget report.
    pub fn memory(&self) -> &MemoryManager {
        &self.memory
    }

    /// Mutable access for frame-time telemetry sampling (budget report
    /// consumes this between frames).
    pub fn memory_mut(&mut self) -> &mut MemoryManager {
        &mut self.memory
    }

    /// G5 diagnostic readback of one internal frame target (padded
    /// rows; decode with `readback::unpad_rows` + f16 conversion).
    pub fn readback_internal(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: InternalTarget,
    ) -> RenderResult<Vec<u8>> {
        let texture = match target {
            InternalTarget::SceneHdr => &self.targets.scene_hdr,
            InternalTarget::Normal => &self.targets.normal,
            InternalTarget::Velocity => &self.targets.velocity,
            InternalTarget::Post0 => &self.targets.post_hdr[0],
            InternalTarget::Post1 => &self.targets.post_hdr[1],
        };
        crate::readback::download_texture(
            device,
            queue,
            texture,
            "anim_render.readback.internal",
        )
    }

    pub fn targets_generation(&self) -> u64 {
        self.generation
    }

    pub fn extent(&self) -> wgpu::Extent3d {
        self.targets.extent
    }

    /// Read-only view of the caller-seeded extraction history.
    /// Where an asset sits in the currently uploaded atlas, if anywhere. A miss
    /// is not an error: the item draws the flat-quad path it drew before
    /// artwork existed, and `set_atlas` is what decides coverage.
    fn atlas_uv_for(&self, asset: anim_core::id::AssetId) -> Option<[f32; 4]> {
        self.atlas.as_ref()?.uv_for(asset)
    }

    /// Upload a packed artwork atlas and make it the renderer's current one.
    ///
    /// Rows are padded to the 256-byte `COPY_BYTES_PER_ROW_ALIGNMENT` using the
    /// same helper the readback path uses for the inverse operation, so the
    /// number is not restated here; an unpadded multi-row upload is a validation
    /// error that arrives as a device error rather than a `RenderError`, which is
    /// the failure mode this function exists to avoid.
    ///
    /// NOT YET ACCOUNTED: the atlas bytes are outside the §16 memory manager
    /// (no `register_resource` call), so a project with heavy artwork reports
    /// lower GPU residency than it really holds. Recorded as a residual rather
    /// than asserted as budget-safe.
    pub fn set_atlas(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        atlas: crate::texture::Atlas,
    ) -> RenderResult<()> {
        let limits = device.limits();
        if atlas.width > limits.max_texture_dimension_2d
            || atlas.height > limits.max_texture_dimension_2d
        {
            return Err(RenderError::InvalidGraph(format!(
                "atlas {}x{} exceeds the adapter's max 2D texture dimension {}",
                atlas.width, atlas.height, limits.max_texture_dimension_2d
            )));
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("anim_render.atlas.artwork"),
            size: wgpu::Extent3d {
                width: atlas.width,
                height: atlas.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let row_bytes = (atlas.width as usize) * 4;
        let padded_row = crate::readback::padded_bytes_per_row(4, atlas.width) as usize;
        let mut staging = vec![0u8; padded_row * (atlas.height as usize)];
        for row in 0..(atlas.height as usize) {
            let src = row * row_bytes;
            let dst = row * padded_row;
            staging[dst..dst + row_bytes]
                .copy_from_slice(&atlas.pixels[src..src + row_bytes]);
        }
        queue.write_texture(
            texture.as_image_copy(),
            &staging,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_row as u32),
                rows_per_image: Some(atlas.height),
            },
            wgpu::Extent3d {
                width: atlas.width,
                height: atlas.height,
                depth_or_array_layers: 1,
            },
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        // The sampler is reused: its parameters are a pipeline contract, not
        // per-atlas state, and rebuilding it would let two projects draw the
        // same sprite with different filtering.
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("anim_render.atlas.bg.artwork"),
            layout: &self.pipelines.scene.atlas_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.atlas_sampler),
                },
            ],
        });
        self.atlas = Some(std::sync::Arc::new(atlas));
        self.atlas_texture = texture;
        self.atlas_view = view;
        self.atlas_bind_group = bind_group;
        // Stored by value inside the Arc: the packer's output is moved here
        // rather than copied, because a full RGBA atlas is exactly the kind of
        // buffer a renderer should not duplicate per upload.
        Ok(())
    }

    pub fn previous_frame_state(&self) -> &PreviousFrameState {
        &self.frame_state
    }

    /// Read-only view for readback goldens (§15.11).
    pub fn readback(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
    ) -> RenderResult<Vec<u8>> {
        crate::readback::download_texture(device, queue, texture, "anim_render.readback")
    }

    /// Caller invalidation hook (load, seek, teleport, …) BEFORE
    /// extraction. The renderer keeps its own serials consistent.
    pub fn invalidate_history(&mut self, reason: &HistoryInvalidation) {
        self.frame_state.history.invalidate(reason);
        self.frame_state.invalidate_meshes();
    }

    /// Atomic resize (§15.8/§15.11): zero extents are REJECTED keeping
    /// the last valid set, otherwise ALL targets (incl. output) are
    /// recreated and the generation bumps. An aspect change
    /// additionally invalidates history as `ProjectionChange`.
    pub fn resize(
        &mut self,
        device: &wgpu::Device,
        extent: wgpu::Extent3d,
    ) -> RenderResult<()> {
        targets::validate_extent(extent)?;
        let aspect = f64::from(extent.width) / f64::from(extent.height);
        let aspect_changed =
            (aspect - self.frame_state.viewport_aspect).abs() > f64::EPSILON * 1_000.0;
        self.targets = RenderTargets::create(device, extent)?;
        self.output = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("anim_render.output"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.output_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        self.generation = self.generation.wrapping_add(1);
        if aspect_changed {
            self.frame_state.viewport_aspect = aspect;
            self.frame_state.history.invalidate(&HistoryInvalidation::ProjectionChange);
        }
        self.frame_state.history.invalidate(&HistoryInvalidation::TargetResize);

        // Re-register all GPU resources at the new extent (new textures
        // = new residency; the old records are orphaned and will be
        // evicted naturally by the memory manager's serial gating).
        let instance_buffer =
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("anim_render.instances.placeholder"),
                contents: bytemuck::bytes_of(&<InstanceData as Zeroable>::zeroed()),
                usage: wgpu::BufferUsages::STORAGE,
            });
        register_renderer_resources(
            &mut self.memory,
            &self.targets,
            &self.output,
            &self.camera_buffer,
            &instance_buffer,
        )
        .map_err(|e| e.to_render_error())?;

        Ok(())
    }

    /// Render one fully-prepared frame: draw list already extracted and
    /// sorted (`RenderFrame.items` from `extract_frame`), camera pair
    /// resolved, `cut` decided. Returns the output target + logs.
    pub fn render_scene(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &RenderFrame,
    ) -> RenderResult<RenderedScene> {
        use crate::trail::{GpuTrailBuffers, PackedTrails};
        let trails = PackedTrails::build(frame, device.limits().max_buffer_size)?;
        GpuTrailBuffers::upload(
            &mut self.trail_buffers,
            &trails,
            device,
            queue,
            &mut self.memory,
        )?;
        let meshes =
            crate::skinning::PackedMeshes::build(frame, device.limits().max_buffer_size)?;
        crate::skinning::GpuMeshBuffers::upload(
            &mut self.mesh_buffers,
            &meshes,
            device,
            queue,
            &mut self.memory,
        )?;
        // ---- 1. instance upload (sorted order = slot order) ----
        // Items with artwork get the textured twin; everything else takes the
        // exact path it took before this slice, which is what keeps the pinned
        // G5 goldens byte-identical while artwork exists at all.
        let instances: Vec<InstanceData> = frame
            .items
            .iter()
            .map(|item| match item.asset.and_then(|a| self.atlas_uv_for(a)) {
                Some(uv) => InstanceData::from_item_textured(item, uv),
                None => InstanceData::from_item(item),
            })
            .collect();

        // ---- 2. camera uniform ----
        let camera = CameraBlock {
            current: crate::instance::to_cols(frame.camera.current_view_proj),
            previous: crate::instance::to_cols(frame.camera.previous_view_proj),
        };
        queue.write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&camera));

        // ---- 3. post settings + params ----
        // ADR-0022 item 19: the pass ENABLING (settings) and the
        // Export-vs-Preview quality contract now reach pixels through
        // resolve_render_post_settings, driven by the requests the
        // renderer carries (set via set_post_requests; empty in the
        // pinned-G5 goldens so they stay byte-identical). The NUMERIC
        // post profile stays §15.7-pinned (graph::PINNED_POST_PROFILE)
        // rather than scattered literals; authored per-request numbers
        // are refused typed upstream, not silently dropped.
        let at = anim_core::FramePos::new(frame.tick.0, anim_core::Rational::zero())
            .map_err(|e| RenderError::InvalidGraph(format!("tick position: {e}")))?;
        let settings = crate::passes::post_chain::resolve_render_post_settings(
            frame.quality,
            &self.post_requests,
            at,
        )?;
        let profile = crate::graph::PINNED_POST_PROFILE;
        self.params_motion.write(
            queue,
            PostParamsBytes { p0: profile.motion_steps, p1: 0.0, p2: 0.0, p3: 0.0 },
        );
        self.params_bloom_bright.write(
            queue,
            PostParamsBytes {
                p0: profile.bloom_threshold, // HDR threshold
                p1: profile.bloom_gain,      // gain
                p2: profile.bloom_radius,    // tap radius
                p3: 0.0,
            },
        );
        self.params_bloom_v.write(
            queue,
            PostParamsBytes { p0: 0.0, p1: 0.0, p2: profile.bloom_radius, p3: 0.0 },
        );
        self.params_bloom_combine.write(
            queue,
            PostParamsBytes {
                p0: 0.0,
                p1: 0.0,
                p2: 0.0,
                p3: profile.bloom_strength, // bloom strength
            },
        );
        self.params_tone
            .write(queue, PostParamsBytes { p0: 0.0, p1: 0.0, p2: 0.0, p3: 0.0 });
        self.params_grade
            .write(queue, PostParamsBytes { p0: 0.0, p1: 0.0, p2: 0.0, p3: 0.0 });
        self.params_output.write(
            queue,
            OutputParamsBytes {
                // sRGB-aware target → hardware encodes exactly once.
                transfer_manual: if is_srgb_aware(self.output_format) { 0.0 } else { 1.0 },
                pad_y: 0.0,
                pad_z: 0.0,
                pad_w: 0.0,
            },
        );

        // ---- 4. per-frame bind groups ----
        let instance_buffer = if instances.is_empty() {
            // An EMPTY storage binding still satisfies min_binding_size.
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("anim_render.instances.empty"),
                contents: bytemuck::bytes_of(&<InstanceData as Zeroable>::zeroed()),
                usage: wgpu::BufferUsages::STORAGE,
            })
        } else {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("anim_render.instances"),
                contents: bytemuck::cast_slice(&instances),
                usage: wgpu::BufferUsages::STORAGE,
            })
        };
        let _ = &self.quad; // vertex data is WGSL-const; buffer kept for future paths
        let instance_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("anim_render.instances.bg"),
            layout: &self.pipelines.scene.instances_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: instance_buffer.as_entire_binding(),
            }],
        });

        let views = TargetViews::from_textures(&self.targets, &self.output);

        macro_rules! tex_bg {
            ($label:literal, $layout:expr, $view:expr) => {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some($label),
                    layout: $layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView($view),
                    }],
                })
            };
        }

        let post_binds = PostBinds {
            params_motion: &self.params_motion.bind_group,
            params_bloom_bright: &self.params_bloom_bright.bind_group,
            params_bloom_v: &self.params_bloom_v.bind_group,
            params_bloom_combine: &self.params_bloom_combine.bind_group,
            params_tone: &self.params_tone.bind_group,
            params_grade: &self.params_grade.bind_group,
            motion_g1_scene_g2_velocity: (
                &tex_bg!(
                    "anim_render.bg.motion.a",
                    &self.pipelines.post.tex_layout,
                    &views.scene_hdr
                ),
                &tex_bg!(
                    "anim_render.bg.motion.b",
                    &self.pipelines.post.tex_layout,
                    &views.velocity
                ),
            ),
            bright_g1_scene: &tex_bg!(
                "anim_render.bg.bright.a",
                &self.pipelines.post.tex_layout,
                &views.scene_hdr
            ),
            bloom_v_g1_post1: &tex_bg!(
                "anim_render.bg.bloom_v.a",
                &self.pipelines.post.tex_layout,
                &views.post[1]
            ),
            combine_g1_scene_g2_post0: (
                &tex_bg!(
                    "anim_render.bg.combine.a",
                    &self.pipelines.post.tex_layout,
                    &views.scene_hdr
                ),
                &tex_bg!(
                    "anim_render.bg.combine.b",
                    &self.pipelines.post.tex_layout,
                    &views.post[0]
                ),
            ),
            tone_g1_scene: &tex_bg!(
                "anim_render.bg.tone.scene",
                &self.pipelines.post.tex_layout,
                &views.scene_hdr
            ),
            tone_g1_post1: &tex_bg!(
                "anim_render.bg.tone.post1",
                &self.pipelines.post.tex_layout,
                &views.post[1]
            ),
            grade_g1_post0: &tex_bg!(
                "anim_render.bg.grade.post0",
                &self.pipelines.post.tex_layout,
                &views.post[0]
            ),
        };

        // Output reads post[1] after grade, post[0] when grade is off.
        let post_final_view =
            if settings.grade_enabled { &views.post[1] } else { &views.post[0] };
        let output_binds = output::OutputBinds {
            params: &self.params_output.bind_group,
            g1_read: &tex_bg!(
                "anim_render.bg.output.a",
                &self.pipelines.output.tex_layout,
                post_final_view
            ),
        };

        // ---- 5. encode the pinned MAIN_PASS_SEQUENCE ----
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("anim_render.frame"),
        });

        // §16.7: assign submission serial, mark all frame-used resources.
        let submission_serial = self.memory.begin_submission();
        // All registered renderer resources are used every frame.
        for (id, _) in self.memory.records() {
            self.memory.mark_used(id, submission_serial, frame.tick.0 as u64);
        }

        let mut main_log: Vec<crate::graph::MainPass> = Vec::with_capacity(5);
        let mut post_log: Vec<&'static str> = Vec::with_capacity(5);

        {
            let mut ctx = PassContext {
                device,
                pipeline_info: &self.pipelines,
                camera_bg: &self.camera_bind_group,
                atlas_bg: &self.atlas_bind_group,
                instance_bg: &instance_bg,
                views: &views,
                items: &frame.items,
                instances: &instances,
                trails: self.trail_buffers.as_ref().map(|buffers| (buffers, &trails)),
                meshes: self.mesh_buffers.as_ref().map(|buffers| (buffers, &meshes)),
                pass_log: &mut main_log,
            };
            opaque::run(&mut ctx, &mut encoder)?;
            ordered_2d::run(&mut ctx, &mut encoder)?;
            transparent::run(&mut ctx, &mut encoder)?;
        }

        let textures = PostTextures {
            scene_hdr: &self.targets.scene_hdr,
            post: [&self.targets.post_hdr[0], &self.targets.post_hdr[1]],
        };
        let mut post_run = post::PostRun {
            pipelines: &self.pipelines,
            settings: &settings,
            extent: self.targets.extent,
            textures: &textures,
            binds: post_binds,
            views: &views,
            main_log: &mut main_log,
            post_log: &mut post_log,
        };
        post::run(&mut post_run, &mut encoder)?;
        // post_run's log borrows end when this scope closes; main_log /
        // post_log are consumed by RenderedScene below.

        output::run(
            &self.pipelines.output,
            !is_srgb_aware(self.output_format),
            &output_binds,
            &views,
            &mut encoder,
            &mut main_log,
        );

        // ---- 6. submit + commit history ----
        queue.submit(Some(encoder.finish()));
        // §16.7 fence lifecycle: submission recorded.
        self.memory.on_submitted(submission_serial);

        // Poll for completion to record the fence (wgpu has no native
        // fence callback; block until the last submitted work completes).
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| RenderError::InvalidSnapshot(format!("completion poll: {e}")))?;
        self.memory.on_completed(submission_serial);

        self.frame_state.record_successful_submission(frame, self.generation);

        Ok(RenderedScene {
            texture: self.output.clone(),
            format: self.output_format,
            extent: self.targets.extent,
            generation: self.generation,
            main_pass_log: main_log,
            post_log,
        })
    }

    /// CPU-mirror helper for tests: items → instance bytes.
    #[cfg(test)]
    #[allow(dead_code)] // used by the G5 golden tests when they land (chunk 3)
    pub(crate) fn instances_of(items: &[crate::draw_list::DrawItem]) -> Vec<InstanceData> {
        items.iter().map(InstanceData::from_item).collect()
    }
}

/// sRGB-aware target check (§15.7): the transfer is performed by the
/// target's own format exactly once when it is sRGB.
fn is_srgb_aware(format: wgpu::TextureFormat) -> bool {
    format.is_srgb()
}

/// Compute GPU byte size of a texture (extent × format block size).
fn texture_bytes(extent: wgpu::Extent3d, format: wgpu::TextureFormat) -> u64 {
    let block =
        wgpu::TextureFormat::block_copy_size(&format, Some(wgpu::TextureAspect::All))
            .unwrap_or(4) as u64;
    u64::from(extent.width)
        * u64::from(extent.height)
        * u64::from(extent.depth_or_array_layers)
        * block
}

/// Register all renderer-owned GPU resources with the memory manager.
fn register_renderer_resources(
    memory: &mut MemoryManager,
    targets: &RenderTargets,
    output: &wgpu::Texture,
    camera_buffer: &wgpu::Buffer,
    instance_buffer: &wgpu::Buffer,
) -> Result<(), MemoryError> {
    let extent = targets.extent;
    // scene_hdr (Rgba16Float = 8 bytes/pixel)
    memory.register_resource(crate::memory::resource::ResourceRecord {
        id: crate::memory::resource::ResourceId::PLACEHOLDER,
        label: "scene_hdr".into(),
        bytes: texture_bytes(extent, targets::format::SCENE_HDR),
        source: crate::memory::resource::ContentSource::Regenerable,
        priority: crate::memory::resource::ResourcePriority::CurrentFrame,
        last_used_serial: 0,
        last_used_frame: 0,
        resident: true,
        locked: false,
        reload_state: crate::memory::resource::ReloadState::Resident,
    })?;
    // normal (Rgba16Float)
    memory.register_resource(crate::memory::resource::ResourceRecord {
        id: crate::memory::resource::ResourceId::PLACEHOLDER,
        label: "normal".into(),
        bytes: texture_bytes(extent, targets::format::NORMAL),
        source: crate::memory::resource::ContentSource::Regenerable,
        priority: crate::memory::resource::ResourcePriority::CurrentFrame,
        last_used_serial: 0,
        last_used_frame: 0,
        resident: true,
        locked: false,
        reload_state: crate::memory::resource::ReloadState::Resident,
    })?;
    // velocity (Rgba16Float)
    memory.register_resource(crate::memory::resource::ResourceRecord {
        id: crate::memory::resource::ResourceId::PLACEHOLDER,
        label: "velocity".into(),
        bytes: texture_bytes(extent, targets::format::VELOCITY),
        source: crate::memory::resource::ContentSource::Regenerable,
        priority: crate::memory::resource::ResourcePriority::CurrentFrame,
        last_used_serial: 0,
        last_used_frame: 0,
        resident: true,
        locked: false,
        reload_state: crate::memory::resource::ReloadState::Resident,
    })?;
    // post_hdr[0] (Rgba16Float)
    memory.register_resource(crate::memory::resource::ResourceRecord {
        id: crate::memory::resource::ResourceId::PLACEHOLDER,
        label: "post_hdr[0]".into(),
        bytes: texture_bytes(extent, targets::format::POST_HDR),
        source: crate::memory::resource::ContentSource::Regenerable,
        priority: crate::memory::resource::ResourcePriority::CurrentFrame,
        last_used_serial: 0,
        last_used_frame: 0,
        resident: true,
        locked: false,
        reload_state: crate::memory::resource::ReloadState::Resident,
    })?;
    // post_hdr[1] (Rgba16Float)
    memory.register_resource(crate::memory::resource::ResourceRecord {
        id: crate::memory::resource::ResourceId::PLACEHOLDER,
        label: "post_hdr[1]".into(),
        bytes: texture_bytes(extent, targets::format::POST_HDR),
        source: crate::memory::resource::ContentSource::Regenerable,
        priority: crate::memory::resource::ResourcePriority::CurrentFrame,
        last_used_serial: 0,
        last_used_frame: 0,
        resident: true,
        locked: false,
        reload_state: crate::memory::resource::ReloadState::Resident,
    })?;
    // output (caller's format)
    memory.register_resource(crate::memory::resource::ResourceRecord {
        id: crate::memory::resource::ResourceId::PLACEHOLDER,
        label: "output".into(),
        bytes: texture_bytes(output.size(), output.format()),
        source: crate::memory::resource::ContentSource::Regenerable,
        priority: crate::memory::resource::ResourcePriority::CurrentFrame,
        last_used_serial: 0,
        last_used_frame: 0,
        resident: true,
        locked: false,
        reload_state: crate::memory::resource::ReloadState::Resident,
    })?;
    // depth (Depth32Float = 4 bytes/pixel, no texture binding)
    memory.register_resource(crate::memory::resource::ResourceRecord {
        id: crate::memory::resource::ResourceId::PLACEHOLDER,
        label: "depth".into(),
        bytes: texture_bytes(extent, targets::format::DEPTH),
        source: crate::memory::resource::ContentSource::Regenerable,
        priority: crate::memory::resource::ResourcePriority::CurrentFrame,
        last_used_serial: 0,
        last_used_frame: 0,
        resident: true,
        locked: false,
        reload_state: crate::memory::resource::ReloadState::Resident,
    })?;
    // camera uniform buffer (128 bytes)
    memory.register_resource(crate::memory::resource::ResourceRecord {
        id: crate::memory::resource::ResourceId::PLACEHOLDER,
        label: "camera_uniform".into(),
        bytes: camera_buffer.size(),
        source: crate::memory::resource::ContentSource::Regenerable,
        priority: crate::memory::resource::ResourcePriority::CurrentFrame,
        last_used_serial: 0,
        last_used_frame: 0,
        resident: true,
        locked: false,
        reload_state: crate::memory::resource::ReloadState::Resident,
    })?;
    // instance storage buffer (per-frame allocation; register with
    // placeholder bytes, updated at first render)
    memory.register_resource(crate::memory::resource::ResourceRecord {
        id: crate::memory::resource::ResourceId::PLACEHOLDER,
        label: "instance_storage".into(),
        bytes: instance_buffer.size(),
        source: crate::memory::resource::ContentSource::Regenerable,
        priority: crate::memory::resource::ResourcePriority::CurrentFrame,
        last_used_serial: 0,
        last_used_frame: 0,
        resident: true,
        locked: false,
        reload_state: crate::memory::resource::ReloadState::Resident,
    })?;
    Ok(())
}

/// Adapter preference for any caller that must not "silently assume the first
/// adapter" (spec 9.6): discrete, then integrated, then virtual, then CPU/other.
///
/// This is a helper FOR callers and does not change D-11 — `create_renderer`
/// still receives a caller-provided `Device` + `Queue` and selects nothing. It
/// exists because two callers needed the same rule: the WP00 GPU probe (which
/// already ranked inline) and `anim_export`, whose first version called
/// `request_adapter` with default options and printed "Ensure the discrete GPU is
/// active" to stderr. On this machine that is an Optimus pair, so an export could
/// have drawn on the iGPU while the goldens drew on the RTX 3050 A and nobody
/// would have known from the artifacts which device made which pixels.
#[must_use]
pub fn adapter_rank(device_type: wgpu::DeviceType) -> u8 {
    match device_type {
        wgpu::DeviceType::DiscreteGpu => 0,
        wgpu::DeviceType::IntegratedGpu => 1,
        wgpu::DeviceType::VirtualGpu => 2,
        wgpu::DeviceType::Cpu | wgpu::DeviceType::Other => 3,
    }
}

/// The adapter [`adapter_rank`] prefers, or `None` when nothing enumerated.
/// `min_by_key` returns the FIRST minimum, so ties keep enumeration order and the
/// choice is reproducible across runs.
#[must_use]
pub fn prefer_adapter(adapters: &[wgpu::Adapter]) -> Option<&wgpu::Adapter> {
    adapters.iter().min_by_key(|adapter| adapter_rank(adapter.get_info().device_type))
}
