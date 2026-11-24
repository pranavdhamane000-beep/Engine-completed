//! Collision detection for secondary motion (spec §27).
//!
//! Query spring chain nodes against collision volumes. Reports penetration
//! depth and separating direction. Advisory only — automatic correction
//! requires explicit opt-in.

use crate::secondary::SpringNode;
use anim_core::NodeId;
use glam::DVec2;

/// A collision volume (circle in 2D).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CollisionCircle {
    pub center: DVec2,
    pub radius: f64,
}

impl CollisionCircle {
    pub fn new(center: DVec2, radius: f64) -> Self {
        Self { center, radius }
    }
}

/// Check a spring node against a collision circle.
pub fn check_node_collision(
    node: &SpringNode,
    collision: &CollisionCircle,
) -> Option<(DVec2, f64)> {
    let to_node = node.offset - collision.center;
    let dist = to_node.length();
    if dist < collision.radius && dist > 1e-6 {
        let depth = collision.radius - dist;
        let normal = to_node / dist;
        Some((normal, depth))
    } else {
        None
    }
}

/// Check all nodes against all collision volumes.
pub fn check_self_collision(
    nodes: &[SpringNode],
    collisions: &[CollisionCircle],
) -> Vec<(NodeId, DVec2, f64)> {
    let mut violations = Vec::new();
    for node in nodes {
        for collision in collisions {
            if let Some((normal, depth)) = check_node_collision(node, collision) {
                violations.push((node.bone, normal, depth));
            }
        }
    }
    violations
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_core::NodeId;

    #[test]
    fn check_node_collision_hit() {
        let node = SpringNode::new(NodeId::from_u128(1), 0.8, 0.2, 0.5);
        // Place node inside the circle
        let _ = node; // node.offset starts at ZERO
        let collision = CollisionCircle::new(DVec2::new(1.0, 0.0), 2.0);
        // Node at (0,0), circle at (1,0) radius 2 → node is inside
        let result = check_node_collision(&node, &collision);
        assert!(result.is_some());
        let (_normal, depth) = result.unwrap();
        assert!(depth > 0.0);
    }

    #[test]
    fn check_node_collision_miss() {
        let node = SpringNode::new(NodeId::from_u128(1), 0.8, 0.2, 0.5);
        let collision = CollisionCircle::new(DVec2::new(100.0, 0.0), 2.0);
        let result = check_node_collision(&node, &collision);
        assert!(result.is_none());
    }

    #[test]
    fn check_self_collision_empty() {
        let violations = check_self_collision(&[], &[]);
        assert!(violations.is_empty());
    }
}
