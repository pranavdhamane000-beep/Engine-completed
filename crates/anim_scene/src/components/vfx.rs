//! VFX scene view (spec §29, WP14).
//!
//! The component types are saved project data (`anim_project::schema::vfx`);
//! this module is the SCENE view of them: the re-exports plus the
//! scene-level resolution helpers.

use anim_core::FramePos;
pub use anim_project::schema::vfx::{
    EmitterId, EmitterSpec, PostEffectId, PostEffectKind, PostEffectRequest,
    StylizedEffectId, StylizedEffectKind, StylizedEffectRequest, MAX_ENABLED_POST_EFFECTS,
};

pub use anim_project::schema::vfx::{
    EmitterId as AuthoredEmitterId, EmitterSpec as AuthoredEmitterSpec,
    PostEffectId as AuthoredPostEffectId, PostEffectKind as AuthoredPostEffectKind,
    PostEffectRequest as AuthoredPostEffectRequest,
    StylizedEffectId as AuthoredStylizedEffectId,
    StylizedEffectKind as AuthoredStylizedEffectKind,
    StylizedEffectRequest as AuthoredStylizedEffectRequest,
    MAX_ENABLED_POST_EFFECTS as AUTHORED_MAX_ENABLED_POST_EFFECTS,
};

/// The emitters of a scene, keyed by emitter id.
pub type EmitterTable = std::collections::BTreeMap<EmitterId, EmitterSpec>;

/// The stylized effect requests of a scene.
pub type StylizedTable =
    std::collections::BTreeMap<StylizedEffectId, StylizedEffectRequest>;

/// The post-effect requests of a scene.
pub type PostEffectTable = std::collections::BTreeMap<PostEffectId, PostEffectRequest>;

/// The emitters active at a frame, ordered by emitter id.
pub fn active_emitters(
    table: &EmitterTable,
    at: FramePos,
) -> Vec<(EmitterId, EmitterSpec)> {
    let t = at.to_f64();
    let mut out: Vec<(EmitterId, EmitterSpec)> = table
        .iter()
        .filter(|(_, e)| t >= e.span.0.to_f64() && t < e.span.1.to_f64())
        .map(|(id, e)| (*id, e.clone()))
        .collect();
    out.sort_by_key(|(id, _)| id.0);
    out
}

/// The stylized effects active at a frame, ordered by id.
pub fn active_stylized(
    table: &StylizedTable,
    at: FramePos,
) -> Vec<(StylizedEffectId, StylizedEffectRequest)> {
    let t = at.to_f64();
    let mut out: Vec<(StylizedEffectId, StylizedEffectRequest)> = table
        .iter()
        .filter(|(_, e)| t >= e.span.0.to_f64() && t < e.span.1.to_f64())
        .map(|(id, e)| (*id, e.clone()))
        .collect();
    out.sort_by_key(|(id, _)| id.0);
    out
}

/// The post-effect requests active at a frame, in the canonical
/// `(order, id)` order (spec §29 Post chain).
pub fn active_post_effects(
    table: &PostEffectTable,
    at: FramePos,
) -> Vec<(PostEffectId, PostEffectRequest)> {
    let t = at.to_f64();
    let mut out: Vec<(PostEffectId, PostEffectRequest)> = table
        .iter()
        .filter(|(_, e)| t >= e.span.0.to_f64() && t < e.span.1.to_f64())
        .map(|(id, e)| (*id, e.clone()))
        .collect();
    // The canonical plan does NOT depend on command insertion order.
    out.sort_by_key(|(id, e)| (e.order, id.0));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_project::schema::vfx::{PostEffectKind, StylizedEffectKind};

    fn emitter(id: u64, span: (f64, f64)) -> (EmitterId, EmitterSpec) {
        let spec = EmitterSpec {
            id: EmitterId::from_u64(id),
            span: (FramePos::from_f64(span.0), FramePos::from_f64(span.1)),
            ..EmitterSpec::default()
        };
        (EmitterId::from_u64(id), spec)
    }

    #[test]
    fn the_active_emitters_are_ordered() {
        let mut table = EmitterTable::new();
        let (id9, e9) = emitter(9, (0.0, 10.0));
        table.insert(id9, e9);
        let (id2, e2) = emitter(2, (0.0, 10.0));
        table.insert(id2, e2);
        let active = active_emitters(&table, FramePos::from_f64(5.0));
        assert_eq!(active.len(), 2);
        assert_eq!(active[0].0, EmitterId::from_u64(2));
        assert_eq!(active[1].0, EmitterId::from_u64(9));
    }

    #[test]
    fn an_inactive_emitter_is_excluded() {
        let mut table = EmitterTable::new();
        let (id1, e1) = emitter(1, (0.0, 10.0));
        table.insert(id1, e1);
        assert!(active_emitters(&table, FramePos::from_f64(20.0)).is_empty());
    }

    #[test]
    fn the_post_plan_is_independent_of_insertion_order() {
        let mut table = PostEffectTable::new();
        for (id, order) in [(3u64, 1u16), (1, 1), (2, 0)] {
            table.insert(
                PostEffectId::from_u64(id),
                PostEffectRequest {
                    id: PostEffectId::from_u64(id),
                    kind: PostEffectKind::Bloom,
                    order,
                    span: (FramePos::from_f64(0.0), FramePos::from_f64(10.0)),
                    parameters: Vec::new(),
                },
            );
        }
        let plan = active_post_effects(&table, FramePos::from_f64(5.0));
        // (order, id): order 0 first, then the two order-1 requests by id.
        assert_eq!(plan[0].0, PostEffectId::from_u64(2));
        assert_eq!(plan[1].0, PostEffectId::from_u64(1));
        assert_eq!(plan[2].0, PostEffectId::from_u64(3));
    }

    #[test]
    fn the_stylized_effects_are_ordered() {
        let mut table = StylizedTable::new();
        for id in [7u64, 3] {
            table.insert(
                StylizedEffectId::from_u64(id),
                StylizedEffectRequest {
                    id: StylizedEffectId::from_u64(id),
                    kind: StylizedEffectKind::Smear,
                    span: (FramePos::from_f64(0.0), FramePos::from_f64(10.0)),
                    parameters: Vec::new(),
                    priority: 0,
                },
            );
        }
        let active = active_stylized(&table, FramePos::from_f64(1.0));
        assert_eq!(active[0].0, StylizedEffectId::from_u64(3));
    }
}
