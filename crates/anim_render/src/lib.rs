//! anim_render — device, graph, passes, GPU resources, memory policy and
//! readback (spec §15, WP06: Forward Render Graph, Color, Alpha, Velocity).
//!
//! WP06 progress (spec §15.5 sequence):
//! - DONE: typed errors, alpha modes/conversion/blend descriptors,
//!   camera matrices + history model, draw extraction + stable total
//!   ordering, target set declarations, pass graph declarations — pure
//!   and unit-tested.
//! - DONE (GPU half): WGSL shaders, pipelines, passes (opaque MRT /
//!   ordered 2D / transparent / post chain / output transfer),
//!   readback, device + render_scene orchestration.
//! - NEXT: tests/golden.rs (G5 gate), ADR-0010, STATUS update.
//!
//! Dependency direction (§15.4): anim_core, anim_assets, anim_scene,
//! anim_sim IN; anim_export/anim_editor consume this crate and are
//! NEVER dependencies of it.

#![deny(clippy::all)]
#![allow(clippy::multiple_crate_versions)] // wgpu/egui ecosystem transitive dup minors; revisit WP11

pub mod alpha;
pub mod camera;
pub mod device;
pub mod draw_bones;
pub mod draw_list;
pub mod error;
pub mod face_draw;
pub mod gpu_arena;
pub mod graph;
pub mod instance;
pub mod memory;
pub(crate) mod passes;
pub mod readback;
pub mod skinning;
pub mod targets;
pub mod texture;
pub mod trail;

pub use alpha::AlphaMode;
pub use camera::{
    CameraForward, CameraMatrices, CameraPostSample, HistoryInvalidation, HistoryState,
};
pub use device::{
    FrameRenderRecipe, InternalTarget, RenderedScene, Renderer, SceneTransition,
    SceneTransitionKind, SecondShot,
};
pub use draw_list::{
    extract_frame, sort_items_total, DrawItem, PreviousFrameState, RenderFrame,
};
pub use error::{RenderError, RenderResult};
pub use gpu_arena::{
    pack_packets, ArenaError, ArenaRange, PackedPacket, VfxArena, VfxBucket,
    VERTEX_STRIDE_BYTES,
};
pub use graph::{post_chain, MainPass, PostPass, PostSettings};
pub use instance::InstanceData;
pub use texture::{
    load_project_atlas_set, pack_atlas, pack_atlas_pages, Atlas, AtlasEntry, AtlasError,
    AtlasLocation, AtlasRect, AtlasSet, RgbaImage, ATLAS_MAX_HEIGHT, ATLAS_MAX_WIDTH,
    ATLAS_PADDING_TEXELS,
};
// WP14 VFX pass plans (CPU-side; the GPU half uploads the packed arena).
pub use memory::{
    eviction::{compute_targets, BudgetSnapshot, EvictionPlan, Targets},
    fences::FenceTracker,
    identity::{AdapterIdentity, IdentityHints, IdentityState},
    metrics::{MetricCounters, MetricsSnapshot},
    resource::{ContentSource, MemoryPolicy, ResourceId, ResourcePriority, ResourceRecord},
    streaming::ReloadBatch,
    MemoryError, MemoryManager, SyntheticBudget,
};
pub use passes::particles::{
    pack_particles, particle_bucket, particle_buckets, SHADER_PARTICLE_BILLBOARD,
};
pub use passes::post_chain::{
    resolve_render_post_settings, resolve_vfx_post_chain, settings_from_requests,
    VfxPostChainPlan,
};
pub use passes::secondary::{
    chain_vertices, pack_ribbons, ribbon_bucket, ribbon_buckets, ribbon_vertices,
    SHADER_CHAIN_RIBBON,
};
pub use passes::stylized::{
    pack_stylized, stylized_bucket, stylized_buckets, stylized_vertices, StylizedEffect,
    SHADER_SHOCKWAVE_WGSL, SHADER_SPEED_LINES_WGSL, SHADER_SWORD_TRAIL,
};

/// Explicit render quality (§15.8). Export receives a FIXED resolved
/// profile — quality is never silently lowered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderQuality {
    Preview,
    PreviewWithEffects(anim_core::camera_optics::CameraPostQuality),
    Export,
}

impl RenderQuality {
    pub fn camera_post_quality(self) -> anim_core::camera_optics::CameraPostQuality {
        match self {
            Self::PreviewWithEffects(effects) => effects,
            Self::Preview | Self::Export => {
                anim_core::camera_optics::CameraPostQuality::Full
            }
        }
    }
}

/// Configuration handed to `create_renderer` (§15.9; consumed by the
/// GPU half). Output format is the CALLER'S decision (anim_app owns
/// surface config; anim_export owns export encoding — §15.10).
#[derive(Debug, Clone)]
pub struct RenderConfig {
    pub extent: wgpu::Extent3d,
    pub quality: RenderQuality,
    /// Explicit export or surface-compatible output format (§15.6).
    pub output_format: wgpu::TextureFormat,
}

/// Compiled frame plan the GPU half executes (declared in §15.5's
/// "concrete pass sequence"; construction is pure, validated here).
#[derive(Debug, Clone, PartialEq)]
pub struct FramePlan {
    pub mains: Vec<MainPass>,
    pub post: Vec<PostPass>,
}

/// Build and validate the pinned frame plan for a frame.
pub fn plan_frame(post_settings: &PostSettings) -> RenderResult<FramePlan> {
    Ok(FramePlan {
        mains: graph::MAIN_PASS_SEQUENCE.to_vec(),
        post: post_chain(post_settings)?,
    })
}

/// Assemble the full VFX arena for a frame (spec §29 `bake_vfx`).
///
/// Concatenates the particle, ribbon and stylized buckets and packs them
/// into the deterministic arena. Duplicate `(bucket, sort_key)` pairs
/// across sources are a caller bug and surface as `InvalidSnapshot`.
pub fn bake_vfx_plan(
    particles: &[anim_vfx::particles::ParticlePacket],
    ribbons: &[(u64, Vec<anim_vfx::gpu_abi::VfxVertex>)],
    stylized: &[StylizedEffect],
    at: anim_core::FramePos,
) -> RenderResult<VfxArena> {
    let mut buckets = passes::particles::particle_buckets(particles);
    buckets.extend(passes::secondary::ribbon_buckets(ribbons));
    buckets.extend(passes::stylized::stylized_buckets(stylized, at));
    gpu_arena::pack_packets(&buckets)
        .map_err(|e| RenderError::InvalidSnapshot(format!("vfx arena: {e:?}")))
}

/// §15.9 interface — `create_renderer(device, queue, config)`.
/// D-11: the caller provides the device and queue; this crate never
/// selects adapters or falls back silently.
pub fn create_renderer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    config: &RenderConfig,
) -> RenderResult<Renderer> {
    device::Renderer::create(device, queue, config)
}
