//! Spring chain topology (spec §27).
//!
//! Builds a stable topological ordering of spring chain nodes from
//! authored bone hierarchy. Parent-before-child ordering ensures
//! deterministic evaluation.

use crate::secondary::ChainId;
use anim_core::NodeId;
use std::collections::BTreeMap;

/// Build topological order for a spring chain from parent-child relationships.
pub fn build_chain_topology(
    _chain_id: ChainId,
    bones: &[NodeId],
    parents: &BTreeMap<NodeId, Option<NodeId>>,
) -> Vec<NodeId> {
    let mut indegree: BTreeMap<NodeId, usize> = BTreeMap::new();
    let mut children: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();

    for &bone in bones {
        indegree.entry(bone).or_insert(0);
        if let Some(parent) = parents.get(&bone).and_then(|p| *p) {
            *indegree.entry(bone).or_insert(0) += 1;
            children.entry(parent).or_default().push(bone);
        }
    }

    let mut queue: Vec<NodeId> =
        indegree.iter().filter(|(_, &deg)| deg == 0).map(|(&id, _)| id).collect();

    let mut topo = Vec::with_capacity(bones.len());
    while let Some(id) = queue.pop() {
        topo.push(id);
        if let Some(kids) = children.get(&id) {
            for &kid in kids {
                if let Some(deg) = indegree.get_mut(&kid) {
                    *deg -= 1;
                    if *deg == 0 {
                        queue.push(kid);
                    }
                }
            }
        }
    }

    topo
}

/// Validate that a chain topology contains all bones without cycles.
pub fn validate_chain_topology(
    _chain_id: ChainId,
    bones: &[NodeId],
    topo: &[NodeId],
) -> crate::error::SimResult<()> {
    if topo.len() != bones.len() {
        return Err(crate::error::SimError::InvalidDrawPacket(format!(
            "chain topology has {} bones but {} topo entries",
            bones.len(),
            topo.len()
        )));
    }
    let bone_set: std::collections::BTreeSet<NodeId> = bones.iter().copied().collect();
    for &bone in topo {
        if !bone_set.contains(&bone) {
            return Err(crate::error::SimError::InvalidDrawPacket(format!(
                "topology contains unknown bone {bone}"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_core::NodeId;
    use std::collections::BTreeMap;

    #[test]
    fn build_chain_topology_simple() {
        let chain_id = ChainId::from_u64(1);
        let bones = vec![NodeId::from_u128(1), NodeId::from_u128(2), NodeId::from_u128(3)];
        let mut parents = BTreeMap::new();
        parents.insert(NodeId::from_u128(1), None);
        parents.insert(NodeId::from_u128(2), Some(NodeId::from_u128(1)));
        parents.insert(NodeId::from_u128(3), Some(NodeId::from_u128(2)));

        let topo = build_chain_topology(chain_id, &bones, &parents);
        assert_eq!(topo.len(), 3);
        // Root should be first
        assert_eq!(topo[0], NodeId::from_u128(1));
    }

    #[test]
    fn validate_chain_topology_ok() {
        let chain_id = ChainId::from_u64(1);
        let bones = vec![NodeId::from_u128(1), NodeId::from_u128(2)];
        let topo = vec![NodeId::from_u128(1), NodeId::from_u128(2)];
        assert!(validate_chain_topology(chain_id, &bones, &topo).is_ok());
    }

    #[test]
    fn validate_chain_topology_wrong_length() {
        let chain_id = ChainId::from_u64(1);
        let bones = vec![NodeId::from_u128(1), NodeId::from_u128(2)];
        let topo = vec![NodeId::from_u128(1)];
        assert!(validate_chain_topology(chain_id, &bones, &topo).is_err());
    }
}
