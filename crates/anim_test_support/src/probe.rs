//! Shared WP00 probe report structures and exit handling (spec 9.3: "structured
//! probe reports"; 9.8: `ProbeReport`, `AdapterIdentity`, `BudgetSnapshot`).

//! Non-fatal findings go in `diagnostics`; prescribed struct fields stay typed.
use serde::Serialize;

#[derive(Serialize)]
pub struct ProbeReport {
    pub schema_version: u32,
    pub capability: String,
    pub success: bool,
    pub diagnostics: Vec<String>,
}

/// Adapter identity exactly as spec 9.8 declares it (signed LUID).
#[derive(Serialize, Clone, Debug)]
pub struct AdapterIdentity {
    pub luid: i64,
    pub description: String,
    pub vendor_id: u32,
    pub device_id: u32,
    pub dedicated_video_memory: u64,
}

/// DXGI budget query result (spec 9.8 `BudgetSnapshot` field order).
#[derive(Serialize, Clone, Copy, Debug, Default)]
pub struct BudgetSnapshot {
    pub budget: u64,
    pub current_usage: u64,
    pub current_reservation: u64,
    pub available_for_reservation: u64,
    pub accounted_usage: u64,
    pub effective_usage: u64,
}

impl ProbeReport {
    pub fn new(capability: &str) -> Self {
        Self {
            schema_version: 1,
            capability: capability.into(),
            success: false,
            diagnostics: Vec::new(),
        }
    }
}

/// Print the report and exit with the prescribed status (spec 9.6: nonzero on
/// unmet requirements; 0 only when every required check verified).
///
/// IT ALSO PERSISTS THE REPORT NOW, AND THAT IS A BUG FIX, NOT A FEATURE.
/// Until 2026-11-18 nothing in this crate ever wrote `artifacts/probe/*_report.json`:
/// the function printed to stdout and exited, and the five files that sat in that
/// directory were hand-made shell redirects dated **2026-11-04**. The release gate
/// read one of them — `Invoke-AdapterPreGate` parses `wp00_gpu_report.json` for
/// `compute_readback_verified` / `rgba16f_attachment` — so the gate's "adapter
/// present" evidence, quoted in STATUS and ADR rows, was a two-week-old file that
/// the run had not touched. Measured directly: all four wp00 probes were run on
/// 2026-11-18, every one exited 0, and every mtime stayed at 2026-11-04.
/// A machine-readable report that only goes to a terminal is evidence nobody can
/// consume after the fact, and a gate that reads a file nobody writes is worse:
/// it cannot tell fresh from abandoned.
///
/// A failure to persist is therefore FATAL to the probe (exit 2). "Capability
/// verified but the evidence vanished" is exactly the state this tier keeps
/// uncovering, and a probe that cannot leave its receipt did not run usefully.
pub fn emit_and_exit(report: &ProbeReport) -> ! {
    finish_json(
        &serde_json::to_string_pretty(report)
            .unwrap_or_else(|e| panic!("probe report must serialize: {e}")),
        report.success,
    )
}

/// The single terminal step for every probe: print, persist, exit.
///
/// Each of the five wp00 bins had its own `println!` + `process::exit` pair, which
/// is why "the probes write artifacts/probe/*.json" survived for two weeks of
/// ledger rows: the shape looked complete at every call site while nothing wrote a
/// file. Funneling all of them through here means the persistence is in one place
/// and is testable (`write_report`), instead of being the absence of a line in five
/// places.
pub fn finish_json(json: &str, success: bool) -> ! {
    println!("{json}");
    if let Err(e) = write_report(json) {
        eprintln!("probe report could not be persisted: {e}");
        std::process::exit(2);
    }
    std::process::exit(if success { 0 } else { 1 });
}

/// Where this invocation's report goes: `<base>/artifacts/probe/<exe>_report.json`.
///
/// Base resolution order: `$ANIM_PROBE_DIR` (an explicit caller override), then the
/// current working directory (the release gate `Push-Location`s to the repo root
/// before invoking), then the compile-time workspace root so a probe run from inside
/// `crates/` still lands where the gate looks.
fn report_target() -> std::path::PathBuf {
    let base = match std::env::var_os("ANIM_PROBE_DIR") {
        Some(dir) => std::path::PathBuf::from(dir),
        None => {
            let cwd = std::env::current_dir().unwrap_or_default();
            if cwd.join("crates").is_dir() {
                cwd
            } else {
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../..")
                    .canonicalize()
                    .unwrap_or(cwd)
            }
        }
    };
    let stem = std::env::args_os()
        .next()
        .map(std::path::PathBuf::from)
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "probe".into());
    base.join("artifacts").join("probe").join(format!("{stem}_report.json"))
}

fn write_report(json: &str) -> Result<(), String> {
    write_report_to(&report_target(), json)
}

/// The persistence itself, with the destination passed in. Everything below the
/// path resolution lives here so the tests can exercise it WITHOUT the
/// process-global `ANIM_PROBE_DIR`: an earlier draft of these tests set and removed
/// that variable from two concurrent test threads, which is a race that fails
/// whenever the scheduler interleaves them (thread A's report landing in thread B's
/// directory). A test that can only pass when threads happen to cooperate is not a
/// test.
fn write_report_to(path: &std::path::Path, json: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("creating {}: {e}", parent.display()))?;
    }
    let tmp = path.with_extension("json.part");
    std::fs::write(&tmp, json.as_bytes())
        .map_err(|e| format!("writing {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path)
        .map_err(|e| format!("renaming {} -> {}: {e}", tmp.display(), path.display()))?;
    // Read-back proof: the gate's contract is "a fresh, parseable file exists",
    // so verify the invariant here rather than discovering it two steps later.
    std::fs::read_to_string(path)
        .map_err(|e| format!("report at {} is not readable back: {e}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The persistence contract: a parseable file lands where the gate looks, with
    /// no temp file left behind. Both halves matter — the earlier defect was "prints
    /// a report, writes nothing", and a `.part` left on disk would satisfy a check
    /// that only looks for existence.
    #[test]
    fn write_report_persists_parseable_json_atomically() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("artifacts/probe/wp00_unit_report.json");
        let mut report = ProbeReport::new("unit_test_capability");
        report.success = true;
        report.diagnostics.push("carried verbatim".into());
        let json = serde_json::to_string_pretty(&report).expect("serialize");

        write_report_to(&path, &json).expect("persist");

        let text = std::fs::read_to_string(&path).expect("read back");
        let parsed: serde_json::Value = serde_json::from_str(&text).expect("parses");
        assert_eq!(parsed["capability"], "unit_test_capability");
        assert_eq!(parsed["success"], true);
        assert_eq!(parsed["schema_version"], 1);
        assert_eq!(parsed["diagnostics"].as_array().map(Vec::len), Some(1));
        assert!(
            std::fs::read_dir(path.parent().expect("parent"))
                .expect("probe dir")
                .filter_map(|e| e.ok())
                .find(|e| e.file_name().to_string_lossy().ends_with(".part"))
                .is_none(),
            "a half-written .part file survived the write"
        );
    }

    /// An unwritable destination must be an ERROR, not a printed line nobody
    /// notices: this is the difference between "the probe ran" and "the probe ran
    /// and can prove it".
    #[test]
    fn an_unwritable_report_path_is_a_typed_failure() {
        let dir = tempfile::tempdir().expect("tempdir");
        // A FILE where the report's directory would have to be: create_dir_all
        // cannot succeed under it.
        let blocker = dir.path().join("not-a-dir");
        std::fs::write(&blocker, b"x").expect("write blocker");
        let path = blocker.join("artifacts/probe/wp00_unit_report.json");
        let err = write_report_to(&path, "{}").expect_err("writing under a file must fail");
        assert!(
            err.contains("creating"),
            "expected the typed directory failure, got {err}"
        );
    }

    /// WHERE the gate will look. Deliberately derived from `report_target()` rather
    /// than hard-coded in the gate too: the writer and the reader must not each
    /// carry their own copy of this path, which is the same two-homes defect this
    /// tier keeps removing.
    #[test]
    fn report_target_follows_the_gate_convention() {
        let path = report_target();
        let name = path.file_name().expect("file name").to_string_lossy().into_owned();
        assert!(name.ends_with("_report.json"), "unexpected report name {name}");
        let grand = path.parent().and_then(|p| p.parent()).expect("two levels of parent");
        assert_eq!(
            grand.file_name().map(|s| s.to_string_lossy().into_owned()),
            Some("artifacts".into()),
            "reports must live under <root>/artifacts/probe/, got {path:?}"
        );
        assert_eq!(
            path.parent()
                .and_then(|p| p.file_name())
                .map(|s| s.to_string_lossy().into_owned()),
            Some("probe".into()),
            "reports must live under <root>/artifacts/probe/, got {path:?}"
        );
    }
}
