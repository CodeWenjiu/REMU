//! Simple three-axis force sensing over a peg-in-hole contact model.
//!
//! The real task reads Franka's `K_F_ext_hat_K` through the server and keeps
//! its first three components as `tcp_force`. Here the contact that would
//! produce that wrench is modelled directly: lateral penetration against the
//! hole wall, friction along the insertion axis, and the bottom of the hole.
//! The sensor adds a first-order lag.

use kinematics::prelude::Vec3;
use libm::sqrtf;

pub(crate) struct Contact {
    /// Hole centre in the base frame (m).
    pub hole_x: f32,
    pub hole_y: f32,
    /// Depth at which the peg enters the hole (m).
    pub hole_top: f32,
    pub peg_radius: f32,
    pub hole_radius: f32,
    pub lateral_stiffness: f32,
    pub axial_stiffness: f32,
    pub friction: f32,
    /// Depth of the hole floor below `hole_top` (m).
    pub floor_depth: f32,
}

impl Contact {
    /// Wrench on the peg, base frame, newtons.
    pub(crate) fn measure(&self, tip: Vec3) -> [f32; 3] {
        let mut f = [0.0f32; 3];
        let depth = self.hole_top - tip[2];
        if depth <= 0.0 {
            return f;
        }
        let dx = tip[0] - self.hole_x;
        let dy = tip[1] - self.hole_y;
        let radius = sqrtf(dx * dx + dy * dy);
        // The chamfer widens what the peg may enter by its depth.
        let allowed = (self.hole_radius - self.peg_radius) + depth.min(0.002);
        let penetration = radius - allowed;
        if penetration > 0.0 && radius > 1.0e-6 {
            let magnitude = self.lateral_stiffness * penetration;
            f[0] = -magnitude * dx / radius;
            f[1] = -magnitude * dy / radius;
            f[2] = self.friction * magnitude;
        }
        let into_floor = depth - self.floor_depth;
        if into_floor > 0.0 {
            f[2] += self.axial_stiffness * into_floor;
        }
        f
    }
}

pub(crate) struct Sensor {
    value: [f32; 3],
    alpha: f32,
}

impl Sensor {
    pub(crate) fn new(alpha: f32) -> Self {
        Self {
            value: [0.0; 3],
            alpha,
        }
    }

    pub(crate) fn update(&mut self, raw: [f32; 3]) -> [f32; 3] {
        for i in 0..3 {
            self.value[i] += self.alpha * (raw[i] - self.value[i]);
        }
        self.value
    }
}

pub(crate) fn norm(f: [f32; 3]) -> f32 {
    sqrtf(f[0] * f[0] + f[1] * f[1] + f[2] * f[2])
}
