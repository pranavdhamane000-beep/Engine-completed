//! Timing links and paired action propagation (spec §27 Algorithms).
//!
//! Applies timing links in source-then-target canonical order.

use crate::error::CombatResult;
use crate::types::{ActionId, TimingLink};

/// Apply timing links to propagate action timing between paired actions.
///
/// The cycle refusal runs the REAL DFS. The pre-fix "cycle check" was
/// a duplicate-source test: it refused legitimate fan-in (one source,
/// many targets — not a cycle) while MISSING actual
/// source->target->source cycles. Output order is canonical (sorted by
/// source, then target id) so it cannot depend on the input's
/// insertion order (ADR-0022 T2.e).
pub fn apply_timing_links(
    links: &[TimingLink],
) -> CombatResult<Vec<(ActionId, ActionId, anim_core::Rational)>> {
    if let Some(member) = cycle_member(links) {
        return Err(crate::error::CombatError::TimingLinkCycle(member));
    }
    let mut out: Vec<(ActionId, ActionId, anim_core::Rational)> =
        links.iter().map(|l| (l.source, l.target, l.offset)).collect();
    out.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    Ok(out)
}

/// Detect timing link cycles via colored DFS over the source adjacency.
pub fn detect_timing_cycle(links: &[TimingLink]) -> bool {
    cycle_member(links).is_some()
}

/// The canonical cycle member: DFS over id-sorted roots with id-sorted
/// adjacency returns the neighbor closing the first back edge, so the
/// reported ActionId is deterministic for a given link SET (the old
/// HashMap iteration made traversal order — and any reported id —
/// input-order dependent).
fn cycle_member(links: &[TimingLink]) -> Option<ActionId> {
    use std::collections::BTreeMap;
    let mut graph: BTreeMap<ActionId, Vec<ActionId>> = BTreeMap::new();
    for link in links {
        graph.entry(link.source).or_default().push(link.target);
    }
    for neighbors in graph.values_mut() {
        neighbors.sort_unstable();
        neighbors.dedup();
    }

    fn dfs(
        id: ActionId,
        graph: &BTreeMap<ActionId, Vec<ActionId>>,
        visited: &mut std::collections::HashSet<ActionId>,
        rec_stack: &mut std::collections::HashSet<ActionId>,
    ) -> Option<ActionId> {
        visited.insert(id);
        rec_stack.insert(id);
        if let Some(neighbors) = graph.get(&id) {
            for &neighbor in neighbors {
                if rec_stack.contains(&neighbor) {
                    return Some(neighbor);
                }
                if !visited.contains(&neighbor) {
                    if let Some(found) = dfs(neighbor, graph, visited, rec_stack) {
                        return Some(found);
                    }
                }
            }
        }
        rec_stack.remove(&id);
        None
    }

    let mut visited = std::collections::HashSet::new();
    let mut rec_stack = std::collections::HashSet::new();
    for root in graph.keys() {
        if !visited.contains(root) {
            if let Some(found) = dfs(*root, &graph, &mut visited, &mut rec_stack) {
                return Some(found);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_timing_links_no_cycle() {
        let links = vec![TimingLink {
            source: crate::types::ActionId::from_u128(1),
            target: crate::types::ActionId::from_u128(2),
            offset: anim_core::Rational::zero(),
        }];
        let result = apply_timing_links(&links);
        assert!(result.is_ok());
        assert_eq!(result.unwrap().len(), 1);
    }

    #[test]
    fn detect_timing_cycle_test() {
        let links = vec![
            TimingLink {
                source: crate::types::ActionId::from_u128(1),
                target: crate::types::ActionId::from_u128(2),
                offset: anim_core::Rational::zero(),
            },
            TimingLink {
                source: crate::types::ActionId::from_u128(2),
                target: crate::types::ActionId::from_u128(1),
                offset: anim_core::Rational::zero(),
            },
        ];
        assert!(super::detect_timing_cycle(&links));
    }
}
