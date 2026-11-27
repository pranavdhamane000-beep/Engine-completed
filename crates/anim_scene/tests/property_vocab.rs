//! WP22 Tier 3 (ADR-0023): the scene property NAMES are the document wire
//! format, and they must have exactly one home.
//!
//! `anim_scene::hierarchy` declares `PROPERTY_*` constants and every lookup in
//! the crate used them - except `evaluator.rs`, which passed `"z"`, `"opacity"`
//! and `"visible"` as literals into the layer-override helpers. That compiles
//! forever. The day a `PROPERTY_*` value changes (a rename is a format change,
//! and format changes are exactly what this project versions), the authored
//! documents move with the constant while the evaluator's override lookups stay
//! behind: overrides silently stop applying, and nothing fails - the node keeps
//! its own track value, which looks like a plausible animation result rather
//! than a bug.
//!
//! Three checks, in the order that makes each one meaningful:
//!   1. the wire names are PINNED by value, so changing one is a deliberate act
//!      that has to pass here first;
//!   2. the names may be WRITTEN only where they are declared, which is what
//!      removes the drift channel;
//!   3. the detector from (2) is proven against synthetic sources carrying both
//!      the violation and the compliant form, so a broken scanner cannot report
//!      universal compliance (the failure mode this whole tier keeps hitting).

use std::path::{Path, PathBuf};

/// The wire names, in one list so the pin and the scan cannot disagree.
const WIRE_NAMES: &[(&str, &str)] = &[
    ("PROPERTY_TRANSLATION_X", "translation_x"),
    ("PROPERTY_TRANSLATION_Y", "translation_y"),
    ("PROPERTY_ROTATION", "rotation"),
    ("PROPERTY_SCALE_X", "scale_x"),
    ("PROPERTY_SCALE_Y", "scale_y"),
    ("PROPERTY_Z", "z"),
    ("PROPERTY_OPACITY", "opacity"),
    ("PROPERTY_VISIBLE", "visible"),
    ("PROPERTY_CAMERA", "camera"),
    ("PROPERTY_CAMERA_ZOOM", "camera_zoom"),
    ("PROPERTY_CEL", "cel"),
];

fn repo_root() -> PathBuf {
    // tests/ -> crate root -> crates/ -> workspace root
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("anim_scene lives at crates/<name>")
        .to_path_buf()
}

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

/// Functions whose property-name argument IS a document lookup. This list, not
/// "any occurrence of the string", is the rule: three sites in the workspace
/// carry `"rotation"` as an ERROR LABEL or diagnostic context
/// (`anim_camera/src/params.rs:74`, `anim_character/src/pose/mod.rs:58`,
/// `anim_render/src/camera.rs:70`), and ADR-0022's Tier-3 audit called those
/// "literals bypassing the hierarchy consts". They are not - a drifted label
/// makes a message inaccurate, while a drifted LOOKUP key makes authored
/// overrides stop applying. A check that flags the first kind gets silenced and
/// then stops guarding the second.
const LOOKUP_CALLS: &[&str] = &[
    "float_property(",
    "bool_property(",
    "override_or(",
    "override_bool_or(",
    "override_int_or(",
    "layer_override_value(",
    "evaluate_property(",
    ".properties.get(",
    "get_property(",
];

/// Text of each lookup call's argument list plus the line where the call
/// begins. Scans the WHOLE text (not line by line) with paren depth counting,
/// so an argument wrapped onto its own line cannot evade the rule - the
/// original per-line version could, which is precisely the quiet hole this file
/// exists to close.
fn lookup_call_spans(src: &str) -> Vec<(usize, String)> {
    let mut spans = Vec::new();
    // Line number of every byte offset, computed once.
    let mut line_starts = vec![0usize];
    for (idx, ch) in src.char_indices() {
        if ch == '\n' {
            line_starts.push(idx + 1);
        }
    }
    let line_of = |offset: usize| -> usize {
        match line_starts.binary_search(&offset) {
            Ok(i) => i + 1,
            Err(0) => 1,
            Err(i) => i,
        }
    };
    for call in LOOKUP_CALLS {
        let mut from = 0usize;
        while let Some(rel) = src[from..].find(call) {
            let open = from + rel + call.len() - 1; // byte index of '('
            let mut depth = 0usize;
            let mut body = String::new();
            let mut closed = false;
            for (offset, ch) in src[open..].char_indices() {
                let abs = open + offset;
                match ch {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            closed = true;
                            break;
                        }
                    }
                    _ => body.push(ch),
                }
                // Guard against scanning to EOF on a malformed/never-closed
                // match; that would swallow unrelated literals.
                if abs - open > 4000 {
                    break;
                }
            }
            if closed {
                spans.push((line_of(open), body));
            }
            from = open + 1;
        }
    }
    spans
}

/// Every wire-name string literal used as an argument to a lookup call, with
/// its line number. Comments are stripped first, so documentation quoting a
/// name is neither a violation nor a mask.
fn literal_wire_names(src: &str) -> Vec<(usize, &'static str)> {
    let mut hits = Vec::new();
    for (line, body) in lookup_call_spans(&strip_comments(src)) {
        for (_, name) in WIRE_NAMES {
            if body.contains(&format!("\"{name}\"")) {
                hits.push((line, *name));
            }
        }
    }
    hits
}

/// CHECK 1 — the wire format itself. These strings appear inside saved
/// `.anim.json` documents, so a change is a migration, not a refactor; the
/// sibling test in `evaluation.rs` also authors `"z"` literally, which is the
/// behavioural pin this list must keep matching.
#[test]
fn scene_property_wire_names_are_pinned() {
    use anim_scene::animation::PROPERTY_CEL;
    use anim_scene::hierarchy::{
        PROPERTY_CAMERA, PROPERTY_CAMERA_ZOOM, PROPERTY_OPACITY, PROPERTY_ROTATION,
        PROPERTY_SCALE_X, PROPERTY_SCALE_Y, PROPERTY_TRANSLATION_X, PROPERTY_TRANSLATION_Y,
        PROPERTY_VISIBLE, PROPERTY_Z,
    };
    assert_eq!(PROPERTY_TRANSLATION_X, "translation_x");
    assert_eq!(PROPERTY_TRANSLATION_Y, "translation_y");
    assert_eq!(PROPERTY_ROTATION, "rotation");
    assert_eq!(PROPERTY_SCALE_X, "scale_x");
    assert_eq!(PROPERTY_SCALE_Y, "scale_y");
    assert_eq!(PROPERTY_Z, "z");
    assert_eq!(PROPERTY_OPACITY, "opacity");
    assert_eq!(PROPERTY_VISIBLE, "visible");
    assert_eq!(PROPERTY_CAMERA, "camera");
    assert_eq!(PROPERTY_CAMERA_ZOOM, "camera_zoom");
    assert_eq!(PROPERTY_CEL, "cel");
    // And the pin list stays in sync with the crate's own declarations, so a
    // new property cannot escape this file.
    let declared = [
        PROPERTY_TRANSLATION_X,
        PROPERTY_TRANSLATION_Y,
        PROPERTY_ROTATION,
        PROPERTY_SCALE_X,
        PROPERTY_SCALE_Y,
        PROPERTY_Z,
        PROPERTY_OPACITY,
        PROPERTY_VISIBLE,
        PROPERTY_CAMERA,
        PROPERTY_CAMERA_ZOOM,
        PROPERTY_CEL,
    ];
    for value in declared {
        assert!(
            WIRE_NAMES.iter().any(|(_, n)| *n == value),
            "`{value}` is a declared PROPERTY_* constant but is missing from \
             WIRE_NAMES, so the no-literal scan below would not police it"
        );
    }
}

/// CHECK 2 — no source file may restate a wire name outside its own
/// `PROPERTY_*` declaration.
#[test]
fn wire_names_are_written_only_where_declared() {
    let root = repo_root();
    let mut offenders = Vec::new();
    let mut scanned = 0usize;
    for crate_dir in std::fs::read_dir(root.join("crates")).expect("crates/") {
        let src_dir = crate_dir.expect("crate entry").path().join("src");
        if !src_dir.is_dir() {
            continue;
        }
        let mut stack = vec![src_dir];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).expect("dir") {
                let path = entry.expect("entry").path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                    continue;
                }
                scanned += 1;
                let text = std::fs::read_to_string(&path).expect("read source");
                for (line, name) in literal_wire_names(&text) {
                    offenders.push(format!(
                        "{}:{} restates \"{name}\" instead of the PROPERTY_* constant",
                        path.strip_prefix(&root).unwrap_or(&path).display(),
                        line
                    ));
                }
            }
        }
    }
    assert!(
        scanned > 100,
        "only {scanned} source files were scanned - the sweep is not covering \
         the workspace, so an empty offender list would mean nothing"
    );
    assert!(
        offenders.is_empty(),
        "property wire names must live in exactly one place (ADR-0022 D5): \
         a literal that drifts from the constant keeps compiling while authored \
         documents and lookups disagree silently.\n{}",
        offenders.join("\n")
    );
}

/// CHECK 3 — the detector proves it can see the defect it claims to prevent,
/// and can tell a LOOKUP key from a diagnostic label.
#[test]
fn control_detector_fires_on_the_literal_it_forbids() {
    // Exactly the pattern evaluator.rs carried.
    let bad = "fn f(s: &SceneData, id: NodeId, t: &Rational) {\n    \
               let o = override_or(s, id, \"opacity\", 1.0, t).unwrap();\n}\n";
    assert_eq!(
        literal_wire_names(bad),
        vec![(2usize, "opacity")],
        "the detector missed the literal it exists to catch"
    );

    // The compliant form must produce nothing - otherwise the check is
    // unconditional and the earlier test proves nothing.
    let good = "fn f(s: &SceneData, id: NodeId, t: &Rational) {\n    \
                let o = override_or(s, id, PROPERTY_OPACITY, 1.0, t).unwrap();\n}\n";
    assert!(
        literal_wire_names(good).is_empty(),
        "a constant reference must not be flagged"
    );

    // A call wrapped across lines must NOT evade the scan (the per-line version
    // of this detector missed exactly this).
    let multiline = "fn f(s: &SceneData) {\n    let o = override_or(\n        s,\n        id,\n        \"z\",\n        1.0,\n        t,\n    ).unwrap();\n}\n";
    assert_eq!(
        literal_wire_names(multiline),
        vec![(2usize, "z")],
        "a wrapped argument list hid its literal from the scanner"
    );

    // A wire-name string used as a DIAGNOSTIC LABEL is out of scope by design
    // (see LOOKUP_CALLS): flagging it is how a real check gets silenced.
    let label = "fn f() -> RenderError {\n    RenderError::NonfiniteCamera(\"rotation\".into())\n}\n";
    assert!(
        literal_wire_names(label).is_empty(),
        "the label site must not be flagged - the rule is about lookups"
    );

    // A lookup written inside a comment is not code, and stripping comments
    // must not blind the scanner to a real call on the following line.
    let commented = "// let o = override_or(s, id, \"opacity\", 1.0, t);\n\
                     let o = float_property(node, \"visible\", true, t);\n";
    assert_eq!(
        literal_wire_names(commented),
        vec![(2usize, "visible")],
        "comment handling must ignore prose and still catch code"
    );

    // Block-comment form as well.
    let blocked =
        "/* float_property(node, \"scale_x\", 1.0, t) */\nfn g() { let x = \"camera\"; }\n";
    assert!(
        literal_wire_names(blocked).is_empty(),
        "commented lookups and unrelated bindings are not violations"
    );

    // An unclosed paren must not swallow the rest of the file.
    let broken =
        "fn f() { override_or(s, id, \"opacity\";\nfn g() { let x = \"visible\"; }\n";
    assert!(
        literal_wire_names(broken).is_empty(),
        "a malformed match must yield nothing rather than scanning to EOF"
    );
}
