use std::path::Path;
use std::process::Command;
use std::str::FromStr;

use remu_simulator::workspace_root;

/// What a cosim invocation asks for, from `--sim-opt action=`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CosimAction {
    /// Simulate the RTL (the default).
    #[default]
    Run,
    /// Deploy the program to the FPGA board's boot loader.
    Flash,
}

impl FromStr for CosimAction {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim() {
            "run" => Ok(Self::Run),
            "flash" => Ok(Self::Flash),
            other => Err(format!(
                "invalid cosim action {other:?} (expected run or flash)"
            )),
        }
    }
}

fn probe_load(elf: &Path) -> std::io::Result<Command> {
    let mut cmd = Command::new("cargo");
    cmd.current_dir(workspace_root())
        .args([
            "run",
            "--locked",
            "--quiet",
            "--release",
            "-p",
            "probe_cli",
            "--",
            "load",
        ])
        .arg(std::path::absolute(elf)?);
    Ok(cmd)
}

pub fn flash(elf: &Path) -> Result<(), String> {
    if !elf.is_file() {
        return Err(format!("ELF to flash not found: {}", elf.display()));
    }
    let status = probe_load(elf)
        .and_then(|mut cmd| cmd.status())
        .map_err(|e| format!("could not run probe_cli: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("probe load failed ({status})"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_parses_run_and_flash_only() {
        assert_eq!("run".parse::<CosimAction>(), Ok(CosimAction::Run));
        assert_eq!("flash".parse::<CosimAction>(), Ok(CosimAction::Flash));
        assert_eq!(CosimAction::default(), CosimAction::Run);
        assert!("frobnicate".parse::<CosimAction>().is_err());
    }

    #[test]
    fn probe_load_keeps_the_callers_elf_path() {
        let elf = Path::new("app with spaces.elf");
        let cmd = probe_load(elf).unwrap();
        assert_eq!(cmd.get_program(), "cargo");
        assert_eq!(cmd.get_current_dir(), Some(workspace_root()));
        let args: Vec<_> = cmd.get_args().collect();
        assert_eq!(&args[4..8], &["-p", "probe_cli", "--", "load"]);
        assert_eq!(args[8], std::path::absolute(elf).unwrap());
    }

    #[test]
    fn a_missing_elf_is_refused_before_probing() {
        let err = flash(Path::new("/nonexistent/remu-flash-test.elf")).unwrap_err();
        assert!(err.contains("not found"), "{err}");
    }
}
