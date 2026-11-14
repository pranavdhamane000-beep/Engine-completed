//! Bounded physical corrections (spec §42).
//!
//! "Given a target and current FK position: delta = target - current;
//! applied = clamp_magnitude(delta, correction_cap). Support foot plant,
//! pelvis height, acceleration lean, weapon reach and balance. Over-cap
//! requests clamp and report. They never silently produce a hidden full
//! correction."

use crate::types::{
    CorrectionKind, DiagnosticCode, DiagnosticSeverity, MechanicDiagnostic,
};

/// One bounded correction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoundedCorrection {
    /// The kind of correction.
    pub kind: CorrectionKind,
    /// The requested delta (target - current).
    pub delta: [f64; 2],
    /// The applied delta (clamped to the cap).
    pub applied: [f64; 2],
    /// Whether the request exceeded the cap.
    pub clamped: bool,
}

/// Clamp a vector's magnitude to a cap.
pub fn clamp_magnitude(value: [f64; 2], cap: f64) -> ([f64; 2], bool) {
    let magnitude = (value[0] * value[0] + value[1] * value[1]).sqrt();
    if !magnitude.is_finite() || magnitude <= cap || magnitude == 0.0 {
        return (value, false);
    }
    let scale = cap / magnitude;
    ([value[0] * scale, value[1] * scale], true)
}

/// The bounded correction of one request.
///
/// The requested delta is clamped to the cap; the caller reports the
/// clamp — a correction never silently produces a full correction.
pub fn bounded(
    kind: CorrectionKind,
    target: [f64; 2],
    current: [f64; 2],
    cap: f64,
) -> BoundedCorrection {
    let delta = [target[0] - current[0], target[1] - current[1]];
    let (applied, clamped) = clamp_magnitude(delta, cap);
    BoundedCorrection { kind, delta, applied, clamped }
}

/// The diagnostic of a clamped correction.
pub fn clamped_diagnostic(
    kind: CorrectionKind,
    requested: f64,
    cap: f64,
) -> MechanicDiagnostic {
    MechanicDiagnostic::simple(
        DiagnosticCode::CorrectionClamped,
        DiagnosticSeverity::Warning,
        format!("{kind:?} correction clamped from {requested} to the cap {cap}"),
    )
}
