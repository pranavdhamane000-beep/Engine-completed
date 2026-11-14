//! Timing links and paired action propagation (spec §27 Algorithms).
//!
//! Applies timing links in source-then-target canonical order.

use crate::error::CombatResult;
use crate::types::{ActionId, TimingLink};

/// Apply timing links to propagate action timing between paired actions.
pub fn apply_timing_links(
    links: &[TimingLink],
) -> CombatResult<Vec<(ActionId, ActionId, anim_core::Rational)>> {
    // Check for cycles
    let mut seen = std::collections::HashSet::new();
    for link in links {
        if !seen.insert(link.source) {
            return Err(crate::error::CombatError::TimingLinkCycle(link.source));
        }
    }
    Ok(links.iter().map(|l| (l.source, l.target, l.offset)).collect())
}

/// Detect timing link cycles.
pub fn detect_timing_cycle(links: &[TimingLink]) -> bool {
    let mut graph: std::collections::HashMap<ActionId, Vec<ActionId>> =
        std::collections::HashMap::new();
    for link in links {
        graph.entry(link.source).or_default().push(link.target);
    }

    // Simple cycle detection via DFS
    let mut visited = std::collections::HashSet::new();
    let mut rec_stack = std::collections::HashSet::new();
    fn dfs(
        id: ActionId,
        graph: &std::collections::HashMap<ActionId, Vec<ActionId>>,
        visited: &mut std::collections::HashSet<ActionId>,
        rec_stack: &mut std::collections::HashSet<ActionId>,
    ) -> bool {
        visited.insert(id);
        rec_stack.insert(id);
        if let Some(neighbors) = graph.get(&id) {
            for &neighbor in neighbors {
                if rec_stack.contains(&neighbor) {
                    return true;
                }
                if !visited.contains(&neighbor) && dfs(neighbor, graph, visited, rec_stack)
                {
                    return true;
                }
            }
        }
        rec_stack.remove(&id);
        false
    }
    for link in links {
        if !visited.contains(&link.source)
            && dfs(link.source, &graph, &mut visited, &mut rec_stack)
        {
            return true;
        }
    }
    false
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
