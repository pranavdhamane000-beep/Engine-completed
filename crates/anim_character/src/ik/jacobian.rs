#![allow(clippy::all)]
//! Jacobian Damped Least Squares (DLS) solver.

use crate::error::{CharError, CharResult};
use crate::pose::Pose;
use crate::skeleton::Skeleton;
use crate::solver_constants::*;
use crate::{BoneId, IkDiagnostic, SolveOutcome};
use std::collections::BTreeSet;

#[allow(clippy::indexing_slicing)]
pub fn solve_jacobian_dls(
    skeleton: &Skeleton,
    pose: &mut Pose,
    chain: &crate::IkChain,
    target: &crate::IkTarget,
    diagnostics: &mut Vec<IkDiagnostic>,
    lambda: f64,
) -> CharResult<SolveOutcome> {
    let n = chain.bones.len();
    if n < 2 {
        return Err(CharError::InvalidRigDefinition(
            "Jacobian DLS requires at least 2 bones".into(),
        ));
    }

    let effector_id = chain.effector;
    let target_pos = target.position;
    let target_orient = target.orientation;

    // The AUTHORED damping, honored. The pre-fix expression
    // `lambda.max(JACOBIAN_BASE_LAMBDA)` silently overrode any authored
    // value below 0.01; JACOBIAN_BASE_LAMBDA now appears ONLY in the
    // singular-escalation path below, where doubling zero damping
    // would otherwise stay zero forever (ADR-0022 T2.b item 7).
    let mut damping = lambda;
    let mut current_pose = pose.clone();
    let mut final_error = 0.0;
    let mut converged = false;
    let mut iterations_used = 0usize;
    let mut reported_conflicts: BTreeSet<BoneId> = BTreeSet::new();

    for iter in 0..JACOBIAN_MAX_ITERATIONS {
        iterations_used = iter + 1;
        let world = crate::fk_eval_world(skeleton, &current_pose)?;
        let effector_world =
            world.get(effector_id).ok_or(CharError::BoneNotFound(effector_id))?;

        let pos_error = target_pos - effector_world.translation;
        let orient_error = crate::normalize_angle(target_orient - effector_world.rotation);

        let pos_norm = (pos_error.x * pos_error.x + pos_error.y * pos_error.y).sqrt();
        // Convergence is checked against SEPARATE position and
        // orientation thresholds. The pre-fix code folded radians and
        // world units into one sqrt(pos² + rad²) norm and compared it
        // to 1e-4: at scene scale the position term dominates and the
        // orientation term can never converge, and the same mixed norm
        // also let a 0.5 rad miss hide under a large position error
        // (ADR-0022 T2.b item 7). final_error stays the mixed norm —
        // it is a REPORTING quantity, not a decision quantity.
        if pos_norm <= JACOBIAN_POS_TOLERANCE
            && orient_error.abs() <= JACOBIAN_ORIENT_TOLERANCE
        {
            converged = true;
            final_error = (pos_norm * pos_norm + orient_error * orient_error).sqrt();
            break;
        }
        final_error = (pos_norm * pos_norm + orient_error * orient_error).sqrt();

        let mut jacobian = vec![vec![0.0; n]; 3];

        let eps = 1e-4;
        for i in 0..n {
            let bone_id = chain.bones[i];
            let original = current_pose
                .get(bone_id)
                .copied()
                .unwrap_or_else(crate::pose::LocalTransform::identity);

            let mut pose_plus = current_pose.clone();
            let mut local_plus = original;
            local_plus.rotation += eps;
            pose_plus.set(bone_id, local_plus);
            let world_plus = crate::fk_eval_world(skeleton, &pose_plus)?;
            let eff_plus =
                world_plus.get(effector_id).ok_or(CharError::BoneNotFound(effector_id))?;
            let pos_plus = eff_plus.translation;
            let orient_plus = eff_plus.rotation;

            let mut pose_minus = current_pose.clone();
            let mut local_minus = original;
            local_minus.rotation -= eps;
            pose_minus.set(bone_id, local_minus);
            let world_minus = crate::fk_eval_world(skeleton, &pose_minus)?;
            let eff_minus =
                world_minus.get(effector_id).ok_or(CharError::BoneNotFound(effector_id))?;
            let pos_minus = eff_minus.translation;
            let orient_minus = eff_minus.rotation;

            jacobian[0][i] = (pos_plus.x - pos_minus.x) / (2.0 * eps);
            jacobian[1][i] = (pos_plus.y - pos_minus.y) / (2.0 * eps);
            jacobian[2][i] =
                crate::normalize_angle(orient_plus - orient_minus) / (2.0 * eps);
        }

        let mut jjt = [[0.0; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                let mut sum = 0.0;
                for k in 0..n {
                    sum += jacobian[i][k] * jacobian[j][k];
                }
                jjt[i][j] = sum + if i == j { damping * damping } else { 0.0 };
            }
        }

        let error_vec = [pos_error.x, pos_error.y, orient_error];
        let delta_err = solve_3x3(&jjt, &error_vec);

        if delta_err.is_none() {
            damping = if damping > 0.0 { damping * 2.0 } else { JACOBIAN_BASE_LAMBDA };
            if damping > 1.0 {
                diagnostics.push(IkDiagnostic::Singular {
                    chain: chain.id,
                    detail: "Jacobian singular, max damping reached".into(),
                });
                break;
            }
            continue;
        }

        let delta_err = delta_err.unwrap();

        let mut delta_theta = vec![0.0; n];
        for i in 0..n {
            let mut sum = 0.0;
            for j in 0..3 {
                sum += jacobian[j][i] * delta_err[j];
            }
            delta_theta[i] = sum.clamp(-JACOBIAN_MAX_DELTA, JACOBIAN_MAX_DELTA);
        }

        let mut new_pose = current_pose.clone();

        for i in 0..n {
            let bone_id = chain.bones[i];
            let original = current_pose
                .get(bone_id)
                .copied()
                .unwrap_or_else(crate::pose::LocalTransform::identity);
            let mut local = original;
            local.rotation = crate::normalize_angle(original.rotation + delta_theta[i]);
            // REAL requested-vs-clamped comparison. The pre-fix check
            // compared the new rotation against the OLD one, so every
            // productive iteration "hit a limit" and emitted the
            // fabricated {0.0, 0.0} pair (ADR-0022 T2.b item 6).
            let requested = local.rotation;

            let bone = skeleton.bone(bone_id)?;
            bone.limit.apply_to_local(&mut local);

            if (requested - local.rotation).abs() > f64::EPSILON
                && reported_conflicts.insert(bone_id)
            {
                diagnostics.push(IkDiagnostic::LimitConflict {
                    bone: bone_id,
                    requested,
                    clamped: local.rotation,
                });
            }
            new_pose.set(bone_id, local);
        }

        current_pose = new_pose;
    }

    *pose = current_pose;

    if !converged {
        diagnostics
            .push(IkDiagnostic::Diverging { chain: chain.id, iterations: iterations_used });
    }

    Ok(SolveOutcome {
        success: converged,
        iterations: iterations_used,
        final_error,
        diagnostics: diagnostics.clone(),
    })
}

fn solve_3x3(a: &[[f64; 3]; 3], b: &[f64; 3]) -> Option<[f64; 3]> {
    let det = a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
        - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
        + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]);

    if det.abs() < JACOBIAN_SINGULAR_EPS {
        return None;
    }

    let mut x = [0.0; 3];
    for i in 0..3 {
        let mut ai = *a;
        for row in 0..3 {
            ai[row][i] = b[row];
        }
        let det_i = ai[0][0] * (ai[1][1] * ai[2][2] - ai[1][2] * ai[2][1])
            - ai[0][1] * (ai[1][0] * ai[2][2] - ai[1][2] * ai[2][0])
            + ai[0][2] * (ai[1][0] * ai[2][1] - ai[1][1] * ai[2][0]);
        x[i] = det_i / det;
    }

    Some(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solve_3x3_identity() {
        let a = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let b = [1.0, 2.0, 3.0];
        let x = solve_3x3(&a, &b).expect("solve");
        assert!((x[0] - 1.0).abs() < 1e-10);
        assert!((x[1] - 2.0).abs() < 1e-10);
        assert!((x[2] - 3.0).abs() < 1e-10);
    }

    #[test]
    fn solve_3x3_singular_returns_none() {
        let a = [[1.0, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        let b = [1.0, 2.0, 3.0];
        assert!(solve_3x3(&a, &b).is_none());
    }
}
