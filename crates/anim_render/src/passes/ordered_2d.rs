//! Explicit 2D layer-order pass (§15.6).
//!
//! Painter's algorithm over the CPU's stable total sort. Single HDR
//! target with Load (the opaque pass cleared and possibly drew it),
//! depth TEST ONLY (LessEqual, no write — coplanar 2D ties both draw).

use super::{draw_item_slot, pipeline_for, PassContext};
use crate::error::RenderResult;
use crate::graph::{MainPass, MATERIAL_ORDERED_2D};

pub(crate) fn run(
    ctx: &mut PassContext,
    encoder: &mut wgpu::CommandEncoder,
) -> RenderResult<()> {
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("anim_render.pass.ordered_2d"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: ctx.views.scene_hdr,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: ctx.views.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    // STORE, not Discard: the transparent pass LOADs this
                    // depth afterwards — Load after Discard is undefined
                    // content (observed: fragments z-fail on the RTX).
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
        });

        draw_ordered(ctx, &mut pass, false)?;
    }
    ctx.pass_log.push(MainPass::Ordered2D);
    Ok(())
}

fn draw_ordered(
    ctx: &PassContext,
    pass: &mut wgpu::RenderPass<'_>,
    geometry: bool,
) -> RenderResult<()> {
    let mut last_pipeline: Option<&wgpu::RenderPipeline> = None;
    let mut last_atlas_page = None;
    for (slot, item) in ctx.items.iter().enumerate() {
        if item.material_pass != MATERIAL_ORDERED_2D {
            continue;
        }
        let mesh = ctx.meshes.and_then(|(buffers, packed)| {
            let key = crate::skinning::MeshKey {
                entity: item.entity,
                draw_index: item.draw_index,
            };
            packed.ranges.get(&key).map(|range| (buffers, range))
        });
        let trail = if item.draw_index == crate::trail::PROP_TRAIL_DRAW_INDEX {
            ctx.trails.and_then(|(buffers, packed)| {
                packed.ranges.get(&item.entity).map(|indices| (buffers, indices))
            })
        } else {
            None
        };
        let pipeline = if geometry {
            let pipelines = &ctx.pipeline_info.camera_geometry;
            if mesh.is_some() {
                &pipelines.mesh
            } else if trail.is_some() {
                &pipelines.ribbon
            } else {
                &pipelines.ordered
            }
        } else if mesh.is_some() {
            &ctx.pipeline_info.scene.ordered_mesh
        } else if trail.is_some() {
            &ctx.pipeline_info.scene.prop_ribbon
        } else {
            pipeline_for(ctx.pipeline_info, item)?
        };
        let pipeline_changed = last_pipeline != Some(pipeline);
        if pipeline_changed {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, ctx.camera_bg, &[]);
            pass.set_bind_group(1, ctx.instance_bg, &[]);
            if let Some((buffers, _)) = mesh {
                pass.set_vertex_buffer(0, buffers.vertices.slice(..));
                pass.set_index_buffer(buffers.indices.slice(..), wgpu::IndexFormat::Uint32);
            } else if let Some((buffers, _)) = trail {
                pass.set_vertex_buffer(0, buffers.vertices.slice(..));
                pass.set_index_buffer(buffers.indices.slice(..), wgpu::IndexFormat::Uint32);
            }
            last_pipeline = Some(pipeline);
        }
        let page = ctx.instance_pages[slot];
        if pipeline_changed || last_atlas_page != Some(page) {
            pass.set_bind_group(2, ctx.atlas_bind_groups[page], &[]);
            last_atlas_page = Some(page);
        }
        if let Some((_, range)) = mesh {
            let slot = u32::try_from(slot).map_err(|_| {
                crate::RenderError::InvalidSnapshot("skin instance slot overflow".into())
            })?;
            let end = slot.checked_add(1).ok_or_else(|| {
                crate::RenderError::InvalidSnapshot("skin instance slot overflow".into())
            })?;
            pass.draw_indexed(range.indices.clone(), 0, slot..end);
        } else if let Some((_, indices)) = trail {
            let slot = u32::try_from(slot).map_err(|_| {
                crate::RenderError::InvalidSnapshot(
                    "prop trail instance slot overflow".into(),
                )
            })?;
            let end = slot.checked_add(1).ok_or_else(|| {
                crate::RenderError::InvalidSnapshot(
                    "prop trail instance slot overflow".into(),
                )
            })?;
            pass.draw_indexed(indices.clone(), 0, slot..end);
        } else {
            draw_item_slot(pass, slot);
        }
    }
    Ok(())
}

pub(crate) fn run_camera_geometry(
    ctx: &mut PassContext,
    encoder: &mut wgpu::CommandEncoder,
    distance: &wgpu::TextureView,
    velocity: &wgpu::TextureView,
    geometry_bg: &wgpu::BindGroup,
) -> RenderResult<()> {
    let attachment = |view| {
        Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(super::CLEAR_TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })
    };
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("anim_render.pass.camera_geometry"),
            color_attachments: &[attachment(distance), attachment(velocity)],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: ctx.views.depth,
                depth_ops: None,
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_pipeline(&ctx.pipeline_info.camera_geometry.opaque);
        pass.set_bind_group(0, ctx.camera_bg, &[]);
        pass.set_bind_group(1, ctx.instance_bg, &[]);
        pass.set_bind_group(3, geometry_bg, &[]);
        // MRT uses Less and keeps the first depth tie. Replaying its survivors
        // in reverse order with Equal restores the same tie owner.
        let mut last_atlas_page = None;
        for (slot, item) in ctx.items.iter().enumerate().rev() {
            if item.material_pass == crate::graph::MATERIAL_OPAQUE_MRT {
                let page = ctx.instance_pages[slot];
                if last_atlas_page != Some(page) {
                    pass.set_bind_group(2, ctx.atlas_bind_groups[page], &[]);
                    last_atlas_page = Some(page);
                }
                draw_item_slot(&mut pass, slot);
            }
        }
        draw_ordered(ctx, &mut pass, true)?;
    }
    ctx.pass_log.push(MainPass::CameraGeometry);
    Ok(())
}
