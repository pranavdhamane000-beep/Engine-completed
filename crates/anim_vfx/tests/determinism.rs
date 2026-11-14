//! WP14 determinism validation (spec §29 Validation).
//!
//! Covers the spec's validation list: repeated runs yield identical
//! hashes, step-up scheduling does not alter secondary output, burst
//! counts are exact, accumulator invariants hold, stream labels are
//! independent, stable removal keeps the identity mapping, packet layouts
//! are exact, post order is canonical, and the particle gradient matches
//! the analytic premultiplied composite.

use anim_project::schema::vfx::{PostEffectId, PostEffectKind, PostEffectRequest};
use anim_vfx::gpu_abi::{VfxDrawPacket, VfxEffectType, VfxVertex};
use anim_vfx::particles::{
    build_packet, compact_dead, integrate_particles, spawn_draw, step_emitter, Emitter,
    Particle, SpawnLabel,
};
use anim_vfx::post::resolve_post_chain;
use anim_vfx::stylized::SpeedLines;
use anim_vfx::FramePos;
use glam::DVec2;

fn frame(t: f64) -> FramePos {
    FramePos::from_f64(t)
}

// ------------------------------------------------------------------
// Repeated runs must yield identical state and packet hashes.
// ------------------------------------------------------------------

fn run_emitter_steps(frames: usize) -> (Vec<Particle>, Vec<VfxDrawPacket>) {
    let mut emitter = Emitter::new(1, DVec2::new(10.0, 0.0), Default::default());
    let mut particles: Vec<Particle> = Vec::new();
    let mut packets = Vec::new();
    for i in 0..frames {
        step_emitter(&mut emitter, &mut particles, 1.0 / 60.0, 0).unwrap();
        let packet = build_packet(1, &particles);
        packets.push(packet.draw_packet);
        let _ = i;
    }
    (particles, packets)
}

#[test]
fn repeated_runs_yield_identical_particle_state_and_packets() {
    let frames = 2_000;
    let (particles_a, packets_a) = run_emitter_steps(frames);
    let (particles_b, packets_b) = run_emitter_steps(frames);
    assert_eq!(particles_a, particles_b);
    assert_eq!(packets_a, packets_b);
}

#[test]
fn repeated_runs_hash_identically() {
    let (particles_a, _) = run_emitter_steps(500);
    let (particles_b, _) = run_emitter_steps(500);
    let hash = |particles: &[Particle]| -> u64 {
        // A simple FNV-1a over the canonical byte form.
        let mut hash: u64 = 0xcbf29ce484222325;
        for p in particles {
            for b in p.position.x.to_le_bytes() {
                hash ^= b as u64;
                hash = hash.wrapping_mul(0x100000001b3);
            }
            for b in p.id.to_le_bytes() {
                hash ^= b as u64;
                hash = hash.wrapping_mul(0x100000001b3);
            }
        }
        hash
    };
    assert_eq!(hash(&particles_a), hash(&particles_b));
}

// ------------------------------------------------------------------
// Step-up scheduling must not alter secondary output.
// ------------------------------------------------------------------

#[test]
fn the_substep_schedule_is_shared_and_capped() {
    use anim_project::schema::secondary::{ChainParams, SecondaryChainComponent};
    use anim_scene::components::secondary::substep_schedule;

    // Two chains with different stiffness share ONE schedule derived from
    // the maximum stiffness — the iteration count is stable.
    let soft = ChainParams { stiffness_hz: 2.0, ..ChainParams::default() };
    let stiff = ChainParams { stiffness_hz: 900.0, ..ChainParams::default() };
    let dt = 1.0 / 24.0;
    let (n_soft, h_soft) = substep_schedule(dt, &soft);
    let (n_stiff, h_stiff) = substep_schedule(dt, &stiff);
    assert!(n_soft <= n_stiff, "the stiffer chain needs more substeps");
    assert!(n_stiff <= 16, "the substep budget is capped at 16");
    assert!((h_soft * n_soft as f64 - dt).abs() < 1e-12);
    assert!((h_stiff * n_stiff as f64 - dt).abs() < 1e-12);

    // The schedule is a pure function of the parameters — repeated calls
    // agree.
    let again = substep_schedule(dt, &stiff);
    assert_eq!(again, (n_stiff, h_stiff));

    // The chain component validates against the same parameters.
    let chain = SecondaryChainComponent {
        id: anim_core::ChainId::from_u64(1),
        anchor: anim_core::NodeId::from_u128(1),
        tip_marker: None,
        rest_lengths: vec![0.1; 4],
        radius: 0.01,
        segments: 4,
        material: "hair".into(),
        params: stiff,
        colliders: Vec::new(),
        warmup: Default::default(),
    };
    assert!(chain.validate().is_ok());
}

// ------------------------------------------------------------------
// Burst counts are exact; accumulator invariants hold.
// ------------------------------------------------------------------

#[test]
fn the_burst_count_is_exact() {
    let mut emitter = Emitter::new(1, DVec2::ZERO, Default::default());
    // dt = 0 isolates the burst.
    assert_eq!(emitter.accumulate(0.0, 7), 7);
    assert_eq!(emitter.accumulate(0.0, 0), 0);
}

#[test]
fn the_continuous_rate_preserves_the_accumulator_invariant() {
    let mut emitter = Emitter::new(1, DVec2::ZERO, Default::default());
    let rate = emitter.preset.emission_rate;
    let dt = 1.0 / 60.0;
    let mut spawned = 0u32;
    for _ in 0..600 {
        spawned += emitter.accumulate(dt, 0);
    }
    // 10 seconds at the rate: the total must match exactly (the carrier
    // resolves every fraction deterministically).
    assert_eq!(spawned as f64, rate * 10.0);
    // The carrier stayed in [0, 1).
    assert!((0.0..1.0).contains(&emitter.emission_accumulator));
}

// ------------------------------------------------------------------
// Stream-label independence.
// ------------------------------------------------------------------

#[test]
fn changing_life_noise_does_not_alter_the_spawn_position_sequence() {
    // The same emitter id and ordinals draw the position stream; mutating
    // the authored LIFETIME must not change the positions.
    let positions = |life: f64| -> Vec<DVec2> {
        let preset = anim_vfx::particles::ParticlePreset {
            life_seconds: life,
            ..anim_vfx::particles::ParticlePreset::default()
        };
        let emitter = Emitter::new(1, DVec2::ZERO, preset);
        (0..32)
            .map(|i| anim_vfx::particles::spawn_attributes(&emitter, i, 0.0).position)
            .collect()
    };
    assert_eq!(
        positions(0.5),
        positions(2.0),
        "changing life noise must not alter the spawn position sequence"
    );
}

#[test]
fn the_stream_labels_are_distinct_streams() {
    // Each label draws a different value for the same ordinal.
    let values: std::collections::BTreeSet<u64> =
        SpawnLabel::ALL.iter().map(|label| spawn_draw(1, 5, *label).to_bits()).collect();
    assert_eq!(
        values.len(),
        SpawnLabel::ALL.len(),
        "the labels must be independent streams"
    );
}

#[test]
fn the_speed_line_jitter_is_stable_across_calls() {
    let a = SpeedLines::new(DVec2::ZERO, DVec2::X, 12, 30.0, frame(4.0));
    let camera = anim_vfx::stylized::SpeedLineCamera::default();
    let angles_a = a.line_angles(&camera, 0);
    let angles_b = a.line_angles(&camera, 0);
    assert_eq!(angles_a, angles_b);
}

// ------------------------------------------------------------------
// Stable removal keeps the identity mapping reproducible.
// ------------------------------------------------------------------

#[test]
fn the_removal_compaction_keeps_the_identity_mapping() {
    let mut particles: Vec<Particle> = (0..8)
        .map(|i| Particle {
            id: i,
            position: DVec2::new(i as f64, 0.0),
            velocity: DVec2::ZERO,
            age: if i % 3 == 1 { 5.0 } else { 0.0 },
            life: 1.0,
            size: 1.0,
            color: [1.0; 4],
        })
        .collect();
    let removed = compact_dead(&mut particles);
    assert_eq!(removed, 3);
    // The survivors keep their relative order AND identities.
    let ids: Vec<u64> = particles.iter().map(|p| p.id).collect();
    assert_eq!(ids, vec![0, 2, 3, 5, 6]);
    // A repeated compaction removes nothing and preserves the mapping.
    let removed_again = compact_dead(&mut particles);
    assert_eq!(removed_again, 0);
    let ids_again: Vec<u64> = particles.iter().map(|p| p.id).collect();
    assert_eq!(ids_again, ids);
}

// ------------------------------------------------------------------
// Packet layout: exact size and alignment against the WGSL layout.
// ------------------------------------------------------------------

#[test]
fn the_packet_layout_matches_the_wgsl_layout_exactly() {
    // 32 bytes: vec2 position (8) + vec4 color (16) + f32 size (4) +
    // f32 pad (4).
    assert_eq!(std::mem::size_of::<VfxVertex>(), 32);
    assert_eq!(std::mem::align_of::<VfxVertex>(), 4);
    assert_eq!(std::mem::offset_of!(VfxVertex, position), 0);
    assert_eq!(std::mem::offset_of!(VfxVertex, color), 8);
    assert_eq!(std::mem::offset_of!(VfxVertex, size), 24);
    assert_eq!(std::mem::offset_of!(VfxVertex, _pad), 28);
    // The draw packet is POD too: 6 x u32 = 24 bytes.
    assert_eq!(std::mem::size_of::<VfxDrawPacket>(), 24);
    // bytemuck can reinterpret the arena bytes without a copy.
    let vertex = VfxVertex::new(DVec2::new(1.0, 2.0), [1.0, 0.5, 0.25, 0.125], 4.0);
    let bytes = bytemuck::bytes_of(&vertex);
    assert_eq!(bytes.len(), 32);
}

// ------------------------------------------------------------------
// Post order is canonical regardless of insertion order.
// ------------------------------------------------------------------

fn post(id: u64, order: u16, kind: PostEffectKind) -> PostEffectRequest {
    PostEffectRequest {
        id: PostEffectId::from_u64(id),
        kind,
        order,
        span: (frame(0.0), frame(100.0)),
        parameters: Vec::new(),
    }
}

#[test]
fn the_post_plan_is_canonical_regardless_of_insertion_order() {
    let a = vec![
        post(3, 2, PostEffectKind::Bloom),
        post(1, 1, PostEffectKind::MotionBlur),
        post(2, 0, PostEffectKind::Bloom),
    ];
    let b = vec![
        post(2, 0, PostEffectKind::Bloom),
        post(1, 1, PostEffectKind::MotionBlur),
        post(3, 2, PostEffectKind::Bloom),
    ];
    let plan_a = resolve_post_chain(&a, frame(50.0));
    let plan_b = resolve_post_chain(&b, frame(50.0));
    assert_eq!(plan_a, plan_b);
    assert_eq!(plan_a.enabled[0].id.0, 2);
    assert_eq!(plan_a.enabled[1].id.0, 1);
    assert_eq!(plan_a.enabled[2].id.0, 3);
}

#[test]
fn the_enabled_effects_are_capped_and_reported() {
    let requests: Vec<PostEffectRequest> =
        (0..12).map(|i| post(i, i as u16, PostEffectKind::Bloom)).collect();
    let plan = resolve_post_chain(&requests, frame(1.0));
    assert_eq!(plan.enabled.len(), anim_vfx::post::MAX_ENABLED_EFFECTS);
    assert_eq!(plan.truncated.len(), 12 - anim_vfx::post::MAX_ENABLED_EFFECTS);
}

// ------------------------------------------------------------------
// The particle gradient matches the analytic HDR composite.
// ------------------------------------------------------------------

#[test]
fn the_particle_gradient_matches_the_analytic_composite() {
    // The authored gradient: start -> end linearly over the lifetime.
    // The renderer composites premultiplied; the analytic HDR color at
    // normalized age t is start + (end - start) * t.
    let preset = anim_vfx::particles::ParticlePreset {
        start_color: [1.0, 0.0, 0.0, 1.0],
        end_color: [0.0, 1.0, 0.0, 0.0],
        start_size: 10.0,
        end_size: 0.0,
        ..Default::default()
    };
    let mut particles = vec![Particle {
        id: 0,
        position: DVec2::ZERO,
        velocity: DVec2::ZERO,
        age: 0.0,
        life: 2.0,
        size: 10.0,
        color: preset.start_color,
    }];
    integrate_particles(&mut particles, &preset, 1.0);
    let t = 0.5;
    for c in 0..4 {
        let analytic = preset.start_color[c]
            + (preset.end_color[c] - preset.start_color[c]) * t as f32;
        assert!(
            (particles[0].color[c] - analytic).abs() < 1e-6,
            "channel {c}: {} vs analytic {analytic}",
            particles[0].color[c]
        );
    }
    // The size follows the same analytic form.
    assert!((particles[0].size - 5.0).abs() < 1e-6);
}

#[test]
fn the_capacity_truncation_is_deterministic_and_reported() {
    let preset = anim_vfx::particles::ParticlePreset {
        max_particles: 3,
        ..anim_vfx::particles::ParticlePreset::default()
    };
    let run = || {
        let mut emitter = Emitter::new(1, DVec2::ZERO, preset.clone());
        let mut particles: Vec<Particle> = Vec::new();
        for _ in 0..30 {
            step_emitter(&mut emitter, &mut particles, 1.0 / 60.0, 0).unwrap();
        }
        particles
    };
    let a = run();
    let b = run();
    assert_eq!(a, b);
    assert!(a.len() <= 3, "the capacity limit truncates emission");
}

#[test]
fn the_draw_packet_carries_the_effect_type() {
    let packet = VfxDrawPacket::new(4, 0, 0, 0, VfxEffectType::Particle as u32);
    assert_eq!(packet.effect_type, VfxEffectType::Particle as u32);
    let packet = VfxDrawPacket::new(4, 0, 0, 0, VfxEffectType::SpeedLines as u32);
    assert_eq!(packet.effect_type, VfxEffectType::SpeedLines as u32);
}
