//! ADR-0022 item 18: motion blur and the alpha-test path were CALLED
//! features while the production pipeline never feeds them. The G5
//! goldens hand-craft MATERIAL_OPAQUE_MRT items, so they could not
//! see this - the defect text asks for the proof to run through the
//! REAL extraction path (`extract_frame`), which is what these tests
//! do. They pin WHAT IS TRUE today; the "is it a feature?" question
//! is answered in ADR-0022 as named debt (wiring velocity into the
//! blended 2D passes is an engine-semantics change, not a repair).
//!
//! The fact chain:
//! 1. extract_frame emits ONLY MATERIAL_ORDERED_2D (nodes) and
//!    MATERIAL_TRANSPARENT (particles) - never the opaque MRT pass
//!    (draw_list.rs:234/268), and only the MRT pass writes the
//!    velocity attachment (scene.wgsl MRT3; ordered_2d.wgsl /
//!    transparent.wgsl output one color target).
//! 2. So the velocity target stays CLEARED for every extracted
//!    frame, post.wgsl's `valid = vd.z > 0.5` is never true, and
//!    the 4-tap motion-blur pass is an identity copy for ALL
//!    production content - even though items legitimately carry
//!    velocity_valid = true and the instance buffer uploads it.
//! 3. Same for alpha-test: extract_frame only authors
//!    Straight/Premultiplied, and the discard lives in scene.wgsl
//!    (the MRT pass), so no extracted item can ever be cut off.

use anim_core::{AssetId, FramePos, NodeId, Rational, Revision, SceneId};
use anim_render::draw_list::{extract_frame, PreviousFrameState};
use anim_render::graph::{MATERIAL_OPAQUE_MRT, MATERIAL_ORDERED_2D, MATERIAL_TRANSPARENT};
use anim_render::readback::unpad_rows;
use anim_render::RenderQuality;
use anim_scene::snapshot::{EvaluatedNode, SceneSnapshot};
use anim_sim::state::{BodyTransform, ParticleDraw, SimulationFrame};
use anim_sim::SimTick;
use std::sync::Arc;

const W: u32 = 64;
const H: u32 = 48;

/// One mover node driven by a sim body (real two-frame pair), plus one
/// aged particle: the shapes production extraction actually produces.
fn pipeline_inputs() -> (SceneSnapshot, SimulationFrame, PreviousFrameState) {
    let node_id = NodeId::from_u128(7);
    let snapshot = SceneSnapshot {
        scene_id: SceneId::from_u128(1),
        revision: Revision::FIRST,
        position: FramePos::from_f64(1.0),
        time: Rational::new(1, 1).unwrap(),
        nodes: Arc::from(vec![EvaluatedNode {
            id: node_id,
            parent: None,
            world_transform: [[1.0, 0.0, 2.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            z: 0.0,
            physical_depth: None,
            cel_index: None,
            deformation: None,
            opacity: 1.0,
            visible: true,
            asset: Some(AssetId::from_u128(11)),
        }]),
        cameras: Arc::from(vec![]),
        audio_cues: Arc::from(vec![]),
        simulation_inputs: Arc::from(vec![]),
        events: Arc::from(vec![]),
        character_rigs: Default::default(),
    };
    let sim = SimulationFrame {
        tick: SimTick(1),
        particles: vec![ParticleDraw {
            id: 9001,
            emitter: NodeId::from_u128(5),
            position: [1.0, 0.5, 0.0],
            previous_position: [0.98, 0.5, 0.0],
            size: 0.2,
            rotation: 0.0,
            age_ticks: 3,
            age_frac: 0.3,
        }],
        bodies: vec![BodyTransform {
            id: node_id,
            current: [2.0, 0.0, 0.0],
            previous: [1.9, 0.0, 0.0],
        }],
        characters: Vec::new(),
        combat: None,
        prop_trails: Default::default(),
    };
    let mut previous = PreviousFrameState::fresh();
    previous.history.valid = true;
    previous
        .previous_node_transforms
        .insert(node_id, glam::Mat4::from_translation(glam::Vec3::new(1.9, 0.0, 0.0)));
    (snapshot, sim, previous)
}

#[test]
fn face_cull_mask_removes_only_bound_parts() {
    use anim_project::schema::face_data::FacePartBinding;
    use anim_project::schema::face_override::{
        CelRef, DeformMask, FaceCelBlend, FaceCelLayer, OverrideId,
    };
    use anim_scene::face_state::PublishedCelOverride;
    let (mut snapshot, sim, previous) = pipeline_inputs();
    let mut nodes = snapshot.nodes.to_vec();
    let mut mouth = nodes[0].clone();
    mouth.id = NodeId::from_u128(8);
    let mut eye = nodes[0].clone();
    eye.id = NodeId::from_u128(9);
    nodes.extend([mouth, eye]);
    snapshot.nodes = Arc::from(nodes);
    let mut frame =
        extract_frame(&snapshot, &sim, &previous, RenderQuality::Export).expect("frame");
    let override_cel = PublishedCelOverride {
        at: snapshot.position,
        target: NodeId::from_u128(7),
        record: OverrideId::from_u64(1),
        cel: CelRef("mouth".into()),
        asset: AssetId::from_u128(42),
        layer: FaceCelLayer::Mouth,
        blend: FaceCelBlend::Replace,
        weight: Rational::new(1, 1).unwrap(),
        cull_mask: DeformMask(1),
    };
    let parts = [
        FacePartBinding {
            node: NodeId::from_u128(8),
            mask_bit: 0,
            zone: Default::default(),
        },
        FacePartBinding {
            node: NodeId::from_u128(9),
            mask_bit: 1,
            zone: Default::default(),
        },
    ];
    let mut invalid = frame.clone();
    let mut bad_cel = override_cel.clone();
    bad_cel.cull_mask = DeformMask(4);
    let before = invalid.clone();
    let error = anim_render::face_draw::apply_face_cel(&mut invalid, &bad_cel, &parts)
        .expect_err("unbound cull bit must be refused");
    assert!(error.to_string().contains("unbound bits"));
    assert_eq!(invalid, before, "a refusal must leave the frame unchanged");
    let mut transparent = override_cel.clone();
    transparent.blend = FaceCelBlend::CrossFade { frames: Rational::new(2, 1).unwrap() };
    transparent.weight = Rational::zero();
    let base = frame.clone();
    anim_render::face_draw::apply_face_cel(&mut frame, &transparent, &parts)
        .expect("the fade endpoint keeps the deformed base");
    assert_eq!(frame, base, "no face part should be culled at zero weight");
    anim_render::face_draw::apply_face_cel(&mut frame, &override_cel, &parts)
        .expect("partial override");
    assert!(!frame.items.iter().any(|item| item.entity == NodeId::from_u128(8)));
    assert!(frame.items.iter().any(|item| item.entity == NodeId::from_u128(9)));
    assert!(frame.items.iter().any(|item| item.asset == Some(AssetId::from_u128(42))));
}

/// Fact 1, CPU side: extracted items NEVER reach the velocity-writing
/// MRT pass, never carry an alpha-test-capable mode - while at the
/// same time the CPU honestly flags velocity_valid on the mover. The
/// flag is truthful about the DATA and useless to the PIPELINE: that
/// gap is the item-18 defect, now pinned where a future "wire the
/// 2D passes" change must UPDATE this test deliberately.
#[test]
fn production_extraction_never_feeds_the_mrt_or_alpha_test_paths() {
    let (snapshot, sim, previous) = pipeline_inputs();
    let frame = extract_frame(&snapshot, &sim, &previous, RenderQuality::Preview)
        .expect("valid extraction");
    assert_eq!(frame.items.len(), 2, "one node + one particle");
    for item in &frame.items {
        assert!(
            item.material_pass == MATERIAL_ORDERED_2D
                || item.material_pass == MATERIAL_TRANSPARENT,
            "extract_frame emitted material_pass {} - the truth this test \
             pins is that production ONLY uses the two single-target passes \
             (MATERIAL_OPAQUE_MRT = {} never appears)",
            item.material_pass,
            MATERIAL_OPAQUE_MRT
        );
        assert!(
            !matches!(
                item.alpha_mode,
                anim_render::AlphaMode::AlphaTest { .. } | anim_render::AlphaMode::Opaque
            ),
            "extract_frame emitted an alpha-test-capable mode; the discard \
             branch of scene.wgsl would suddenly be LIVE for production data"
        );
    }
    // The mover DOES carry a valid velocity pair per CPU contract...
    let mover =
        frame.items.iter().find(|i| i.entity == NodeId::from_u128(7)).expect("node item");
    assert!(
        mover.velocity_valid,
        "CPU velocity_valid must be honest about the pair it has"
    );
    assert_ne!(
        mover.current_transform, mover.previous_transform,
        "mover must actually move for the pipeline proof below to mean anything"
    );
    // ...which NO pass consuming ordered_2d/transparent ever reads.
}

fn decode_f16_rgba(padded: &[u8]) -> Vec<[f32; 4]> {
    let tight = unpad_rows(padded, 8, W, H).expect("unpad rows");
    tight
        .as_chunks::<8>()
        .0
        .iter()
        .map(|p| {
            let u = |i: usize| u16::from_le_bytes([p[i * 2], p[i * 2 + 1]]);
            [
                half::f16::from_bits(u(0)).to_f32(),
                half::f16::from_bits(u(1)).to_f32(),
                half::f16::from_bits(u(2)).to_f32(),
                half::f16::from_bits(u(3)).to_f32(),
            ]
        })
        .collect()
}

#[path = "support/gpu_device.rs"]
mod gpu_device;
#[path = "support/weighted_mesh.rs"]
mod weighted_mesh;

/// Fact 2, GPU side (the pipeline-driven golden the defect asked
/// for): an extracted frame with a genuinely moving, CPU-flagged
/// velocity pair leaves the velocity attachment FULLY CLEARED - so
/// post.wgsl's `valid = vd.z > 0.5` is false at every pixel and the
/// motion-blur pass is provably an identity copy for production
/// content. The hand-crafted-MRT goldens could not see this; this
/// test drives the REAL extract_frame.
#[test]
fn extracted_frames_leave_the_velocity_target_cleared_motion_blur_is_identity() {
    let (device, queue) = gpu_device::require_gpu("extract_pipeline_truth");
    let config = anim_render::RenderConfig {
        extent: wgpu::Extent3d { width: W, height: H, depth_or_array_layers: 1 },
        quality: RenderQuality::Preview,
        output_format: wgpu::TextureFormat::Rgba8Unorm,
    };
    let mut renderer =
        anim_render::create_renderer(&device, &queue, &config).expect("renderer");
    let (snapshot, sim, previous) = pipeline_inputs();
    let frame =
        extract_frame(&snapshot, &sim, &previous, RenderQuality::Preview).expect("extract");
    // Sanity against the stale-golden blind spot: this frame has
    // ZERO MRT items.
    assert!(frame.items.iter().all(|i| i.material_pass != MATERIAL_OPAQUE_MRT));
    let _scene =
        renderer.render_scene(&device, &queue, &frame).expect("render extracted frame");
    let vel = decode_f16_rgba(
        &renderer
            .readback_internal(&device, &queue, anim_render::InternalTarget::Velocity)
            .expect("velocity readback"),
    );
    let mut written = 0usize;
    for texel in &vel {
        if texel[2] > 0.5 {
            written += 1;
        }
    }
    assert_eq!(
        written, 0,
        "velocity VALIDITY was set on {} texels for a production frame - \
         either the 2D passes now write velocity (update ADR-0022 item 18: \
         motion blur became REAL and this test's meaning flips) or something \
         fabricated validity; historically this number is EXACTLY 0",
        written
    );
    // xy too: the target is not just invalid-flagged, it is the
    // cleared texture.
    for texel in &vel {
        assert!(
            texel[0] == 0.0 && texel[1] == 0.0,
            "cleared velocity target expected, got {texel:?}"
        );
    }
}

/// One `access(texel, N) <op> <f32 literal>` comparison, as found in a WGSL
/// function's expression arena.
#[derive(Debug, Clone, PartialEq)]
struct ThresholdGate {
    /// Component selected from the loaded texel (0=r, 1=g, 2=b, 3=a). For the
    /// velocity attachment this is the VALIDITY channel.
    component: u32,
    /// Name of the texture binding the texel came from.
    source_texture: String,
    threshold: f32,
}

/// Walk `Load` indirections until reaching the `textureLoad` that produced the
/// value; `None` if the expression is not derived from a texture load at all
/// (a uniform field, a computed float, etc.), so unrelated comparisons are not
/// collected as gates.
fn texture_origin(
    fun: &wgpu::naga::Function,
    start: wgpu::naga::Handle<wgpu::naga::Expression>,
) -> Option<wgpu::naga::Handle<wgpu::naga::Expression>> {
    use wgpu::naga::Expression as E;
    let mut cur = start;
    loop {
        match fun.expressions[cur] {
            E::Load { pointer } => cur = pointer,
            E::ImageLoad { image, .. } => return Some(image),
            _ => return None,
        }
    }
}

/// Parse `src` with naga (CPU side, no device) and return every
/// `something.z > 0.5`-shaped gate inside the function named `fn_name`.
///
/// This replaces the ADR-0022 text canary `src.contains("let valid = vd.z >
/// 0.5;")`, which tested spelling rather than meaning: renaming one local,
/// adding a type annotation, or parenthesizing the comparison made it fail on
/// unchanged semantics, while a gate moved to `vd.x` (a DIFFERENT channel,
/// changing what the blur actually does) kept it green. The structural form
/// inverts both: it survives any reformat and is sensitive to the component
/// index and the texture binding, which are the two things fact 2 above
/// depends on.
fn threshold_gates(src: &str, fn_name: &str) -> Vec<ThresholdGate> {
    use wgpu::naga::{BinaryOperator as Op, Expression as E, Literal};
    let module = wgsl_parse(src, fn_name);
    let mut out = Vec::new();
    // `fs_motion_blur` is a @fragment ENTRY POINT, and naga keeps entry points
    // in `module.entry_points`, NOT in `module.functions`. Iterating only the
    // latter yields zero functions to scan and therefore zero gates - which is
    // exactly the vacuous-pass shape this file exists to refuse, so the caller
    // asserts non-emptiness rather than trusting an empty result.
    let helpers = module.functions.iter().map(|(_, fun)| fun);
    let entries = module.entry_points.iter().map(|ep| &ep.function);
    for fun in helpers.chain(entries) {
        if fun.name.as_deref() != Some(fn_name) {
            continue;
        }
        for (_h, expr) in fun.expressions.iter() {
            // Only `X > LIT` / `X >= LIT` with the literal on the right. A
            // rewrite to `0.5 < vd.z` yields ZERO gates here, and the caller
            // asserts non-emptiness, so that change fails loudly instead of
            // quietly dropping the contract.
            let E::Binary { op, left, right } = expr else { continue };
            if !matches!(op, Op::Greater | Op::GreaterEqual) {
                continue;
            }
            let E::Literal(Literal::F32(threshold)) = fun.expressions[*right] else {
                continue;
            };
            let E::AccessIndex { base, index } = fun.expressions[*left] else {
                continue;
            };
            // Unwrap any Load chain, then require the origin to be a
            // textureLoad of a named binding.
            let Some(image) = texture_origin(fun, base) else {
                continue;
            };
            let E::GlobalVariable(gh) = fun.expressions[image] else {
                continue;
            };
            let Some(name) = module.global_variables[gh].name.clone() else {
                continue;
            };
            out.push(ThresholdGate { component: index, source_texture: name, threshold });
        }
    }
    out
}

/// naga parse with the failure naming the function under test, so a parse
/// error cannot be mistaken for "no gates found".
fn wgsl_parse(src: &str, fn_name: &str) -> wgpu::naga::Module {
    wgpu::naga::front::wgsl::parse_str(src).unwrap_or_else(|e| {
        panic!(
            "{fn_name}: WGSL failed to parse, so no gate \
                                     analysis was performed: {e}"
        )
    })
}

/// Fact 3, now STRUCTURAL: post.wgsl gates motion blur on the validity channel
/// of the velocity texture - the very channel fact 2 measures as always zero -
/// and this pins that coupling by meaning. Renaming, reformatting or
/// re-wrapping the comparison keeps this green (it should: semantics did not
/// change); moving the gate to another component, another texture, or dropping
/// it breaks here rather than in production pixels.
#[test]
fn the_motion_gate_is_the_velocity_textures_validity_channel() {
    let src = include_str!("../src/shaders/post.wgsl");
    let gates = threshold_gates(src, "fs_motion_blur");
    assert!(
        !gates.is_empty(),
        "no f32-threshold gate found in fs_motion_blur by the structural \
         analyzer - either the blur is no longer gated at all (then motion \
         blur's dead-for-production status must be re-derived and ADR-0022 \
         item 18 updated) or the analyzer cannot see the guard, which would \
         make this test vacuous"
    );
    for gate in &gates {
        assert_eq!(
            (gate.source_texture.as_str(), gate.component),
            ("input_b", 2),
            "fs_motion_blur gate {gate:?} is not the velocity texture's \
             validity channel (input_b component 2); item 18's proof rests on \
             the gate reading THAT channel, which extract_frame leaves cleared"
        );
        assert!(
            gate.threshold > 0.0 && gate.threshold < 1.0,
            "validity threshold {gate:?} is outside (0,1), so the flag is no \
             longer a 0/1 validity bit and the 0-of-N-texels-set measurement \
             in this file needs re-deriving"
        );
    }
    assert_eq!(
        gates.len(),
        1,
        "expected exactly one f32-threshold gate in fs_motion_blur, got {gates:?} \
         - a second gate means the pass now has another unconditional path and \
         the identity-copy claim needs re-measuring"
    );
}

// ————————————————— control: the analyzer must be able to FAIL —————————————————

/// Smallest shaders that declare the same binding shapes as post.wgsl, so the
/// analyzer can be pointed at a WRONG channel and a WRONG texture. Without
/// these, "the gate is input_b component 2" is an assertion nobody has seen
/// fail.
#[test]
fn control_gate_analyzer_is_sensitive_to_channel_texture_and_spelling() {
    let preamble = "@group(1) @binding(0) var input_a: texture_2d<f32>;\n\
                    @group(2) @binding(0) var input_b: texture_2d<f32>;\n";

    // Same semantics as production, different spelling: renamed local,
    // parenthesized comparison, no `let` for the threshold.
    let renamed = format!(
        "{preamble}fn probe(px: vec2<i32>) -> f32 {{ let q = textureLoad(input_b, px, 0); \
         if ((q.z > 0.5)) {{ return 1.0; }} return 0.0; }}"
    );
    let found = threshold_gates(&renamed, "probe");
    assert_eq!(
        found.len(),
        1,
        "a reformatted but semantically identical gate must still be found"
    );
    assert_eq!(
        found[0],
        ThresholdGate { component: 2, source_texture: "input_b".into(), threshold: 0.5 }
    );

    // WRONG CHANNEL: the alpha component instead of validity. Production text
    // is unchanged in shape, so only a structural check can tell these apart.
    let wrong_channel = format!(
        "{preamble}fn probe(px: vec2<i32>) -> f32 {{ let vd = textureLoad(input_b, px, 0); \
         if (vd.w > 0.5) {{ return 1.0; }} return 0.0; }}"
    );
    let gates = threshold_gates(&wrong_channel, "probe");
    assert_eq!(gates.len(), 1, "the wrong-channel gate must still be found");
    assert_eq!(gates[0].component, 3);
    assert_ne!(
        (gates[0].source_texture.as_str(), gates[0].component),
        ("input_b", 2),
        "the analyzer reported an input_b.2 gate for a shader gating on .w"
    );

    // WRONG TEXTURE: gating on the color input rather than velocity.
    let wrong_texture = format!(
        "{preamble}fn probe(px: vec2<i32>) -> f32 {{ let cd = textureLoad(input_a, px, 0); \
         if (cd.z > 0.5) {{ return 1.0; }} return 0.0; }}"
    );
    let gates = threshold_gates(&wrong_texture, "probe");
    assert_eq!(gates[0].source_texture, "input_a");
    assert_ne!(gates[0].source_texture, "input_b");

    // NO GATE AT ALL: the analyzer must find nothing rather than invent the
    // shape it expects.
    let ungated = format!(
        "{preamble}fn probe(px: vec2<i32>) -> f32 {{ let vd = textureLoad(input_b, px, 0); \
         return vd.z; }}"
    );
    assert!(
        threshold_gates(&ungated, "probe").is_empty(),
        "an ungated shader must yield zero gates - finding one here would mean \
         the analyzer is pattern-matching expectation, not code"
    );

    // ENTRY-POINT SHAPE. Production's fs_motion_blur is a `@fragment` entry
    // point, and naga keeps those OUTSIDE module.functions: a first version of
    // this analyzer passed every plain-helper control above while finding zero
    // gates in the real shader. The entry-point path is pinned here so that
    // cannot regress into a silently-empty analysis.
    let entry_point = concat!(
        "@group(1) @binding(0) var input_a: texture_2d<f32>;\n",
        "@group(2) @binding(0) var input_b: texture_2d<f32>;\n",
        "struct FsIn { @builtin(position) pos: vec4<f32> }\n",
        "@fragment\n",
        "fn probe(in: FsIn) -> @location(0) vec4<f32> {\n",
        "    let px = vec2<i32>(i32(in.pos.x), i32(in.pos.y));\n",
        "    let vd = textureLoad(input_b, px, 0);\n",
        "    if (vd.z > 0.5) { return vec4<f32>(1.0); }\n",
        "    return vec4<f32>(0.0);\n",
        "}\n",
    );
    let gates = threshold_gates(entry_point, "probe");
    assert_eq!(
        gates.len(),
        1,
        "an entry-point gate must be found; naga stores entry_points \
         separately from functions"
    );
    assert_eq!(gates[0].component, 2);
    assert_eq!(gates[0].source_texture, "input_b");

    // INTEGER comparisons (steps > 1) are NOT validity gates and must not be
    // collected: fs_motion_blur legitimately contains them.
    let int_gate = format!(
        "{preamble}fn probe(steps: i32) -> f32 {{ if (steps > 1) {{ return 1.0; }} return 0.0; }}"
    );
    assert!(
        threshold_gates(&int_gate, "probe").is_empty(),
        "an i32 step-count comparison must not be read as a validity gate"
    );
}
