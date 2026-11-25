//! Rigid-body dynamics and Cartesian impedance control for the 7-joint chain.
//!
//! The controller mirrors the one a Franka runs on its control box for the
//! recording project (the `franka_ros` Cartesian impedance example): pose
//! error becomes a Cartesian wrench, `Jᵀ·wrench` the task torque, a nullspace
//! pull holds a nominal posture, and gravity/Coriolis come from one recursive
//! Newton-Euler pass. Torques are recomputed from scratch every cycle.

use kinematics::prelude::{Quat, Vec3};

use crate::kin;

type M3 = [[f32; 3]; 3];

pub(crate) const JOINTS: usize = kin::NJ;
/// Joint links plus the fixed hand that rides on the last one.
pub(crate) const LINKS: usize = JOINTS + 1;

const GRAVITY: f32 = 9.81;

pub(crate) struct Model {
    pub mass: [f32; LINKS],
    /// Centre of mass in each link frame.
    pub com: [Vec3; LINKS],
    /// Symmetric inertia about the COM in the link frame:
    /// `Ixx Iyy Izz Ixy Ixz Iyz`.
    pub inertia: [[f32; 6]; LINKS],
    /// Posture held by the nullspace layer.
    pub posture: [f32; JOINTS],
}

pub(crate) struct Gains {
    pub linear: f32,
    pub angular: f32,
    pub nullspace: f32,
}

pub(crate) struct Target {
    pub pos: Vec3,
    /// Flange orientation (the dataset's convention).
    pub rot: Quat,
}

pub(crate) struct State {
    pub q: [f32; JOINTS],
    pub dq: [f32; JOINTS],
}

#[derive(Clone, Copy)]
pub(crate) struct Link {
    /// Link origin in world.
    p: Vec3,
    /// Body-to-world rotation.
    r: M3,
    /// Joint axis in world (the hand reuses the last joint's, unused).
    z: Vec3,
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

/// Torque command for one control cycle.
pub(crate) fn torques(model: &Model, state: &State, target: &Target, gains: &Gains) -> [f32; JOINTS] {
    let (links, flange) = forward(&state.q);

    let mut tau_task = [0.0f32; JOINTS];
    let (jv, jw) = jacobian(&links);
    let mut v_lin = Vec3::new(0.0, 0.0, 0.0);
    let mut v_ang = Vec3::new(0.0, 0.0, 0.0);
    for i in 0..JOINTS {
        v_lin = v_lin + jv[i] * state.dq[i];
        v_ang = v_ang + jw[i] * state.dq[i];
    }

    let e_pos = links[JOINTS].p - target.pos;
    let e_ori = orientation_error(flange, &links[JOINTS - 1].r, target);
    let d_lin = 2.0 * sqrt(gains.linear);
    let d_ang = 2.0 * sqrt(gains.angular);
    let f_lin = e_pos * (-gains.linear) - v_lin * d_lin;
    let f_ang = e_ori * (-gains.angular) - v_ang * d_ang;
    for i in 0..JOINTS {
        tau_task[i] = jv[i].dot(f_lin) + jw[i].dot(f_ang);
    }

    let tau_null = nullspace(model, state, gains, &jv, &jw);
    let tau_gc = gravity_coriolis(model, state, &links);

    let mut tau = [0.0f32; JOINTS];
    for i in 0..JOINTS {
        tau[i] = tau_task[i] + tau_null[i] + tau_gc[i];
    }
    tau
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

fn orientation_error(current: Quat, current_r: &M3, target: &Target) -> Vec3 {
    let mut err = current.conjugate() * target.rot;
    if err.0[0] < 0.0 {
        err = Quat([-err.0[0], -err.0[1], -err.0[2], -err.0[3]]);
    }
    let v = Vec3::new(err.0[1], err.0[2], err.0[3]);
    m3_vec(current_r, v) * -1.0
}

pub(crate) fn nullspace(
    model: &Model,
    state: &State,
    gains: &Gains,
    jv: &[Vec3; JOINTS],
    jw: &[Vec3; JOINTS],
) -> [f32; JOINTS] {
    let mut a = [[0.0f32; 6]; 6];
    for i in 0..6 {
        for j in 0..6 {
            let mut sum = 0.0;
            for k in 0..JOINTS {
                sum += row(jv, jw, i, k) * row(jv, jw, j, k);
            }
            a[i][j] = sum;
        }
        a[i][i] += 1.0e-4;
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
        pull[i] = gains.nullspace * (model.posture[i] - state.q[i])
            - 2.0 * sqrt(gains.nullspace) * state.dq[i];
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
    let mut a_prev = Vec3::new(0.0, 0.0, -GRAVITY) * -1.0;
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
