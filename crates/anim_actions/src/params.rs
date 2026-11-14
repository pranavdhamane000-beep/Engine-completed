//! Parameter specs, quantization and range validation (spec §42).
//!
//! The resolution NEVER fails on an out-of-range value: it clamps, reports
//! and keeps the bake going (the animator sees what changed). A value of
//! the WRONG KIND is an error — the bake must not guess.

use crate::error::{ActionError, ActionResult};
use crate::template::MechanicTemplate;
use crate::types::{
    DiagnosticCode, DiagnosticSeverity, MechanicDiagnostic, ParamKind, ParamValue,
    ParamsMap, ResolvedParams,
};
use anim_core::MechanicParamId;

/// Resolve the authored parameters against the template specs.
///
/// The result contains every spec's value (defaults filled in), clamped to
/// the declared range and quantized to the declared quantum.
pub fn resolve(
    template: &MechanicTemplate,
    params: &ParamsMap,
) -> ActionResult<ResolvedParams> {
    let mut resolved = ResolvedParams::default();

    for spec in &template.params {
        let authored = params.get(spec.id);
        let value = match authored {
            Some(value) => {
                check_kind(spec, value)?;
                value.clone()
            }
            None => {
                if spec.required {
                    return Err(ActionError::InvalidParam {
                        param: spec.name.clone(),
                        reason: "the parameter is required but not authored".into(),
                    });
                }
                spec.default.clone()
            }
        };
        let value = apply_range_and_quantum(spec, value, &mut resolved.diagnostics);
        resolved.values.insert(spec.id, value);
    }

    // Authored parameters that the template does not declare are ignored —
    // but the animator is told, so a typo is not silent.
    for (id, value) in &params.values {
        if template.param(*id).is_none() {
            resolved.diagnostics.push(MechanicDiagnostic::simple(
                DiagnosticCode::ParameterClamped,
                DiagnosticSeverity::Info,
                format!("parameter {id} is not declared by the template and was ignored"),
            ));
            let _ = value;
        }
    }

    Ok(resolved)
}

/// The value kind must match the spec.
fn check_kind(spec: &crate::types::ParamSpec, value: &ParamValue) -> ActionResult<()> {
    let ok = match spec.kind {
        ParamKind::Float => {
            matches!(value, ParamValue::Float(_)) || matches!(value, ParamValue::Int(_))
        }
        ParamKind::Int => matches!(value, ParamValue::Int(_)),
        ParamKind::Bool => matches!(value, ParamValue::Bool(_)),
    };
    if ok {
        Ok(())
    } else {
        Err(ActionError::InvalidParam {
            param: spec.name.clone(),
            reason: format!(
                "expected {:?}, found {:?}",
                spec.kind,
                match value {
                    ParamValue::Float(_) => "Float",
                    ParamValue::Int(_) => "Int",
                    ParamValue::Bool(_) => "Bool",
                    ParamValue::Text(_) => "Text",
                }
            ),
        })
    }
}

/// Clamp into the range and quantize to the step.
fn apply_range_and_quantum(
    spec: &crate::types::ParamSpec,
    value: ParamValue,
    diagnostics: &mut Vec<MechanicDiagnostic>,
) -> ParamValue {
    match value {
        ParamValue::Float(v) => {
            let mut out = v;
            if let Some(min) = spec.min {
                if out < min {
                    out = min;
                    diagnostics.push(clamped(spec, out, v));
                }
            }
            if let Some(max) = spec.max {
                if out > max {
                    out = max;
                    diagnostics.push(clamped(spec, out, v));
                }
            }
            if let Some(quantum) = spec.quantum {
                if quantum > 0.0 {
                    let steps = (out / quantum).floor();
                    let quantized = steps * quantum;
                    if (quantized - out).abs() > f64::EPSILON {
                        diagnostics.push(MechanicDiagnostic::simple(
                            DiagnosticCode::ParameterQuantized,
                            DiagnosticSeverity::Info,
                            format!(
                                "parameter {} quantized from {} to {} (step {})",
                                spec.name, v, quantized, quantum
                            ),
                        ));
                        out = quantized;
                    }
                }
            }
            ParamValue::Float(out)
        }
        ParamValue::Int(v) => {
            let mut out = v;
            let f = v as f64;
            if let Some(min) = spec.min {
                if f < min {
                    out = min as i64;
                    diagnostics.push(clamped(spec, out as f64, f));
                }
            }
            if let Some(max) = spec.max {
                if f > max {
                    out = max as i64;
                    diagnostics.push(clamped(spec, out as f64, f));
                }
            }
            ParamValue::Int(out)
        }
        other => other,
    }
}

/// A "value was clamped" diagnostic.
fn clamped(spec: &crate::types::ParamSpec, to: f64, from: f64) -> MechanicDiagnostic {
    MechanicDiagnostic::simple(
        DiagnosticCode::ParameterClamped,
        DiagnosticSeverity::Warning,
        format!("parameter {} clamped from {} to {}", spec.name, from, to),
    )
}

/// The parameter id of a template parameter by name.
pub fn param_id(template: &MechanicTemplate, name: &str) -> Option<MechanicParamId> {
    template.param_by_name(name).map(|p| p.id)
}
