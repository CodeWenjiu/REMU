//! Shared simulation core: one model + one data, driven by actuator targets
//! with a published snapshot for the monitor. Embedded by the bus arm device
//! (register surface) and the native host arm backend (direct calls), so both
//! platforms run the same behavior.

use std::sync::Arc;

use super::flow::ObstacleCommand;
use super::snapshot::ArmSnapshot;
use crate::{ModelSource, MujocoError, Session, TripleBuffer};

/// Default microsteps per commit: 16 × 1 ms ≈ one 60 Hz frame of simulated
/// time at the built-in toy arm's timestep.
const DEFAULT_STEPS: u32 = 16;

pub struct ArmCore {
    source: ModelSource,
    session: Session,
    /// Actuator targets (ctrl values), one per `session.nu()`.
    targets: Vec<f32>,
    steps: u32,
    commits: u32,
    /// Shared with the monitor window (read by the render thread).
    snapshot: Arc<TripleBuffer<ArmSnapshot>>,
    /// Desired obstacle set (read before each commit).
    obstacle_cmd: Arc<TripleBuffer<ObstacleCommand>>,
    /// Scratch buffers for the engine state transfers; `qpos`/`qvel`/`mocap`
    /// keep the last committed state, serving the register readback and the
    /// snapshot.
    ctrl: Vec<f64>,
    qpos: Vec<f64>,
    qvel: Vec<f64>,
    mocap: Vec<f64>,
    /// Bumped whenever the model is rebuilt for an obstacle set change.
    model_version: u64,
}

impl ArmCore {
    /// Load the model of `source` and publish its initial (obstacle-free) state.
    pub fn load(source: &ModelSource) -> Result<Self, MujocoError> {
        let session = source.load()?;
        let mut mocap = vec![0.0; 3 * session.mocap_count()];
        session.read_mocap(&mut mocap)?;
        debug_assert!(
            mocap.is_empty(),
            "arm model must not declare mocap bodies; obstacles are dynamic"
        );
        let mut core = Self {
            source: source.clone(),
            targets: vec![0.0; session.nu()],
            ctrl: vec![0.0; session.nu()],
            qpos: vec![0.0; session.nq()],
            qvel: vec![0.0; session.nv()],
            session,
            steps: DEFAULT_STEPS,
            commits: 0,
            snapshot: Arc::new(TripleBuffer::new()),
            obstacle_cmd: Arc::new(TripleBuffer::new()),
            mocap,
            model_version: 0,
        };
        core.publish();
        Ok(core)
    }

    /// Actuator target count (ctrl channels).
    pub fn nu(&self) -> usize {
        self.targets.len()
    }

    /// Joint position count.
    pub fn nq(&self) -> usize {
        self.session.nq()
    }

    pub fn time(&self) -> f64 {
        self.session.time()
    }

    pub fn timestep(&self) -> f64 {
        self.session.timestep()
    }

    pub fn steps(&self) -> u32 {
        self.steps
    }

    pub fn commits(&self) -> u32 {
        self.commits
    }

    pub fn target(&self, channel: usize) -> f32 {
        self.targets[channel]
    }

    /// Read MuJoCo's control inputs, not the pending targets for the next commit.
    pub fn read_ctrl(&self, out: &mut [f64]) -> Result<(), MujocoError> {
        self.session.read_ctrl(out)
    }

    pub fn set_target(&mut self, channel: usize, value: f32) {
        self.targets[channel] = value;
    }

    pub fn set_steps(&mut self, steps: u32) {
        self.steps = steps.clamp(1, 100_000);
    }

    /// Apply the targets, advance the simulation, publish a snapshot.
    pub fn commit(&mut self) {
        self.apply_obstacle_command();
        for (c, t) in self.ctrl.iter_mut().zip(&self.targets) {
            *c = f64::from(*t);
        }
        self.session.set_ctrl(&self.ctrl).expect("arm: ctrl size");
        for _ in 0..self.steps {
            self.session.step();
        }
        self.commits = self.commits.wrapping_add(1);
        self.publish();
    }

    /// Copy the engine state into the shared snapshot and the readback cache.
    pub fn publish(&mut self) {
        self.session
            .read_qpos(&mut self.qpos)
            .expect("arm: qpos size");
        self.session
            .read_qvel(&mut self.qvel)
            .expect("arm: qvel size");
        self.session
            .read_mocap(&mut self.mocap)
            .expect("arm: mocap size");
        let version = self.model_version;
        self.snapshot.publish(|snap| {
            snap.qpos.clone_from(&self.qpos);
            snap.qvel.clone_from(&self.qvel);
            snap.mocap.clone_from(&self.mocap);
            snap.model_version = version;
        });
    }

    /// Apply the newest UI obstacle set before the next physics step: a
    /// same-length set moves the bodies, a length change adds or removes them
    /// by rebuilding the model.
    fn apply_obstacle_command(&mut self) {
        let desired = self.obstacle_cmd.read().pos.clone();
        if !desired.len().is_multiple_of(3) {
            eprintln!(
                "arm: obstacle command length {} is not a multiple of 3",
                desired.len()
            );
            return;
        }
        if desired.len() == self.mocap.len() {
            if desired != self.mocap {
                self.session.set_mocap(&desired).expect("arm: mocap size");
                self.mocap = desired;
            }
            return;
        }
        if let Err(e) = self.rebuild(&desired) {
            eprintln!("arm: rebuilding the obstacle set failed: {e}");
        }
    }

    /// Rebuild the model with `positions` as the obstacle set, carrying the
    /// simulation state across the swap.
    fn rebuild(&mut self, positions: &[f64]) -> Result<(), MujocoError> {
        let obstacles = positions.as_chunks::<3>().0.to_vec();
        let mut session = self.source.load_with(&obstacles)?;
        session.copy_simulation_state(&self.session);
        session.set_mocap(positions)?;
        session.forward();
        self.session = session;
        self.mocap = positions.to_vec();
        self.model_version = self.model_version.wrapping_add(1);
        Ok(())
    }

    /// Read one joint position as of the last commit (from the cached state).
    pub fn read_qpos_f32(&self, joint: usize) -> f32 {
        self.qpos[joint] as f32
    }

    /// Cast one planar fan of rays from `origin` (world frame): ray `i` runs
    /// along yaw `angle_min + i * angle_incr` about world Z. `out` receives the
    /// nearest surface distance per ray, `f32::INFINITY` for no hit within
    /// `range_max`; rays are cast against the model as of its committed state.
    pub fn cast_fan(
        &mut self,
        origin: [f64; 3],
        angle_min: f64,
        angle_incr: f64,
        range_max: f64,
        out: &mut [f32],
    ) {
        let mut dirs = Vec::with_capacity(3 * out.len());
        for i in 0..out.len() {
            let a = angle_min + angle_incr * i as f64;
            dirs.extend_from_slice(&[a.cos(), a.sin(), 0.0]);
        }
        let mut dists = vec![0.0; out.len()];
        self.session
            .multi_ray(origin, &dirs, &mut dists, range_max)
            .expect("arm: multi_ray sizes");
        for (o, d) in out.iter_mut().zip(dists) {
            *o = if d >= 0.0 && d < range_max {
                d as f32
            } else {
                f32::INFINITY
            };
        }
    }

    /// The snapshot channel shared with the monitor window's render thread.
    pub fn snapshot(&self) -> Arc<TripleBuffer<ArmSnapshot>> {
        Arc::clone(&self.snapshot)
    }

    /// The obstacle command channel shared with the monitor window's UI.
    pub fn obstacle_command(&self) -> Arc<TripleBuffer<ObstacleCommand>> {
        Arc::clone(&self.obstacle_cmd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EMPTY_XML: &str = "<mujoco model=\"empty\"><worldbody></worldbody></mujoco>";

    fn with_obstacle(at: [f64; 3]) -> ArmCore {
        let mut core = ArmCore::load(&ModelSource::Xml(EMPTY_XML.to_string())).expect("load");
        core.obstacle_command().publish(|c| c.pos = at.to_vec());
        core.commit();
        core
    }

    #[test]
    fn fan_hits_a_runtime_obstacle_and_misses_elsewhere() {
        let mut core = with_obstacle([1.0, 0.0, 0.0]);
        let mut out = [0.0f32; 4];
        core.cast_fan(
            [0.0, 0.0, 0.25],
            0.0,
            std::f64::consts::FRAC_PI_2,
            5.0,
            &mut out,
        );
        // Ray 0 heads +x into the capsule side (1 - radius); the rest see nothing.
        assert!((out[0] - 0.965).abs() < 1.0e-3, "{out:?}");
        assert!(out[1..].iter().all(|r| r.is_infinite()), "{out:?}");
    }

    #[test]
    fn obstacle_command_moves_the_body_for_rays() {
        let mut core = with_obstacle([1.0, 0.0, 0.0]);
        let mut out = [0.0f32; 2];
        core.cast_fan(
            [0.0, 0.0, 0.25],
            0.0,
            std::f64::consts::FRAC_PI_2,
            5.0,
            &mut out,
        );
        assert!((out[0] - 0.965).abs() < 1.0e-3, "{out:?}");
        assert!(out[1].is_infinite(), "{out:?}");

        core.obstacle_command()
            .publish(|c| c.pos = vec![0.0, 1.0, 0.0]);
        core.commit();
        core.cast_fan(
            [0.0, 0.0, 0.25],
            0.0,
            std::f64::consts::FRAC_PI_2,
            5.0,
            &mut out,
        );
        assert!(out[0].is_infinite(), "{out:?}");
        assert!((out[1] - 0.965).abs() < 1.0e-3, "{out:?}");
    }

    #[test]
    fn an_empty_set_removes_the_obstacle() {
        let mut core = with_obstacle([1.0, 0.0, 0.0]);
        let mut out = [0.0f32; 1];
        core.cast_fan([0.0, 0.0, 0.25], 0.0, 0.0, 5.0, &mut out);
        assert!(out[0].is_finite(), "{out:?}");

        core.obstacle_command().publish(|c| c.pos.clear());
        core.commit();
        core.cast_fan([0.0, 0.0, 0.25], 0.0, 0.0, 5.0, &mut out);
        assert!(out[0].is_infinite(), "{out:?}");
    }

    #[test]
    fn pending_targets_are_not_applied_until_commit() {
        let mut core = ArmCore::load(&ModelSource::Xml(crate::ARM_XML.to_string())).unwrap();
        let mut ctrl = [0.0; 3];
        core.set_target(1, 0.25);
        core.read_ctrl(&mut ctrl).unwrap();
        assert_eq!(ctrl, [0.0; 3]);
        core.commit();
        core.set_target(1, 0.5);
        core.read_ctrl(&mut ctrl).unwrap();
        assert_eq!(ctrl, [0.0, 0.25, 0.0]);
    }

    #[test]
    fn rebuild_keeps_the_arm_state_and_bumps_the_version() {
        let mut core = ArmCore::load(&ModelSource::Xml(crate::ARM_XML.to_string())).expect("load");
        core.set_steps(1);
        core.session.set_qpos(&[0.3, -0.2, 0.1]).unwrap();
        core.session.forward();
        for (i, q) in [0.3f32, -0.2, 0.1].iter().enumerate() {
            core.set_target(i, *q);
        }
        core.commit();
        let time = core.time();
        let joint = core.read_qpos_f32(0);
        let version = core.snapshot().read().model_version;

        core.obstacle_command()
            .publish(|c| c.pos = vec![1.0, 0.0, 0.0]);
        core.commit();

        assert!(core.time() > time, "time restarted after the rebuild");
        assert!(
            (core.read_qpos_f32(0) - joint).abs() < 0.02,
            "qpos changed across the rebuild"
        );
        assert!(core.snapshot().read().model_version > version);
    }
}
