#![cfg_attr(any(target_os = "none", target_os = "rcore"), no_std, no_main)]
#![allow(unexpected_cfgs)]

// Panda controller: drives a Franka Emika Panda (7 joint servos + 1
// gripper channel) through the arm device registers. The host loads the
// Menagerie scene declared by `[package.metadata.remu] env.REMU_ARM_MODEL`;
// this app exits early when the model is not a Panda.
//
// Motion: the arm view publishes waypoints through the `motion` device. The
// app follows them at a fixed speed; without a command it holds the current
// target. Obstacles are *perceived*: each tick reads the scan device's laser
// fan, drops self returns against the arm's own link polyline (see `perceive`),
// and feeds the rest to the solver as 2.5D columns. Each control tick runs
// dense damped least-squares IK (`kinematics`, over the model-generated joint
// chain) and streams the solved configuration; the gripper opens and closes on
// a slow cycle. The chain length, `home` pose and the expected model counts are
// generated from the MJCF at build time (see `kin`). Run with the world device
// group: `--dev-addon configs/devices/world.conf`.

extern crate alloc;

remu_macro::mod_prv!(kin, perceive, playback, replay, trace);

use kinematics::prelude::{Avoiding, Chain, IkError, Residual, Task, Vec3};
use libm::{roundf, sinf, sqrtf};
use remu_hal::{
    MOTION_BLOCKED, MOTION_MAX_POINTS, MOTION_REACHED, MOTION_RUNNING, MOTION_UNREACHABLE,
    MTIME_TICK_HZ, SCAN_RAYS_MAX, armview_alive, bench_start, bench_stop, commit, exit_success,
    read_angle_incr, read_angle_min, read_motion, read_mtime, read_n_rays, read_nq, read_nu,
    read_origin_x, read_origin_y, read_origin_z, read_range, read_range_max, read_timestep,
    set_steps, set_target, write_motion_ack, write_motion_status,
};

/// Arm chain length, generated from the model (`mjcf`); the gripper rides the
/// actuator channel after the joints.
const JOINTS: usize = kin::NJ;
const GRIPPER: usize = JOINTS;

/// `home` keyframe pose (joints only), from the model's `home` key when
/// present; the hold target is its FK tip position.
const HOME: [f32; JOINTS] = match kin::HOME_Q {
    Some(home) => home,
    None => [0.0; JOINTS],
};

/// The generated chain as const data; `ARM.reach(..)` specializes to `NJ`.
const ARM: Chain<{ kin::NJ }> = Chain {
    joints: &kin::JOINTS,
    tip_offset: kin::TIP_OFFSET,
    tip_quat: kin::TIP_QUAT,
};

/// IK iterations per control tick.
const IK_ITERS: u32 = 16;

/// Obstacle avoidance: minimum clearance from the arm spine (m) and the
/// constraint row weight (heavy enough that a blocked crossing only grazes
/// the clearance zone instead of ploughing through it).
const AVOID_CLEARANCE: f32 = 0.08;
const AVOID_WEIGHT: f32 = 4.0;

/// Gripper channel range (model: 0..255, 255 = open).
const GRIPPER_OPEN: f32 = 255.0;
const GRIPPER_MOSTLY_CLOSED: f32 = 60.0;

/// Control period (~60 Hz).
const TICK_MS: u64 = 16;

/// Waypoint following: constant speed (m/s) and arrival tolerance (m).
const PATH_SPEED: f32 = 0.12;
const PATH_EPS: f32 = 0.008;

/// Report `UNREACHABLE` after this many ticks with a large IK residual.
const UNREACHABLE_RESIDUAL: f32 = 0.05;
const UNREACHABLE_TICKS: u32 = 30;

#[remu_hal::entry]
fn main() -> ! {
    remu_hal::init();
    #[cfg(any(unix, windows))]
    if let Some(arg) = std::env::args().nth(1) {
        if let Err(err) = replay::run(&arg) {
            eprintln!("robot_arm: {err}");
            remu_hal::exit_failure();
        }
        exit_success();
    }
    if let Some(controller) = Controller::new() {
        interactive(controller);
    }
    exit_success();
}

fn interactive(mut controller: Controller) {
    loop {
        // The monitor window is the only visible output: when it goes away,
        // stop instead of controlling with nothing to show.
        if !armview_alive() {
            remu_hal::println!("robot_arm: armview monitor closed, exiting");
            return;
        }
        controller.step();
    }
}

/// One control loop: arm state, target, perception and the latched command.
struct Controller {
    q: [f32; JOINTS],
    target: Vec3,
    perception: perceive::Perception,
    scan: Scan,
    motion: Motion,
    /// Simulated time at startup and the throttling watermark (ms).
    t0: u64,
    last: u64,
    tick: u32,
}

impl Controller {
    fn new() -> Option<Self> {
        let nu = read_nu();
        let nq = read_nq();
        remu_hal::println!("robot_arm: Menagerie Panda (nu={nu}, nq={nq})");
        if nu != kin::NU as u32 || nq != kin::NQ as u32 {
            remu_hal::println!(
                "robot_arm: unexpected model (nu={nu}, nq={nq}; expected nu={}, nq={}); set \
                 REMU_ARM_MODEL=$MUJOCO_MENAGERIE_DIR/{} (dev shell) and retry",
                kin::NU,
                kin::NQ,
                kin::SOURCE
            );
            return None;
        }

        // One commit ≈ TICK_MS of simulated time (the Panda steps at 2 ms).
        set_steps(Self::steps_per_tick());

        let home_tip = ARM.tip_pos(&HOME);
        let home_r = sqrtf(home_tip[0] * home_tip[0] + home_tip[1] * home_tip[1]);
        remu_hal::println!(
            "robot_arm: home tip=[{:.3} {:.3} {:.3}] r={:.3}",
            home_tip[0],
            home_tip[1],
            home_tip[2],
            home_r
        );

        let Some(scan) = Scan::new() else {
            remu_hal::println!(
                "robot_arm: no scan device (n_rays=0); run remu with \
                 `--dev-addon configs/devices/world.conf`"
            );
            return None;
        };

        Some(Self {
            q: HOME,
            target: home_tip,
            perception: perceive::Perception::new(),
            scan,
            motion: Motion::new(),
            t0: read_mtime(),
            last: 0,
            tick: 0,
        })
    }

    fn steps_per_tick() -> u32 {
        (roundf(TICK_MS as f32 / 1000.0 / read_timestep()) as u32).clamp(1, 64)
    }

    /// One control tick: advance the target, perceive, solve, publish.
    fn step(&mut self) {
        let ms = read_mtime().wrapping_sub(self.t0) * 1000 / MTIME_TICK_HZ;
        let t = ms as f32 / 1000.0;

        bench_start();
        self.motion.poll();
        let (residual, _) = self.control(t);
        bench_stop();
        self.telemetry(t, residual.pos, residual.gap);
        self.tick = self.tick.wrapping_add(1);
        self.wait(ms);
    }

    fn control(&mut self, t: f32) -> (Residual, Option<IkError>) {
        if self.motion.active() {
            self.target = self.motion.advance(self.target);
        }

        let fan = self.scan.read();
        let links = ARM.links(&self.q);
        self.perception.update(&fan, &links);
        let task = Task {
            obstacles: self.perception.obstacles(),
            clearance: AVOID_CLEARANCE,
            avoid_weight: AVOID_WEIGHT,
            ..Task::position(self.target)
        };
        let (residual, error) = match ARM.solve::<Avoiding>(&mut self.q, &task, IK_ITERS) {
            Ok(sol) => (sol.residual, None),
            Err(e) => (e.residual(), Some(e)),
        };
        self.motion.report(residual.pos, residual.gap);

        self.publish(t);
        (residual, error)
    }

    /// Stream the solved configuration to the servos.
    fn publish(&self, t: f32) {
        for (j, &qi) in self.q.iter().enumerate() {
            set_target(j, qi);
        }
        set_target(GRIPPER, gripper(t));
        commit();
    }

    fn telemetry(&self, t: f32, residual: f32, gap: f32) {
        if !self.tick.is_multiple_of(64) {
            return;
        }
        let tip = ARM.tip_pos(&self.q);
        remu_hal::println!(
            "t={:.2}s err={:.2}mm gap={:.0}mm obs={} self={} tip=[{:.3} {:.3} {:.3}]",
            t,
            residual * 1000.0,
            gap * 1000.0,
            self.perception.obstacles().len(),
            self.perception.self_hits(),
            tip[0],
            tip[1],
            tip[2]
        );
    }

    /// Throttle to the control period.
    fn wait(&mut self, now_ms: u64) {
        let mut now = now_ms;
        while now < self.last + TICK_MS {
            now = read_mtime().wrapping_sub(self.t0) * 1000 / MTIME_TICK_HZ;
        }
        self.last = now;
    }
}

/// Latched waypoint command and its progress.
struct Motion {
    seq: u32,
    path: [[f32; 3]; MOTION_MAX_POINTS],
    len: usize,
    idx: usize,
    unreachable: u32,
    reached: bool,
}

impl Motion {
    const fn new() -> Self {
        Self {
            seq: 0,
            path: [[0.0; 3]; MOTION_MAX_POINTS],
            len: 0,
            idx: 0,
            unreachable: 0,
            reached: false,
        }
    }

    /// Latch the device's command when its sequence moved.
    fn poll(&mut self) {
        let command = read_motion();
        if command.seq == self.seq {
            return;
        }
        self.seq = command.seq;
        write_motion_ack(command.seq);
        self.path = command.points;
        self.len = command.count.min(MOTION_MAX_POINTS);
        self.idx = 0;
        self.unreachable = 0;
        self.reached = false;
        if self.len == 0 {
            write_motion_status(0);
        } else {
            write_motion_status(MOTION_RUNNING);
        }
    }

    fn active(&self) -> bool {
        self.len > 0
    }

    /// One constant-speed step toward the current waypoint.
    fn advance(&mut self, mut target: Vec3) -> Vec3 {
        if self.idx >= self.len {
            return target;
        }
        let point = self.path[self.idx];
        let goal = Vec3::new(point[0], point[1], point[2]);
        let delta = goal - target;
        let dist = sqrtf(delta.dot(delta));
        let step = PATH_SPEED * (TICK_MS as f32 / 1000.0);
        if dist <= step.max(PATH_EPS) {
            target = goal;
            self.idx += 1;
        } else {
            target = target + delta * (step / dist);
        }
        target
    }

    /// Publish task status once the IK residual says something durable.
    fn report(&mut self, residual: f32, gap: f32) {
        if !self.active() {
            return;
        }
        if residual > UNREACHABLE_RESIDUAL {
            self.unreachable = (self.unreachable + 1).min(UNREACHABLE_TICKS);
            if self.unreachable == UNREACHABLE_TICKS {
                let status = if gap < AVOID_CLEARANCE {
                    MOTION_BLOCKED
                } else {
                    MOTION_UNREACHABLE
                };
                write_motion_status(status);
            }
        } else {
            self.unreachable = 0;
            if self.idx >= self.len && !self.reached {
                self.reached = true;
                write_motion_status(MOTION_REACHED);
            }
        }
    }
}

/// Fixed sensor installation plus the per-tick range buffer.
struct Scan {
    origin: Vec3,
    angle_min: f32,
    angle_incr: f32,
    range_max: f32,
    rays: usize,
    ranges: [f32; SCAN_RAYS_MAX],
}

impl Scan {
    fn new() -> Option<Self> {
        let rays = (read_n_rays() as usize).min(SCAN_RAYS_MAX);
        if rays == 0 {
            return None;
        }
        Some(Self {
            origin: Vec3::new(read_origin_x(), read_origin_y(), read_origin_z()),
            angle_min: read_angle_min(),
            angle_incr: read_angle_incr(),
            range_max: read_range_max(),
            rays,
            ranges: [0.0; SCAN_RAYS_MAX],
        })
    }

    /// Sample one frame; only the ranges change per tick.
    fn read(&mut self) -> perceive::Fan<'_> {
        for (i, r) in self.ranges.iter_mut().enumerate().take(self.rays) {
            *r = read_range(i);
        }
        perceive::Fan {
            origin: self.origin,
            angle_min: self.angle_min,
            angle_incr: self.angle_incr,
            range_max: self.range_max,
            ranges: &self.ranges[..self.rays],
        }
    }
}

/// Slow open/close cycle on the gripper channel.
fn gripper(t: f32) -> f32 {
    GRIPPER_MOSTLY_CLOSED + (GRIPPER_OPEN - GRIPPER_MOSTLY_CLOSED) * 0.5 * (1.0 + sinf(0.3 * t))
}
