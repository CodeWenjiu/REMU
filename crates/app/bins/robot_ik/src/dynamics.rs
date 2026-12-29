//! Rigid-body dynamics and the Cartesian impedance controller of
//! `rail-berkeley/serl_franka_controllers` (`cartesian_impedance_controller.cpp`),
//! carried over to the bare-metal core: the same pose error clipping, integral
//! term, gain filtering, joint-1 nullspace scaling and torque-rate saturation,
//! fed by our own forward kinematics, Jacobian and recursive Newton-Euler pass
//! where the original calls libfranka's model.

use kinematics::prelude::{Quat, Vec3};

use crate::kin;

type M3 = [[f32; 3]; 3];

pub(crate) const JOINTS: usize = kin::NJ;
/// Joint links plus the fixed hand that rides on the last one.
pub(crate) const LINKS: usize = JOINTS + 1;

const GRAVITY: f32 = 9.81;
/// `filter_params_` from the controller header.
const FILTER: f32 = 0.005;
/// `delta_tau_max_` from the controller header.
const DELTA_TAU_MAX: f32 = 1.0;

pub(crate) struct Model {
    pub mass: [f32; LINKS],
    pub com: [Vec3; LINKS],
    pub inertia: [[f32; 6]; LINKS],
    pub posture: [f32; JOINTS],
}

/// One of the controller's two parameter sets (SERL `peg_env/config.py`).
pub(crate) struct Gains {
    pub trans: f32,
    pub trans_damp: f32,
    pub rot: f32,
    pub rot_damp: f32,
    pub trans_ki: f32,
    pub rot_ki: f32,
    /// Per-axis `[min, max]` error clips, metres and radians.
    pub trans_clip: [[f32; 2]; 3],
    pub rot_clip: [[f32; 2]; 3],
}

pub(crate) const COMPLIANCE: Gains = Gains {
    trans: 2000.0,
    trans_damp: 89.0,
    rot: 150.0,
    rot_damp: 7.0,
    trans_ki: 0.0,
    rot_ki: 0.0,
    trans_clip: [[-0.003, 0.003], [-0.003, 0.003], [-0.01, 0.01]],
    rot_clip: [[-0.02, 0.02], [-0.02, 0.02], [-0.02, 0.02]],
};

pub(crate) const PRECISION: Gains = Gains {
    trans: 3000.0,
    trans_damp: 89.0,
    rot: 300.0,
    rot_damp: 9.0,
    trans_ki: 0.1,
    rot_ki: 0.1,
    trans_clip: [[-0.01, 0.01], [-0.01, 0.01], [-0.01, 0.01]],
    rot_clip: [[-0.05, 0.05], [-0.05, 0.05], [-0.05, 0.05]],
};

pub(crate) struct Target {
    pub pos: Vec3,
    /// Target orientation in the chain's tip frame (`flange * TIP_QUAT`).
    pub rot: Quat,
}

pub(crate) struct State {
    pub q: [f32; JOINTS],
    pub dq: [f32; JOINTS],
}

pub(crate) struct Controller {
    stiffness: [f32; 6],
    damping: [f32; 6],
    stiffness_target: [f32; 6],
    damping_target: [f32; 6],
    ki: [f32; 2],
    ki_target: [f32; 2],
    nullspace: f32,
    nullspace_target: f32,
    joint1_nullspace: f32,
    joint1_nullspace_target: f32,
    /// `translational_clip_min/max_`, `rotational_clip_min/max_`.
    trans_clip: [[f32; 2]; 3],
    rot_clip: [[f32; 2]; 3],
    error_i: [f32; 6],
    position_d: Vec3,
    position_d_target: Vec3,
    orientation_d: Quat,
    orientation_d_target: Quat,
    tau_prev: [f32; JOINTS],
}

impl Controller {
    /// `starting()`: command and nullspace equilibrium both start at the
    /// current state; the filtered gains start at the header defaults.
    pub(crate) fn new(position: Vec3, orientation: Quat) -> Self {
        Self {
            stiffness: [0.0; 6],
            damping: [0.0; 6],
            stiffness_target: [0.0; 6],
            damping_target: [0.0; 6],
            ki: [0.0; 2],
            ki_target: [0.0; 2],
            nullspace: 20.0,
            nullspace_target: 20.0,
            joint1_nullspace: 20.0,
            joint1_nullspace_target: 20.0,
            trans_clip: [[-0.01, 0.01]; 3],
            rot_clip: [[-0.05, 0.05]; 3],
            error_i: [0.0; 6],
            position_d: position,
            position_d_target: position,
            orientation_d: orientation,
            orientation_d_target: orientation,
            tau_prev: [0.0; JOINTS],
        }
    }

    /// The dynamic-reconfigure callback: only the targets move.
    pub(crate) fn set_gains(&mut self, gains: &Gains) {
        for i in 0..3 {
            self.stiffness_target[i] = gains.trans;
            self.stiffness_target[i + 3] = gains.rot;
            self.damping_target[i] = gains.trans_damp;
            self.damping_target[i + 3] = gains.rot_damp;
        }
        self.ki_target = [gains.trans_ki, gains.rot_ki];
        self.trans_clip = gains.trans_clip;
        self.rot_clip = gains.rot_clip;
        self.nullspace_target = 0.2;
        self.joint1_nullspace_target = 100.0;
    }

    pub(crate) fn update(
        &mut self,
        model: &Model,
        state: &State,
        target: &Target,
    ) -> [f32; JOINTS] {
        let (links, flange) = forward(&state.q);
        let (jv, jw) = jacobian(&links);
        self.position_d_target = target.pos;
        self.orientation_d_target = target.rot;

        // Position error against the filtered command, clipped per axis.
        let mut error = [0.0f32; 6];
        let delta = links[JOINTS].p - self.position_d;
        for i in 0..3 {
            error[i] = delta[i].clamp(self.trans_clip[i][0], self.trans_clip[i][1]);
        }

        // Orientation error, flipped to the shortest arc, in the flange frame
        // then rotated to base, clipped per axis.
        let mut cur = flange;
        let des = self.orientation_d;
        if cur.0[0] * des.0[0] + cur.0[1] * des.0[1] + cur.0[2] * des.0[2] + cur.0[3] * des.0[3]
            < 0.0
        {
            cur = Quat([-cur.0[0], -cur.0[1], -cur.0[2], -cur.0[3]]);
        }
        let e = cur.conjugate() * des;
        let world = m3_vec(&links[JOINTS - 1].r, Vec3::new(e.0[1], e.0[2], e.0[3]));
        for i in 0..3 {
            error[i + 3] = (-world[i]).clamp(self.rot_clip[i][0], self.rot_clip[i][1]);
        }

        // Integrator, clamped before the control law sees it.
        for i in 0..3 {
            self.error_i[i] = (self.error_i[i] + error[i]).clamp(-0.1, 0.1);
            self.error_i[i + 3] = (self.error_i[i + 3] + error[i + 3]).clamp(-0.3, 0.3);
        }

        // tau_task = J^T (-K e - D (J dq) - Ki e_i)
        let mut v = [0.0f32; 6];
        for i in 0..JOINTS {
            for k in 0..3 {
                v[k] += jv[i][k] * state.dq[i];
                v[k + 3] += jw[i][k] * state.dq[i];
            }
        }
        let mut wrench = [0.0f32; 6];
        for k in 0..3 {
            wrench[k] = -self.stiffness[k] * error[k] - self.damping[k] * v[k]
                - self.ki[0] * self.error_i[k];
            wrench[k + 3] = -self.stiffness[k + 3] * error[k + 3]
                - self.damping[k + 3] * v[k + 3]
                - self.ki[1] * self.error_i[k + 3];
        }
        let mut tau_task = [0.0f32; JOINTS];
        for i in 0..JOINTS {
            for k in 0..3 {
                tau_task[i] += jv[i][k] * wrench[k] + jw[i][k] * wrench[k + 3];
            }
        }

        let tau_null = self.nullspace(model, state, &jv, &jw);
        let tau_gc = gravity_coriolis(model, state, &links);

        let mut tau = [0.0f32; JOINTS];
        for i in 0..JOINTS {
            let wanted = tau_task[i] + tau_null[i] + tau_gc[i];
            let difference = wanted - self.tau_prev[i];
            tau[i] = self.tau_prev[i] + difference.clamp(-DELTA_TAU_MAX, DELTA_TAU_MAX);
        }
        self.tau_prev = tau;

        // Filter the gains and the command toward their targets.
        for k in 0..6 {
            self.stiffness[k] =
                FILTER * self.stiffness_target[k] + (1.0 - FILTER) * self.stiffness[k];
            self.damping[k] = FILTER * self.damping_target[k] + (1.0 - FILTER) * self.damping[k];
        }
        self.ki[0] = FILTER * self.ki_target[0] + (1.0 - FILTER) * self.ki[0];
        self.ki[1] = FILTER * self.ki_target[1] + (1.0 - FILTER) * self.ki[1];
        self.nullspace = FILTER * self.nullspace_target + (1.0 - FILTER) * self.nullspace;
        self.joint1_nullspace =
            FILTER * self.joint1_nullspace_target + (1.0 - FILTER) * self.joint1_nullspace;
        self.position_d = self.position_d + (self.position_d_target - self.position_d) * FILTER;
        self.orientation_d = slerp(self.orientation_d, self.orientation_d_target, FILTER);

        tau
    }

    fn nullspace(
        &self,
        model: &Model,
        state: &State,
        jv: &[Vec3; JOINTS],
        jw: &[Vec3; JOINTS],
    ) -> [f32; JOINTS] {
        // Damped pseudo-inverse of J^T (SERL uses a damped SVD; the damping
        // term is the same 0.2).
        let mut a = [[0.0f32; 6]; 6];
        for i in 0..6 {
            for j in 0..6 {
                let mut sum = 0.0;
                for k in 0..JOINTS {
                    sum += row(jv, jw, i, k) * row(jv, jw, j, k);
                }
                a[i][j] = sum;
            }
            a[i][i] += 0.2 * 0.2;
        }
        let mut x = [[0.0f32; JOINTS]; 6];
        for k in 0..JOINTS {
            let mut rhs = [0.0f32; 6];
            for i in 0..6 {
                rhs[i] = row(jv, jw, i, k);
            }
            let solved = cholesky_solve(&a, &rhs);
            for i in 0..6 {
                x[i][k] = solved[i];
            }
        }

        let mut pull = [0.0f32; JOINTS];
        for i in 0..JOINTS {
            let mut qe = model.posture[i] - state.q[i];
            let mut dqe = state.dq[i];
            if i == 0 {
                qe *= self.joint1_nullspace;
                dqe *= 2.0 * sqrt(self.joint1_nullspace);
            }
            pull[i] = self.nullspace * qe - (2.0 * sqrt(self.nullspace)) * dqe;
        }

        let mut tau = [0.0f32; JOINTS];
        for i in 0..JOINTS {
            let mut out = pull[i];
            for j in 0..JOINTS {
                let mut projected = 0.0;
                for k in 0..6 {
                    projected += row(jv, jw, k, i) * x[k][j];
                }
                out -= projected * pull[j];
            }
            tau[i] = out;
        }
        tau
    }
}

fn slerp(a: Quat, b: Quat, t: f32) -> Quat {
    let dot = a.0[0] * b.0[0] + a.0[1] * b.0[1] + a.0[2] * b.0[2] + a.0[3] * b.0[3];
    let (sign, dot) = if dot < 0.0 { (-1.0, -dot) } else { (1.0, dot) };
    if dot > 0.9995 {
        let mut v = [0.0f32; 4];
        for i in 0..4 {
            v[i] = a.0[i] + (sign * b.0[i] - a.0[i]) * t;
        }
        let n = sqrt(v[0] * v[0] + v[1] * v[1] + v[2] * v[2] + v[3] * v[3]);
        return Quat([v[0] / n, v[1] / n, v[2] / n, v[3] / n]);
    }
    let theta = libm::acosf(dot.clamp(-1.0, 1.0));
    let sin = libm::sinf(theta);
    let wa = libm::sinf((1.0 - t) * theta) / sin;
    let wb = libm::sinf(t * theta) / sin * sign;
    Quat([
        wa * a.0[0] + wb * b.0[0],
        wa * a.0[1] + wb * b.0[1],
        wa * a.0[2] + wb * b.0[2],
        wa * a.0[3] + wb * b.0[3],
    ])
}

pub(crate) fn model() -> Model {
    let mut mass = [0.0; LINKS];
    let mut com = [Vec3::new(0.0, 0.0, 0.0); LINKS];
    let mut inertia = [[0.0; 6]; LINKS];
    mass[..JOINTS].copy_from_slice(&kin::MASS);
    com[..JOINTS].copy_from_slice(&kin::COM);
    inertia[..JOINTS].copy_from_slice(&kin::INERTIA);
    mass[JOINTS] = kin::TIP_MASS;
    com[JOINTS] = kin::TIP_COM;
    inertia[JOINTS] = kin::TIP_INERTIA;
    Model {
        mass,
        com,
        inertia,
        posture: kin::HOME_Q.unwrap_or([0.0; JOINTS]),
    }
}

pub(crate) fn forward(q: &[f32; JOINTS]) -> ([Link; LINKS], Quat) {
    let mut links = [Link {
        p: Vec3::new(0.0, 0.0, 0.0),
        r: identity(),
        z: Vec3::new(0.0, 0.0, 0.0),
    };
        LINKS];
    let mut pos = Vec3::new(0.0, 0.0, 0.0);
    let mut ori = Quat::IDENTITY;
    for i in 0..JOINTS {
        let joint = &kin::JOINTS[i];
        pos = pos + ori.rotate(joint.offset);
        ori = ori * joint.quat;
        let z = ori.rotate(joint.axis);
        ori = ori * Quat::from_axis_angle(joint.axis, q[i]);
        links[i] = Link {
            p: pos,
            r: from_quat(ori),
            z,
        };
    }
    let flange = ori;
    let hand_ori = flange * kin::TIP_QUAT;
    links[JOINTS] = Link {
        p: pos + flange.rotate(kin::TIP_OFFSET),
        r: from_quat(hand_ori),
        z: links[JOINTS - 1].z,
    };
    (links, flange)
}

pub(crate) fn jacobian(links: &[Link; LINKS]) -> ([Vec3; JOINTS], [Vec3; JOINTS]) {
    let tip = links[JOINTS].p;
    let mut jv = [Vec3::new(0.0, 0.0, 0.0); JOINTS];
    let mut jw = [Vec3::new(0.0, 0.0, 0.0); JOINTS];
    for i in 0..JOINTS {
        jv[i] = links[i].z.cross(tip - links[i].p);
        jw[i] = links[i].z;
    }
    (jv, jw)
}

#[derive(Clone, Copy)]
pub(crate) struct Link {
    p: Vec3,
    r: M3,
    z: Vec3,
}

/// One step of the plant: a resolved-rate position servo that drives the grasp
/// point toward `target` at `gain` per cycle, joints clamped to their ranges.
pub(crate) fn servo_step(q: &[f32; JOINTS], target: Vec3, gain: f32) -> [f32; JOINTS] {
    let (links, _) = forward(q);
    let (jv, _) = jacobian(&links);
    let error = target - links[JOINTS].p;

    let mut a = [[0.0f32; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            let mut sum = 0.0;
            for k in 0..JOINTS {
                sum += jv[k][i] * jv[k][j];
            }
            a[i][j] = sum;
        }
        a[i][i] += 1.0e-4;
    }
    let y = solve3(&a, &[error[0], error[1], error[2]]);

    let mut out = *q;
    for i in 0..JOINTS {
        let mut dq = 0.0;
        for k in 0..3 {
            dq += jv[i][k] * y[k];
        }
        let mut next = q[i] + gain * dq;
        if let Some([lo, hi]) = kin::JOINTS[i].range {
            next = next.clamp(lo, hi);
        }
        out[i] = next;
    }
    out
}

/// Gaussian elimination with partial pivoting for a 3x3 system.
fn solve3(a: &[[f32; 3]; 3], b: &[f32; 3]) -> [f32; 3] {
    let mut m = [[a[0][0], a[0][1], a[0][2], b[0]],
                 [a[1][0], a[1][1], a[1][2], b[1]],
                 [a[2][0], a[2][1], a[2][2], b[2]]];
    for col in 0..3 {
        let mut pivot = col;
        for row in (col + 1)..3 {
            if absf(m[row][col]) > absf(m[pivot][col]) {
                pivot = row;
            }
        }
        m.swap(col, pivot);
        let d = m[col][col];
        if absf(d) < 1.0e-9 {
            return [0.0; 3];
        }
        for k in col..4 {
            m[col][k] /= d;
        }
        for row in 0..3 {
            if row != col {
                let factor = m[row][col];
                for k in col..4 {
                    m[row][k] -= factor * m[col][k];
                }
            }
        }
    }
    [m[0][3], m[1][3], m[2][3]]
}

fn absf(x: f32) -> f32 {
    if x < 0.0 { -x } else { x }
}

fn row(jv: &[Vec3; JOINTS], jw: &[Vec3; JOINTS], r: usize, k: usize) -> f32 {
    if r < 3 {
        jv[k][r]
    } else {
        jw[k][r - 3]
    }
}

pub(crate) fn gravity_coriolis(model: &Model, state: &State, links: &[Link; LINKS]) -> [f32; JOINTS] {
    let zero = Vec3::new(0.0, 0.0, 0.0);
    let mut w = [zero; LINKS];
    let mut alpha = [zero; LINKS];
    let mut a = [zero; LINKS];

    let mut w_prev = zero;
    let mut al_prev = zero;
    let mut a_prev = Vec3::new(0.0, 0.0, GRAVITY);
    let mut p_prev = Vec3::new(0.0, 0.0, 0.0);
    for i in 0..LINKS {
        let (w_i, al_i) = if i < JOINTS {
            (
                w_prev + links[i].z * state.dq[i],
                al_prev + w_prev.cross(links[i].z * state.dq[i]),
            )
        } else {
            (w_prev, al_prev)
        };
        let d = links[i].p - p_prev;
        let a_i = a_prev + al_prev.cross(d) + w_prev.cross(w_prev.cross(d));
        w[i] = w_i;
        alpha[i] = al_i;
        a[i] = a_i;
        w_prev = w_i;
        al_prev = al_i;
        a_prev = a_i;
        p_prev = links[i].p;
    }

    let mut f = [zero; LINKS];
    let mut n = [zero; LINKS];
    for i in 0..LINKS {
        let rc = m3_vec(&links[i].r, model.com[i]);
        let ac = a[i] + alpha[i].cross(rc) + w[i].cross(w[i].cross(rc));
        let iw = world_inertia(&links[i].r, &model.inertia[i]);
        f[i] = ac * model.mass[i];
        n[i] = m3_vec(&iw, alpha[i]) + w[i].cross(m3_vec(&iw, w[i]));
    }

    let mut tau = [0.0f32; JOINTS];
    let mut f_next = zero;
    let mut n_next = zero;
    let mut p_next = zero;
    for i in (0..LINKS).rev() {
        let rc = m3_vec(&links[i].r, model.com[i]);
        let mut ni = n[i] + n_next + rc.cross(f[i]);
        if i + 1 < LINKS {
            ni = ni + (p_next - links[i].p).cross(f_next);
        }
        if i < JOINTS {
            tau[i] = ni.dot(links[i].z);
        }
        f_next = f[i] + f_next;
        n_next = ni;
        p_next = links[i].p;
    }
    tau
}

fn world_inertia(r: &M3, inertia: &[f32; 6]) -> M3 {
    let local = [
        [inertia[0], inertia[3], inertia[4]],
        [inertia[3], inertia[1], inertia[5]],
        [inertia[4], inertia[5], inertia[2]],
    ];
    let rt = transpose(r);
    m3_mul(&m3_mul(r, &local), &rt)
}

fn identity() -> M3 {
    [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
}

fn transpose(a: &M3) -> M3 {
    [
        [a[0][0], a[1][0], a[2][0]],
        [a[0][1], a[1][1], a[2][1]],
        [a[0][2], a[1][2], a[2][2]],
    ]
}

fn m3_mul(a: &M3, b: &M3) -> M3 {
    let mut out = [[0.0f32; 3]; 3];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            for k in 0..3 {
                *cell += a[i][k] * b[k][j];
            }
        }
    }
    out
}

fn m3_vec(a: &M3, v: Vec3) -> Vec3 {
    Vec3::new(
        a[0][0] * v[0] + a[0][1] * v[1] + a[0][2] * v[2],
        a[1][0] * v[0] + a[1][1] * v[1] + a[1][2] * v[2],
        a[2][0] * v[0] + a[2][1] * v[1] + a[2][2] * v[2],
    )
}

fn from_quat(q: Quat) -> M3 {
    let [w, x, y, z] = q.0;
    [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y - w * z),
            2.0 * (x * z + w * y),
        ],
        [
            2.0 * (x * y + w * z),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z - w * x),
        ],
        [
            2.0 * (x * z - w * y),
            2.0 * (y * z + w * x),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ]
}

fn cholesky_solve(a: &[[f32; 6]; 6], b: &[f32; 6]) -> [f32; 6] {
    let mut l = [[0.0f32; 6]; 6];
    for i in 0..6 {
        for j in 0..=i {
            let mut sum = a[i][j];
            for k in 0..j {
                sum -= l[i][k] * l[j][k];
            }
            l[i][j] = if i == j { sqrt(sum) } else { sum / l[j][j] };
        }
    }
    let mut y = [0.0f32; 6];
    for i in 0..6 {
        let mut sum = b[i];
        for k in 0..i {
            sum -= l[i][k] * y[k];
        }
        y[i] = sum / l[i][i];
    }
    let mut x = [0.0f32; 6];
    for i in (0..6).rev() {
        let mut sum = y[i];
        for k in (i + 1)..6 {
            sum -= l[k][i] * x[k];
        }
        x[i] = sum / l[i][i];
    }
    x
}

fn sqrt(x: f32) -> f32 {
    libm::sqrtf(x)
}
