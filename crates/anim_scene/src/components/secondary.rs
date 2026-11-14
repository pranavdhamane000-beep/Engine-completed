//! Secondary motion scene view (spec §29, WP14).
//!
//! The component types are saved project data (`anim_project::schema::secondary`);
//! this module resolves them against a scene and provides the canonical
//! substep schedule.

use anim_core::ChainId;
pub use anim_project::schema::secondary::{
    ChainParams, ColliderId, ColliderShape, FollowDriverComponent, SecondaryChainComponent,
    WarmupSpec,
};

pub use anim_project::schema::secondary::{
    ChainParams as AuthoredChainParams, ColliderId as AuthoredColliderId,
    ColliderShape as AuthoredColliderShape, FollowDriverComponent as AuthoredFollowDriver,
    SecondaryChainComponent as AuthoredSecondaryChain, WarmupSpec as AuthoredWarmupSpec,
};

/// The collider shapes a scene defines, keyed by collider id.
pub type ColliderTable = std::collections::BTreeMap<ColliderId, ColliderShape>;

/// Resolve the colliders a chain collides with.
///
/// The result is ordered by collider id, so the collision resolution order
/// is stable across runs.
pub fn resolve_chain_colliders(
    chain: &SecondaryChainComponent,
    table: &ColliderTable,
) -> Vec<(ColliderId, ColliderShape)> {
    let mut out: Vec<(ColliderId, ColliderShape)> = chain
        .colliders
        .iter()
        .filter_map(|id| table.get(id).map(|shape| (*id, *shape)))
        .collect();
    out.sort_by_key(|(id, _)| id.0);
    out
}

/// The canonical substep schedule for a chain (spec §29 Substep schedule).
///
/// Given a rational step `dt` and the maximum stiffness frequency `f0`,
/// the angular frequency is `omega = 2*pi*f0`; a fixed stability multiplier
/// derives `n = clamp(ceil(dt/h_max), 1, 16)` and `h = dt/n`.
///
/// Chain islands share one schedule so the iteration count is stable.
pub fn substep_schedule(dt: f64, params: &ChainParams) -> (usize, f64) {
    const STABILITY_MULTIPLIER: f64 = 2.0;
    const MAX_SUBSTEPS: usize = 16;

    let omega = std::f64::consts::TAU * params.stiffness_hz;
    if omega <= 0.0 || dt <= 0.0 {
        return (1, dt.max(0.0));
    }
    // The stable step is the inverse of the angular frequency, scaled by the
    // stability multiplier.
    let h_max = STABILITY_MULTIPLIER / omega;
    let n = (dt / h_max).ceil().max(1.0) as usize;
    let n = n.clamp(1, MAX_SUBSTEPS);
    (n, dt / n as f64)
}

/// The follow drivers of a scene, ordered by bone id.
pub fn ordered_follow_drivers(
    drivers: &std::collections::BTreeMap<anim_core::NodeId, FollowDriverComponent>,
) -> Vec<(anim_core::NodeId, FollowDriverComponent)> {
    let mut out: Vec<(anim_core::NodeId, FollowDriverComponent)> =
        drivers.iter().map(|(k, v)| (*k, *v)).collect();
    out.sort_by_key(|(bone, _)| bone.0.as_u128());
    out
}

/// The chains of a scene, ordered by chain id.
pub fn ordered_chains(
    chains: &std::collections::BTreeMap<ChainId, SecondaryChainComponent>,
) -> Vec<(ChainId, SecondaryChainComponent)> {
    let mut out: Vec<(ChainId, SecondaryChainComponent)> =
        chains.iter().map(|(k, v)| (*k, v.clone())).collect();
    out.sort_by_key(|(id, _)| id.0);
    out
}

/// The warm-up window of a chain, in frames.
pub fn warmup_frames(chain: &SecondaryChainComponent) -> u32 {
    chain.warmup.frames
}

/// Re-export the authored warm-up type for callers that only need it.
pub type ChainWarmup = WarmupSpec;

#[cfg(test)]
mod tests {
    use super::*;
    use anim_core::NodeId;

    fn chain(stiffness_hz: f64) -> SecondaryChainComponent {
        SecondaryChainComponent {
            id: ChainId::from_u64(1),
            anchor: NodeId::from_u128(1),
            tip_marker: None,
            rest_lengths: vec![0.1, 0.1],
            radius: 0.01,
            segments: 2,
            material: "hair".into(),
            params: ChainParams { stiffness_hz, ..ChainParams::default() },
            colliders: Vec::new(),
            warmup: WarmupSpec::default(),
        }
    }

    #[test]
    fn the_colliders_resolve_in_a_stable_order() {
        let mut table = ColliderTable::new();
        table.insert(
            ColliderId::from_u64(9),
            ColliderShape::Sphere { center: [0.0, 0.0], radius: 1.0 },
        );
        table.insert(
            ColliderId::from_u64(2),
            ColliderShape::Sphere { center: [0.0, 0.0], radius: 1.0 },
        );
        let mut c = chain(8.0);
        c.colliders = vec![ColliderId::from_u64(9), ColliderId::from_u64(2)];
        let resolved = resolve_chain_colliders(&c, &table);
        assert_eq!(resolved.len(), 2);
        assert_eq!(resolved[0].0, ColliderId::from_u64(2));
        assert_eq!(resolved[1].0, ColliderId::from_u64(9));
    }

    #[test]
    fn an_unknown_collider_is_skipped_not_faked() {
        let mut c = chain(8.0);
        c.colliders = vec![ColliderId::from_u64(404)];
        assert!(resolve_chain_colliders(&c, &ColliderTable::new()).is_empty());
    }

    #[test]
    fn the_substep_schedule_is_capped_and_stable() {
        // A very stiff chain needs many substeps — but never more than 16.
        let (n, h) = substep_schedule(1.0 / 24.0, &chain(1000.0).params);
        assert!((1..=16).contains(&n));
        assert!((h * n as f64 - 1.0 / 24.0).abs() < 1e-12);

        // A soft chain needs one.
        let (n, h) = substep_schedule(1.0 / 24.0, &chain(1.0).params);
        assert_eq!(n, 1);
        assert!((h - 1.0 / 24.0).abs() < 1e-12);
    }

    #[test]
    fn the_substep_schedule_never_diverges_on_bad_input() {
        let (n, h) = substep_schedule(0.0, &chain(0.0).params);
        assert_eq!(n, 1);
        assert!(h.abs() < f64::EPSILON);
    }

    #[test]
    fn the_follow_drivers_are_ordered() {
        let mut drivers = std::collections::BTreeMap::new();
        drivers.insert(NodeId::from_u128(9), FollowDriverComponent::default());
        drivers.insert(NodeId::from_u128(2), FollowDriverComponent::default());
        let ordered = ordered_follow_drivers(&drivers);
        assert_eq!(ordered[0].0, NodeId::from_u128(2));
        assert_eq!(ordered[1].0, NodeId::from_u128(9));
    }
}
