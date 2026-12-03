#![cfg_attr(any(target_os = "none", target_os = "rcore"), no_std, no_main)]
#![allow(unexpected_cfgs)]

//! SERL peg insertion on the bare-metal core, closed through a force loop:
//! the reference is the task's own grasp pose and its compliance / precision
//! parameter sets, the controller is the ported `serl_franka_controllers`
//! Cartesian impedance law at 1 kHz, the plant is a resolved-rate position
//! servo, and a three-axis contact force feeds an admittance term that shifts
//! the commanded pose. What is measured is the controller's own work.

remu_macro::mod_prv!(kin, dynamics, force);

use kinematics::prelude::{Basic, Chain, Quat, Task, Vec3};
use libm::sqrtf;
use remu_hal::{bench_start, bench_stop, exit_failure, exit_success};

use crate::dynamics::{Controller, Model, State, Target};
use crate::force::{Contact, Sensor};

const JOINTS: usize = kin::NJ;

/// Cycles measured at the controller's 1 kHz rate.
const TICKS: u32 = 1100;
const PERIOD: f32 = 0.001;
const DESCENT_S: f32 = 1.0;

/// SERL's `TARGET_POSE`: metres and `[yaw, pitch, roll]`.
const TARGET_POS: [f32; 3] = [0.5906439143742067, 0.07771711953459341, 0.0937835826958042];
const TARGET_RPY: [f32; 3] = [3.1099675, 0.0146619, -0.0078615];
const RESET_LIFT: f32 = 0.1;

/// Contact force that switches the controller to PRECISION (N).
const CONTACT_N: f32 = 2.0;
/// Force at which the descent stops (N).
const FORCE_LIMIT_N: f32 = 20.0;
/// Admittance stiffness: metres of command shift per newton.
const ADMITTANCE: f32 = 3000.0;
/// Plant servo gain per 1 ms cycle.
const SERVO_GAIN: f32 = 0.2;

const ARM: Chain<{ kin::NJ }> = Chain {
    joints: &kin::JOINTS,
    tip_offset: kin::TIP_OFFSET,
    tip_quat: kin::TIP_QUAT,
};

/// `franka_env/utils/rotations.py: euler_2_quat`, including its yaw flip.
fn serl_rotation(rpy: [f32; 3]) -> Quat {
    let yaw = core::f32::consts::PI - rpy[0];
    Quat::from_axis_angle(Vec3::new(0.0, 0.0, 1.0), yaw)
        * Quat::from_axis_angle(Vec3::new(0.0, 1.0, 0.0), rpy[1])
        * Quat::from_axis_angle(Vec3::new(1.0, 0.0, 0.0), rpy[2])
}

fn solve_pose(
    position: Vec3,
    orientation: Quat,
    seed: &[f32; JOINTS],
) -> ([f32; JOINTS], f32, f32) {
    let mut q = *seed;
    for _ in 0..60 {
        let task = Task {
            ori: Some((orientation, 1.0)),
            ..Task::position(position)
        };
        let _ = ARM.solve::<Basic>(&mut q, &task, 16);
    }
    let tip = ARM.tip_pos(&q);
    let (_, tip_ori) = ARM.tip_frame(&q);
    let e = tip_ori.conjugate() * orientation;
    let v = sqrtf(e.0[1] * e.0[1] + e.0[2] * e.0[2] + e.0[3] * e.0[3]).min(1.0);
    (
        q,
        sqrtf((tip - position).dot(tip - position)),
        2.0 * libm::asinf(v),
    )
}

#[remu_hal::entry]
fn main() -> ! {
    remu_hal::init();

    let mut model: Model = dynamics::model();
    let target_pos = Vec3::new(TARGET_POS[0], TARGET_POS[1], TARGET_POS[2]);
    let reset_pos = target_pos + Vec3::new(0.0, 0.0, RESET_LIFT);
    let target_ori = serl_rotation(TARGET_RPY) * kin::TIP_QUAT;

    let home = kin::HOME_Q.unwrap_or([0.0; JOINTS]);
    let (q_reset, pos_e0, ori_e0) = solve_pose(reset_pos, target_ori, &home);
    let (_, pos_e1, ori_e1) = solve_pose(target_pos, target_ori, &q_reset);
    model.posture = q_reset;

    let contact = Contact {
        hole_x: TARGET_POS[0] + 0.003,
        hole_y: TARGET_POS[1],
        hole_top: TARGET_POS[2] + 0.01,
        peg_radius: 0.010,
        hole_radius: 0.0105,
        lateral_stiffness: 5000.0,
        axial_stiffness: 20000.0,
        friction: 0.2,
        floor_depth: 0.01,
    };
    let mut sensor = Sensor::new(0.2);

    remu_hal::println!(
        "robot_ik: serl peg nj={} ticks={} period_us={}",
        JOINTS,
        TICKS,
        (PERIOD * 1.0e6) as u32,
    );
    remu_hal::println!(
        "robot_ik: ik reset={:.2}mm/{:.3}deg target={:.2}mm/{:.3}deg",
        pos_e0 * 1000.0,
        ori_e0.to_degrees(),
        pos_e1 * 1000.0,
        ori_e1.to_degrees(),
    );

    let mut controller = Controller::new(reset_pos, target_ori);
    controller.set_gains(&dynamics::COMPLIANCE);

    let mut q = q_reset;
    let mut state = State {
        q: q_reset,
        dq: [0.0; JOINTS],
    };
    let mut precision = false;
    let mut stopped = false;
    let mut held_s = 0.0f32;
    let mut max_force = 0.0f32;
    let mut max_shift = 0.0f32;
    let mut max_tau = 0.0f32;
    let mut sum_tau = 0.0f32;
    let mut checksum = 0u32;
    let mut cycles = 0u32;

    for tick in 0..TICKS {
        let t = tick as f32 * PERIOD;
        let mut s = (t / DESCENT_S).min(1.0);
        if stopped {
            s = held_s;
        } else {
            held_s = s;
        }
        let reference = reset_pos + (target_pos - reset_pos) * s;

        // Sense: peg-in-hole contact, then the sensor's first-order lag.
        let tip = ARM.tip_pos(&q);
        let measured = sensor.update(contact.measure(tip));
        let force_norm = force::norm(measured);

        // Admittance: shift the command away from the contact force.
        let shift = Vec3::new(
            measured[0] / ADMITTANCE,
            measured[1] / ADMITTANCE,
            measured[2] / ADMITTANCE,
        );
        let command = reference + shift;

        // Plant: resolved-rate servo toward the commanded pose.
        let next = dynamics::servo_step(&q, command, SERVO_GAIN);
        for i in 0..JOINTS {
            state.dq[i] = (next[i] - q[i]) / PERIOD;
        }
        q = next;
        state.q = q;

        if force_norm > CONTACT_N && !precision {
            precision = true;
            controller.set_gains(&dynamics::PRECISION);
        }
        if force_norm > FORCE_LIMIT_N {
            stopped = true;
        }

        bench_start();
        let tau = controller.update(
            &model,
            &state,
            &Target {
                pos: command,
                rot: target_ori,
            },
        );
        bench_stop();

        let mut norm = 0.0f32;
        for value in tau {
            norm += value * value;
            checksum = checksum.rotate_left(5) ^ value.to_bits();
        }
        let norm = sqrtf(norm);
        max_tau = max_tau.max(norm);
        sum_tau += norm;
        max_force = max_force.max(force_norm);
        let shift_norm = sqrtf(shift.dot(shift));
        max_shift = max_shift.max(shift_norm);
        cycles += 1;

        if tick % 100 == 0 {
            remu_hal::println!(
                "robot_ik: tick={} |tau|={:.2}Nm |F|={:.2}N shift={:.2}mm s={:.3}",
                tick,
                norm,
                force_norm,
                shift_norm * 1000.0,
                s
            );
        }
    }

    remu_hal::println!(
        "robot_ik: ticks={} max_tau={:.2}Nm mean_tau={:.2}Nm max_force={:.2}N max_shift={:.2}mm checksum={:#010x}",
        cycles,
        max_tau,
        sum_tau / cycles as f32,
        max_force,
        max_shift * 1000.0,
        checksum,
    );
    if !max_tau.is_finite() || max_tau > 1000.0 || !max_force.is_finite() {
        exit_failure();
    }
    exit_success();
}
