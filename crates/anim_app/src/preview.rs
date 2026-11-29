//! Offscreen and windowed desktop caller of the shared playback and render recipe.
//!
//! Task 26: the preview is driven by the live editor document and transport.
//! A revision-safe cache key ensures that paused redraws consume zero solver
//! ticks and that edits/undos/asset changes rebuild the playback session.
//!
//! Task 27: adds `wgpu::Surface<'static>` presentation via `present.wgsl`,
//! letterboxing to project aspect, resize/zero-size suspension, and typed
//! surface error recovery (`Lost`/`Outdated`, `Timeout`, `OutOfMemory`).

use crate::editor_ui::UiRender;
use anim_assets::ContentHash;
use anim_core::{Rational, Revision, SceneId};
use anim_playback::{CameraSampler, PlaybackConfig, PlaybackResult, PlaybackSession};
use anim_project::ProjectDocument;
use anim_render::{RenderConfig, RenderQuality, RenderedScene, Renderer};
use std::error::Error;
use std::fmt;
use std::path::Path;
use std::sync::Arc;
use winit::window::Window;

/// Every field that must match for a cached frame to be reusable.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CacheKey {
    document_revision: Revision,
    playback_generation: u64,
    asset_manifest_digest: ContentHash,
    scene_id: SceneId,
    frame: i64,
    width: u32,
    height: u32,
    quality: RenderQuality,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PresentOutcome {
    Presented,
    OffscreenOnly,
    Suspended,
    Reconfigured,
    Timeout,
}

#[derive(Debug)]
pub(crate) enum PresentError {
    OutOfMemory,
    Other(Box<dyn Error>),
}

impl fmt::Display for PresentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfMemory => write!(f, "GPU surface out of memory"),
            Self::Other(e) => write!(f, "{e}"),
        }
    }
}

impl Error for PresentError {}

impl From<Box<dyn Error>> for PresentError {
    fn from(e: Box<dyn Error>) -> Self {
        Self::Other(e)
    }
}

struct SurfaceState {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniform_buffer: wgpu::Buffer,
    egui: egui_wgpu::Renderer,
    suspended: bool,
}

pub(crate) struct Preview {
    // Immutable across a single playback generation.
    document: ProjectDocument,
    scene: SceneId,
    aspect: Rational,
    playback: PlaybackSession,
    renderer: Renderer,
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: Option<SurfaceState>,
    // Revision-safe cache.
    cached: Option<(CacheKey, RenderedScene)>,
    generation: u64,
    project_path: std::path::PathBuf,
}

impl Preview {
    /// Open an offscreen-only preview (used by headless tests and pre-surface init).
    pub(crate) fn open(
        document: ProjectDocument,
        path: &Path,
        scene_id: Option<SceneId>,
    ) -> Result<Self, Box<dyn Error>> {
        let extent = wgpu::Extent3d { width: 1280, height: 720, depth_or_array_layers: 1 };
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&Default::default()))?;
        Self::build(document, path, scene_id, extent, &adapter, device, queue, None)
    }

    /// Open a preview bound to an `Arc<Window>` surface for live viewport presentation.
    pub(crate) fn open_with_surface(
        document: ProjectDocument,
        path: &Path,
        scene_id: Option<SceneId>,
        window: Arc<Window>,
    ) -> Result<Self, Box<dyn Error>> {
        let size = window.inner_size();
        let width = size.width.max(1);
        let height = size.height.max(1);
        let extent = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let surface = instance.create_surface(window)?;
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: Some(&surface),
                ..Default::default()
            }))?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&Default::default()))?;
        let surface_state =
            create_surface_state(&device, &adapter, surface, width, height)?;
        Self::build(
            document,
            path,
            scene_id,
            extent,
            &adapter,
            device,
            queue,
            Some(surface_state),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn build(
        document: ProjectDocument,
        path: &Path,
        scene_id: Option<SceneId>,
        extent: wgpu::Extent3d,
        adapter: &wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
        surface: Option<SurfaceState>,
    ) -> Result<Self, Box<dyn Error>> {
        let scene = match scene_id {
            Some(id) => {
                if !document.scenes.contains_key(&id) {
                    return Err(format!("scene {id} not found in project").into());
                }
                id
            }
            None => *document.scenes.first_key_value().ok_or("project has no scenes")?.0,
        };
        let aspect = Rational::new(extent.width.into(), extent.height.into())?;
        let playback = preview_session(&document, scene, aspect)?;

        let store = anim_assets::AssetStore::new(path.parent().unwrap_or(Path::new(".")));
        let resolver = anim_assets::AssetResolver::new(&store, &document.assets);
        resolver
            .verify_all(&document.assets.records.keys().copied().collect::<Vec<_>>())?;
        let atlas = anim_render::texture::load_project_atlas_set(&store, &document.assets)?;
        let mut renderer = Renderer::create(
            &device,
            &queue,
            &RenderConfig {
                extent,
                quality: RenderQuality::Preview,
                output_format: wgpu::TextureFormat::Rgba8UnormSrgb,
            },
        )?;
        use anim_render::memory::dxgi::{hints_from_adapter, DxgiTelemetry};
        if let Some(telemetry) = DxgiTelemetry::resolve(&hints_from_adapter(adapter))? {
            renderer.memory_mut().set_identity(telemetry.identity_state());
            renderer.memory_mut().set_telemetry(Box::new(telemetry));
        }
        if let Some(atlas) = atlas {
            renderer.set_atlas_set(&device, &queue, atlas)?;
        }
        renderer.set_post_requests(
            &document.scenes[&scene].post_effects.values().cloned().collect::<Vec<_>>(),
        );
        Ok(Self {
            document,
            scene,
            aspect,
            playback,
            renderer,
            device,
            queue,
            surface,
            cached: None,
            generation: 0,
            project_path: path.to_path_buf(),
        })
    }

    pub(crate) fn scene_id(&self) -> SceneId {
        self.scene
    }

    /// Cycle transiently through scenes in the loaded document.
    pub(crate) fn cycle_scene(&mut self, delta: isize) -> Result<SceneId, Box<dyn Error>> {
        let ids: Vec<SceneId> = self.document.scenes.keys().copied().collect();
        if ids.is_empty() {
            return Err("project has no scenes".into());
        }
        let cur = ids.iter().position(|id| *id == self.scene).unwrap_or(0) as isize;
        let next = (cur + delta).rem_euclid(ids.len() as isize) as usize;
        let target = ids[next];
        if target != self.scene {
            self.scene = target;
            self.generation += 1;
            self.renderer.set_post_requests(
                &self.document.scenes[&target]
                    .post_effects
                    .values()
                    .cloned()
                    .collect::<Vec<_>>(),
            );
            self.playback = preview_session(&self.document, target, self.aspect)?;
            self.renderer
                .invalidate_history(&anim_render::HistoryInvalidation::DiscontinuousSeek);
            self.cached = None;
        }
        Ok(target)
    }

    /// Build the cache key for the current state.
    fn cache_key(&self, frame: i64) -> CacheKey {
        CacheKey {
            document_revision: self.document.revision,
            playback_generation: self.generation,
            asset_manifest_digest: anim_assets::manifest_digest(&self.document.assets)
                .unwrap_or(ContentHash([0; 32])),
            scene_id: self.scene,
            frame,
            width: self.renderer.extent().width,
            height: self.renderer.extent().height,
            quality: RenderQuality::Preview,
        }
    }

    /// Handle window resize. Zero-size windows suspend the surface without
    /// destroying renderer targets. Nonzero resizes update surface, renderer
    /// extent/aspect, generation, and histories.
    pub(crate) fn resize(&mut self, width: u32, height: u32) -> Result<(), Box<dyn Error>> {
        if width == 0 || height == 0 {
            if let Some(surface) = &mut self.surface {
                surface.suspended = true;
            }
            return Ok(());
        }
        let extent = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
        if let Some(surface) = &mut self.surface {
            surface.suspended = false;
            surface.config.width = width;
            surface.config.height = height;
            surface.surface.configure(&self.device, &surface.config);
        }
        if self.renderer.extent() != extent {
            self.renderer.resize(&self.device, extent)?;
            self.aspect = Rational::new(width.into(), height.into())?;
            self.playback = preview_session(&self.document, self.scene, self.aspect)?;
            self.generation += 1;
            self.cached = None;
        }
        Ok(())
    }

    /// Reload the playback session from a new document snapshot.
    /// Called when the document revision or playback generation changes.
    pub(crate) fn reload(
        &mut self,
        document: ProjectDocument,
        generation: u64,
    ) -> Result<(), Box<dyn Error>> {
        let scene = if document.scenes.contains_key(&self.scene) {
            self.scene
        } else {
            *document.scenes.first_key_value().ok_or("project has no scenes")?.0
        };

        // Reload atlas if assets changed.
        let new_digest =
            anim_assets::manifest_digest(&document.assets).unwrap_or(ContentHash([0; 32]));
        let old_digest = anim_assets::manifest_digest(&self.document.assets)
            .unwrap_or(ContentHash([0; 32]));
        if new_digest != old_digest {
            let store = anim_assets::AssetStore::new(
                self.project_path.parent().unwrap_or(Path::new(".")),
            );
            let resolver = anim_assets::AssetResolver::new(&store, &document.assets);
            resolver
                .verify_all(&document.assets.records.keys().copied().collect::<Vec<_>>())?;
            if let Some(atlas) =
                anim_render::texture::load_project_atlas_set(&store, &document.assets)?
            {
                self.renderer.set_atlas_set(&self.device, &self.queue, atlas)?;
            } else {
                self.renderer.clear_atlas(&self.device, &self.queue)?;
            }
        }

        self.renderer.set_post_requests(
            &document.scenes[&scene].post_effects.values().cloned().collect::<Vec<_>>(),
        );
        self.playback = preview_session(&document, scene, self.aspect)?;
        self.renderer
            .invalidate_history(&anim_render::HistoryInvalidation::DiscontinuousSeek);
        self.document = document;
        self.scene = scene;
        self.generation = generation;
        self.cached = None;
        Ok(())
    }

    /// Render at the given frame, using the cache when every key field matches.
    pub(crate) fn render_at(
        &mut self,
        target: i64,
    ) -> Result<&RenderedScene, Box<dyn Error>> {
        let key = self.cache_key(target);

        // Fast path: exact cache hit (paused redraws).
        if self.cached.as_ref().is_some_and(|(k, _)| *k == key) {
            return Ok(&self.cached.as_ref().unwrap().1);
        }

        // Determine whether we can advance sequentially or must seek.
        let sequential = self.cached.as_ref().is_some_and(|(k, _)| {
            k.document_revision == key.document_revision
                && k.playback_generation == key.playback_generation
                && k.frame == self.playback.current_frame()
                && k.frame.checked_add(1) == Some(target)
        });

        let first = if sequential {
            self.playback.advance_to(target)?;
            target
        } else {
            self.playback = preview_session(&self.document, self.scene, self.aspect)?;
            self.renderer
                .invalidate_history(&anim_render::HistoryInvalidation::DiscontinuousSeek);
            let first = self.playback.first_render_frame(target)?;
            self.playback.warm_to(first)?;
            first
        };

        for frame in first..=target {
            if frame != first {
                self.playback.advance_to(frame)?;
            }
            let recipe = self.playback.assemble(frame)?;
            let rendered = self.renderer.render_recipe(
                &self.device,
                &self.queue,
                &recipe.render_recipe()?,
            )?;
            self.playback.commit(&recipe);
            let key = self.cache_key(frame);
            self.cached = Some((key, rendered));
        }

        Ok(&self.cached.as_ref().ok_or("preview frame is outside the timeline")?.1)
    }

    /// Render at `target` and blit into the window surface if attached.
    /// Never holds a `SurfaceTexture` across event-loop iterations.
    pub(crate) fn present(&mut self, target: i64) -> Result<PresentOutcome, PresentError> {
        self.present_internal(target, None)
    }

    pub(crate) fn present_with_ui(
        &mut self,
        target: i64,
        ui: &UiRender,
    ) -> Result<PresentOutcome, PresentError> {
        self.present_internal(target, Some(ui))
    }

    fn present_internal(
        &mut self,
        target: i64,
        ui: Option<&UiRender>,
    ) -> Result<PresentOutcome, PresentError> {
        self.render_at(target)?;

        let Some(surface) = &mut self.surface else {
            return Ok(PresentOutcome::OffscreenOnly);
        };
        if surface.suspended {
            return Ok(PresentOutcome::Suspended);
        }

        let frame_tex = match surface.surface.get_current_texture() {
            Ok(tex) => tex,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                surface.surface.configure(&self.device, &surface.config);
                self.renderer
                    .invalidate_history(&anim_render::HistoryInvalidation::TargetResize);
                self.cached = None;
                return Ok(PresentOutcome::Reconfigured);
            }
            Err(wgpu::SurfaceError::Timeout) => {
                return Ok(PresentOutcome::Timeout);
            }
            Err(wgpu::SurfaceError::OutOfMemory) => {
                return Err(PresentError::OutOfMemory);
            }
            Err(e) => {
                return Err(PresentError::Other(Box::new(e)));
            }
        };

        let rendered = &self.cached.as_ref().expect("rendered above").1;
        let src_view =
            rendered.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let dst_view =
            frame_tex.texture.create_view(&wgpu::TextureViewDescriptor::default());

        let scale = letterbox_scale(
            rendered.extent.width,
            rendered.extent.height,
            surface.config.width,
            surface.config.height,
        );
        let encode_srgb = if surface.config.format.is_srgb() { 0.0 } else { 1.0 };
        self.queue.write_buffer(
            &surface.uniform_buffer,
            0,
            &uniform_bytes([scale[0], scale[1], encode_srgb, 0.0]),
        );

        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("anim_app.present.bg"),
            layout: &surface.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&src_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&surface.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: surface.uniform_buffer.as_entire_binding(),
                },
            ],
        });

        if let Some(ui) = ui {
            for (id, delta) in &ui.textures.set {
                surface.egui.update_texture(&self.device, &self.queue, *id, delta);
            }
        }

        let mut encoder =
            self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("anim_app.present.encoder"),
            });
        let screen_descriptor = ui.map(|ui| egui_wgpu::ScreenDescriptor {
            size_in_pixels: [surface.config.width, surface.config.height],
            pixels_per_point: ui.pixels_per_point,
        });
        let user_command_buffers =
            if let (Some(ui), Some(descriptor)) = (ui, &screen_descriptor) {
                surface.egui.update_buffers(
                    &self.device,
                    &self.queue,
                    &mut encoder,
                    &ui.primitives,
                    descriptor,
                )
            } else {
                Vec::new()
            };
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("anim_app.present.pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &dst_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            pass.set_pipeline(&surface.pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..4, 0..1);
            if let (Some(ui), Some(descriptor)) = (ui, &screen_descriptor) {
                let mut pass = pass.forget_lifetime();
                surface.egui.render(&mut pass, &ui.primitives, descriptor);
            }
        }
        let encoded = encoder.finish();
        self.queue.submit(user_command_buffers.into_iter().chain([encoded]));
        if let Some(ui) = ui {
            for id in &ui.textures.free {
                surface.egui.free_texture(id);
            }
        }
        frame_tex.present();
        Ok(PresentOutcome::Presented)
    }

    /// Capture the pre-blit offscreen output bytes for parity verification.
    #[cfg(test)]
    pub(crate) fn capture_offscreen_rgba(
        &mut self,
        target: i64,
    ) -> Result<Vec<u8>, Box<dyn Error>> {
        let device = self.device.clone();
        let queue = self.queue.clone();
        let rendered = self.render_at(target)?;
        Ok(rendered.readback_output_unpadded(&device, &queue)?)
    }
}

fn letterbox_scale(src_w: u32, src_h: u32, dst_w: u32, dst_h: u32) -> [f32; 2] {
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return [1.0, 1.0];
    }
    let src_aspect = src_w as f32 / src_h as f32;
    let dst_aspect = dst_w as f32 / dst_h as f32;
    if dst_aspect > src_aspect {
        [src_aspect / dst_aspect, 1.0]
    } else {
        [1.0, dst_aspect / src_aspect]
    }
}

fn uniform_bytes(v: [f32; 4]) -> [u8; 16] {
    let mut out = [0u8; 16];
    for (i, f) in v.iter().enumerate() {
        out[i * 4..(i + 1) * 4].copy_from_slice(&f.to_le_bytes());
    }
    out
}

fn create_surface_state(
    device: &wgpu::Device,
    adapter: &wgpu::Adapter,
    surface: wgpu::Surface<'static>,
    width: u32,
    height: u32,
) -> Result<SurfaceState, Box<dyn Error>> {
    let caps = surface.get_capabilities(adapter);
    let format = caps
        .formats
        .iter()
        .copied()
        .find(|f| f.is_srgb())
        .or_else(|| caps.formats.first().copied())
        .ok_or("surface reports no supported formats")?;
    let present_mode = if caps.present_modes.contains(&wgpu::PresentMode::Fifo) {
        wgpu::PresentMode::Fifo
    } else {
        caps.present_modes[0]
    };
    let config = wgpu::SurfaceConfiguration {
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        format,
        width: width.max(1),
        height: height.max(1),
        present_mode,
        alpha_mode: caps.alpha_modes[0],
        view_formats: vec![],
        desired_maximum_frame_latency: 2,
    };
    surface.configure(device, &config);

    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("anim_app.present.wgsl"),
        source: wgpu::ShaderSource::Wgsl(include_str!("present.wgsl").into()),
    });
    let bind_group_layout =
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("anim_app.present.bgl"),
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
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("anim_app.present.pl"),
        bind_group_layouts: &[&bind_group_layout],
        push_constant_ranges: &[],
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("anim_app.present.pipeline"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleStrip,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    });
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("anim_app.present.sampler"),
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("anim_app.present.uniform"),
        size: 16,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    Ok(SurfaceState {
        surface,
        config,
        pipeline,
        bind_group_layout,
        sampler,
        uniform_buffer,
        egui: egui_wgpu::Renderer::new(device, format, Default::default()),
        suspended: false,
    })
}

fn preview_session(
    document: &ProjectDocument,
    scene: SceneId,
    aspect: Rational,
) -> PlaybackResult<PlaybackSession> {
    let face = anim_playback::SolverFaceOracle::from_document(document, scene)?
        .map(|face| Box::new(face) as Box<dyn anim_playback::FaceOracle>);
    PlaybackSession::new(
        document.clone(),
        scene,
        document.frame_rate,
        aspect,
        CameraSampler::Shared,
        face,
        PlaybackConfig { quality: RenderQuality::Preview, ..Default::default() },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_core::{EmitterSettings, FrameRate, NodeId};
    use anim_project::{NodeData, SceneData};

    #[test]
    fn desktop_preview_matches_the_export_recipe_before_encoding() {
        let mut project = ProjectDocument::new(FrameRate::new(24, 1).unwrap());
        let scene_id = SceneId::from_u128(24);
        let node = NodeId::from_u128(1);
        let mut scene = SceneData::new("preview parity");
        scene.nodes.insert(
            node,
            NodeData {
                name: "emitter".into(),
                parent: None,
                asset: None,
                properties: Default::default(),
            },
        );
        scene.emitters.insert(
            node,
            EmitterSettings {
                spawn_rate: 40.0,
                initial_speed: 2.0,
                lifetime_ticks: 30,
                size: 0.4,
            },
        );
        project.scenes.insert(scene_id, scene);
        let mut preview =
            Preview::open(project.clone(), Path::new("preview.anim.json"), None).unwrap();
        let (device, queue) = (preview.device.clone(), preview.queue.clone());
        let pixels = preview
            .render_at(3)
            .unwrap()
            .readback_output_unpadded(&device, &queue)
            .unwrap();
        assert!(
            pixels.chunks_exact(4).any(|pixel| pixel[3] > 0),
            "preview rendered no particles"
        );

        let mut export = PlaybackSession::new(
            project.clone(),
            scene_id,
            project.frame_rate,
            preview.aspect,
            CameraSampler::Shared,
            None,
            PlaybackConfig::default(),
        )
        .unwrap();
        let mut renderer = Renderer::create(
            &device,
            &queue,
            &RenderConfig {
                extent: preview.renderer.extent(),
                quality: RenderQuality::Export,
                output_format: preview.renderer.output_format(),
            },
        )
        .unwrap();
        export.warm_to(0).unwrap();
        let mut output = None;
        for frame in 0..=3 {
            if frame > 0 {
                export.advance_to(frame).unwrap();
            }
            let recipe = export.assemble(frame).unwrap();
            output = Some(
                renderer
                    .render_recipe(&device, &queue, &recipe.render_recipe().unwrap())
                    .unwrap(),
            );
            export.commit(&recipe);
        }
        let reference = output.unwrap().readback_output_unpadded(&device, &queue).unwrap();
        assert_eq!(pixels, reference);
        preview.render_at(1).unwrap();
        let after_seek = preview
            .render_at(3)
            .unwrap()
            .readback_output_unpadded(&device, &queue)
            .unwrap();
        assert_eq!(after_seek, reference);
    }

    #[test]
    fn paused_redraw_reuses_cached_frame() {
        let mut project = ProjectDocument::new(FrameRate::new(24, 1).unwrap());
        let scene_id = SceneId::from_u128(42);
        let node = NodeId::from_u128(1);
        let mut scene = SceneData::new("cache test");
        scene.nodes.insert(
            node,
            NodeData {
                name: "node".into(),
                parent: None,
                asset: None,
                properties: Default::default(),
            },
        );
        scene.emitters.insert(
            node,
            EmitterSettings {
                spawn_rate: 10.0,
                initial_speed: 1.0,
                lifetime_ticks: 20,
                size: 0.3,
            },
        );
        project.scenes.insert(scene_id, scene);
        let mut preview =
            Preview::open(project.clone(), Path::new("cache.anim.json"), None).unwrap();
        preview.render_at(2).unwrap();
        let key = preview.cache_key(2);
        assert!(preview.cached.as_ref().is_some_and(|(k, _)| *k == key));
        preview.render_at(2).unwrap();
        assert_eq!(preview.playback.current_frame(), 2);
    }

    #[test]
    fn reload_invalidates_cache_and_rebuilds_session() {
        let mut project = ProjectDocument::new(FrameRate::new(24, 1).unwrap());
        let scene_id = SceneId::from_u128(55);
        let node = NodeId::from_u128(1);
        let mut scene = SceneData::new("reload test");
        scene.nodes.insert(
            node,
            NodeData {
                name: "node".into(),
                parent: None,
                asset: None,
                properties: Default::default(),
            },
        );
        project.scenes.insert(scene_id, scene);
        let mut preview =
            Preview::open(project.clone(), Path::new("reload.anim.json"), None).unwrap();
        preview.render_at(0).unwrap();
        assert!(preview.cached.is_some());

        let mut updated = project.clone();
        updated.revision = Revision(project.revision.0 + 1);
        preview.reload(updated, 1).unwrap();
        assert!(preview.cached.is_none(), "reload must invalidate the cache");
        assert_eq!(preview.generation, 1);
    }

    #[test]
    fn missing_asset_is_rejected_on_open() {
        use anim_assets::{AssetKind, AssetManifestEntry};
        use anim_core::AssetId;

        let mut project = ProjectDocument::new(FrameRate::new(24, 1).unwrap());
        let scene_id = SceneId::from_u128(66);
        project.scenes.insert(scene_id, SceneData::new("missing asset"));
        let entry = AssetManifestEntry::new(
            AssetId::from_u128(1),
            ContentHash([0xAB; 32]),
            128,
            AssetKind::Image,
            1,
            vec![],
            "missing.png".into(),
        )
        .unwrap();
        project.assets.insert(entry).unwrap();

        let err =
            Preview::open(project, Path::new("nonexistent_dir/missing.anim.json"), None)
                .err()
                .expect("missing asset must be rejected");
        assert!(!err.to_string().is_empty());
    }

    #[test]
    fn asset_manifest_change_updates_cache_key_digest() {
        use anim_assets::{AssetKind, AssetManifestEntry};
        use anim_core::AssetId;

        let mut project = ProjectDocument::new(FrameRate::new(24, 1).unwrap());
        let scene_id = SceneId::from_u128(77);
        project.scenes.insert(scene_id, SceneData::new("manifest hash"));
        let preview =
            Preview::open(project.clone(), Path::new("manifest.anim.json"), None).unwrap();
        let before = preview.cache_key(0);

        let mut other = project;
        let entry = AssetManifestEntry::new(
            AssetId::from_u128(2),
            ContentHash([0xCD; 32]),
            64,
            AssetKind::Other,
            1,
            vec![],
            "prop.bin".into(),
        )
        .unwrap();
        other.assets.insert(entry).unwrap();
        let after_digest = anim_assets::manifest_digest(&other.assets).unwrap();
        assert_ne!(before.asset_manifest_digest, after_digest);
    }

    #[test]
    fn letterbox_scale_preserves_aspect_ratio() {
        assert_eq!(letterbox_scale(1280, 720, 1280, 720), [1.0, 1.0]);
        let wide = letterbox_scale(1280, 720, 2560, 720);
        assert!((wide[0] - 0.5).abs() < 1e-5 && (wide[1] - 1.0).abs() < 1e-5);
        let tall = letterbox_scale(1280, 720, 1280, 1440);
        assert!((tall[0] - 1.0).abs() < 1e-5 && (tall[1] - 0.5).abs() < 1e-5);
    }

    #[test]
    fn offscreen_capture_and_resize_preserve_export_parity() {
        let mut project = ProjectDocument::new(FrameRate::new(24, 1).unwrap());
        let scene_id = SceneId::from_u128(88);
        let node = NodeId::from_u128(1);
        let mut scene = SceneData::new("capture resize parity");
        scene.nodes.insert(
            node,
            NodeData {
                name: "emitter".into(),
                parent: None,
                asset: None,
                properties: Default::default(),
            },
        );
        scene.emitters.insert(
            node,
            EmitterSettings {
                spawn_rate: 30.0,
                initial_speed: 2.0,
                lifetime_ticks: 30,
                size: 0.4,
            },
        );
        project.scenes.insert(scene_id, scene);
        let mut preview =
            Preview::open(project.clone(), Path::new("capture.anim.json"), None).unwrap();
        // Zero-size resize must suspend cleanly without touching targets.
        preview.resize(0, 0).unwrap();
        assert_eq!(preview.renderer.extent().width, 1280);

        // Nonzero resize to 640x360 updates renderer extent and matches export at 640x360.
        preview.resize(640, 360).unwrap();
        assert_eq!(preview.present(2).unwrap(), PresentOutcome::OffscreenOnly);
        let captured = preview.capture_offscreen_rgba(2).unwrap();

        let (device, queue) = (preview.device.clone(), preview.queue.clone());
        let mut export = PlaybackSession::new(
            project.clone(),
            scene_id,
            project.frame_rate,
            Rational::new(640, 360).unwrap(),
            CameraSampler::Shared,
            None,
            PlaybackConfig::default(),
        )
        .unwrap();
        let mut renderer = Renderer::create(
            &device,
            &queue,
            &RenderConfig {
                extent: wgpu::Extent3d {
                    width: 640,
                    height: 360,
                    depth_or_array_layers: 1,
                },
                quality: RenderQuality::Export,
                output_format: preview.renderer.output_format(),
            },
        )
        .unwrap();
        export.warm_to(0).unwrap();
        let mut out = None;
        for frame in 0..=2 {
            if frame > 0 {
                export.advance_to(frame).unwrap();
            }
            let recipe = export.assemble(frame).unwrap();
            out = Some(
                renderer
                    .render_recipe(&device, &queue, &recipe.render_recipe().unwrap())
                    .unwrap(),
            );
            export.commit(&recipe);
        }
        let expected = out.unwrap().readback_output_unpadded(&device, &queue).unwrap();
        assert_eq!(captured, expected);
    }
}
