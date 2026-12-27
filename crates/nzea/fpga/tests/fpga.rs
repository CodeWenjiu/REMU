use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use nzea_fpga::{
    BoardClock, BoardXdc, ClockOut, ClockPlan, ClockPrimitive, ClockingWizard,
    ClockingWizardParameter, ClockingWizardRegistry, Clocks, ErrorKind, MmcmOutput, XdcRegistry,
};

fn out(mhz: f64, phase: f64) -> ClockOut {
    ClockOut::new(mhz, phase).unwrap()
}

fn default_clock_plan() -> ClockPlan {
    ClockPlan::new(
        50.0,
        vec![
            out(100.0, 0.0),
            out(200.0, 0.0),
            out(200.0, 45.0),
            out(400.0, 0.0),
            out(400.0, 90.0),
            out(200.0, 180.0),
        ],
    )
    .unwrap()
}

fn request_ddr_grids(clocks: &mut Clocks) {
    clocks.request(out(200.0, 0.0));
    clocks.request(out(200.0, 45.0));
    clocks.request(out(400.0, 0.0));
    clocks.request(out(400.0, 90.0));
    clocks.request(out(200.0, 180.0));
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nzea-fpga-{}-{}-{}",
            tag,
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn clock_plan_parse_and_validation_match_reference() {
    let plan = default_clock_plan();
    assert_eq!(
        ClockPlan::parse("50:100,200,200@45,400,400@90,200@180"),
        Ok(plan.clone())
    );
    assert_eq!(
        ClockPlan::parse("27:148.5"),
        Ok(ClockPlan::new(27.0, vec![out(148.5, 0.0)]).unwrap())
    );
    assert!(ClockPlan::parse("50:200,100:MMCM").is_err());
    assert!(ClockPlan::parse("50:").is_err());
    assert!(ClockPlan::parse("x:200").is_err());
    assert_eq!(ClockOut::parse("400@90"), Ok(out(400.0, 90.0)));
    assert!(ClockOut::parse("400@360").is_err());

    let err = ClockPlan::new(50.0, vec![out(33.3333, 0.0)]).unwrap_err();
    assert!(err.message().contains("kHz grid"), "{err}");
    assert!(ClockOut::new(0.0, 0.0).is_err());
    assert!(ClockOut::new(100.0, -1.0).is_err());
    assert!(ClockOut::new(100.0, 360.0).is_err());
    assert!(ClockPlan::new(50.0, vec![]).is_err());
    assert!(ClockPlan::new(0.0, vec![out(100.0, 0.0)]).is_err());
}

#[test]
fn primitive_selection_is_automatic() {
    assert_eq!(
        ClockPlan::new(50.0, vec![out(200.0, 0.0), out(100.0, 0.0)])
            .unwrap()
            .primitive(),
        ClockPrimitive::Pll
    );
    assert_eq!(
        ClockPlan::new(50.0, vec![out(140.0, 0.0)])
            .unwrap()
            .primitive(),
        ClockPrimitive::Pll
    );
    assert_eq!(default_clock_plan().primitive(), ClockPrimitive::Mmcm);
    assert_eq!(
        ClockPlan::new(27.0, vec![out(148.5, 0.0)])
            .unwrap()
            .primitive(),
        ClockPrimitive::Pll
    );
    assert_eq!(
        ClockPlan::new(100.0, vec![out(33.3, 0.0)])
            .unwrap()
            .primitive(),
        ClockPrimitive::Mmcm
    );
    assert_eq!(
        ClockPlan::new(50.0, vec![out(200.0, 0.0), out(400.0, 90.0)])
            .unwrap()
            .primitive(),
        ClockPrimitive::Mmcm
    );
    let phased = ClockPlan::new(50.0, vec![out(400.0, 90.0)]).unwrap();
    assert!(ClockPrimitive::mmcm_solution(&phased).is_some());

    let unphased = ClockPlan::new(100.0, vec![out(33.3, 0.0)]).unwrap();
    let parameter = ClockingWizardParameter::new("clk_wiz_0", unphased, false).unwrap();
    let tcl = ClockingWizard::tcl(&parameter).unwrap();
    assert!(tcl.contains("CONFIG.PRIMITIVE {MMCM}"));
    assert!(!tcl.contains("CONFIG.PRIM_SOURCE"));
    assert!(!tcl.contains("CONFIG.OVERRIDE_MMCM"));
}

#[test]
fn wizard_tcl_follows_the_default_plan() {
    let plan = default_clock_plan();
    let parameter = ClockingWizardParameter::new("clk_wiz_0", plan, true).unwrap();
    let tcl = parameter.tcl().unwrap();
    assert!(tcl.contains("module_name clk_wiz_0"));
    assert!(tcl.contains("CONFIG.PRIMITIVE {MMCM}"));
    assert!(tcl.contains("CONFIG.PRIM_IN_FREQ {50.000}"));
    assert!(tcl.contains("CONFIG.PRIM_SOURCE {No_buffer}"));
    assert!(tcl.contains("CONFIG.CLKOUT1_REQUESTED_OUT_FREQ {100.000}"));
    assert!(tcl.contains("CONFIG.CLKOUT2_REQUESTED_OUT_FREQ {200.000}"));
    assert!(tcl.contains("CONFIG.CLKOUT3_REQUESTED_OUT_FREQ {200.000}"));
    assert!(tcl.contains("CONFIG.CLKOUT3_REQUESTED_PHASE {45.000}"));
    assert!(tcl.contains("CONFIG.CLKOUT5_REQUESTED_OUT_FREQ {400.000}"));
    assert!(tcl.contains("CONFIG.CLKOUT5_REQUESTED_PHASE {90.000}"));
    assert!(tcl.contains("CONFIG.CLKOUT6_REQUESTED_PHASE {180.000}"));
    assert!(tcl.contains("CONFIG.USE_LOCKED {true}"));
    assert!(tcl.contains("CONFIG.USE_RESET {true}"));
    assert!(tcl.contains("generate_target all [get_ips clk_wiz_0]"));
    assert!(tcl.starts_with(
        "# Auto-generated clocking wizard snippet (from ClockPlan(50.0, 100.0@0.0, 200.0@0.0, 200.0@45.0, 400.0@0.0, 400.0@90.0, 200.0@180.0, MMCM)).\n"
    ));
}

#[test]
fn mmcm_solution_matches_reference() {
    let default_outputs = default_clock_plan().outputs().to_vec();

    let mut outputs = vec![out(160.0, 0.0)];
    outputs.extend(default_outputs.clone());
    let plan = ClockPlan::new(50.0, outputs).unwrap();
    let solution = ClockPrimitive::mmcm_solution(&plan).unwrap();
    assert_eq!(solution.input_divide, 1);
    assert_eq!(solution.mult, 24);
    let divides: Vec<f64> = solution.outputs.iter().map(MmcmOutput::divide).collect();
    assert_eq!(divides, vec![7.5, 12.0, 6.0, 6.0, 3.0, 3.0, 6.0]);
    let phases: Vec<i32> = solution.outputs.iter().map(|out| out.phase_steps).collect();
    assert_eq!(phases, vec![0, 0, 0, 42, 0, 42, 168]);

    let mut outputs = vec![out(150.0, 0.0)];
    outputs.extend(default_outputs.clone());
    let integer = ClockPrimitive::mmcm_solution(&ClockPlan::new(50.0, outputs).unwrap()).unwrap();
    assert_eq!(integer.mult, 24);
    assert_eq!(integer.outputs[0].divide(), 8.0);

    let mut outputs = default_outputs.clone();
    outputs.push(out(128.0, 0.0));
    assert!(ClockPrimitive::mmcm_solution(&ClockPlan::new(50.0, outputs).unwrap()).is_none());

    let mut outputs = vec![out(128.0, 90.0)];
    outputs.extend(default_outputs);
    assert!(ClockPrimitive::mmcm_solution(&ClockPlan::new(50.0, outputs).unwrap()).is_none());
}

#[test]
fn fractional_core_matches_reference() {
    let plan = ClockPlan::new(50.0, vec![out(133.0, 0.0)]).unwrap();
    assert_eq!(
        ClockPrimitive::fractional_core(&plan),
        Some((1, 16.625, 6.25))
    );
    let off_grid = ClockPlan::new(50.0, vec![out(133.001, 0.0)]).unwrap();
    assert!(ClockPrimitive::fractional_core(&off_grid).is_none());
}

#[test]
fn planner_tracks_requests_order_and_names() {
    let mut clocks = Clocks::new();
    let a = out(200.0, 0.0);
    let b = out(400.0, 90.0);
    clocks.clock(a.clone());
    clocks.request(a.clone());
    clocks.clock(b.clone());
    assert_eq!(clocks.planned(), vec![a.clone(), b.clone()]);
    assert_eq!(Clocks::port_name(&a), "clk200_0");
    assert_eq!(Clocks::port_name(&b), "clk400_90");
    assert_eq!(clocks.output_name(&a).unwrap(), "clk_out1_clk_wiz_0");
    assert_eq!(clocks.output_name(&b).unwrap(), "clk_out2_clk_wiz_0");
    let err = clocks.output_name(&out(100.0, 0.0)).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::Constraint);
    assert!(
        err.message()
            .contains("a constraint names a clock this design did not ask for")
    );

    let materialized = clocks.materialize(50.0).unwrap();
    assert_eq!(materialized.plan.outputs(), &[a, b]);
    assert!(materialized.core.is_none());
    assert!(clocks.materialize(50.0).is_err());
}

#[test]
fn planner_rejects_oscillator_rate_and_overflowing_plan() {
    let mut clocks = Clocks::new();
    clocks.request(out(50.0, 0.0));
    let err = clocks.materialize(50.0).unwrap_err();
    assert!(err.message().contains("oscillator's own"), "{err}");

    let mut clocks = Clocks::new();
    for index in 0..8 {
        clocks.request(out(100.0 + 10.0 * index as f64, 0.0));
    }
    let err = clocks.materialize(50.0).unwrap_err();
    assert!(
        err.message().contains("a second wizard is not built yet"),
        "{err}"
    );

    let mut clocks = Clocks::new();
    let err = clocks.materialize(50.0).unwrap_err();
    assert!(err.message().contains("asked for nothing"), "{err}");

    let mut clocks = Clocks::new();
    let err = clocks
        .core_pll_if_needed(out(125.0, 0.0), 50.0)
        .unwrap_err();
    assert_eq!(err.kind(), ErrorKind::State);
}

#[test]
fn default_plan_materializes_one_wizard() {
    let mut clocks = Clocks::new();
    clocks.request(out(100.0, 0.0));
    clocks.request(out(100.0, 0.0));
    request_ddr_grids(&mut clocks);
    assert_eq!(clocks.planned(), default_clock_plan().outputs());
    assert_eq!(
        clocks.output_name(&out(200.0, 45.0)).unwrap(),
        "clk_out3_clk_wiz_0"
    );
    assert!(
        clocks
            .core_pll_if_needed(out(100.0, 0.0), 50.0)
            .unwrap()
            .is_none()
    );
    let materialized = clocks.materialize(50.0).unwrap();
    assert_eq!(materialized.plan, default_clock_plan());
    assert_eq!(materialized.ip_parameters().len(), 1);
}

#[test]
fn core_clock_125_uses_a_pll_wizard() {
    let mut clocks = Clocks::new();
    clocks.request(out(125.0, 0.0));
    clocks.request(out(100.0, 0.0));
    request_ddr_grids(&mut clocks);
    let core = clocks
        .core_pll_if_needed(out(125.0, 0.0), 50.0)
        .unwrap()
        .expect("125 MHz should split onto a core PLL");
    assert_eq!(clocks.independent_core(), Some(out(125.0, 0.0)));
    assert_eq!(clocks.planned(), default_clock_plan().outputs());
    assert_eq!(
        clocks.output_name(&out(125.0, 0.0)).unwrap(),
        "clk_out1_clk_wiz_core"
    );
    assert_eq!(
        clocks.output_name(&out(200.0, 45.0)).unwrap(),
        "clk_out3_clk_wiz_0"
    );
    let core_tcl = core.tcl().unwrap();
    assert!(core_tcl.contains("CONFIG.PRIMITIVE {PLL}"));
    assert!(core_tcl.contains("CONFIG.PRIM_SOURCE {No_buffer}"));
    assert!(core_tcl.contains("CONFIG.USE_PHASE_ALIGNMENT {false}"));
    assert!(core_tcl.contains("CONFIG.CLKOUT1_REQUESTED_OUT_FREQ {125.000}"));

    let materialized = clocks.materialize(50.0).unwrap();
    assert!(materialized.core.is_some());
    let main_tcl = materialized.wizard.tcl().unwrap();
    assert!(main_tcl.contains("CONFIG.PRIMITIVE {MMCM}"));
    assert!(main_tcl.contains("CONFIG.PRIM_SOURCE {No_buffer}"));
    assert!(main_tcl.contains("CONFIG.MMCM_CLKFBOUT_MULT_F {24}"));
    assert!(main_tcl.contains("CONFIG.MMCM_CLKOUT2_DIVIDE {6}"));
    assert!(main_tcl.contains("CONFIG.MMCM_CLKOUT3_DIVIDE {3}"));
}

#[test]
fn core_clock_133_uses_fractional_mmcm_counters() {
    let mut clocks = Clocks::new();
    clocks.request(out(133.0, 0.0));
    clocks.request(out(100.0, 0.0));
    request_ddr_grids(&mut clocks);
    let core = clocks
        .core_pll_if_needed(out(133.0, 0.0), 50.0)
        .unwrap()
        .expect("133 MHz should split onto a fractional core MMCM");
    assert_eq!(clocks.independent_core(), Some(out(133.0, 0.0)));
    assert_eq!(clocks.planned(), default_clock_plan().outputs());
    let core_tcl = core.tcl().unwrap();
    assert!(core_tcl.contains("CONFIG.PRIMITIVE {MMCM}"));
    assert!(core_tcl.contains("CONFIG.MMCM_CLKFBOUT_MULT_F {16.625}"));
    assert!(core_tcl.contains("CONFIG.MMCM_CLKOUT0_DIVIDE_F {6.25}"));

    let materialized = clocks.materialize(50.0).unwrap();
    assert!(
        materialized
            .wizard
            .tcl()
            .unwrap()
            .contains("CONFIG.MMCM_CLKFBOUT_MULT_F {24}")
    );
}

#[test]
fn shared_160_mhz_plan_uses_first_output_fractional_divider() {
    let mut clocks = Clocks::new();
    let grid = out(160.0, 0.0);
    clocks.request(grid.clone());
    clocks.request(out(100.0, 0.0));
    request_ddr_grids(&mut clocks);
    let mut expected = vec![grid];
    expected.extend(default_clock_plan().outputs().iter().cloned());
    assert_eq!(clocks.planned(), expected);
    assert!(
        clocks
            .core_pll_if_needed(out(160.0, 0.0), 50.0)
            .unwrap()
            .is_none()
    );
    assert!(clocks.independent_core().is_none());
    let materialized = clocks.materialize(50.0).unwrap();
    let tcl = materialized.wizard.tcl().unwrap();
    assert!(tcl.contains("CONFIG.PRIM_SOURCE {No_buffer}"));
    assert!(tcl.contains("CONFIG.OVERRIDE_MMCM {true}"));
    assert!(tcl.contains("CONFIG.MMCM_DIVCLK_DIVIDE {1}"));
    assert!(tcl.contains("CONFIG.MMCM_CLKFBOUT_MULT_F {24}"));
    assert!(tcl.contains("CONFIG.MMCM_CLKOUT0_DIVIDE_F {7.5}"));
    for (divide, index) in [12, 6, 6, 3, 3, 6].iter().zip(0..) {
        assert!(tcl.contains(&format!(
            "CONFIG.MMCM_CLKOUT{}_DIVIDE {{{divide}}}",
            index + 1
        )));
    }
}

#[test]
fn shared_120_mhz_plan_uses_seven_output_mmcm() {
    let mut clocks = Clocks::new();
    clocks.request(out(120.0, 0.0));
    clocks.request(out(100.0, 0.0));
    request_ddr_grids(&mut clocks);
    assert!(
        clocks
            .core_pll_if_needed(out(120.0, 0.0), 50.0)
            .unwrap()
            .is_none()
    );
    assert!(clocks.independent_core().is_none());
    assert_eq!(clocks.planned().len(), 7);
    assert_eq!(clocks.planned()[0], out(120.0, 0.0));
    let materialized = clocks.materialize(50.0).unwrap();
    assert_eq!(materialized.plan.outputs().len(), 7);
    assert!(
        materialized
            .wizard
            .tcl()
            .unwrap()
            .contains("CONFIG.CLKOUT7_USED {true}")
    );
}

#[test]
fn unsolvable_frequencies_report_explicit_errors() {
    let single = ClockPlan::new(50.0, vec![out(33.333, 0.0)]).unwrap();
    assert_eq!(single.primitive(), ClockPrimitive::Mmcm);
    assert!(ClockPrimitive::fractional_core(&single).is_none());
    let parameter = ClockingWizardParameter::new("clk_wiz_0", single.clone(), true).unwrap();
    let err = ClockingWizard::tcl(&parameter).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::Unsolvable);
    assert!(
        err.message().contains("no exact core MMCM solution"),
        "{err}"
    );
    assert!(err.message().contains("33.333"), "{err}");

    let mut outputs = vec![out(128.0, 90.0)];
    outputs.extend(default_clock_plan().outputs().iter().cloned());
    let multi = ClockPlan::new(50.0, outputs).unwrap();
    assert!(ClockPrimitive::mmcm_solution(&multi).is_none());
    let parameter = ClockingWizardParameter::new("clk_wiz_0", multi, true).unwrap();
    let err = ClockingWizard::tcl(&parameter).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::Unsolvable);
    assert!(err.message().contains("no exact MMCM solution"), "{err}");

    let mut clocks = Clocks::new();
    clocks.request(out(33.333, 0.0));
    let err = clocks.materialize(50.0).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::Unsolvable);
    assert!(
        err.message().contains("no exact core MMCM solution"),
        "{err}"
    );

    let mut clocks = Clocks::new();
    clocks.request(out(33.333, 0.0));
    let err = clocks
        .core_pll_if_needed(out(33.333, 0.0), 50.0)
        .unwrap_err();
    assert_eq!(err.kind(), ErrorKind::Unsolvable);
    assert!(err.message().contains("no exact core clock"), "{err}");
}

#[test]
fn xdc_registry_keeps_first_registration_per_owner() {
    let mut registry = XdcRegistry::new();
    registry.on_emit("a", "first");
    registry.on_emit("a", "second");
    registry.on_emit("b", "other");
    let files = registry.files();
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].name, "a.xdc");
    assert_eq!(files[0].owner, "a");
    assert_eq!(files[1].name, "b.xdc");
    assert_eq!(registry.list_text(), "a.xdc\nb.xdc\n");
    assert!(files[0].text.contains("do not edit"));
    assert!(files[0].text.ends_with("first\n"));
    assert!(!files[0].text.contains("second"));
    assert!(files[1].text.ends_with("other\n"));

    let mut registry = XdcRegistry::new();
    registry.on_emit("x", "line\n");
    assert!(registry.files()[0].text.ends_with("line\n"));
    assert!(!registry.files()[0].text.ends_with("line\n\n"));

    let empty = XdcRegistry::new();
    assert!(empty.files().is_empty());
    assert_eq!(empty.list_text(), "");
}

#[test]
fn xdc_registry_writes_files_and_list() {
    let dir = TempDir::new("xdc");
    let mut registry = XdcRegistry::new();
    registry.on_emit("a", "first");
    registry.on_emit("b", "other");
    registry.write_all(dir.path()).unwrap();
    assert_eq!(
        fs::read_to_string(dir.path().join("xcdfiles.f")).unwrap(),
        "a.xdc\nb.xdc\n"
    );
    let a = fs::read_to_string(dir.path().join("a.xdc")).unwrap();
    assert!(a.contains("do not edit"));
    assert!(a.ends_with("first\n"));
    let b = fs::read_to_string(dir.path().join("b.xdc")).unwrap();
    assert!(b.ends_with("other\n"));

    let empty_dir = TempDir::new("xdc-empty");
    XdcRegistry::new().write_all(empty_dir.path()).unwrap();
    assert_eq!(fs::read_dir(empty_dir.path()).unwrap().count(), 0);
}

#[test]
fn board_facts_and_xdc_match_reference() {
    assert_eq!(BoardClock::OSCILLATOR_MHZ, 50.0);
    let board = BoardXdc::text();
    assert!(board.contains("set_property CFGBVS VCCO [current_design]"));
    assert!(board.contains("set_property CONFIG_VOLTAGE 3.3 [current_design]"));
    assert!(board.contains("set_property PACKAGE_PIN J19 [get_ports CLK_50M]"));
    assert!(board.contains("set_property PACKAGE_PIN L18 [get_ports RESET]"));
    assert!(board.contains("set_property PACKAGE_PIN M18 [get_ports LED1]"));
    assert!(board.contains("set_property PACKAGE_PIN N18 [get_ports LED2]"));
    assert!(board.contains("set_property IOSTANDARD LVCMOS33 [get_ports CLK_50M]"));
    assert!(board.contains("set_property IOSTANDARD LVCMOS33 [get_ports RESET]"));
    assert!(board.contains("set_property IOSTANDARD LVCMOS33 [get_ports LED1]"));
    assert!(board.contains("set_property IOSTANDARD LVCMOS33 [get_ports LED2]"));
    assert!(board.contains("create_clock -period 20.000 -name CLK_50M [get_ports CLK_50M]"));
    assert!(board.contains("set_input_jitter [get_clocks CLK_50M] 0.200"));
    assert!(board.contains("set_false_path -from [get_ports RESET]"));
    assert!(board.contains(
        "set_property ASYNC_REG TRUE [get_cells -hierarchical -filter {NAME =~ *Sync/stage*_reg*}]"
    ));
    assert!(board.contains(
        "set_false_path -to [get_pins -hierarchical -filter {NAME =~ *Sync/stage*_reg*/CLR}]"
    ));
    assert!(board.contains("set_false_path -to [get_clocks -quiet {CLK_50M}]"));
    assert!(!board.contains("clk_wiz"));
    assert!(board.ends_with('\n'));
    assert!(!board.ends_with("\n\n"));

    let mut registry = XdcRegistry::new();
    BoardXdc::register(&mut registry);
    BoardXdc::register(&mut registry);
    let files = registry.files();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].name, "board.xdc");
    assert!(files[0].text.contains("the \"board\" constraints"));
    assert!(files[0].text.ends_with(board));
    assert_eq!(registry.list_text(), "board.xdc\n");
}

#[test]
fn ip_artifacts_follow_registration_order_and_lists() {
    let mut clocks = Clocks::new();
    clocks.request(out(125.0, 0.0));
    clocks.request(out(100.0, 0.0));
    request_ddr_grids(&mut clocks);
    let _core = clocks
        .core_pll_if_needed(out(125.0, 0.0), 50.0)
        .unwrap()
        .unwrap();
    let materialized = clocks.materialize(50.0).unwrap();
    let registry = materialized.registry();
    let artifacts = registry.artifacts().unwrap();
    assert_eq!(
        artifacts
            .tcl_files
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>(),
        vec!["ip_clk_wiz_core.tcl", "ip_clk_wiz_0.tcl"]
    );
    assert_eq!(artifacts.ipfiles, "ip_clk_wiz_core.tcl\nip_clk_wiz_0.tcl\n");
    assert_eq!(
        artifacts.simfiles,
        "clk_wiz_core/clk_wiz_core_sim_netlist.v\nclk_wiz_0/clk_wiz_0_sim_netlist.v\n"
    );

    let dir = TempDir::new("ips");
    let written = materialized.write_ips(dir.path()).unwrap();
    assert_eq!(written, artifacts);
    for (name, tcl) in &written.tcl_files {
        assert_eq!(fs::read_to_string(dir.path().join(name)).unwrap(), *tcl);
    }
    assert_eq!(
        fs::read_to_string(dir.path().join("ipfiles.f")).unwrap(),
        written.ipfiles
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("simfiles.f")).unwrap(),
        written.simfiles
    );

    let empty_dir = TempDir::new("ips-empty");
    assert!(
        ClockingWizardRegistry::new()
            .emit(empty_dir.path())
            .unwrap()
            .tcl_files
            .is_empty()
    );
    assert_eq!(fs::read_dir(empty_dir.path()).unwrap().count(), 0);
}
