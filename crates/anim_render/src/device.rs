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
use crate::draw_list::{DrawItem, PreviousFrameState, RenderFrame};
use crate::error::{RenderError, RenderResult};
use crate::instance::{InstanceData, QUAD_VERTICES};
use crate::memory::{MemoryError, MemoryManager};
use crate::passes::opaque;
use crate::passes::ordered_2d;
use crate::passes::output;
use crate::passes::post::{self, PostBinds, PostTextures};
use crate::passes::transparent;
use crate::passes::{PassContext, Pipelines, TargetViews};
use crate::skinning::MeshKey;
use crate::targets::{self, RenderTargets};
use anim_core::Rational;
use bytemuck::{Pod, Zeroable};
use std::collections::{BTreeMap, BTreeSet};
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

/// Uniform for the optional sorted camera-geometry pass.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct CameraGeometryBytes {
    pub previous: [[f32; 4]; 4],
    pub positive_depth: [f32; 4],
    pub history: [f32; 4],
}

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
    use super::{CameraBlock, CameraGeometryBytes, OutputParamsBytes, PostParamsBytes};
    use crate::instance::wgsl_gen::{emit_struct, WgslMember, WgslTy};
    use crate::instance::{alpha_kind, wgsl_corner_table, wgsl_instance_block};

    /// Raw shader files (the mirrored blocks live in these).
    pub const SCENE: &str = include_str!("shaders/scene.wgsl");
    pub const ORDERED_2D: &str = include_str!("shaders/ordered_2d.wgsl");
    pub const TRANSPARENT: &str = include_str!("shaders/transparent.wgsl");
    pub const FACE: &str = include_str!("shaders/face.wgsl");
    pub const POST: &str = include_str!("shaders/post.wgsl");
    pub const OUTPUT: &str = include_str!("shaders/output.wgsl");

    /// Which MAIN-pass shader module to compose.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum MainShader {
        Scene,
        Ordered2D,
        Transparent,
        Face,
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
    pub fn camera_geometry() -> String {
        use std::mem::{offset_of, size_of};
        emit_struct(
            "CameraGeometry",
            "device::CameraGeometryBytes",
            size_of::<CameraGeometryBytes>(),
            &[
                WgslMember {
                    name: "previous",
                    ty: WgslTy::Mat4x4F32,
                    rust_offset: offset_of!(CameraGeometryBytes, previous),
                    doc: None,
                },
                WgslMember {
                    name: "positive_depth",
                    ty: WgslTy::Vec4F32,
                    rust_offset: offset_of!(CameraGeometryBytes, positive_depth),
                    doc: None,
                },
                WgslMember {
                    name: "history",
                    ty: WgslTy::Vec4F32,
                    rust_offset: offset_of!(CameraGeometryBytes, history),
                    doc: None,
                },
            ],
        )
    }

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
                        name: "CameraGeometry",
                        is_struct: true,
                        text: camera_geometry(),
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
            MainShader::Face => (
                "anim_render.shader.face",
                FACE,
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

/// The kind of composite between two camera views. Kept next to the recipe so
/// playback and the renderer share one vocabulary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneTransitionKind {
    /// Uniform crossfade; `progress` is the incoming view's weight.
    CrossFade,
    /// Left-to-right hard edge at `progress`.
    WipeLinear,
    /// Hard circle growing from the centre; radius reaches the corners at 1.
    WipeRadial,
    /// Feathered circle growing from the centre.
    WipeIris,
}

impl SceneTransitionKind {
    /// Shader mode written to `p1` of the scene-blend uniform.
    pub fn shader_mode(self) -> f32 {
        match self {
            Self::CrossFade => 0.0,
            Self::WipeLinear => 1.0,
            Self::WipeRadial => 2.0,
            Self::WipeIris => 3.0,
        }
    }
}

/// One two-shot transition sample in exact project frames.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneTransition {
    pub kind: SceneTransitionKind,
    pub progress: Rational,
}

impl SceneTransition {
    /// Normalised progress as uploaded. Endpoints are pinned by the shader.
    pub fn progress_f32(self) -> f32 {
        self.progress.to_f64().clamp(0.0, 1.0) as f32
    }
}

/// The second camera view of a transition: its own solved world, its own
/// previous-frame history and an optional face replacement.
pub struct SecondShot<'a> {
    pub frame: &'a RenderFrame,
    pub alternate: Option<(Vec<DrawItem>, Rational)>,
    pub transition: SceneTransition,
}

/// One evaluated frame with either its original draws or a second draw list
/// to composite into the common post chain. Both lists share the pose,
/// geometry, camera and timeline sample.
pub struct FrameRenderRecipe<'a> {
    frame: &'a RenderFrame,
    alternate: Option<(Vec<DrawItem>, Rational)>,
    second: Option<SecondShot<'a>>,
}

impl<'a> FrameRenderRecipe<'a> {
    pub fn single(frame: &'a RenderFrame) -> Self {
        Self { frame, alternate: None, second: None }
    }

    /// A face A/B blend inside one camera view.
    pub fn blend(
        frame: &'a RenderFrame,
        replacement: Vec<DrawItem>,
        weight: Rational,
    ) -> RenderResult<Self> {
        validate_weight(weight, "scene blend weight")?;
        Ok(Self {
            frame,
            alternate: (!weight.is_zero()).then_some((replacement, weight)),
            second: None,
        })
    }

    /// Two camera views with a transition. Each view may carry its own face
    /// blend, which the renderer schedules through scratch targets so no pass
    /// reads and writes the same texture.
    #[allow(clippy::too_many_arguments)]
    pub fn two_shot(
        outgoing: &'a RenderFrame,
        outgoing_face: Option<(Vec<DrawItem>, Rational)>,
        incoming: &'a RenderFrame,
        incoming_face: Option<(Vec<DrawItem>, Rational)>,
        transition: SceneTransition,
    ) -> RenderResult<Self> {
        if let Some((_, weight)) = &outgoing_face {
            validate_weight(*weight, "outgoing face blend weight")?;
        }
        if let Some((_, weight)) = &incoming_face {
            validate_weight(*weight, "incoming face blend weight")?;
        }
        validate_weight(transition.progress, "transition progress")?;
        Ok(Self {
            frame: outgoing,
            alternate: outgoing_face.filter(|(_, weight)| !weight.is_zero()),
            second: Some(SecondShot {
                frame: incoming,
                alternate: incoming_face.filter(|(_, weight)| !weight.is_zero()),
                transition,
            }),
        })
    }
}

fn validate_weight(weight: Rational, what: &str) -> RenderResult<()> {
    if weight.num() < 0 || weight.num() > weight.den() {
        return Err(RenderError::InvalidSnapshot(format!("{what} must lie in [0, 1]")));
    }
    Ok(())
}

struct RegisteredCameraGeometry {
    targets: targets::CameraGeometryTargets,
    record: crate::memory::resource::ResourceId,
}

struct SceneBlendTargets {
    views: [wgpu::TextureView; 2],
    record: crate::memory::resource::ResourceId,
}

/// Four HDR scratch colors for a two-shot frame: the composite is built here
/// before the single post chain sees `scene_hdr`.
struct TwoShotTargets {
    colors: [wgpu::Texture; 4],
    views: [wgpu::TextureView; 4],
    record: crate::memory::resource::ResourceId,
}

/// Remember exactly which draws differ between the two branches, so a
/// dominance change invalidates their velocity without disrupting other art.
struct SceneBranchHistory {
    scene: anim_core::SceneId,
    revision: anim_core::Revision,
    alternate: bool,
    divergent: BTreeSet<MeshKey>,
}

fn draw_key(item: &DrawItem) -> MeshKey {
    MeshKey { entity: item.entity, draw_index: item.draw_index }
}

fn divergent_draws(base: &[DrawItem], replacement: &[DrawItem]) -> BTreeSet<MeshKey> {
    let base: BTreeMap<_, _> = base.iter().map(|item| (draw_key(item), item)).collect();
    let replacement: BTreeMap<_, _> =
        replacement.iter().map(|item| (draw_key(item), item)).collect();
    base.keys()
        .chain(replacement.keys())
        .filter(|key| base.get(key) != replacement.get(key))
        .copied()
        .collect()
}

struct GpuAtlasPage {
    _texture: wgpu::Texture,
    _view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
    record: Option<crate::memory::resource::ResourceId>,
}

fn retire_atlas_pages(memory: &mut MemoryManager, pages: Vec<GpuAtlasPage>) {
    for page in pages {
        if let Some(record) = page.record {
            memory.retire_completed_resource(record);
        }
    }
}

/// The WP06 renderer session. Targets and pipelines are owned here;
/// the `Device`/`Queue` are borrowed per call (D-11).
pub struct Renderer {
    /// GPU memory manager (§16 WP07): tracks residency, budgets, serials.
    memory: MemoryManager,
    targets: RenderTargets,
    output: wgpu::Texture,
    target_records: [crate::memory::resource::ResourceId; 7],
    scene_blend_targets: Option<SceneBlendTargets>,
    two_shot_targets: Option<TwoShotTargets>,
    camera_geometry: Option<RegisteredCameraGeometry>,
    branch_history: Option<SceneBranchHistory>,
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
    params_focus: ParamsUniform,
    params_shutter: ParamsUniform,
    params_scene_blend: ParamsUniform,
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

    /// Artwork atlas pages. Page 0 is the transparent fallback until a project
    /// atlas is uploaded; every page shares one sampler and one bind-group layout.
    atlas_sampler: wgpu::Sampler,
    atlas_pages: Vec<GpuAtlasPage>,
    /// CPU locations for the currently uploaded pages; `None` means fallback only.
    atlas: Option<std::sync::Arc<crate::texture::AtlasSet>>,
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
    /// Positive distance from the camera eye for visible artwork.
    CameraDistance,
    /// Camera-aware ordered velocity and validity from the geometry pass.
    CameraVelocity,
    /// Current depth from the selected non-color branch.
    Depth,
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
        let target_records = register_render_targets(&mut memory, &targets, &output)
            .map_err(|error| error.to_render_error())?;
        register_renderer_resource(&mut memory, "camera_uniform", camera_buffer.size())
            .map_err(|error| error.to_render_error())?;
        register_renderer_resource(&mut memory, "instance_storage", instance_buffer.size())
            .map_err(|error| error.to_render_error())?;

        let params_motion = ParamsUniform::new(
            device,
            &pipelines.post.params_layout,
            "anim_render.params.motion",
        );
        let params_focus = ParamsUniform::new(
            device,
            &pipelines.post.params_layout,
            "anim_render.params.focus",
        );
        let params_shutter = ParamsUniform::new(
            device,
            &pipelines.post.params_layout,
            "anim_render.params.shutter",
        );
        let params_scene_blend = ParamsUniform::new(
            device,
            &pipelines.post.params_layout,
            "anim_render.params.scene_blend",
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
            target_records,
            scene_blend_targets: None,
            two_shot_targets: None,
            camera_geometry: None,
            branch_history: None,
            output_format: config.output_format,
            generation: 0,
            frame_state: PreviousFrameState::fresh(),
            pipelines,
            camera_buffer,
            camera_bind_group,
            atlas_sampler: atlas.2,
            atlas_pages: vec![GpuAtlasPage {
                _texture: atlas.0,
                _view: atlas.1,
                bind_group: atlas.3,
                record: None,
            }],
            atlas: None,
            quad,
            trail_buffers: None,
            mesh_buffers: None,
            params_motion,
            params_focus,
            params_shutter,
            params_scene_blend,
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
            InternalTarget::CameraDistance | InternalTarget::CameraVelocity => {
                let geometry = self.camera_geometry.as_ref().ok_or_else(|| {
                    RenderError::InvalidGraph(
                        "camera geometry has not been rendered".into(),
                    )
                })?;
                if target == InternalTarget::CameraDistance {
                    &geometry.targets.distance
                } else {
                    &geometry.targets.velocity
                }
            }
            InternalTarget::Depth => &self.targets.depth,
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
    /// Where an asset sits in the currently uploaded atlas set, if anywhere. A
    /// miss is not an error: the item keeps the flat-quad path.
    fn atlas_location_for(
        &self,
        asset: anim_core::id::AssetId,
    ) -> Option<crate::texture::AtlasLocation> {
        self.atlas.as_ref()?.resolve(asset)
    }

    /// Compatibility wrapper for the legacy single-atlas API.
    pub fn set_atlas(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        atlas: crate::texture::Atlas,
    ) -> RenderResult<()> {
        let locations = atlas
            .entries
            .iter()
            .map(|entry| {
                (entry.asset, crate::texture::AtlasLocation { page: 0, uv: entry.uv })
            })
            .collect();
        self.set_atlas_set(
            device,
            queue,
            crate::texture::AtlasSet { pages: vec![atlas], locations },
        )
    }

    /// Upload every atlas page before replacing the current set. Rows are padded
    /// to the 256-byte copy alignment, and each page is registered with §16
    /// memory accounting while its CPU shadow remains alive in the `AtlasSet`.
    pub fn set_atlas_set(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        atlas: crate::texture::AtlasSet,
    ) -> RenderResult<()> {
        if atlas.pages.is_empty() {
            return self.clear_atlas(device, queue);
        }
        let limits = device.limits();
        for page in &atlas.pages {
            if page.width > limits.max_texture_dimension_2d
                || page.height > limits.max_texture_dimension_2d
            {
                return Err(RenderError::InvalidGraph(format!(
                    "atlas page {}x{} exceeds the adapter's max 2D texture dimension {}",
                    page.width, page.height, limits.max_texture_dimension_2d
                )));
            }
            let expected = (page.width as usize)
                .checked_mul(page.height as usize)
                .and_then(|pixels| pixels.checked_mul(4))
                .ok_or_else(|| {
                    RenderError::InvalidGraph("atlas page size overflow".into())
                })?;
            if page.width == 0 || page.height == 0 || page.pixels.len() != expected {
                return Err(RenderError::InvalidGraph(
                    "atlas page dimensions and pixel length disagree".into(),
                ));
            }
        }
        for (asset, location) in &atlas.locations {
            let valid = atlas
                .pages
                .get(location.page)
                .is_some_and(|page| page.uv_for(*asset) == Some(location.uv));
            if !valid {
                return Err(RenderError::InvalidGraph(format!(
                    "atlas location for {asset} does not match page {}",
                    location.page
                )));
            }
        }
        let entry_count = atlas.pages.iter().map(|page| page.entries.len()).sum::<usize>();
        if atlas.locations.len() != entry_count {
            return Err(RenderError::InvalidGraph(
                "atlas set locations do not cover every page entry".into(),
            ));
        }
        let total = atlas.pages.iter().try_fold(0u64, |total, page| {
            total
                .checked_add(page.byte_size() as u64)
                .ok_or_else(|| RenderError::InvalidGraph("atlas byte size overflow".into()))
        })?;
        let submitted = self.memory.submitted_high();
        if submitted > self.memory.completed_high() {
            device.poll(wgpu::PollType::wait_indefinitely()).map_err(|error| {
                RenderError::InvalidSnapshot(format!("atlas retirement: {error}"))
            })?;
            self.memory.on_completed(submitted);
        }
        let permit = if self.memory.metrics().telemetry_available {
            Some(
                self.memory
                    .preflight_owned_allocation(
                        total,
                        crate::ResourcePriority::CurrentFrame,
                    )
                    .map_err(|error| error.to_render_error())?,
            )
        } else {
            None
        };
        device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let mut pages = Vec::with_capacity(atlas.pages.len());
        for (index, page) in atlas.pages.iter().enumerate() {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(&format!("anim_render.atlas.artwork.{index}")),
                size: wgpu::Extent3d {
                    width: page.width,
                    height: page.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let row_bytes = (page.width as usize) * 4;
            let padded_row = crate::readback::padded_bytes_per_row(4, page.width) as usize;
            let mut staging = vec![0u8; padded_row * (page.height as usize)];
            for row in 0..(page.height as usize) {
                let src = row * row_bytes;
                let dst = row * padded_row;
                staging[dst..dst + row_bytes]
                    .copy_from_slice(&page.pixels[src..src + row_bytes]);
            }
            queue.write_texture(
                texture.as_image_copy(),
                &staging,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_row as u32),
                    rows_per_image: Some(page.height),
                },
                wgpu::Extent3d {
                    width: page.width,
                    height: page.height,
                    depth_or_array_layers: 1,
                },
            );
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(&format!("anim_render.atlas.bg.artwork.{index}")),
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
            pages.push(GpuAtlasPage {
                _texture: texture,
                _view: view,
                bind_group,
                record: None,
            });
        }
        if let Some(error) = pollster::block_on(device.pop_error_scope()) {
            return Err(RenderError::OutOfMemory(error.to_string()));
        }
        let mut records = Vec::with_capacity(pages.len());
        for (index, page) in atlas.pages.iter().enumerate() {
            match self.memory.register_resource(crate::memory::resource::ResourceRecord {
                id: crate::memory::resource::ResourceId::PLACEHOLDER,
                label: format!("artwork_atlas_page_{index}"),
                bytes: page.byte_size() as u64,
                source: crate::ContentSource::CpuShadow,
                priority: crate::ResourcePriority::CurrentFrame,
                last_used_serial: 0,
                last_used_frame: 0,
                resident: true,
                locked: true,
                reload_state: crate::memory::resource::ReloadState::Resident,
            }) {
                Ok(record) => records.push(Some(record)),
                Err(error) => {
                    retire_atlas_pages(&mut self.memory, pages);
                    return Err(error.to_render_error());
                }
            }
        }
        for (gpu, record) in pages.iter_mut().zip(records) {
            gpu.record = record;
        }
        if let Some(permit) = permit {
            permit.commit();
        }
        let old = std::mem::replace(&mut self.atlas_pages, pages);
        self.atlas = Some(std::sync::Arc::new(atlas));
        retire_atlas_pages(&mut self.memory, old);
        Ok(())
    }

    /// Drop the current project atlas and restore the transparent fallback.
    pub fn clear_atlas(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> RenderResult<()> {
        let submitted = self.memory.submitted_high();
        if submitted > self.memory.completed_high() {
            device.poll(wgpu::PollType::wait_indefinitely()).map_err(|error| {
                RenderError::InvalidSnapshot(format!("atlas clear retirement: {error}"))
            })?;
            self.memory.on_completed(submitted);
        }
        let fallback =
            create_fallback_atlas(device, queue, &self.pipelines.scene.atlas_layout)?;
        let old = std::mem::replace(
            &mut self.atlas_pages,
            vec![GpuAtlasPage {
                _texture: fallback.0,
                _view: fallback.1,
                bind_group: fallback.3,
                record: None,
            }],
        );
        self.atlas = None;
        retire_atlas_pages(&mut self.memory, old);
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
        self.branch_history = None;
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
        let targets = RenderTargets::create(device, extent)?;
        let output = device.create_texture(&wgpu::TextureDescriptor {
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
        let submitted = self.memory.submitted_high();
        if submitted > self.memory.completed_high() {
            device.poll(wgpu::PollType::wait_indefinitely()).map_err(|error| {
                RenderError::InvalidSnapshot(format!("resize completion: {error}"))
            })?;
            self.memory.on_completed(submitted);
        }
        let records = register_render_targets(&mut self.memory, &targets, &output)
            .map_err(|error| error.to_render_error())?;
        self.targets = targets;
        self.output = output;
        for id in std::mem::replace(&mut self.target_records, records) {
            self.memory.retire_completed_resource(id);
        }
        if let Some(old) = self.scene_blend_targets.take() {
            self.memory.retire_completed_resource(old.record);
        }
        if let Some(old) = self.two_shot_targets.take() {
            self.memory.retire_completed_resource(old.record);
        }
        if let Some(old) = self.camera_geometry.take() {
            self.memory.retire_completed_resource(old.record);
        }
        self.generation = self.generation.wrapping_add(1);
        if aspect_changed {
            self.frame_state.viewport_aspect = aspect;
            self.frame_state.history.invalidate(&HistoryInvalidation::ProjectionChange);
        }
        self.frame_state.history.target_generation = self.generation;
        self.invalidate_history(&HistoryInvalidation::TargetResize);

        Ok(())
    }

    fn prepare_scene_blend_targets(&mut self, device: &wgpu::Device) -> RenderResult<()> {
        if self.scene_blend_targets.is_some() {
            return Ok(());
        }
        let extent = self.targets.extent;
        let bytes = 2 * texture_bytes(extent, targets::format::SCENE_HDR);
        let permit = self
            .memory
            .preflight_owned_allocation(bytes, crate::ResourcePriority::CurrentFrame)
            .map_err(|error| error.to_render_error())?;
        device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let colors = targets::create_blend_colors(device, extent);
        if let Some(error) = pollster::block_on(device.pop_error_scope()) {
            return Err(RenderError::OutOfMemory(error.to_string()));
        }
        let views = std::array::from_fn(|i| colors[i].create_view(&Default::default()));
        let record = self
            .memory
            .register_resource(crate::memory::resource::ResourceRecord {
                id: crate::memory::resource::ResourceId::PLACEHOLDER,
                label: "scene_blend_hdr".into(),
                bytes,
                source: crate::ContentSource::Regenerable,
                priority: crate::ResourcePriority::CurrentFrame,
                last_used_serial: 0,
                last_used_frame: 0,
                resident: true,
                locked: true,
                reload_state: crate::memory::resource::ReloadState::Resident,
            })
            .map_err(|error| error.to_render_error())?;
        permit.commit();
        self.scene_blend_targets = Some(SceneBlendTargets { views, record });
        Ok(())
    }

    /// Allocate the four HDR colors a two-shot frame needs. Kept separate from
    /// `scene_blend_targets` so the historical two-texture `scene_blend_hdr`
    /// allocation (and the test that pins it) is untouched.
    fn prepare_two_shot_targets(&mut self, device: &wgpu::Device) -> RenderResult<()> {
        if self.two_shot_targets.is_some() {
            return Ok(());
        }
        let extent = self.targets.extent;
        let bytes = 4 * texture_bytes(extent, targets::format::SCENE_HDR);
        let permit = self
            .memory
            .preflight_owned_allocation(bytes, crate::ResourcePriority::CurrentFrame)
            .map_err(|error| error.to_render_error())?;
        device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let colors = targets::create_two_shot_colors(device, extent);
        if let Some(error) = pollster::block_on(device.pop_error_scope()) {
            return Err(RenderError::OutOfMemory(error.to_string()));
        }
        let views = std::array::from_fn(|i| colors[i].create_view(&Default::default()));
        let record = self
            .memory
            .register_resource(crate::memory::resource::ResourceRecord {
                id: crate::memory::resource::ResourceId::PLACEHOLDER,
                label: "two_shot_hdr".into(),
                bytes,
                source: crate::ContentSource::Regenerable,
                priority: crate::ResourcePriority::CurrentFrame,
                last_used_serial: 0,
                last_used_frame: 0,
                resident: true,
                locked: true,
                reload_state: crate::memory::resource::ReloadState::Resident,
            })
            .map_err(|error| error.to_render_error())?;
        permit.commit();
        self.two_shot_targets = Some(TwoShotTargets { colors, views, record });
        Ok(())
    }

    fn prepare_camera_geometry(&mut self, device: &wgpu::Device) -> RenderResult<()> {
        if self.camera_geometry.is_some() {
            return Ok(());
        }
        let extent = self.targets.extent;
        let bytes = texture_bytes(extent, targets::format::CAMERA_DISTANCE)
            + texture_bytes(extent, targets::format::VELOCITY);
        let permit = self
            .memory
            .preflight_owned_allocation(bytes, crate::ResourcePriority::CurrentFrame)
            .map_err(|error| error.to_render_error())?;
        device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let targets = targets::CameraGeometryTargets::create(device, extent);
        if let Some(error) = pollster::block_on(device.pop_error_scope()) {
            return Err(RenderError::OutOfMemory(error.to_string()));
        }
        let record = self
            .memory
            .register_resource(crate::memory::resource::ResourceRecord {
                id: crate::memory::resource::ResourceId::PLACEHOLDER,
                label: "camera_geometry".into(),
                bytes,
                source: crate::ContentSource::Regenerable,
                priority: crate::ResourcePriority::CurrentFrame,
                last_used_serial: 0,
                last_used_frame: 0,
                resident: true,
                locked: true,
                reload_state: crate::memory::resource::ReloadState::Resident,
            })
            .map_err(|error| error.to_render_error())?;
        permit.commit();
        self.camera_geometry = Some(RegisteredCameraGeometry { targets, record });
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
        self.render_recipe(device, queue, &FrameRenderRecipe::single(frame))
    }

    pub fn render_recipe(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        recipe: &FrameRenderRecipe<'_>,
    ) -> RenderResult<RenderedScene> {
        use crate::trail::{GpuTrailBuffers, PackedTrails};
        let frame = recipe.frame;
        let two_shot = recipe.second.is_some();
        let alternate =
            recipe.alternate.as_ref().map(|(items, weight)| (items.as_slice(), *weight));
        let blend = if two_shot {
            None
        } else {
            alternate.filter(|&(_, weight)| weight.num() < weight.den())
        };
        // A two-shot frame commits the DOMINANT view's history (the view drawn
        // last, whose depth/velocity the post chain reads).
        let incoming_dominant = recipe.second.as_ref().is_some_and(|second| {
            let progress = second.transition.progress;
            progress.num() >= progress.den() - progress.num()
        });
        let alternate_owns_history = if two_shot {
            false
        } else {
            alternate.is_some_and(|(_, weight)| weight.num() > weight.den() / 2)
        };
        let base = frame.items.as_slice();
        let dominant = if alternate_owns_history {
            alternate.expect("alternate is dominant").0
        } else {
            base
        };
        let next_history = if two_shot {
            let second = recipe.second.as_ref().expect("two shot");
            let dominant_frame = if incoming_dominant { second.frame } else { frame };
            SceneBranchHistory {
                scene: dominant_frame.scene_id,
                revision: dominant_frame.revision,
                alternate: false,
                divergent: BTreeSet::new(),
            }
        } else {
            SceneBranchHistory {
                scene: frame.scene_id,
                revision: frame.revision,
                alternate: alternate_owns_history,
                divergent: alternate
                    .map_or_else(BTreeSet::new, |(items, _)| divergent_draws(base, items)),
            }
        };
        let invalid_velocity = self
            .branch_history
            .as_ref()
            .filter(|previous| {
                self.frame_state.history.valid
                    && !(frame.cut || frame.topology_changed)
                    && previous.scene == frame.scene_id
                    && previous.revision == frame.revision
                    && previous.alternate != alternate_owns_history
            })
            .map(|previous| {
                previous
                    .divergent
                    .union(&next_history.divergent)
                    .copied()
                    .collect::<BTreeSet<_>>()
            });

        let settings = crate::passes::post_chain::resolve_render_post_settings(
            frame.quality,
            &self.post_requests,
            frame.position,
        )?;
        let history_valid = !(frame.cut || frame.topology_changed)
            && self.frame_state.history.valid
            && self.branch_history.as_ref().is_some_and(|branch| {
                branch.scene == frame.scene_id && branch.revision == frame.revision
            });
        let mut camera_plan = crate::passes::post_chain::resolve_camera_post(
            settings,
            frame.quality,
            if two_shot { None } else { frame.camera_post },
            history_valid && !two_shot,
        )?;
        if two_shot {
            // Each view has already run its own motion passes before the HDR blend.
            camera_plan.use_pinned_motion = false;
        }
        if camera_plan.geometry_needed() {
            self.prepare_camera_geometry(device)?;
        }
        if blend.is_some() {
            self.prepare_scene_blend_targets(device)?;
        }
        if two_shot {
            self.prepare_two_shot_targets(device)?;
        }
        let trails = PackedTrails::build(frame, device.limits().max_buffer_size)?;
        GpuTrailBuffers::upload(
            &mut self.trail_buffers,
            &trails,
            device,
            queue,
            &mut self.memory,
        )?;
        let geometry_items = if blend.is_some() { base } else { dominant };
        let meshes = crate::skinning::PackedMeshes::build_for_items(
            frame,
            geometry_items,
            device.limits().max_buffer_size,
        )?;
        crate::skinning::GpuMeshBuffers::prepare(
            &mut self.mesh_buffers,
            &meshes,
            device,
            &mut self.memory,
        )?;
        // ---- 2. camera uniform ----
        let camera = CameraBlock {
            current: crate::instance::to_cols(frame.camera.current_view_proj),
            previous: crate::instance::to_cols(frame.camera.previous_view_proj),
        };
        queue.write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&camera));

        self.write_camera_post_params(queue, &camera_plan);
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
        let _ = &self.quad; // vertex data is WGSL-const; buffer kept for future paths

        // ---- 3.5 two-shot views ----
        // Each view is its own submission, so the single camera uniform and the
        // shared mesh/trail buffers are fully consumed before the next view
        // rewrites them. Both results land in the two-shot colors; the pass
        // below composites them into scene_hdr.
        if two_shot {
            self.draw_two_shot_views(device, queue, recipe, settings)?;
        }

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

        let camera_geometry = camera_plan
            .geometry_needed()
            .then(|| self.camera_geometry_binds(device, frame, history_valid));
        let focus_depth_bg = camera_plan.focus.map(|_| {
            tex_bg!(
                "anim_render.bg.focus.depth",
                &self.pipelines.post.camera_distance_layout,
                &camera_geometry.as_ref().expect("focus geometry").0
            )
        });
        let shutter_velocity_bg = camera_plan.shutter_fraction.map(|_| {
            tex_bg!(
                "anim_render.bg.shutter.velocity",
                &self.pipelines.post.tex_layout,
                &camera_geometry.as_ref().expect("shutter geometry").1
            )
        });
        let post_binds = PostBinds {
            optics: post::OpticalBinds {
                focus: focus_depth_bg
                    .as_ref()
                    .map(|bg| (&self.params_focus.bind_group, bg)),
                shutter: shutter_velocity_bg
                    .as_ref()
                    .map(|bg| (&self.params_shutter.bind_group, bg)),
                use_pinned_motion: camera_plan.use_pinned_motion,
            },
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

        let mut main_log: Vec<crate::graph::MainPass> = Vec::with_capacity(5);
        let mut post_log: Vec<&'static str> = Vec::with_capacity(5);

        let draw_scene = |items: &[DrawItem],
                          color: &wgpu::TextureView,
                          owns_geometry: bool,
                          encoder: &mut wgpu::CommandEncoder,
                          log: &mut Vec<crate::graph::MainPass>|
         -> RenderResult<()> {
            // Each branch uses its own sorted instance order and shares the
            // immutable geometry buffers by draw identity.
            let mut instance_pages = Vec::with_capacity(items.len());
            let instances: Vec<_> = items
                .iter()
                .map(|item| {
                    let mut instance =
                        match item.asset.and_then(|asset| self.atlas_location_for(asset)) {
                            Some(location) => {
                                instance_pages.push(location.page);
                                InstanceData::from_item_textured(item, location.uv)
                            }
                            None => {
                                instance_pages.push(0);
                                InstanceData::from_item(item)
                            }
                        };
                    if invalid_velocity
                        .as_ref()
                        .is_some_and(|keys| keys.contains(&draw_key(item)))
                    {
                        instance.flags[2] = 0.0;
                    }
                    instance
                })
                .collect();
            let empty = <InstanceData as Zeroable>::zeroed();
            let bytes = if instances.is_empty() {
                bytemuck::bytes_of(&empty)
            } else {
                bytemuck::cast_slice(&instances)
            };
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("anim_render.instances"),
                contents: bytes,
                usage: wgpu::BufferUsages::STORAGE,
            });
            let instance_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("anim_render.instances.bg"),
                layout: &self.pipelines.scene.instances_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                }],
            });
            let atlas_bind_groups: Vec<_> =
                self.atlas_pages.iter().map(|page| &page.bind_group).collect();
            let mut ctx = PassContext {
                device,
                pipeline_info: &self.pipelines,
                camera_bg: &self.camera_bind_group,
                atlas_bind_groups: &atlas_bind_groups,
                instance_bg: &instance_bg,
                views: views.scene(color),
                items,
                instances: &instances,
                instance_pages: &instance_pages,
                trails: self.trail_buffers.as_ref().map(|buffers| (buffers, &trails)),
                meshes: self.mesh_buffers.as_ref().map(|buffers| (buffers, &meshes)),
                pass_log: log,
            };
            opaque::run(&mut ctx, encoder)?;
            ordered_2d::run(&mut ctx, encoder)?;
            transparent::run(&mut ctx, encoder)?;
            if owns_geometry {
                if let Some((distance, velocity, bg)) = camera_geometry.as_ref() {
                    ordered_2d::run_camera_geometry(
                        &mut ctx, encoder, distance, velocity, bg,
                    )?;
                }
            }
            Ok(())
        };

        if two_shot {
            let transition = recipe.second.as_ref().expect("two shot").transition;
            let colors = &self.two_shot_targets.as_ref().expect("two shot targets").views;
            self.params_scene_blend.write(
                queue,
                PostParamsBytes {
                    p0: transition.progress_f32(),
                    p1: transition.kind.shader_mode(),
                    p2: transition.progress_f32(),
                    p3: 0.0,
                },
            );
            let layout = &self.pipelines.post.tex_layout;
            let outgoing_bg =
                tex_bg!("anim_render.bg.two_shot.outgoing", layout, &colors[2]);
            let incoming_bg =
                tex_bg!("anim_render.bg.two_shot.incoming", layout, &colors[3]);
            post::fs_pass(
                &mut encoder,
                "anim_render.pass.two_shot",
                &self.pipelines.scene_blend,
                &self.params_scene_blend.bind_group,
                &outgoing_bg,
                Some(&incoming_bg),
                &views.scene_hdr,
            );
            main_log.push(crate::graph::MainPass::SceneBlend);
        } else if let Some((replacement, weight)) = blend {
            let [base_color, replacement_color] =
                &self.scene_blend_targets.as_ref().expect("blend targets prepared").views;
            // Shared depth/normal/velocity are cleared on each branch.
            // Drawing the dominant branch last leaves its current values.
            let base_pass = (base, base_color);
            let replacement_pass = (replacement, replacement_color);
            let order = if alternate_owns_history {
                [base_pass, replacement_pass]
            } else {
                [replacement_pass, base_pass]
            };
            for (index, (items, color)) in order.into_iter().enumerate() {
                draw_scene(items, color, index == 1, &mut encoder, &mut main_log)?;
            }
            self.params_scene_blend.write(
                queue,
                PostParamsBytes { p0: weight.to_f64() as f32, p1: 0.0, p2: 0.0, p3: 0.0 },
            );
            let layout = &self.pipelines.post.tex_layout;
            let base_bg = tex_bg!("anim_render.bg.blend.base", layout, base_color);
            let replacement_bg =
                tex_bg!("anim_render.bg.blend.replacement", layout, replacement_color);
            post::fs_pass(
                &mut encoder,
                "anim_render.pass.scene_blend",
                &self.pipelines.scene_blend,
                &self.params_scene_blend.bind_group,
                &base_bg,
                Some(&replacement_bg),
                &views.scene_hdr,
            );
            main_log.push(crate::graph::MainPass::SceneBlend);
        } else {
            draw_scene(dominant, &views.scene_hdr, true, &mut encoder, &mut main_log)?;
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
        if !two_shot {
            if let Some(buffers) = &mut self.mesh_buffers {
                buffers.write(&meshes, queue);
            }
        }
        let submission_serial = self.memory.begin_submission();
        for (id, record) in self.memory.records() {
            if record.resident {
                self.memory.mark_used(id, submission_serial, frame.tick.0 as u64);
            }
        }
        queue.submit(Some(encoder.finish()));
        // §16.7 fence lifecycle: submission recorded.
        self.memory.on_submitted(submission_serial);

        // Poll for completion to record the fence (wgpu has no native
        // fence callback; block until the last submitted work completes).
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| RenderError::InvalidSnapshot(format!("completion poll: {e}")))?;
        self.memory.on_completed(submission_serial);

        if two_shot {
            let second = recipe.second.as_ref().expect("two shot");
            let dominant_frame = if incoming_dominant { second.frame } else { frame };
            self.frame_state.record_successful_submission(dominant_frame, self.generation);
        } else if alternate_owns_history {
            self.frame_state.record_rendered_items(frame, dominant, self.generation);
        } else {
            self.frame_state.record_successful_submission(frame, self.generation);
        }
        self.branch_history = Some(next_history);

        Ok(RenderedScene {
            texture: self.output.clone(),
            format: self.output_format,
            extent: self.targets.extent,
            generation: self.generation,
            main_pass_log: main_log,
            post_log,
        })
    }

    /// Draw both views of a transition into the two-shot colors.
    ///
    /// Each view finishes its geometry and optical effects before the next
    /// view can reuse those targets and uniforms.
    fn draw_two_shot_views(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        recipe: &FrameRenderRecipe<'_>,
        settings: crate::graph::PostSettings,
    ) -> RenderResult<()> {
        let second = recipe.second.as_ref().expect("two shot");
        let progress = second.transition.progress;
        let incoming_dominant = progress.num() >= progress.den() - progress.num();
        let outgoing = (recipe.frame, recipe.alternate.as_ref(), 2usize);
        let incoming = (second.frame, second.alternate.as_ref(), 3usize);
        let order =
            if incoming_dominant { [outgoing, incoming] } else { [incoming, outgoing] };
        // `TextureView` is a cheap handle; cloning the four out of `self` is what
        // lets `draw_one_view` take `&mut self`.
        let colors =
            self.two_shot_targets.as_ref().expect("two shot targets").views.clone();
        for (frame, alternate, result) in order {
            let plan = crate::passes::post_chain::resolve_camera_post(
                settings,
                frame.quality,
                frame.camera_post,
                !(frame.cut || frame.topology_changed),
            )?;
            if plan.geometry_needed() {
                self.prepare_camera_geometry(device)?;
            }
            self.draw_one_view(device, queue, frame, alternate, &colors, result, &plan)?;
            self.apply_view_optics(device, queue, frame, result, &plan)?;
        }
        Ok(())
    }

    /// One view of a transition, including its own face A/B blend.
    #[allow(clippy::too_many_arguments)]
    fn draw_one_view(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &RenderFrame,
        alternate: Option<&(Vec<DrawItem>, Rational)>,
        colors: &[wgpu::TextureView; 4],
        result: usize,
        plan: &crate::passes::post_chain::CameraPostPlan,
    ) -> RenderResult<()> {
        let geometry = plan.geometry_needed().then(|| {
            self.camera_geometry_binds(
                device,
                frame,
                !(frame.cut || frame.topology_changed),
            )
        });
        let base = frame.items.as_slice();
        let (items, blend) = match alternate {
            Some((replacement, weight))
                if !weight.is_zero() && weight.num() < weight.den() =>
            {
                (replacement.as_slice(), Some(*weight))
            }
            // A full-weight replacement owns the view: draw only it.
            Some((replacement, weight)) if !weight.is_zero() => {
                (replacement.as_slice(), None)
            }
            _ => (base, None),
        };
        let Some(weight) = blend else {
            return self.render_view_into(
                device,
                queue,
                frame,
                items,
                &colors[result],
                geometry.as_ref(),
            );
        };
        // Base and replacement go to the scratch pair; the blend pass writes
        // the view's result target, so no pass aliases its own input.
        let replacement_dominates = weight.num() > weight.den() / 2;
        let passes = if replacement_dominates {
            [(base, &colors[0]), (items, &colors[1])]
        } else {
            [(items, &colors[1]), (base, &colors[0])]
        };
        for (index, (items, color)) in passes.into_iter().enumerate() {
            self.render_view_into(
                device,
                queue,
                frame,
                items,
                color,
                if index == 1 { geometry.as_ref() } else { None },
            )?;
        }
        self.params_scene_blend.write(
            queue,
            PostParamsBytes { p0: weight.to_f64() as f32, p1: 0.0, p2: 0.0, p3: 0.0 },
        );
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("anim_render.two_shot.face"),
        });
        {
            let layout = &self.pipelines.post.tex_layout;
            let base_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("anim_render.bg.two_shot.face.base"),
                layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&colors[0]),
                }],
            });
            let replacement_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("anim_render.bg.two_shot.face.replacement"),
                layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&colors[1]),
                }],
            });
            post::fs_pass(
                &mut encoder,
                "anim_render.pass.two_shot.face",
                &self.pipelines.scene_blend,
                &self.params_scene_blend.bind_group,
                &base_bg,
                Some(&replacement_bg),
                &colors[result],
            );
        }
        self.submit_and_wait(device, queue, encoder, frame.tick.0 as u64)
    }

    /// Draw one draw list with its frame's camera into `color`, then submit and
    /// wait. Used only by the two-shot path, where every pass must observe its
    /// own uniform/buffer contents before the next pass rewrites them.
    #[allow(clippy::too_many_arguments)]
    fn render_view_into(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &RenderFrame,
        items: &[DrawItem],
        color: &wgpu::TextureView,
        geometry: Option<&(wgpu::TextureView, wgpu::TextureView, wgpu::BindGroup)>,
    ) -> RenderResult<()> {
        use crate::trail::{GpuTrailBuffers, PackedTrails};
        let trails = PackedTrails::build(frame, device.limits().max_buffer_size)?;
        GpuTrailBuffers::upload(
            &mut self.trail_buffers,
            &trails,
            device,
            queue,
            &mut self.memory,
        )?;
        let meshes = crate::skinning::PackedMeshes::build_for_items(
            frame,
            items,
            device.limits().max_buffer_size,
        )?;
        crate::skinning::GpuMeshBuffers::prepare(
            &mut self.mesh_buffers,
            &meshes,
            device,
            &mut self.memory,
        )?;
        let camera = CameraBlock {
            current: crate::instance::to_cols(frame.camera.current_view_proj),
            previous: crate::instance::to_cols(frame.camera.previous_view_proj),
        };
        queue.write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&camera));
        let views = TargetViews::from_textures(&self.targets, &self.output);
        let mut instance_pages = Vec::with_capacity(items.len());
        let instances: Vec<InstanceData> = items
            .iter()
            .map(|item| match item.asset.and_then(|asset| self.atlas_location_for(asset)) {
                Some(location) => {
                    instance_pages.push(location.page);
                    InstanceData::from_item_textured(item, location.uv)
                }
                None => {
                    instance_pages.push(0);
                    InstanceData::from_item(item)
                }
            })
            .collect();
        let empty = <InstanceData as Zeroable>::zeroed();
        let bytes = if instances.is_empty() {
            bytemuck::bytes_of(&empty)
        } else {
            bytemuck::cast_slice(&instances)
        };
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("anim_render.two_shot.instances"),
            contents: bytes,
            usage: wgpu::BufferUsages::STORAGE,
        });
        let instance_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("anim_render.two_shot.instances.bg"),
            layout: &self.pipelines.scene.instances_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("anim_render.two_shot.view"),
        });
        {
            let mut log: Vec<crate::graph::MainPass> = Vec::new();
            let atlas_bind_groups: Vec<_> =
                self.atlas_pages.iter().map(|page| &page.bind_group).collect();
            let mut ctx = PassContext {
                device,
                pipeline_info: &self.pipelines,
                camera_bg: &self.camera_bind_group,
                atlas_bind_groups: &atlas_bind_groups,
                instance_bg: &instance_bg,
                views: views.scene(color),
                items,
                instances: &instances,
                instance_pages: &instance_pages,
                trails: self.trail_buffers.as_ref().map(|buffers| (buffers, &trails)),
                meshes: self.mesh_buffers.as_ref().map(|buffers| (buffers, &meshes)),
                pass_log: &mut log,
            };
            crate::passes::opaque::run(&mut ctx, &mut encoder)?;
            crate::passes::ordered_2d::run(&mut ctx, &mut encoder)?;
            crate::passes::transparent::run(&mut ctx, &mut encoder)?;
            if let Some((distance, velocity, uniforms)) = geometry {
                crate::passes::ordered_2d::run_camera_geometry(
                    &mut ctx,
                    &mut encoder,
                    distance,
                    velocity,
                    uniforms,
                )?;
            }
        }
        if let Some(buffers) = &mut self.mesh_buffers {
            buffers.write(&meshes, queue);
        }
        self.submit_and_wait(device, queue, encoder, frame.tick.0 as u64)
    }

    fn write_camera_post_params(
        &self,
        queue: &wgpu::Queue,
        camera_plan: &crate::passes::post_chain::CameraPostPlan,
    ) {
        if let Some((gain, distance)) = camera_plan.focus {
            self.params_focus.write(
                queue,
                PostParamsBytes {
                    p0: gain,
                    p1: distance,
                    p2: crate::graph::CAMERA_DOF_RADIUS_CAP,
                    p3: crate::graph::CAMERA_DOF_MIN_DEPTH_TOLERANCE,
                },
            );
        }
        if let Some(fraction) = camera_plan.shutter_fraction {
            self.params_shutter.write(
                queue,
                PostParamsBytes {
                    p0: crate::graph::CAMERA_SHUTTER_STEPS,
                    p1: fraction,
                    p2: 0.0,
                    p3: 0.0,
                },
            );
        }
    }

    fn camera_geometry_binds(
        &self,
        device: &wgpu::Device,
        frame: &RenderFrame,
        history_valid: bool,
    ) -> (wgpu::TextureView, wgpu::TextureView, wgpu::BindGroup) {
        let targets =
            &self.camera_geometry.as_ref().expect("camera geometry prepared").targets;
        let sample = frame.camera_post.expect("typed optics selected");
        let geometry = CameraGeometryBytes {
            previous: frame.camera.previous_view_proj.to_cols_array_2d(),
            positive_depth: sample.positive_depth_row.to_array(),
            history: [
                if history_valid && sample.optics.motion_history_valid { 1.0 } else { 0.0 },
                0.0,
                0.0,
                0.0,
            ],
        };
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("anim_render.camera_geometry.uniform"),
            contents: bytemuck::bytes_of(&geometry),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("anim_render.camera_geometry.bg"),
            layout: &self.pipelines.camera_geometry.uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        (
            targets.distance.create_view(&Default::default()),
            targets.velocity.create_view(&Default::default()),
            bind_group,
        )
    }

    fn apply_view_optics(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &RenderFrame,
        result: usize,
        plan: &crate::passes::post_chain::CameraPostPlan,
    ) -> RenderResult<()> {
        if !plan.geometry_needed() && !plan.use_pinned_motion {
            return Ok(());
        }
        self.write_camera_post_params(queue, plan);
        let targets = self.two_shot_targets.as_ref().expect("two shot targets");
        let post = &self.pipelines.post;
        let views = TargetViews::from_textures(&self.targets, &self.output);
        let bind_texture = |layout, view: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("anim_render.bg.two_shot.optics"),
                layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                }],
            })
        };
        let source = bind_texture(&post.tex_layout, &targets.views[result]);
        let camera = self.camera_geometry.as_ref();
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("anim_render.two_shot.optics"),
        });
        let mut apply = |label, pipeline, params, layout, geometry: &wgpu::TextureView| {
            let auxiliary = bind_texture(layout, geometry);
            post::fs_pass(
                &mut encoder,
                label,
                pipeline,
                params,
                &source,
                Some(&auxiliary),
                &views.post[0],
            );
            encoder.copy_texture_to_texture(
                self.targets.post_hdr[0].as_image_copy(),
                targets.colors[result].as_image_copy(),
                self.targets.extent,
            );
        };
        if plan.focus.is_some() {
            let geometry = &camera.expect("focus geometry").targets;
            let distance = geometry.distance.create_view(&Default::default());
            apply(
                "anim_render.pass.two_shot.focus",
                &post.camera_focus,
                &self.params_focus.bind_group,
                &post.camera_distance_layout,
                &distance,
            );
        }
        if plan.shutter_fraction.is_some() {
            let geometry = &camera.expect("shutter geometry").targets;
            let velocity = geometry.velocity.create_view(&Default::default());
            apply(
                "anim_render.pass.two_shot.shutter",
                &post.camera_shutter,
                &self.params_shutter.bind_group,
                &post.tex_layout,
                &velocity,
            );
        } else if plan.use_pinned_motion {
            apply(
                "anim_render.pass.two_shot.motion",
                &post.motion_blur,
                &self.params_motion.bind_group,
                &post.tex_layout,
                &views.velocity,
            );
        }
        self.submit_and_wait(device, queue, encoder, frame.tick.0 as u64)
    }

    fn submit_and_wait(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: wgpu::CommandEncoder,
        frame: u64,
    ) -> RenderResult<()> {
        let submission_serial = self.memory.begin_submission();
        for (id, record) in self.memory.records() {
            if record.resident {
                self.memory.mark_used(id, submission_serial, frame);
            }
        }
        queue.submit(Some(encoder.finish()));
        self.memory.on_submitted(submission_serial);
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| RenderError::InvalidSnapshot(format!("completion poll: {e}")))?;
        self.memory.on_completed(submission_serial);
        Ok(())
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

/// Register the size-dependent textures as one generation of targets.
fn register_render_targets(
    memory: &mut MemoryManager,
    targets: &RenderTargets,
    output: &wgpu::Texture,
) -> Result<[crate::memory::resource::ResourceId; 7], MemoryError> {
    let extent = targets.extent;
    let entries = [
        ("scene_hdr", targets::format::SCENE_HDR),
        ("normal", targets::format::NORMAL),
        ("velocity", targets::format::VELOCITY),
        ("post_hdr[0]", targets::format::POST_HDR),
        ("post_hdr[1]", targets::format::POST_HDR),
        ("output", output.format()),
        ("depth", targets::format::DEPTH),
    ];
    let mut records = [crate::memory::resource::ResourceId::PLACEHOLDER; 7];
    for (record, (label, format)) in records.iter_mut().zip(entries) {
        *record = register_renderer_resource(memory, label, texture_bytes(extent, format))?;
    }
    Ok(records)
}

fn register_renderer_resource(
    memory: &mut MemoryManager,
    label: &str,
    bytes: u64,
) -> Result<crate::memory::resource::ResourceId, MemoryError> {
    memory.register_resource(crate::memory::resource::ResourceRecord {
        id: crate::memory::resource::ResourceId::PLACEHOLDER,
        label: label.into(),
        bytes,
        source: crate::memory::resource::ContentSource::Regenerable,
        priority: crate::memory::resource::ResourcePriority::CurrentFrame,
        last_used_serial: 0,
        last_used_frame: 0,
        resident: true,
        locked: false,
        reload_state: crate::memory::resource::ReloadState::Resident,
    })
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
