//! ADR-0022 item 20: the alpha-kind table must have ONE source of
//! truth. instance.rs pins {0=ALPHA_TEST, 1=STRAIGHT, 2=PREMULTIPLIED,
//! 3=ADDITIVE} and claims the kinds are "the shader dispatch table
//! shared with the WGSL files"; scene.wgsl disproved it - it decoded
//! the band [2.5, 3.5) (kind 3.0 = ADDITIVE) as straight rgb*=a and
//! never decoded kind 1.0 at all, while ordered_2d.wgsl and
//! transparent.wgsl decoded [0.5, 1.5) correctly. Latent today only
//! because straight/additive items happen to route to those two passes.
//!
//! The repair makes the WGSL constant block GENERATED from the Rust
//! table (alpha_kind::wgsl_consts, prepended at shader-module creation
//! in passes/mod.rs) and pins it four ways: decode bands must center
//! on the table's STRAIGHT value (literal bands - the pre-fix authoring
//! style - stay detectable: the baseline red was measured through this
//! same parser), the generated header must carry exactly the Rust
//! values, the shader guards must reference the generated NAMES (not
//! duplicate table literals), and header+source concatenated exactly
//! as passes/mod.rs builds it must parse as WGSL (naga, CPU side - a
//! malformed include fails here, not only on a GPU machine).

/// The four table names as the generated header declares them, in
/// kind order.
const KIND_NAMES: [(&str, f32); 4] = [
    ("ALPHA_KIND_ALPHA_TEST", 0.0),
    ("ALPHA_KIND_STRAIGHT", 1.0),
    ("ALPHA_KIND_PREMULTIPLIED", 2.0),
    ("ALPHA_KIND_ADDITIVE", 3.0),
];

/// Evaluate one band operand: `BASE`, `BASE - m`, or `BASE + m`,
/// where BASE is a float literal or a generated ALPHA_KIND_ constant.
fn evaluate(base: &str, sign: &str, margin: &str) -> Option<f64> {
    let base = base.trim_end_matches(')');
    let v = if let Ok(f) = base.parse::<f64>() {
        f
    } else {
        f64::from(KIND_NAMES.iter().find(|(n, _)| *n == base)?.1)
    };
    if sign.is_empty() || sign == "&&" {
        return Some(v);
    }
    let m = margin.trim_end_matches(')').parse::<f64>().ok()?;
    match sign {
        "-" => Some(v - m),
        "+" => Some(v + m),
        _ => None,
    }
}

/// Center of the straight-decode band: the `in.flags.x >= EXPR &&
/// in.flags.x < EXPR` guard protecting a `color.rgb * color.a` decode.
fn straight_band_center(src: &str) -> Option<f64> {
    let pos = src.find("in.flags.x >=")?;
    let mut lo_toks = src[pos + "in.flags.x >=".len()..].split_whitespace();
    let lo = evaluate(
        lo_toks.next()?,
        lo_toks.next().unwrap_or(""),
        lo_toks.next().unwrap_or(""),
    )?;
    let hpos = src[pos..].find("in.flags.x <")?;
    let mut hi_toks = src[pos + hpos + "in.flags.x <".len()..].split_whitespace();
    let hi = evaluate(
        hi_toks.next()?,
        hi_toks.next().unwrap_or(""),
        hi_toks.next().unwrap_or(""),
    )?;
    src[pos..].contains("color.rgb * color.a").then(|| (lo + hi) / 2.0)
}

fn shaders() -> [(&'static str, &'static str); 3] {
    [
        ("scene.wgsl", include_str!("../src/shaders/scene.wgsl")),
        ("ordered_2d.wgsl", include_str!("../src/shaders/ordered_2d.wgsl")),
        ("transparent.wgsl", include_str!("../src/shaders/transparent.wgsl")),
    ]
}

#[test]
fn every_shader_decodes_the_straight_kind_at_the_rust_table_value() {
    use anim_render::instance::alpha_kind;
    let expected_center = f64::from(alpha_kind::STRAIGHT);
    for (name, src) in shaders() {
        let center = straight_band_center(src)
            .unwrap_or_else(|| panic!("{name}: no straight-decode band found"));
        assert!(
            (center - expected_center).abs() < 0.5,
            "{name} centers its STRAIGHT decode band at kind {center}; the \
             Rust table pins STRAIGHT at {expected_center} - a shader whose \
             band centers on 3.0 decodes the ADDITIVE passthrough kind as \
             straight (the item-20 divergence; measured red at baseline: \
             scene.wgsl band [2.5, 3.5))"
        );
    }
}

/// The generated WGSL header must carry exactly the Rust table values
/// - it IS the single source of truth at shader-creation time.
/// Compile-red at HEAD (wgsl_consts did not exist).
#[test]
fn generated_wgsl_header_matches_the_rust_constants() {
    use anim_render::instance::alpha_kind;
    let header = alpha_kind::wgsl_consts();
    let expected = [
        ("ALPHA_KIND_ALPHA_TEST", alpha_kind::ALPHA_TEST),
        ("ALPHA_KIND_STRAIGHT", alpha_kind::STRAIGHT),
        ("ALPHA_KIND_PREMULTIPLIED", alpha_kind::PREMULTIPLIED),
        ("ALPHA_KIND_ADDITIVE", alpha_kind::ADDITIVE),
    ];
    for (name, value) in expected {
        let line = format!("const {name}: f32 = {value:?};");
        assert!(
            header.contains(&line),
            "generated header must declare `{line}` verbatim, got:\n{header}"
        );
    }
}

/// Every alpha-decoding shader must reference the generated constant
/// NAMES inside its decode guard (not raw table literals), so a table
/// change propagates by construction.
#[test]
fn decode_guards_use_the_shared_constant_names() {
    for (name, src) in shaders() {
        assert!(
            src.contains("in.flags.x >= ALPHA_KIND_STRAIGHT"),
            "{name}: straight-decode guard must reference ALPHA_KIND_STRAIGHT"
        );
        assert!(
            !src.contains("const ALPHA_KIND"),
            "{name}: the table is GENERATED by wgsl_consts(); a local const \
             in the shader file is a second source of truth"
        );
    }
}

/// CPU-side WGSL validation: header + shader source concatenated
/// exactly as passes/mod.rs creates them must parse through naga.
#[test]
fn generated_header_and_shader_sources_parse_as_wgsl() {
    use anim_render::instance::alpha_kind;
    let header = alpha_kind::wgsl_consts();
    for (name, src) in shaders() {
        let combined = format!("{header}\n{src}");
        wgpu::naga::front::wgsl::parse_str(&combined)
            .unwrap_or_else(|e| panic!("{name}: generated WGSL failed to parse: {e}"));
    }
}
