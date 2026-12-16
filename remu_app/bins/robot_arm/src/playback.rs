#![cfg(any(unix, windows))]

use std::fs::{self, File};
use std::io::{self, Write};

use kinematics::prelude::Vec3;
use remu_hal::{
    commit, read_arm_ctrl, read_commits, read_qpos, read_time, read_timestep, set_steps, set_target,
};

use super::replay::{MOTION, SETTLE, init_headless};
use super::{ARM, Controller, GRIPPER, HOME, JOINTS, TICK_MS, gripper_target, kin};

struct Command {
    id: i32,
    joints: [f32; JOINTS],
    gripper: f32,
}

struct Frame {
    command: Command,
    waypoint: usize,
    target: Vec3,
    start: f32,
    end: f32,
}

fn parse(input: &str) -> io::Result<Vec<Frame>> {
    let mut lines = input.lines();
    let header: Vec<_> = lines.next().unwrap_or_default().split(',').collect();
    if header
        .iter()
        .filter(|key| key.starts_with("q_cmd_"))
        .count()
        != JOINTS
    {
        return Err(io::Error::other("expected a six-axis Lois command trace"));
    }
    let mut frames = Vec::new();
    for (tick, line) in lines.enumerate() {
        let values: Vec<_> = line.split(',').collect();
        let field = |key: &str| {
            header
                .iter()
                .position(|&s| s == key)
                .and_then(|i| values.get(i).copied())
                .ok_or_else(|| io::Error::other(format!("tick {tick}: missing {key}")))
        };
        let number = |key: &str| {
            field(key)?
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite())
                .ok_or_else(|| io::Error::other(format!("tick {tick}: invalid {key}")))
        };
        let phase = if tick < SETTLE as usize {
            "settle"
        } else {
            "motion"
        };
        if values.len() != header.len()
            || field("tick")? != tick.to_string()
            || field("issued_id")? != field("tick")?
            || field("phase")? != phase
        {
            return Err(io::Error::other(format!(
                "tick {tick}: invalid R3 sequence"
            )));
        }
        let mut joints = [0.0; JOINTS];
        for (i, q) in joints.iter_mut().enumerate() {
            *q = number(&format!("q_cmd_{}_rad", i + 1))?;
        }
        frames.push(Frame {
            command: Command {
                id: tick as i32,
                joints,
                gripper: number("gripper_ctrl")?,
            },
            waypoint: field("waypoint_id")?.parse().map_err(io::Error::other)?,
            target: Vec3::new(number("x_ref_m")?, number("y_ref_m")?, number("z_ref_m")?),
            start: number("t_sample_s")?,
            end: number("t_end_s")?,
        });
    }
    if frames.len() != (SETTLE + MOTION) as usize {
        return Err(io::Error::other("expected the complete R3 trace"));
    }
    Ok(frames)
}

fn header(out: &mut impl Write) -> io::Result<()> {
    write!(
        out,
        "tick,phase,waypoint_id,t_sample_s,t_end_s,issued_id,applied_id,t_issue_s,t_apply_s,gripper_ctrl,gripper_applied_ctrl"
    )?;
    for group in ["q_cmd", "q_applied", "q_meas_before", "q_meas_after"] {
        for j in 1..=JOINTS {
            write!(out, ",{group}_{j}_rad")?;
        }
    }
    for group in ["ref", "meas_before", "meas_after"] {
        for axis in ['x', 'y', 'z'] {
            write!(out, ",{axis}_{group}_m")?;
        }
    }
    writeln!(out)
}

pub(super) fn run(args: &str) -> io::Result<()> {
    let mut parts = args.splitn(3, ':');
    let lag = match parts.next() {
        Some("0") => 0,
        Some("1") => 1,
        _ => return Err(io::Error::other("delay must be 0 or 1 tick")),
    };
    let (Some(input), Some(output)) = (parts.next(), parts.next()) else {
        return Err(io::Error::other(
            "expected play:<0|1>:<input.csv>:<output.csv>",
        ));
    };
    let frames = parse(&fs::read_to_string(input)?)?;
    init_headless()?;

    let steps = Controller::steps_per_tick();
    set_steps(steps);
    let hold = Command {
        id: -1,
        joints: HOME,
        gripper: gripper_target(0.0),
    };
    let mut out = io::BufWriter::new(File::create_new(output)?);
    header(&mut out)?;
    println!(
        "backend=host+MuJoCo scene={} input={input} delay_ticks={lag} timestep_s={} steps_per_tick={steps} tick_ms={TICK_MS}",
        kin::SOURCE,
        read_timestep()
    );
    println!(
        "initial time_s={} qpos_rad={:?} hold_rad={:?} hold_gripper={}",
        read_time(),
        kin::QPOS.map(read_qpos),
        hold.joints,
        hold.gripper
    );
    for (k, frame) in frames.iter().enumerate() {
        let issued = &frame.command;
        let applied = k.checked_sub(lag).map_or(&hold, |i| &frames[i].command);
        let start = read_time();
        let before = kin::QPOS.map(read_qpos);
        for (j, &q) in applied.joints.iter().enumerate() {
            set_target(j, q);
        }
        set_target(GRIPPER, applied.gripper);
        let apply_time = read_time();
        commit();
        let end = read_time();
        let after = kin::QPOS.map(read_qpos);
        let mut ctrl = [0.0; JOINTS + 1];
        read_arm_ctrl(&mut ctrl);
        if ctrl[..JOINTS] != applied.joints.map(f64::from)
            || ctrl[GRIPPER] != f64::from(applied.gripper)
        {
            return Err(io::Error::other(format!("tick {k}: MuJoCo ctrl mismatch")));
        }
        if start != frame.start || end != frame.end || read_commits() as usize != k + 1 {
            return Err(io::Error::other(format!("tick {k}: clock differs from R3")));
        }
        let phase = if k < SETTLE as usize {
            "settle"
        } else {
            "motion"
        };
        write!(
            out,
            "{k},{phase},{},{start},{end},{},{},{start},{apply_time},{},{}",
            frame.waypoint, issued.id, applied.id, issued.gripper, ctrl[GRIPPER]
        )?;
        for q in [
            issued.joints,
            std::array::from_fn(|i| ctrl[i] as f32),
            before,
            after,
        ] {
            for v in q {
                write!(out, ",{v}")?;
            }
        }
        for p in [frame.target, ARM.tip_pos(&before), ARM.tip_pos(&after)] {
            write!(out, ",{},{},{}", p[0], p[1], p[2])?;
        }
        writeln!(out)?;
    }
    out.flush()?;
    println!(
        "commits={} time_s={} output={output}",
        read_commits(),
        read_time()
    );
    Ok(())
}
