#![cfg(any(unix, windows))]

use std::f64::consts::{PI, TAU};
use std::io;
use std::time::{Duration, Instant};

use remu_hal::{
    armview_alive, commit, read_commits, read_qpos, read_time, read_timestep, set_steps, set_target,
};

use super::{GRIPPER, gripper, kin, model_matches};

const STEPS: u32 = 7200;
const INSPECT: [f64; 6] = [0.1, 0.2, 1.15, 0.34, 0.22, 0.15];

fn targets(t: f64) -> ([f32; 6], f32) {
    let ramp = (t / 2.0).min((6.7 - t) / 2.0).clamp(0.0, 1.0);
    let scale = (1.0 - (PI * ramp).cos()) / 2.0;
    let grip = ((t - 1.45) / 3.8).clamp(0.0, 1.0);
    let j7 = 1.1 * (1.0 - (TAU * grip).cos()) / 2.0;
    (INSPECT.map(|q| (q * scale) as f32), j7 as f32)
}

pub(super) fn run() -> io::Result<()> {
    if !model_matches() {
        return Err(io::Error::other("expected the Lois v1 joint layout"));
    }
    let start = Instant::now();
    simulate(|step, _| {
        if step.is_multiple_of(15) {
            if !armview_alive() {
                return Ok(false);
            }
            let elapsed = Duration::from_millis(u64::from(step));
            std::thread::sleep(elapsed.saturating_sub(start.elapsed()));
        }
        Ok(true)
    })
}

fn simulate(mut sample: impl FnMut(u32, &[f32; kin::NQ]) -> io::Result<bool>) -> io::Result<()> {
    if read_timestep() != 0.001 {
        return Err(io::Error::other("expected a 1 ms timestep"));
    }
    set_steps(1);
    let mut peak = 0.0_f32;
    for i in 0..STEPS {
        let (arm, j7) = targets(f64::from(i) * 0.001);
        for (channel, q) in arm.into_iter().chain([j7]).enumerate() {
            set_target(channel, q);
        }
        commit();
        let actual = std::array::from_fn(read_qpos);
        if !actual.iter().all(|q| q.is_finite()) {
            return Err(io::Error::other(format!(
                "non-finite qpos at step {}",
                i + 1
            )));
        }
        peak = peak.max(actual[GRIPPER]);
        if !sample(i + 1, &actual)? {
            return Ok(());
        }
    }
    let (steps, time) = (read_commits(), read_time());
    let grip = gripper::geometry(f64::from(peak))
        .ok_or_else(|| io::Error::other("J7 exceeded the modeled closure interval"))?;
    println!(
        "Lois J1..J6 + gripper: steps={steps} time_s={time} peak_J7_rad={peak:.6} ideal_gap_mm={:.3} ideal_bar_rad={:.6} ideal_slide_m={:.6}",
        grip.gap_mm, grip.bar_rad, grip.slide_m
    );
    if steps != STEPS || time != 7.2 || peak <= 1.0 {
        return Err(io::Error::other("incomplete Lois motion"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::{BufWriter, Write};
    use std::path::Path;
    use std::process::{Command, Stdio};

    use super::*;
    use crate::{ARM, HOME, replay};

    #[test]
    fn gripper_cycles_independently_of_the_arm() {
        let inspect = INSPECT.map(|x| x as f32);
        assert_eq!(targets(0.0), ([0.0; 6], 0.0));
        assert_eq!(targets(1.0), (inspect.map(|x| x * 0.5), 0.0));
        assert_eq!(targets(3.35), (inspect, 1.1));
        assert_eq!(targets(5.7), (inspect.map(|x| x * 0.5), 0.0));
        assert_eq!(targets(7.199), ([0.0; 6], 0.0));
    }

    fn write_fk(out: &mut impl Write, q: &[f32; kin::NJ]) -> io::Result<()> {
        let (pos, quat) = ARM.tip_frame(q);
        for v in pos.0.into_iter().chain(quat.0) {
            write!(out, "{v} ")?;
        }
        writeln!(out)
    }

    #[test]
    #[ignore = "requires MuJoCo SDK and REMU_ARM_MODEL"]
    fn tool0_matches_mujoco() -> io::Result<()> {
        replay::init_headless()?;
        let sdk = std::path::PathBuf::from(std::env::var_os("MUJOCO_DIR").expect("MUJOCO_DIR"));
        let exe = Path::new(env!("OUT_DIR")).join("tool0");
        let status = Command::new("cc")
            .arg("-I")
            .arg(sdk.join("include"))
            .arg("-L")
            .arg(sdk.join("lib"))
            .args(["tests/tool0.c", "-lmujoco", "-lm", "-o"])
            .arg(&exe)
            .status()?;
        assert!(status.success());
        let mut reference = Command::new(exe)
            .arg(kin::SOURCE)
            .stdin(Stdio::piped())
            .spawn()?;
        let mut out = BufWriter::new(reference.stdin.take().unwrap());
        write_fk(&mut out, &HOME)?;
        write_fk(&mut out, &kin::QPOS.map(|i| INSPECT[i] as f32))?;
        let mut max_bar_error = 0.0_f64;
        let mut max_slide_error = 0.0_f64;
        simulate(|_, actual| {
            // The solver can overshoot the open stop slightly at rest.
            let grip = gripper::geometry(f64::from(actual[GRIPPER].max(0.0))).unwrap();
            for &bar in &actual[7..9] {
                max_bar_error = max_bar_error.max((f64::from(bar) - grip.bar_rad).abs());
            }
            for &slide in &actual[9..11] {
                max_slide_error = max_slide_error.max((f64::from(slide) - grip.slide_m).abs());
            }
            for q in actual {
                write!(out, "{q} ")?;
            }
            write_fk(&mut out, &kin::QPOS.map(|j| actual[j]))?;
            Ok(true)
        })?;
        out.flush()?;
        drop(out);
        assert!(reference.wait()?.success());
        println!("max_bar_error_rad={max_bar_error:.9} max_slide_error_m={max_slide_error:.9}");
        assert!(max_bar_error < 1e-4 && max_slide_error < 1e-6);
        Ok(())
    }
}
