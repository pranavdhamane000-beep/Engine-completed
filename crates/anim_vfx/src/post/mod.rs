//! Post effect ordering (spec §29 Data structures).
//!
//! Ordered HDR post effects: motion blur, bloom, tone map, neutral grade,
//! manual-or-hardware transfer. Exactly one encode per frame.
//!
//! [`order`] resolves the authored requests into the canonical plan.

mod order;
mod spec;

pub use order::{
    resolve_post_chain, validate_post_chain, PostChainPlan, MAX_ENABLED_EFFECTS,
};
pub use spec::{
    validate_post_effect_order, PostEffectOrder, PostEffectSpec, PostEffectStep, ToneMap,
};

pub use spec::validate_post_effect_order as validate_order;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn re_export_works() {
        let order = PostEffectOrder::default();
        assert!(validate_order(&order).is_ok());
    }
}
