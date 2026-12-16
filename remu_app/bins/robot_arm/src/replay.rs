#![cfg(any(unix, windows))]

use std::fs::{self, File};
use std::io::{self, Write};

use remu_hal::{
    MOTION_MAX_POINTS, init_headless_arm, read_commits, read_motion, read_qpos, read_time,
    read_timestep,
};

use super::{
    Controller, IK_ITERS, Motion, PATH_SPEED, TICK_MS, gripper_target, interactive, kin, trace,
};

const DEMO: &str = include_str!("../waypoints.csv");
const HEADER: &str = "id,x_m,y_m,z_m";
pub(super) const SETTLE: u32 = 125;
pub(super) const MOTION: u32 = 350;

pub(super) fn run(arg: &str) -> io::Result<()> {
    if let Some(path) = arg.strip_prefix("record:") {
        interactive(controller()?);
        return record(path);
    }
    if arg == "demo" {
        super::demo::run()
    } else if arg == "replay" {
        replay("waypoints.csv", DEMO, None)
    } else if let Some(path) = arg.strip_prefix("replay:") {
        replay(path, &fs::read_to_string(path)?, None)
    } else if let Some(path) = arg.strip_prefix("track:") {
        replay("waypoints.csv", DEMO, Some(path))
    } else if let Some(args) = arg.strip_prefix("play:") {
        super::playback::run(args)
    } else {
        Err(io::Error::other(
            "expected demo, record:<file>, replay[:<file>], track:<output.csv> or play:<0|1>:<input.csv>:<output.csv>",
        ))
    }
}

fn controller() -> io::Result<Controller> {
    Controller::new().ok_or_else(|| io::Error::other("arm unavailable"))
}

fn record(path: &str) -> io::Result<()> {
    let command = read_motion();
    if command.count == 0 {
        return Err(io::Error::other("no waypoints to record"));
    }
    let mut file = File::create_new(path)?;
    writeln!(
        file,
        "# robot_arm armview, motion seq={}, world frame, metres",
        command.seq
    )?;
    writeln!(file, "{HEADER}")?;
    for (i, [x, y, z]) in command.points[..command.count].iter().enumerate() {
        writeln!(file, "{},{x},{y},{z}", i + 1)?;
    }
    println!("recorded {} waypoints to {path}", command.count);
    Ok(())
}

fn parse(input: &str) -> io::Result<Motion> {
    let mut rows = input.lines().filter(|line| !line.starts_with('#'));
    if rows.next() != Some(HEADER) {
        return Err(io::Error::other("expected id,x_m,y_m,z_m header"));
    }
    let mut motion = Motion::new();
    for row in rows {
        let mut fields = row.split(',');
        let id = fields.next().and_then(|s| s.parse::<usize>().ok());
        if motion.len == MOTION_MAX_POINTS || id != Some(motion.len + 1) {
            return Err(io::Error::other(format!("invalid waypoint ID: {row}")));
        }
        for axis in &mut motion.path[motion.len] {
            *axis = fields
                .next()
                .and_then(|s| s.parse::<f32>().ok())
                .filter(|v| v.is_finite())
                .ok_or_else(|| io::Error::other(format!("invalid coordinate: {row}")))?;
        }
        if fields.next().is_some() {
            return Err(io::Error::other(format!("extra waypoint field: {row}")));
        }
        motion.len += 1;
    }
    if motion.len == 0 {
        return Err(io::Error::other("empty path"));
    }
    Ok(motion)
}

pub(super) fn init_headless() -> io::Result<()> {
    let scene = std::env::var("REMU_ARM_MODEL").unwrap_or_default();
    if scene != kin::SOURCE {
        return Err(io::Error::other("expected the build-time arm scene"));
    }
    init_headless_arm();
    if !super::model_matches() {
        return Err(io::Error::other("expected the Lois v1 joint layout"));
    }
    Ok(())
}

fn replay(name: &str, input: &str, trace_path: Option<&str>) -> io::Result<()> {
    let path = parse(input)?;
    init_headless()?;
    let mut arm = controller()?;
    println!(
        "backend=host+MuJoCo scene={} input={name} obstacles=none",
        kin::SOURCE
    );
    println!("joint_names={:?} qpos_indices={:?}", kin::NAMES, kin::QPOS);
    println!(
        "timestep_s={} steps_per_tick={} tick_ms={TICK_MS} ik_iters={IK_ITERS} speed_m_s={PATH_SPEED} settle_ticks={SETTLE} motion_ticks={MOTION}",
        read_timestep(),
        Controller::steps_per_tick()
    );
    let snapshot = |phase: &str| {
        println!(
            "{phase} commits={} time_s={} qpos_rad={:?}",
            read_commits(),
            read_time(),
            kin::QPOS.map(read_qpos)
        );
    };
    let count = (SETTLE + MOTION) as usize;
    let mut samples = Vec::with_capacity(count);
    let mut tracking = trace_path.map(|_| Vec::with_capacity(count));
    for (phase, ticks, motion) in [("settle", SETTLE, Motion::new()), ("motion", MOTION, path)] {
        snapshot(if phase == "settle" {
            "initial"
        } else {
            "settled"
        });
        arm.motion = motion;
        for _ in 0..ticks {
            let tick = arm.tick;
            let id = (arm.motion.idx + 1).min(arm.motion.len);
            let start = read_time();
            let before = tracking.as_ref().map(|_| kin::QPOS.map(read_qpos));
            let t = (u64::from(tick) * TICK_MS) as f32 / 1000.0;
            let (residual, error) = arm.control(t);
            let end = read_time();
            if let (Some(rows), Some(before)) = (&mut tracking, before) {
                let commits = read_commits();
                if commits != tick + 1 {
                    return Err(io::Error::other("expected one commit per command"));
                }
                rows.push(trace::Sample {
                    tick,
                    phase,
                    waypoint: id,
                    start,
                    end,
                    applied_id: commits - 1,
                    target: arm.target,
                    command: arm.q,
                    gripper: gripper_target(t),
                    before,
                    after: kin::QPOS.map(read_qpos),
                    residual: residual.pos,
                    error,
                });
            } else {
                samples.push((tick, phase, id, start, end, arm.target));
            }
            arm.tick += 1;
        }
    }
    if let (Some(path), Some(rows)) = (trace_path, tracking) {
        trace::write_csv(File::create_new(path)?, &rows)?;
        println!("recorded {} samples to {path}", rows.len());
    } else {
        let mut out = io::BufWriter::new(io::stdout().lock());
        writeln!(
            out,
            "tick,phase,waypoint_id,t_sample_s,t_end_s,x_ref_m,y_ref_m,z_ref_m"
        )?;
        for (tick, phase, id, start, end, target) in samples {
            writeln!(
                out,
                "{tick},{phase},{id},{start},{end},{},{},{}",
                target[0], target[1], target[2]
            )?;
        }
        out.flush()?;
    }
    if arm.motion.idx != arm.motion.len {
        return Err(io::Error::other("path exceeds the fixed replay window"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ARM, HOME};

    #[test]
    fn demo_moves_and_finishes_in_the_motion_window() {
        let mut motion = parse(DEMO).unwrap();
        let mut target = ARM.tip_pos(&HOME);
        let start = target;
        let mut q = HOME;
        for _ in 0..MOTION {
            target = motion.advance(target);
            let task = crate::Task::position(target);
            ARM.solve::<crate::Avoiding>(&mut q, &task, IK_ITERS)
                .unwrap();
        }
        assert_eq!(motion.idx, motion.len);
        assert!((target - start).dot(target - start) > 0.0);
    }

    #[test]
    fn rejects_invalid_waypoints() {
        for row in ["", "2,0,0,0", "1,NaN,0,0", "1,0,0", "1,0,0,0,0"] {
            assert!(parse(&format!("{HEADER}\n{row}")).is_err());
        }
    }
}
