#![cfg(any(unix, windows))]

use std::io::{self, Write};

use kinematics::prelude::{IkError, Vec3};

use super::{ARM, JOINTS};

pub(super) struct Sample {
    pub(super) tick: u32,
    pub(super) phase: &'static str,
    pub(super) waypoint: usize,
    pub(super) start: f32,
    pub(super) end: f32,
    pub(super) applied_id: u32,
    pub(super) target: Vec3,
    pub(super) command: [f32; JOINTS],
    pub(super) gripper: f32,
    pub(super) before: [f32; JOINTS],
    pub(super) after: [f32; JOINTS],
    pub(super) residual: f32,
    pub(super) error: Option<IkError>,
}

fn status(error: Option<IkError>) -> &'static str {
    match error {
        None => "ok",
        Some(IkError::Unreachable { .. }) => "unreachable",
        Some(IkError::LimitLocked { .. }) => "limit_locked",
        Some(IkError::Stalled { .. }) => "stalled",
        Some(IkError::Singular { .. }) => "singular",
    }
}

pub(super) fn write_csv(file: impl Write, rows: &[Sample]) -> io::Result<()> {
    let mut out = io::BufWriter::new(file);
    write!(
        out,
        "tick,phase,waypoint_id,t_sample_s,t_end_s,issued_id,applied_id,ik_status,solver_residual_m,gripper_ctrl"
    )?;
    for group in ["q_cmd", "q_meas_before", "q_meas_after"] {
        for j in 1..=JOINTS {
            write!(out, ",{group}_{j}_rad")?;
        }
    }
    for group in ["ref", "cmd", "meas_before", "meas_after"] {
        for axis in ['x', 'y', 'z'] {
            write!(out, ",{axis}_{group}_m")?;
        }
    }
    writeln!(out)?;
    for s in rows {
        write!(
            out,
            "{},{},{},{},{},{},{},{},{},{}",
            s.tick,
            s.phase,
            s.waypoint,
            s.start,
            s.end,
            s.tick,
            s.applied_id,
            status(s.error),
            s.residual,
            s.gripper
        )?;
        for q in [&s.command, &s.before, &s.after] {
            for v in q {
                write!(out, ",{v}")?;
            }
        }
        for p in [
            s.target,
            ARM.tip_pos(&s.command),
            ARM.tip_pos(&s.before),
            ARM.tip_pos(&s.after),
        ] {
            write!(out, ",{},{},{}", p[0], p[1], p[2])?;
        }
        writeln!(out)?;
    }
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HOME;
    use kinematics::prelude::Residual;

    #[test]
    fn trace_keeps_failed_solves_and_distinguishes_measured_states() {
        let residual = Residual {
            pos: 0.1,
            ori: 0.0,
            gap: f32::INFINITY,
        };
        let mut after = HOME;
        after[0] += 0.1;
        let sample = Sample {
            tick: 1,
            phase: "motion",
            waypoint: 1,
            start: 0.016,
            end: 0.032,
            applied_id: 1,
            target: ARM.tip_pos(&HOME),
            command: HOME,
            gripper: 100.0,
            before: [0.0; JOINTS],
            after,
            residual: residual.pos,
            error: Some(IkError::Unreachable { residual }),
        };
        let mut buf = Vec::new();
        write_csv(&mut buf, &[sample]).unwrap();
        let csv = String::from_utf8(buf).unwrap();
        let (header, row) = csv.trim().split_once('\n').unwrap();
        assert_eq!(header.split(',').count(), row.split(',').count());
        let fields: std::collections::HashMap<_, _> =
            header.split(',').zip(row.split(',')).collect();
        assert_eq!(fields["ik_status"], "unreachable");
        for (group, q) in [
            ("cmd", HOME),
            ("meas_before", [0.0; JOINTS]),
            ("meas_after", after),
        ] {
            for (i, axis) in ['x', 'y', 'z'].iter().enumerate() {
                let key = format!("{axis}_{group}_m");
                assert_eq!(
                    fields[key.as_str()].parse::<f32>().unwrap(),
                    ARM.tip_pos(&q)[i]
                );
            }
        }
    }
}
