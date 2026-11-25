#![cfg_attr(any(target_os = "none", target_os = "rcore"), no_std, no_main)]
#![allow(unexpected_cfgs)]

//! Recorded Panda pose replay through a Cartesian impedance controller: the
//! reference is episode 141's own `observation.state` (grasp point plus flange
//! roll/pitch/yaw), the plant state is the recorded joint stream, and every
//! millisecond the controller returns joint torques from the pose error, a
//! nullspace pull and gravity/Coriolis. That is the job the recording
//! project's robot runs on its control box; no actuator device, no physics
//! and no window here.

remu_macro::mod_prv!(kin, traj, dynamics);

use kinematics::prelude::{Quat, Vec3};
use libm::sqrtf;
use remu_hal::{bench_start, bench_stop, exit_failure, exit_success};

use crate::dynamics::{Gains, Model, State, Target};

const JOINTS: usize = traj::JOINTS;
const SAMPLES: usize = traj::SAMPLES;

/// Control cycles measured, at the controller's 1 kHz rate.
const TICKS: u32 = 1000;
/// Controller period (s): the robot-side impedance loop runs at 1 kHz.
const PERIOD: f32 = 0.001;

const LINEAR: f32 = 150.0;
const ANGULAR: f32 = 10.0;
const NULLSPACE: f32 = 10.0;

/// Phase microbenchmarks run before the control loop. Their START/STOP pairs
/// (64 iterations each) land in the platform timer's aggregates, so a run with
/// this enabled is for the breakdown only, never for the per-cycle numbers.
const PHASES: bool = false;

/// `R = Rz(yaw) * Ry(pitch) * Rx(roll)`, the dataset's flange convention.
fn flange_rotation(roll: f32, pitch: f32, yaw: f32) -> Quat {
    Quat::from_axis_angle(Vec3::new(0.0, 0.0, 1.0), yaw)
        * Quat::from_axis_angle(Vec3::new(0.0, 1.0, 0.0), pitch)
        * Quat::from_axis_angle(Vec3::new(1.0, 0.0, 0.0), roll)
}

fn nlerp(a: Quat, b: Quat, t: f32) -> Quat {
    let dot = a.0[0] * b.0[0] + a.0[1] * b.0[1] + a.0[2] * b.0[2] + a.0[3] * b.0[3];
    let sign = if dot < 0.0 { -1.0 } else { 1.0 };
    let mut v = [0.0f32; 4];
    for (i, out) in v.iter_mut().enumerate() {
        *out = a.0[i] + (sign * b.0[i] - a.0[i]) * t;
    }
    let norm = sqrtf(v[0] * v[0] + v[1] * v[1] + v[2] * v[2] + v[3] * v[3]);
    Quat([v[0] / norm, v[1] / norm, v[2] / norm, v[3] / norm])
}

/// Last interval latched by the platform timer (`nzea_bench` window, `+0xc`).
fn last_cycles() -> u32 {
    unsafe { core::ptr::read_volatile(0x0020_000cu32 as *const u32) }
}

fn measure<F: FnMut()>(mut work: F, iters: u32) -> u32 {
    bench_start();
    for _ in 0..iters {
        work();
    }
    bench_stop();
    last_cycles()
}

fn bench_phases(model: &Model, state: &State, gains: &Gains) {
    use core::hint::black_box;

    let q = state.q;
    let (links, _) = dynamics::forward(&q);
    let (jv, jw) = dynamics::jacobian(&links);
    let target = Target {
        pos: Vec3::new(0.121, 0.471, 0.315),
        rot: flange_rotation(1.734, 0.717, 1.721),
    };

    bench_start();
    bench_stop();

    let n = 64u32;
    let fk = measure(
        || {
            black_box(dynamics::forward(black_box(&q)));
        },
        n,
    ) / n;
    let jac = measure(
        || {
            black_box(dynamics::jacobian(black_box(&links)));
        },
        n,
    ) / n;
    let nsp = measure(
        || {
            black_box(dynamics::nullspace(
                black_box(model),
                black_box(state),
                black_box(gains),
                black_box(&jv),
                black_box(&jw),
            ));
        },
        n,
    ) / n;
    let rnea = measure(
        || {
            black_box(dynamics::gravity_coriolis(
                black_box(model),
                black_box(state),
                black_box(&links),
            ));
        },
        n,
    ) / n;
    let full = measure(
        || {
            black_box(dynamics::torques(
                black_box(model),
                black_box(state),
                black_box(&target),
                black_box(gains),
            ));
        },
        n,
    ) / n;

    let mut angle = 0.0f32;
    let trig = measure(
        || {
            angle = black_box(angle) + 0.013;
            black_box(Quat::from_axis_angle(
                Vec3::new(0.0, 0.0, 1.0),
                black_box(angle),
            ));
        },
        n,
    ) / n;

    remu_hal::println!(
        "phase: fk={} jacobian={} nullspace={} rnea={} full={} trig_pair={}",
        fk,
        jac,
        nsp,
        rnea,
        full,
        trig,
    );
}

#[remu_hal::entry]
fn main() -> ! {
    remu_hal::init();

    let mut model: Model = dynamics::model();
    let gains = Gains {
        linear: LINEAR,
        angular: ANGULAR,
        nullspace: NULLSPACE,
    };

    let mut pos = [[0.0f32; 3]; SAMPLES];
    let mut rot = [Quat::IDENTITY; SAMPLES];
    let mut qs = [[0.0f32; JOINTS]; SAMPLES];
    for index in 0..SAMPLES {
        let s = traj::sample(index);
        qs[index].copy_from_slice(&s[..JOINTS]);
        pos[index] = [s[7], s[8], s[9]];
        rot[index] = flange_rotation(s[10], s[11], s[12]);
    }
    model.posture = qs[0];

    let mut state = State {
        q: qs[0],
        dq: [0.0; JOINTS],
    };
    let start = dynamics::torques(
        &model,
        &state,
        &Target {
            pos: Vec3::new(pos[0][0], pos[0][1], pos[0][2]),
            rot: rot[0],
        },
        &gains,
    );
    let mut start_norm = 0.0f32;
    for t in start {
        start_norm += t * t;
    }

    remu_hal::println!(
        "robot_ik: panda nj={} samples={} ticks={} period_us={}",
        JOINTS,
        SAMPLES,
        TICKS,
        (PERIOD * 1.0e6) as u32,
    );
    remu_hal::println!(
        "robot_ik: start pos=[{:.3} {:.3} {:.3}] |tau|={:.2}Nm",
        pos[0][0],
        pos[0][1],
        pos[0][2],
        sqrtf(start_norm),
    );
    remu_hal::println!(
        "robot_ik: tau=[{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} {:.2}]",
        start[0],
        start[1],
        start[2],
        start[3],
        start[4],
        start[5],
        start[6],
    );

    if PHASES {
        bench_phases(&model, &state, &gains);
    }

    let mut max_tau = 0.0f32;
    let mut sum_tau = 0.0f32;
    let mut checksum = 0u32;
    let mut cycles = 0u32;

    for tick in 0..TICKS {
        let at = tick as f32 * PERIOD * traj::SOURCE_HZ;
        let index = at as usize;
        if index + 1 >= SAMPLES {
            break;
        }
        let frac = at - index as f32;

        let a = qs[index];
        let b = qs[index + 1];
        for i in 0..JOINTS {
            state.q[i] = a[i] + (b[i] - a[i]) * frac;
            state.dq[i] = (b[i] - a[i]) * traj::SOURCE_HZ;
        }
        let pa = pos[index];
        let pb = pos[index + 1];
        let target = Target {
            pos: Vec3::new(
                pa[0] + (pb[0] - pa[0]) * frac,
                pa[1] + (pb[1] - pa[1]) * frac,
                pa[2] + (pb[2] - pa[2]) * frac,
            ),
            rot: nlerp(rot[index], rot[index + 1], frac),
        };

        bench_start();
        let tau = dynamics::torques(&model, &state, &target, &gains);
        bench_stop();

        let mut norm = 0.0f32;
        for t in tau {
            norm += t * t;
            checksum = checksum.rotate_left(5) ^ t.to_bits();
        }
        let norm = sqrtf(norm);
        max_tau = max_tau.max(norm);
        sum_tau += norm;
        cycles += 1;

        if tick % 200 == 0 {
            remu_hal::println!("robot_ik: tick={} |tau|={:.2}Nm", tick, norm);
        }
    }

    remu_hal::println!(
        "robot_ik: ticks={} max_tau={:.2}Nm mean_tau={:.2}Nm checksum={:#010x}",
        cycles,
        max_tau,
        sum_tau / cycles as f32,
        checksum,
    );
    if !max_tau.is_finite() || max_tau > 1000.0 {
        exit_failure();
    }
    exit_success();
}
