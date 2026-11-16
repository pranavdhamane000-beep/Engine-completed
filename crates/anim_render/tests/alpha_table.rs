//! ADR-0022 item 20: the alpha-kind table must have ONE source of truth.
//! instance.rs pins {0=ALPHA_TEST, 1=STRAIGHT, 2=PREMULTIPLIED, 3=ADDITIVE} and
//! claimed the kinds are "the shader dispatch table shared with the WGSL
//! files"; scene.wgsl disproved it - it decoded the band [2.5, 3.5) (kind 3.0 =
//! ADDITIVE) as straight rgb*a and never decoded kind 1.0 at all, while
//! ordered_2d.wgsl and transparent.wgsl decoded [0.5, 1.5) correctly. Latent
//! today only because straight/additive items happen to route to those two
//! passes.
//!
//! The repair made the WGSL constant block GENERATED from the Rust table
//! (`alpha_kind::wgsl_consts`, prepended at module creation in passes/mod.rs)
//! and this file pinned it four ways.
//!
//! WP22 TIER 3 rewrote the CHECKER, because the checker itself had three of
//! the defects it was supposed to catch:
//!
//!   * it carried a hand-typed `KIND_NAMES: [(&str, f32); 4]` table resolving
//!     the band operands - the FOURTH copy of the very table item 20 had just
//!     consolidated, and the one copy a table change would not touch. This was
//!     LIVE, not latent: with the 0.5 tolerance, editing
//!     `alpha_kind::PREMULTIPLIED` to 2.5 leaves the resolved band centered on
//!     the stale 2.0 and the suite stays green (control
//!     `control_operand_values_track_the_live_rust_constants` now pins the
//!     expectation to the live constant instead).
//!   * `src.find("in.flags.x >=")` took the FIRST match in the file. Measured
//!     on today's shaders this was CORRECT BY LUCK: each of the three contains
//!     exactly one occurrence, so the first match was the real guard. Any
//!     comment quoting the guard - a review note, a reformatting TODO, the
//!     item-20 postmortem itself - outranks the code and the check silently
//!     evaluates prose. Latent today, fatal the day someone writes the
//!     sentence (control `control_comments_cannot_hijack_or_satisfy_the_scan`).
//!   * exact-whitespace string asserts (`"in.flags.x >= ALPHA_KIND_STRAIGHT"`)
//!     die on a reformat and survive a semantic change: they test the text, not
//!     the shader.
//!
//! Now: comments are stripped, the guard is matched on TOKENS (any
//! whitespace/parenthesization), operand values resolve through
//! `alpha_kind::*` LIVE, and the whole parser is exercised against synthetic
//! shader sources - including the pre-fix band that produced the original
//! divergence, and the decoy-comment case that used to defeat it.

use anim_render::instance::alpha_kind;

/// One resolved `flags.x` comparison band.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Band {
    lo: f64,
    hi: f64,
    /// True when BOTH operands are derived from a generated `ALPHA_KIND_*`
    /// name rather than a hand-typed numeric literal.
    named: bool,
}

impl Band {
    fn center(&self) -> f64 {
        (self.lo + self.hi) / 2.0
    }
}

/// Remove `//` line comments and `/* */` block comments, preserving line
/// structure. Without this, any prose that mentions the guard text outranks the
/// guard itself.
fn strip_comments(src: &str) -> String {
    let chars: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if chars[i] == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i += 2;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// Split into WGSL-ish tokens in ONE pass. `.` inside `in.flags.x` is
/// preserved so the access chain stays a single token.
///
/// Sequential `String::replace` calls cannot do this: replacing `>=` and then
/// `>` re-splits the token it just produced (measured: the first version of
/// this function yielded ["in.flags.x", ">", "=", "2.5", ...] and every band
/// assertion failed on a well-formed shader). Two-character operators must be
/// matched before their one-character prefixes.
fn tokenize(src: &str) -> Vec<String> {
    let bytes = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if c.is_whitespace() || matches!(c, '(' | ')' | '{' | '}' | '[' | ']' | ';' | ',') {
            i += 1;
            continue;
        }
        if let Some(two) = src.get(i..i + 2) {
            if matches!(two, "&&" | ">=" | "<=" | "!=") {
                out.push(two.to_string());
                i += 2;
                continue;
            }
        }
        if matches!(c, '<' | '>' | '+' | '-' | '*' | '/' | '=' | '!') {
            out.push(c.to_string());
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() {
            let ch = bytes[i] as char;
            if ch.is_ascii_alphanumeric() || ch == '_' || ch == '.' {
                i += 1;
            } else {
                break;
            }
        }
        if i == start {
            // Non-ASCII or unrecognized byte: skip it rather than slice it.
            i += 1;
            continue;
        }
        if let Some(word) = src.get(start..i) {
            out.push(word.to_string());
        }
    }
    out
}

/// Resolve one band operand. Returns (value, next_token_index, named), where
/// `named` records that the operand was written as a generated `ALPHA_KIND_*`
/// identifier rather than a numeric literal - the distinction IS the contract
/// under test, so a band whose numbers merely HAPPEN to match is still reported
/// as unnamed. Names resolve through the LIVE Rust table: that is the whole
/// point of this file, so a local copy here would recreate the defect.
fn resolve_operand(toks: &[String], pos: usize) -> Option<(f64, usize, bool)> {
    let base_tok = toks.get(pos)?.as_str();
    let mut value = match base_tok {
        "ALPHA_KIND_ALPHA_TEST" => f64::from(alpha_kind::ALPHA_TEST),
        "ALPHA_KIND_STRAIGHT" => f64::from(alpha_kind::STRAIGHT),
        "ALPHA_KIND_PREMULTIPLIED" => f64::from(alpha_kind::PREMULTIPLIED),
        "ALPHA_KIND_ADDITIVE" => f64::from(alpha_kind::ADDITIVE),
        other => other.parse::<f64>().ok()?,
    };
    let named = !base_tok.parse::<f64>().is_ok();
    let mut next = pos + 1;
    if let (Some(sign), Some(margin)) = (toks.get(next), toks.get(next + 1)) {
        if (sign == "-" || sign == "+") && margin != "&&" {
            if let Ok(m) = margin.parse::<f64>() {
                value = if sign == "-" { value - m } else { value + m };
                next += 2;
            }
        }
    }
    Some((value, next, named))
}

/// Every `expr >= LO && expr < HI` band in the source, where `expr` is any
/// access chain ending in `.flags.x`.
fn bands(src: &str) -> Vec<Band> {
    let toks = tokenize(&strip_comments(src));
    let mut found = Vec::new();
    let mut i = 0;
    while i + 2 < toks.len() {
        let is_access = toks[i].ends_with(".flags.x");
        if is_access && toks[i + 1] == ">=" {
            if let Some((lo, mut p, named_lo)) = resolve_operand(&toks, i + 2) {
                // expect: [&&] <access> < [hi]
                if toks.get(p).map(String::as_str) == Some("&&") {
                    p += 1;
                }
                if p + 2 < toks.len() && toks[p].ends_with(".flags.x") && toks[p + 1] == "<"
                {
                    if let Some((hi, _, named_hi)) = resolve_operand(&toks, p + 2) {
                        found.push(Band { lo, hi, named: named_lo && named_hi });
                    }
                }
            }
        }
        i += 1;
    }
    found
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
    let expected = f64::from(alpha_kind::STRAIGHT);
    for (name, src) in shaders() {
        let all = bands(src);
        assert!(
            !all.is_empty(),
            "{name}: no `flags.x` decode band found by the token parser - if the \
             guard changed shape, teach the parser rather than trusting a green \
             run (a checker that finds nothing reports success)"
        );
        let straight = all.iter().filter(|b| (b.center() - expected).abs() < 0.5);
        assert!(
            straight.count() >= 1,
            "{name}: bands {:?} none centered on STRAIGHT={expected}; the item-20 \
             divergence is exactly a shader whose straight band centers elsewhere",
            all.iter().map(|b| (b.lo, b.hi)).collect::<Vec<_>>()
        );
    }
}

/// The decode band must be expressed through the GENERATED NAMES. A numeric
/// band is legal WGSL but is the second source of truth that diverged once.
#[test]
fn decode_bands_reference_generated_names_not_literals() {
    for (name, src) in shaders() {
        for band in bands(src) {
            assert!(
                band.named,
                "{name}: band [{}, {}] is written with numeric literals; the \
                 table is GENERATED by wgsl_consts() so guards must name it \
                 (ADR-0022 item 20)",
                band.lo, band.hi
            );
        }
        assert!(
            !strip_comments(src)
                .lines()
                .any(|l| l.trim_start().starts_with("const ALPHA_KIND")),
            "{name}: the table is GENERATED by wgsl_consts(); a local const in \
             the shader file is a second source of truth"
        );
    }
}

/// The generated WGSL header must carry exactly the Rust table values.
/// Compile-red at HEAD (wgsl_consts did not exist).
#[test]
fn generated_wgsl_header_matches_the_rust_constants() {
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

/// CPU-side WGSL validation: header + source, concatenated exactly as
/// passes/mod.rs builds them, must parse through naga.
#[test]
fn generated_header_and_shader_sources_parse_as_wgsl() {
    let header = alpha_kind::wgsl_consts();
    for (name, src) in shaders() {
        let combined = format!("{header}\n{src}");
        wgpu::naga::front::wgsl::parse_str(&combined)
            .unwrap_or_else(|e| panic!("{name}: generated WGSL failed to parse: {e}"));
    }
}

// ————————————————————— controls: the parser must be able to FAIL

/// The historical defect, reproduced from text: scene.wgsl's pre-fix band
/// decoded kind 3.0 as straight. The parser must measure 3.0, or every
/// assertion above is certifying a scanner that cannot see the bug it exists
/// for.
#[test]
fn control_parser_detects_the_original_scene_wgsl_divergence() {
    let prefix = "
fn main(in: In) -> Color {
    var color = in.color;
    if (in.flags.x >= 2.5 && in.flags.x < 3.5) {
        color.rgb = color.rgb * color.a;
    }
    return color;
}";
    let found = bands(prefix);
    assert_eq!(found.len(), 1, "the pre-fix band must be found");
    assert!(
        (found[0].center() - 3.0).abs() < f64::EPSILON,
        "pre-fix band must center on ADDITIVE (3.0), got {}",
        found[0].center()
    );
    assert!(!found[0].named, "a numeric band is the second-source authoring style");
    // and it must NOT pass the straight-decode assertion:
    assert!(
        (found[0].center() - f64::from(alpha_kind::STRAIGHT)).abs() >= 0.5,
        "the divergence the item-20 test exists to catch now centers on \
         STRAIGHT, which means the tolerance is too wide to detect anything"
    );
}

/// Whitespace, indentation and parentheses are not semantics: a correctly
/// reformatted guard must still parse, which the exact-string asserts this
/// replaced could not survive.
#[test]
fn control_parser_is_whitespace_and_paren_insensitive() {
    let reformatted = "
    if   (  in.flags.x
             >=   ALPHA_KIND_STRAIGHT - 0.5
             &&   in.flags.x < ALPHA_KIND_STRAIGHT +   0.5  ) { }";
    let found = bands(reformatted);
    assert_eq!(found.len(), 1, "a reformatted correct guard must still be found");
    assert!(found[0].named);
    assert!((found[0].center() - 1.0).abs() < f64::EPSILON);
}

/// THE HIJACK CASE: the old scanner took the first `in.flags.x >=` in the file,
/// so a mention in a comment outranked the real guard. A comment must be
/// invisible, and a decoy above the guard must not displace it.
#[test]
fn control_comments_cannot_hijack_or_satisfy_the_scan() {
    let with_decoy_above = "
// the old guard read: if (in.flags.x >= 0.5 && in.flags.x < 1.5) { rgb*=a }
fn f(in: In) {
    if (in.flags.x >= ALPHA_KIND_STRAIGHT - 0.5 && in.flags.x < ALPHA_KIND_STRAIGHT + 0.5) { }
}";
    let found = bands(with_decoy_above);
    assert_eq!(found.len(), 1, "exactly the real guard may be found");
    assert!(found[0].named, "the comment's numeric band must not be parsed");

    let comment_only = "// if (in.flags.x >= ALPHA_KIND_STRAIGHT - 0.5 && in.flags.x < ALPHA_KIND_STRAIGHT + 0.5)";
    assert!(
        bands(comment_only).is_empty(),
        "a guard that exists only in a comment proves nothing; a parser that \
         finds one reports success without a shader"
    );
}

/// Operand values come from the LIVE Rust table. This is what the deleted
/// `KIND_NAMES` copy broke: it resolved against a local list, so a table change
/// could not move the expectation.
#[test]
fn control_operand_values_track_the_live_rust_constants() {
    let src = "if (in.flags.x >= ALPHA_KIND_PREMULTIPLIED - 0.5 && in.flags.x < ALPHA_KIND_PREMULTIPLIED + 0.5) { }";
    let found = bands(src);
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].center(),
        f64::from(alpha_kind::PREMULTIPLIED),
        "band center must equal the live alpha_kind::PREMULTIPLIED, not a copy"
    );
    assert_eq!(found[0].lo, f64::from(alpha_kind::PREMULTIPLIED) - 0.5);
    assert_eq!(found[0].hi, f64::from(alpha_kind::PREMULTIPLIED) + 0.5);
}

/// Tokenizer contract, pinned because the first implementation silently
/// produced `">", "="` from `">="` (a replace chain re-splitting its own
/// output) and every band assertion then failed against valid shaders. If this
/// ever regresses it fails here, naming the cause, rather than as "no decode
/// band found" in an unrelated shader test.
#[test]
fn control_tokenizer_keeps_two_char_operators_intact() {
    let t = tokenize("if (in.flags.x >= 2.5 && in.flags.x < 3.5) { }");
    assert_eq!(t, vec!["if", "in.flags.x", ">=", "2.5", "&&", "in.flags.x", "<", "3.5"]);
    assert_eq!(bands("if (in.flags.x >= 2.5 && in.flags.x < 3.5) { }").len(), 1);
    // `<=` must not become `<` `=` either.
    assert_eq!(tokenize("a <= b >= c"), vec!["a", "<=", "b", ">=", "c"]);
}
