//! WP22 Tier 3 (ADR-0023): a `*VERSION` constant is a compatibility CLAIM. If
//! nothing writes it into a record and nothing compares it, the claim is
//! theatre - and worse than absent, because it reads like coverage.
//!
//! Nine constants in this workspace were exactly that when measured
//! (`ADAPTIVE_FRAMING`, `ARC_PAN`, `CRANE`, `HANDHELD`, `RACK_FOCUS`,
//! `WHIP_PAN`, `EASING_ALGORITHM`, `IMPORTER`, `RANDOM_ALGORITHM`), plus a
//! tenth - `VISEME_SET_VERSION` - whose only "reference" was a `pub use`
//! re-export. `ARC_PAN`/`CRANE` were bumped 1 -> 2 in ADR-0022 T2.c with the
//! stated purpose of making pre-v2 documents detectable, and were written into
//! no record, so the detectability the bump claimed did not exist (ADR-0022
//! named debt 6, closed here by removal + this guard rather than by faking a
//! reader).
//!
//! The two rules that make this check meaningful are both things a naive
//! scanner gets wrong, so each has a control:
//!   * comments are stripped, otherwise prose naming a constant counts as a
//!     reference (and every deletion note in this workspace names the constant
//!     it removed);
//!   * `use` statements are stripped, otherwise a re-export counts as a
//!     reference and `VISEME_SET_VERSION` looks used while no code reads it.

use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("anim_core lives at crates/<name>")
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

/// Remove whole `use ...;` statements (including multi-line brace lists). A
/// re-export is not a read: it moves a name, it does not consume its value.
fn strip_use_statements(src: &str) -> String {
    let mut out = src.to_string();
    while let Some(start) = find_use_start(&out) {
        // A `use` with no terminating semicolon is malformed; stop rather than
        // spin on the same offset forever.
        let Some(rel_end) = out[start..].find(';') else { break };
        out.replace_range(start..start + rel_end + 1, "");
    }
    out
}

fn find_use_start(text: &str) -> Option<usize> {
    let b = text.as_bytes();
    let mut idx = 0usize;
    while idx < b.len() {
        let line_start = idx;
        let mut j = line_start;
        while j < b.len() && (b[j] as char).is_whitespace() && b[j] != b'\n' {
            j += 1;
        }
        let rest = &text[j..];
        let is_use = rest.starts_with("use ")
            || rest.starts_with("pub use ")
            || rest.starts_with("pub(crate) use ");
        if is_use {
            return Some(line_start);
        }
        let nl = text[idx..].find('\n')?;
        idx += nl + 1;
    }
    None
}

/// `NAME` -> declared in this file. Matches `const SOME_VERSION: u32 = 1;`
/// (and the non-pub form) on comment-stripped text.
fn version_declarations(text: &str) -> Vec<String> {
    let re_body = strip_comments(text);
    let mut names = Vec::new();
    for line in re_body.lines() {
        let t = line.trim_start();
        let Some(rest) = t.strip_prefix("pub const ").or_else(|| t.strip_prefix("const "))
        else {
            continue;
        };
        let Some(eq) = rest.find('=') else { continue };
        let head = rest[..eq].trim();
        let name = head.split(':').next().unwrap_or("").trim().to_string();
        let looks_like_version = name.contains("VERSION")
            && name
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
            && !name.is_empty();
        let is_integer = head.contains(": u8")
            || head.contains(": u16")
            || head.contains(": u32")
            || head.contains(": u64")
            || head.contains(": usize");
        if looks_like_version && is_integer {
            names.push(name);
        }
    }
    names
}

fn is_ident_byte(b: u8) -> bool {
    b == b'_' || b.is_ascii_alphanumeric()
}

/// Whole-word occurrences of `needle` in `hay`. Plain `str::matches` is WRONG
/// here: `SET_VERSION` is a substring of `VISEME_SET_VERSION`, so a substring
/// count lets one constant mark another as consumed and the check would pass on
/// dead surface.
fn count_word(hay: &str, needle: &str) -> usize {
    let hb = hay.as_bytes();
    let mut n = 0usize;
    let mut pos = 0usize;
    while let Some(rel) = hay[pos..].find(needle) {
        let start = pos + rel;
        let end = start + needle.len();
        let before_ok = start == 0 || !is_ident_byte(hb[start - 1]);
        let after_ok = end >= hb.len() || !is_ident_byte(hb[end]);
        if before_ok && after_ok {
            n += 1;
        }
        pos = end;
    }
    n
}

/// Version constants declared in `files` that have NO consumer: zero whole-word
/// occurrences outside the declaration, over comment-stripped and
/// use-stripped text.
fn unreferenced_versions(files: &[(String, String)]) -> (Vec<String>, Vec<String>) {
    let prepared: Vec<(String, String)> = files
        .iter()
        .map(|(p, t)| (p.clone(), strip_use_statements(&strip_comments(t))))
        .collect();
    let mut declared = Vec::new();
    let mut dead = Vec::new();
    for (path, text) in files {
        for name in version_declarations(text) {
            declared.push(format!("{path}::{name}"));
            let mut refs = 0usize;
            for (_, clean) in &prepared {
                let occurrences = count_word(clean, &name);
                let decl_lines = clean
                    .lines()
                    .filter(|l| {
                        let t = l.trim_start();
                        (t.starts_with("pub const ") || t.starts_with("const "))
                            && count_word(t, &name) > 0
                    })
                    .count();
                refs += occurrences.saturating_sub(decl_lines);
            }
            if refs == 0 {
                dead.push(name);
            }
        }
    }
    (dead, declared)
}

fn workspace_sources() -> Vec<(String, String)> {
    let root = repo_root();
    let mut files = Vec::new();
    let mut stack = vec![root.join("crates")];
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
            let text = std::fs::read_to_string(&path).expect("read");
            let rel = path
                .strip_prefix(&root)
                .unwrap_or(&path)
                .display()
                .to_string()
                .replace('\\', "/");
            files.push((rel, text));
        }
    }
    // Tooling counts as a consumer: a gate step that compares a version is a
    // real reader, so excluding scripts would push toward re-adding ceremony.
    let gate = root.join("tools/verify_release.ps1");
    if let Ok(text) = std::fs::read_to_string(&gate) {
        files.push(("tools/verify_release.ps1".to_string(), text));
    }
    files
}

#[test]
fn no_version_constant_is_declared_without_a_consumer() {
    let files = workspace_sources();
    let (dead, declared) = unreferenced_versions(&files);

    // ANCHORS, not a head-count. An earlier draft asserted `declared >= 25`,
    // which came from a pre-deletion measurement and became false the moment
    // this commit removed 13 reader-less constants - a threshold that moves
    // with the fix is a trap. Two stable checks instead: the traversal must
    // reach known files, and known-live constants must be discovered.
    let paths: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
    for expected in [
        "crates/anim_project/src/document.rs",
        "crates/anim_sim/src/state.rs",
        "crates/anim_commands/src/envelope.rs",
    ] {
        assert!(
            paths.contains(&expected),
            "the scan did not read {expected} (paths seen: {:?}) - separator \
             handling or traversal is broken, which would make every verdict \
             below vacuous",
            &paths[..paths.len().min(3)]
        );
    }
    for name in [
        "PROJECT_SCHEMA_VERSION",
        "SIM_ALGORITHM_VERSION",
        "SIMULATION_INPUT_VERSION",
        "ROOT_MOTION_ALGORITHM_VERSION",
        "COMMAND_SCHEMA_VERSION",
    ] {
        assert!(
            declared.iter().any(|d| d.ends_with(&format!("::{name}"))),
            "the detector did not discover `{name}`, which is certainly \
             declared in this workspace - the scanner is under-reading, so an \
             empty `dead` list would mean nothing"
        );
    }
    assert!(
        declared.len() >= 15,
        "only {} version constants discovered; the five anchors above passed, \
         so the scan is partial in some other direction",
        declared.len()
    );
    assert!(
        declared.len() - dead.len() >= declared.len() * 8 / 10,
        "only {} of {} version constants have consumers; a detector that calls \
         most of the tree dead is broken, not informative (dead: {dead:?})",
        declared.len() - dead.len(),
        declared.len()
    );
    assert!(
        dead.is_empty(),
        "these `*VERSION` constants are declared and never consumed - written \
         into no record and compared by nothing, so they advertise a \
         compatibility guarantee that cannot act. Either record the version in \
         the artifact it describes AND read it at the boundary, or delete it and \
         keep the history in prose (ADR-0023): {dead:?}"
    );
}

/// Every rule above is a claim about the SCANNER too. Each control is a
/// one-file workspace whose correct verdict is known.
#[test]
fn control_verdicts_for_written_reexported_and_commented_versions() {
    let written = vec![(
        "a.rs".to_string(),
        "pub const THING_VERSION: u32 = 2;\nfn f() { let v = THING_VERSION; }\n"
            .to_string(),
    )];
    let (dead, declared) = unreferenced_versions(&written);
    assert_eq!(declared.len(), 1, "the declaration must be discovered");
    assert!(dead.is_empty(), "a constant whose value is read is not dead: {dead:?}");

    // The VISEME_SET_VERSION case: re-exported, never read.
    let reexported = vec![
        ("a.rs".to_string(), "pub const SET_VERSION: u32 = 1;\n".to_string()),
        (
            "b.rs".to_string(),
            "pub use crate::a::{ITEM, SET_VERSION};\npub fn item() {}\n".to_string(),
        ),
    ];
    let (dead, declared) = unreferenced_versions(&reexported);
    assert_eq!(declared.len(), 1);
    assert_eq!(
        dead,
        vec!["SET_VERSION".to_string()],
        "a `pub use` moves a name, it does not consume a value - counting it \
         as a reference is how VISEME_SET_VERSION looked used"
    );

    // Prose must not count as a reader (every deletion note in this workspace
    // names the constant it removed).
    let commented = vec![(
        "a.rs".to_string(),
        "pub const DOC_VERSION: u32 = 1;\n// DOC_VERSION was removed, see ADR-0023\n"
            .to_string(),
    )];
    let (dead, _) = unreferenced_versions(&commented);
    assert_eq!(
        dead,
        vec!["DOC_VERSION".to_string()],
        "a comment naming a constant is not a consumer"
    );

    // A comparison at a boundary IS a consumer.
    let compared = vec![(
        "a.rs".to_string(),
        "pub const EDGE_VERSION: u32 = 3;\nfn g(v: u32) -> bool { v == EDGE_VERSION }\n"
            .to_string(),
    )];
    let (dead, _) = unreferenced_versions(&compared);
    assert!(dead.is_empty(), "a compared version must not be reported dead: {dead:?}");

    // SUBSTRING TRAP: `SET_VERSION` must not count as consumed merely because
    // another constant's NAME contains it (VISEME_SET_VERSION). This is why the
    // counter is word-boundary based rather than `str::matches`.
    let nested = vec![(
        "a.rs".to_string(),
        "pub const VISEME_SET_VERSION: u32 = 1;\npub const SET_VERSION: u32 = 2;\n"
            .to_string(),
    )];
    let (mut dead, declared) = unreferenced_versions(&nested);
    assert_eq!(declared.len(), 2, "both declarations must be discovered");
    dead.sort();
    assert_eq!(
        dead,
        vec!["SET_VERSION".to_string(), "VISEME_SET_VERSION".to_string()],
        "neither is consumed; a substring match would have marked one alive"
    );

    // Non-version and non-integer constants are out of scope.
    let unrelated = vec![(
        "a.rs".to_string(),
        "pub const MAX_NODES: u32 = 9;\npub const KIND_LABEL: &str = \"x_VERSION\";\n"
            .to_string(),
    )];
    let (dead, declared) = unreferenced_versions(&unrelated);
    assert!(declared.is_empty(), "a non-VERSION const is out of scope: {declared:?}");
    assert!(dead.is_empty());
}
