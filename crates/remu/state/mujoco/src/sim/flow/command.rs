//! Obstacle command published by the arm view and applied by the core.

/// Desired obstacle set: flat `x y z` per obstacle, in mocap-index order. A
/// length change adds or removes bodies (the core rebuilds the model); a
/// same-length change only moves them.
#[derive(Clone, Default)]
pub struct ObstacleCommand {
    pub pos: Vec<f64>,
}
