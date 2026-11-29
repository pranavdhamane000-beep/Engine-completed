//! Live GPU budget report (spec §16.12 G6 anchor: anim_headless
//! budget_report). Runs on the real adapter, correlates by LUID,
//! prints budget/usage/eviction/pressure diagnostics every frame.

use anim_render::{
    create_renderer, memory::dxgi::DxgiTelemetry, IdentityHints, IdentityState,
    RenderConfig,
};
use pollster::FutureExt;
use std::time::Duration;
use wgpu::Backends;

fn main() {
    println!("=== anim_headless budget_report (WP07 chunk 2) ===");

    // 1. Get a real device (caller chooses the adapter — D-11).
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: Backends::all(),
        ..Default::default()
    });
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        })
        .block_on()
        .expect("no adapter");
    println!("Adapter: {}", adapter.get_info().name);

    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("anim_headless.budget_report"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            memory_hints: Default::default(),
            trace: Default::default(),
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
        })
        .block_on()
        .expect("device request failed");

    // 2. Build renderer + memory manager.
    let config = RenderConfig {
        extent: wgpu::Extent3d { width: 64, height: 64, depth_or_array_layers: 1 },
        quality: anim_render::RenderQuality::Preview,
        output_format: wgpu::TextureFormat::Rgba8UnormSrgb,
    };
    let mut renderer =
        create_renderer(&device, &queue, &config).expect("renderer creation failed");
    let _ = &queue; // suppress unused warning

    // 3. Correlate DXGI telemetry (ADR-0003: LUID from the Vulkan path;
    //    here we fall back to vendor/device/description if no LUID).
    //    wgpu Device doesn't expose adapter(); use the Instance adapter we already have.
    let adapter_info = adapter.get_info();
    let hints = IdentityHints {
        luid: None, // caller fills if available (Vulkan deviceLUID)
        vendor_id: Some(adapter_info.vendor),
        device_id: Some(adapter_info.device),
        description: Some(adapter_info.name),
    };
    println!("Correlation hints: {:?}", hints);
    if let Some(telemetry) = DxgiTelemetry::resolve(&hints).expect("DXGI resolve failed") {
        let id_state = telemetry.identity_state();
        // Extract AdapterIdentity from Resolved variant
        let adapter_identity = match &id_state {
            anim_render::memory::IdentityState::Resolved(id) => id,
            _ => unreachable!(),
        };
        println!(
            "DXGI correlated: {} (LUID={:x}, VRAM={} MiB)",
            adapter_identity.description,
            adapter_identity.luid,
            adapter_identity.dedicated_video_memory / (1024 * 1024)
        );
        renderer.memory_mut().set_telemetry(Box::new(telemetry));
        renderer.memory_mut().set_identity(id_state);
    } else {
        println!("DXGI correlation unavailable — conservative estimates only");
        renderer.memory_mut().set_identity(IdentityState::Unavailable {
            reason: "no confident LUID/vendor/device match".into(),
        });
    }

    // 4. Render loop with periodic budget reporting.
    let frame = diagnostic_frame(DIAGNOSTIC_NODES, DIAGNOSTIC_PARTICLES);
    println!(
        "Frame: {} items extracted from {} scene nodes + {} sim particles",
        frame.items.len(),
        DIAGNOSTIC_NODES,
        DIAGNOSTIC_PARTICLES
    );
    for i in 0..60 {
        let _scene =
            renderer.render_scene(&device, &queue, &frame).expect("frame render failed");

        // Sample pressure each frame (production would throttle by
        // query_interval; this demo forces it for visibility).
        let _ = renderer.memory_mut().sample_pressure().expect("pressure sample failed");

        // Print metrics every 15 frames.
        if i % 15 == 0 {
            let m = renderer.memory().metrics();
            println!("\n--- Frame {} ---", i);
            println!("  {}", m.summary_line());
            if let Some(s) = m.last_snapshot {
                println!(
                    "  budget={} MiB usage={} MiB effective={} MiB accounted={} MiB",
                    s.budget / (1024 * 1024),
                    s.current_usage / (1024 * 1024),
                    s.effective_usage / (1024 * 1024),
                    s.accounted_usage / (1024 * 1024),
                );
                println!(
                    "  soft_target={} MiB release_wm={} MiB",
                    (s.budget as f32 * 0.80) as u64 / (1024 * 1024),
                    ((s.budget as f32 * 0.80) as u64 - 64 * 1024 * 1024) / (1024 * 1024),
                );
            }
            println!(
                "  evictions={} evicted_bytes={} MiB stalls={} pressure_events={}",
                m.counters.evictions,
                m.counters.evicted_bytes / (1024 * 1024),
                m.counters.reload_stalls,
                m.counters.persistent_pressure_events,
            );
        }

        // Small sleep so the output is readable.
        std::thread::sleep(Duration::from_millis(33));
    }

    println!("\n=== budget_report completed ===");
}

/// How much scene the diagnostic renders. The numbers are arbitrary; the
/// PROVENANCE is not — see `diagnostic_frame`.
const DIAGNOSTIC_NODES: usize = 24;
const DIAGNOSTIC_PARTICLES: usize = 8;

/// The scene + sim the diagnostic renders, built deterministically.
///
/// Determinism is the point of the id scheme: the previous version of this file
/// handed the renderer two hand-written `DrawItem`s whose `entity` came from
/// `NodeId::new_v4()`, so EVERY RUN of the "live diagnostic" registered a
/// different resource identity set — which is exactly why nobody noticed the
/// frame had no producer. `WP07 chunk 2 — 9 registered GPU resources` in the
/// ledger is a claim about a shape that changed per invocation.
fn diagnostic_inputs(
    node_count: usize,
    particle_count: usize,
) -> (anim_scene::snapshot::SceneSnapshot, anim_sim::state::SimulationFrame) {
    use anim_scene::snapshot::{EvaluatedNode, SceneSnapshot};

    let nodes: Vec<EvaluatedNode> = (0..node_count)
        .map(|i| EvaluatedNode {
            id: anim_core::NodeId::from_u128(
                0x0b00_0000_0000_0000_0000_0000_0000_0000_u128 + i as u128,
            ),
            parent: None,
            world_transform: anim_scene::hierarchy::IDENTITY,
            z: i as f64 * 0.5,
            physical_depth: None,
            cel_index: None,
            deformation: None,
            opacity: 1.0 - (i as f64 / 100.0),
            visible: true,
            asset: Some(anim_core::AssetId::from_u128(1 + i as u128)),
        })
        .collect();
    let scene = SceneSnapshot {
        scene_id: anim_core::SceneId::from_u128(0x5ce0e),
        revision: anim_core::Revision::FIRST,
        position: anim_core::FramePos::new(0, anim_core::Rational::zero())
            .expect("integral frame position"),
        time: anim_core::Rational::zero(),
        nodes: nodes.into(),
        cameras: Vec::new().into(),
        audio_cues: Vec::new().into(),
        simulation_inputs: Vec::new().into(),
        events: Vec::new().into(),
        character_rigs: Default::default(),
    };
    let particles = (0..particle_count)
        .map(|i| anim_sim::state::ParticleDraw {
            // Kept in a disjoint id range from the nodes: extraction refuses a
            // particle whose derived entity id collides with a node identity.
            id: 0x0f00_0000_0000_0000_0000_0000_0000_0000_u128 + i as u128,
            emitter: anim_core::NodeId::from_u128(
                0x0b00_0000_0000_0000_0000_0000_0000_0000_u128,
            ),
            position: [i as f32 * 0.1, 0.25, 0.0],
            previous_position: [i as f32 * 0.1, 0.25, 0.0],
            size: 0.2,
            rotation: 0.0,
            age_ticks: 2 + i as u64,
            age_frac: 0.5,
        })
        .collect();
    let sim = anim_sim::state::SimulationFrame {
        tick: anim_sim::SimTick(0),
        particles,
        bodies: Vec::new(),
        characters: Vec::new(),
        combat: None,
        prop_trails: Default::default(),
    };
    (scene, sim)
}

/// The frame this diagnostic renders, produced by THE PRODUCTION EXTRACTION
/// PATH (`anim_render::draw_list::extract_frame`) rather than by hand-writing
/// `DrawItem`s in shipped code.
///
/// WHY THIS IS A REPAIR AND NOT A TIDY-UP: a hand-built frame asserts whatever
/// its author typed. The two items here claimed a transparent, premultiplied
/// item with tint `[0.5, 1.0, 0.5, 0.5]` and `layer_order: 1` — a shape the
/// extractor never produces (particles get the particle layer band and an
/// opaque premultiplied tint, and node items get `tint = [1,1,1,opacity]` with
/// `AlphaMode::Straight`). So the memory/budget machinery under test was being
/// fed a fiction: nothing in the diagnostic could catch an extraction change
/// (a new pass, a new layer rule, a new alpha contract) because the diagnostic
/// never called extraction. ADR-0023 T3.goldens item: goldens and diagnostics
/// driven through real entry points.
fn diagnostic_frame(node_count: usize, particle_count: usize) -> anim_render::RenderFrame {
    let (scene, sim) = diagnostic_inputs(node_count, particle_count);
    anim_render::draw_list::extract_frame(
        &scene,
        &sim,
        &anim_render::draw_list::PreviousFrameState::fresh(),
        anim_render::RenderQuality::Preview,
    )
    .expect("the diagnostic inputs must extract cleanly")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The frame must be the extractor's output, item for item: identity,
    /// pass, alpha contract and tint all come from `draw_list.rs`, not from
    /// anything this file types.
    #[test]
    fn the_diagnostic_frame_is_produced_by_the_production_extractor() {
        let frame = diagnostic_frame(DIAGNOSTIC_NODES, DIAGNOSTIC_PARTICLES);
        let (scene, sim) = diagnostic_inputs(DIAGNOSTIC_NODES, DIAGNOSTIC_PARTICLES);

        assert_eq!(
            frame.items.len(),
            scene.nodes.len() + sim.particles.len(),
            "every visible asset-bearing node plus every particle must reach the \
             frame - a count that is not DERIVED from the inputs is the old \
             hand-written shape coming back"
        );

        let base = 0x0b00_0000_0000_0000_0000_0000_0000_0000_u128;
        for (i, node) in scene.nodes.iter().enumerate() {
            let item = frame
                .items
                .iter()
                .find(|it| it.entity == node.id)
                .unwrap_or_else(|| panic!("node {} produced no item", i));
            assert_eq!(item.entity, anim_core::NodeId::from_u128(base + i as u128));
            assert_eq!(
                item.material_pass,
                anim_render::graph::MATERIAL_ORDERED_2D,
                "node items belong to the ordered-2D pass"
            );
            assert_eq!(
                item.alpha_mode,
                anim_render::AlphaMode::Straight,
                "the MVP material contract decodes straight alpha in this pass"
            );
            // The extractor's own rule: tint carries the node opacity, so a
            // hand-picked tint (the pre-repair `[1,0,0,1]` / `[0.5,1,0.5,0.5]`)
            // cannot survive this assertion.
            assert_eq!(
                item.tint,
                [1.0, 1.0, 1.0, node.opacity as f32],
                "item {} tint is not the extractor's node-opacity rule",
                i
            );
            assert_eq!(item.opacity, node.opacity as f32);
        }

        for p in &sim.particles {
            let item = frame
                .items
                .iter()
                .find(|it| it.entity == anim_core::NodeId::from_u128(p.id))
                .unwrap_or_else(|| panic!("particle {} produced no item", p.id));
            assert_eq!(item.entity, anim_core::NodeId::from_u128(p.id));
            assert_eq!(item.material_pass, anim_render::graph::MATERIAL_TRANSPARENT);
            assert_eq!(item.alpha_mode, anim_render::AlphaMode::Premultiplied);
            assert!(
                item.layer_order >= anim_render::graph::PARTICLE_LAYER_ORDER,
                "particles must land in the particle layer band, above every node"
            );
        }
    }

    /// Two runs must agree byte for byte. The pre-repair frame could not: its
    /// entities were fresh UUIDs, so the "live" diagnostic registered different
    /// identities on every invocation while its ledger row reported a fixed
    /// resource count.
    #[test]
    fn the_diagnostic_inputs_are_deterministic_across_runs() {
        let a = diagnostic_frame(DIAGNOSTIC_NODES, DIAGNOSTIC_PARTICLES);
        let b = diagnostic_frame(DIAGNOSTIC_NODES, DIAGNOSTIC_PARTICLES);
        assert_eq!(a.items, b.items, "the diagnostic frame changed between runs");
        assert!(!a.items.is_empty(), "the comparison above would pass on two empty frames");
    }

    /// NON-VACUITY: hide every node and the node items must disappear while the
    /// particles remain. Without this, the counts asserted above could be
    /// constants this file types rather than what extraction decided.
    #[test]
    fn control_hiding_the_nodes_leaves_only_the_particle_items() {
        let (scene, sim) = diagnostic_inputs(DIAGNOSTIC_NODES, DIAGNOSTIC_PARTICLES);
        // `SceneSnapshot::nodes` is an `Arc<[EvaluatedNode]>` (share-by-design),
        // so "hide everything" is a rebuilt snapshot rather than a mutation.
        let hidden: Vec<anim_scene::snapshot::EvaluatedNode> = scene
            .nodes
            .iter()
            .map(|node| {
                let mut n = node.clone();
                n.visible = false;
                n
            })
            .collect();
        let scene =
            anim_scene::snapshot::SceneSnapshot { nodes: hidden.into(), ..scene.clone() };
        assert_eq!(scene.nodes.len(), DIAGNOSTIC_NODES);
        let frame = anim_render::draw_list::extract_frame(
            &scene,
            &sim,
            &anim_render::draw_list::PreviousFrameState::fresh(),
            anim_render::RenderQuality::Preview,
        )
        .expect("an all-hidden scene still extracts");
        assert_eq!(
            frame.items.len(),
            sim.particles.len(),
            "hiding every node changed nothing - the item set is not coming from \
             the extractor"
        );
    }
}
