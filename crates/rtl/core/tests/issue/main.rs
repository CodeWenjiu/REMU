use nzea::Generator;
use nzea_test::{Pulse, PulseExt, TempDir, WaveError, run};
use rtl_core::{CoreConfig, CorePolicy, Xlen, middle::Middle};
use std::path::Path;

fn standalone(work: &Path) -> Result<Pulse, WaveError> {
    let cfg = CoreConfig {
        isa: rtl_core::Isa {
            has_m: true,
            has_f: true,
            ..rtl_core::Isa::i(Xlen::Rv32)
        },
        reset_pc: 0x8000_0000,
        policy: CorePolicy::BASELINE,
    };
    let (design, stats) = rtl_common::stat::with_stats(|| Middle(cfg).elaborate());
    let dir = nzea_test::lower(&design, Middle::NAME);
    stats.emit(dir.path(), Middle::NAME).unwrap();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/fp/hardfloat.nu");
    run(
        "nu",
        &["-n", script.to_str().unwrap(), "FpIssue.sv"],
        dir.path(),
    );
    Ok(simulate(work, dir.path(), &["design.sv"])?.with_trace(design.trace()))
}

fn simulate(work: &Path, rtl: &Path, sources: &[&str]) -> Result<Pulse, WaveError> {
    let filelist = std::fs::read_to_string(rtl.join("filelist.f"))?;
    let counters = filelist
        .lines()
        .filter(|name| name.starts_with("stat_core_middle_"));
    let files: Vec<_> = sources
        .iter()
        .copied()
        .chain(["FpIssue.sv"])
        .chain(counters)
        .map(|name| rtl.join(name))
        .collect();
    std::fs::write(work.join("tb.sv"), include_str!("issue_tb.sv"))?;
    let mut args = vec!["10s", "iverilog", "-g2012", "-s", "tb", "-o", "tb", "tb.sv"];
    args.extend(files.iter().map(|file| file.to_str().unwrap()));
    run("timeout", &args, work);
    run("timeout", &["3s", "vvp", "tb"], work);
    Pulse::open(work.join("issue.vcd"))
}

#[test]
fn issue_events_match_hardware_counters() -> Result<(), WaveError> {
    let work = TempDir::new("issue");
    let mut wave = match std::env::var_os("NZEA_ISSUE_RTL") {
        Some(path) => {
            let rtl = Path::new(&path);
            simulate(work.path(), rtl, &["Middle.sv", "rs_32x32.sv"])?
                .with_trace_file(rtl.join("trace.json"))?
        }
        None => standalone(work.path())?,
    };
    let mut issue = wave
        .scope_as("tb.dut", Middle::NAME)?
        .events(include_str!("../../src/middle/issue.pulse"))?;
    assert_eq!(issue.cycles("backpressure")?, [9, 10, 11, 12]);
    assert_eq!(issue.cycles("operand_wait")?, [13, 14]);
    assert_eq!(issue.cycles("fp_wait")?, [15]);
    assert_eq!(issue.cycles("uop_move")?, [16]);
    Ok(())
}
