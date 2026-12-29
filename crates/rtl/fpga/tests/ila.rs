use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use nzea::{
    Circuit, Generator,
    Type::{Bool, Clock, UInt},
    interface,
};
use nzea_test::lower;
use rtl_core::{CoreConfig, Xlen};
use rtl_fpga::BoardLogic;
use rtl_fpga::boot::BootDdr;
use rtl_fpga::ddr3::Ddr3;
use rtl_fpga::ila::{self, with_probes};
use rtl_fpga::memory::DdrPath;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nzea-ila-{}-{}-{}",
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

fn boot() -> BootDdr {
    BootDdr {
        clock_hz: 1000,
        line_hz: 50,
    }
}

fn board() -> BoardLogic {
    BoardLogic {
        core: CoreConfig {
            xlen: Xlen::Rv32,
            reset_pc: 0x8000_0000,
            has_m: false,
            policy: rtl_core::CorePolicy::FPGA,
            has_c: false,
            has_f: false,
        },
        clock_hz: 100_000_000,
        boot_baud: rtl_platform::LINE_HZ,
    }
}

#[test]
fn default_build_keeps_no_probe_logic_or_artifacts() {
    let plain = boot().elaborate();
    assert!(!plain.mlir().contains("probe_"));
    assert!(!plain.mlir().contains("ila_clock"));

    let (design, table) = with_probes("", || boot().elaborate());
    assert!(table.is_empty());
    assert!(table.names().is_empty());
    assert!(table.widths().is_empty());
    assert!(table.patterns().is_empty());
    assert!(!design.mlir().contains("probe_"));
    assert!(!design.mlir().contains("ila_clock"));

    let dir = lower(&design, "BootDdr");
    let sv = fs::read_to_string(dir.path().join("design.sv")).unwrap();
    assert!(!sv.contains("probe_"), "{sv}");
    assert!(!sv.contains("ila_clock"), "{sv}");

    let out = TempDir::new("quiet");
    for name in ["ila_debug.tcl", "ila_capture.tcl", "ila_probes.map"] {
        fs::write(out.path().join(name), "stale").unwrap();
    }
    table.emit(out.path()).unwrap();
    for name in ["ila_debug.tcl", "ila_capture.tcl", "ila_probes.map"] {
        assert!(!out.path().join(name).exists(), "{name} was not removed");
    }
    assert_eq!(fs::read_dir(out.path()).unwrap().count(), 0);
}

#[test]
fn selection_keeps_only_matching_probes() {
    let (design, table) = with_probes("bootState, bootMagic", || boot().elaborate());
    assert_eq!(table.names(), vec!["bootState", "bootMagic"]);
    assert_eq!(table.widths(), vec![3, 32]);
    assert_eq!(
        table.patterns(),
        vec!["*probe_bootState*", "*probe_bootMagic*"]
    );
    let mlir = design.mlir();
    assert!(mlir.contains("probe_bootState"), "{mlir}");
    assert!(mlir.contains("probe_bootMagic"), "{mlir}");
    assert!(!mlir.contains("probe_bootAddr"), "{mlir}");
    assert!(!mlir.contains("probe_rx_data"), "{mlir}");
}

#[test]
fn boot_probes_lower_with_mark_debug() {
    let (design, table) = with_probes("*", || boot().elaborate());
    assert_eq!(
        table.names(),
        vec![
            "bootState",
            "bootMagic",
            "bootAddr",
            "bootWords",
            "bootWritten",
            "rx_data",
            "rx_valid",
        ]
    );
    assert_eq!(table.widths(), vec![3, 32, 32, 32, 32, 8, 1]);
    assert_eq!(
        table.patterns(),
        vec![
            "*probe_bootState*",
            "*probe_bootMagic*",
            "*probe_bootAddr*",
            "*probe_bootWords*",
            "*probe_bootWritten*",
            "*probe_rx_data*",
            "*probe_rx_valid*",
        ]
    );
    let dir = lower(&design, "BootDdr");
    let sv = fs::read_to_string(dir.path().join("design.sv")).unwrap();
    assert!(sv.contains("(* mark_debug = \"true\" *)"), "{sv}");
    for name in [
        "probe_bootState",
        "probe_bootMagic",
        "probe_bootAddr",
        "probe_bootWords",
        "probe_bootWritten",
        "probe_rx_data",
        "probe_rx_valid",
    ] {
        assert!(sv.contains(name), "missing {name}:\n{sv}");
    }
}

#[test]
fn ddr3_probes_keep_two_digit_capture_names() {
    let (design, table) = with_probes("captured*,calibrated", || Ddr3.elaborate());
    let mut expected = vec!["calibrated".to_owned()];
    expected.extend((0..13).map(|k| format!("captured{k:02}")));
    assert_eq!(table.names(), expected);
    let mut widths = vec![1];
    widths.extend(std::iter::repeat_n(64, 13));
    assert_eq!(table.widths(), widths);
    assert!(!table.names().iter().any(|name| name == "captured1"));
    assert!(table.patterns().contains(&"*probe_captured12*".to_owned()));
    assert!(design.mlir().contains("probe_captured00"));
    assert!(design.mlir().contains("probe_captured12"));
}

#[test]
fn ddr_path_probes_latency_and_gap() {
    let (design, table) = with_probes("ddr*", || DdrPath.elaborate());
    assert_eq!(
        table.names(),
        vec!["ddrLatLast", "ddrLatMax", "ddrGapLast", "ddrGapMax"]
    );
    assert_eq!(table.widths(), vec![16, 16, 16, 16]);
    assert_eq!(
        table.patterns(),
        vec![
            "*probe_ddrLatLast*",
            "*probe_ddrLatMax*",
            "*probe_ddrGapLast*",
            "*probe_ddrGapMax*",
        ]
    );
    assert!(design.mlir().contains("probe_ddrLatLast"));
    assert!(design.mlir().contains("probe_ddrGapMax"));
}

#[test]
fn board_probes_cover_reset_boot_calibration_and_finished() {
    let patterns = "finished,buttonPin,pllLocked,ddr3TapsReady,ddr3Ready,ddr3Reset,bootHoldN,*Reset,boot*,calibrated,ddrLat*,ddrGap*";
    let (design, table) = with_probes(patterns, || board().elaborate());
    let names = table.names();
    let widths = table.widths();
    let width_of = |wanted: &str| {
        names
            .iter()
            .zip(widths.iter())
            .find(|(name, _)| name.as_str() == wanted)
            .map(|(_, width)| *width)
            .unwrap_or_else(|| panic!("missing probe {wanted} in {names:?}"))
    };
    for (name, width) in [
        ("finished", 1),
        ("buttonPin", 1),
        ("pllLocked", 1),
        ("ddr3TapsReady", 1),
        ("ddr3Ready", 1),
        ("ddr3Reset", 1),
        ("bootHoldN", 1),
        ("board50Reset", 1),
        ("board100Reset", 1),
        ("bootReset", 1),
        ("coreReset", 1),
        ("timeReset", 1),
        ("bootState", 3),
        ("bootMagic", 32),
        ("bootAddr", 32),
        ("bootWords", 32),
        ("bootWritten", 32),
        ("calibrated", 1),
        ("ddrLatLast", 16),
        ("ddrLatMax", 16),
        ("ddrGapLast", 16),
        ("ddrGapMax", 16),
    ] {
        assert_eq!(width_of(name), width, "width of {name}");
    }
    let mlir = design.mlir();
    assert!(mlir.contains("ila_clock"), "{mlir}");
    assert!(mlir.contains("probe_finished"), "{mlir}");
    assert!(mlir.contains("probe_bootState"), "{mlir}");
    assert!(mlir.contains("probe_ddrLatLast"), "{mlir}");
    assert!(table.patterns().contains(&"*probe_finished*".to_owned()));
}

interface! {
    struct ProbeIo() {
        clk: Input(Clock),
        flag: Input(Bool),
        byte: Input(UInt(8)),
        out: Output(Bool),
    }
}

fn probe_circuit() -> Circuit {
    let c = Circuit::with_ports("ProbeIla", &ProbeIo::ports());
    let io = ProbeIo::bind(&c);
    ila::clock(io.clk);
    ila::mark("flag", io.flag);
    ila::mark("byte", io.byte);
    io.out.connect(io.flag);
    c
}

#[test]
fn ila_artifacts_follow_probe_table_and_clock() {
    let (design, table) = with_probes("flag,byte", probe_circuit);
    assert!(design.verify());
    assert_eq!(table.names(), vec!["flag", "byte"]);
    assert_eq!(table.widths(), vec![1, 8]);
    assert_eq!(table.patterns(), vec!["*probe_flag*", "*probe_byte*"]);

    let dir = TempDir::new("artifacts");
    for name in ["ila_debug.tcl", "ila_capture.tcl", "ila_probes.map"] {
        fs::write(dir.path().join(name), "stale").unwrap();
    }
    table.emit(dir.path()).unwrap();
    let debug = fs::read_to_string(dir.path().join("ila_debug.tcl")).unwrap();
    let capture = fs::read_to_string(dir.path().join("ila_capture.tcl")).unwrap();
    let map = fs::read_to_string(dir.path().join("ila_probes.map")).unwrap();

    assert!(debug.contains("# The ILA debug core — generated by Ila.emit, do not edit."));
    assert!(debug.contains("create_debug_core u_ila_0 ila"));
    assert_eq!(debug.matches("create_debug_port u_ila_0 probe").count(), 1);
    assert!(debug.contains("set_property C_DATA_DEPTH 1024 [get_debug_cores u_ila_0]"));
    assert!(debug.contains("connect_debug_port u_ila_0/clk [ila_leaf {*ila_clock*} 1]"));
    assert!(debug.contains("-filter \"NAME !~ u_ila_0*\""));
    assert!(debug.contains("-filter \"NAME =~ $pattern && NAME !~ u_ila_0*\""));
    assert!(debug.contains("set_property port_width 1 [get_debug_ports u_ila_0/probe0]"));
    assert!(debug.contains("connect_debug_port u_ila_0/probe0 [ila_leaf {*probe_flag*} 1]"));
    assert!(debug.contains("set_property port_width 8 [get_debug_ports u_ila_0/probe1]"));
    assert!(debug.contains("connect_debug_port u_ila_0/probe1 [ila_leaf {*probe_byte*} 8]"));
    assert!(
        debug.contains(
            "puts \"ILA: u_ila_0 created with 2 probes, connected to the declared nets\""
        )
    );
    assert!(debug.ends_with('\n'));

    assert_eq!(
        map,
        "probe_flag flag\nprobe_byte byte\nprobe0 flag\nprobe1 byte\n"
    );
    assert!(capture.contains("set_property CONTROL.TRIGGER_POSITION 256 $hw_ila"));
    assert!(capture.contains("run_hw_ila -trigger_now $hw_ila"));
    assert!(capture.contains("set_property TRIGGER_COMPARE_VALUE $literal $probe"));
    assert!(capture.contains("ila_probes.map"));
    assert!(capture.contains("$value >= (1 << $width)"));
    assert!(capture.ends_with('\n'));
}

#[test]
fn emit_rejects_a_probe_table_without_a_kept_clock() {
    let (design, table) = with_probes("flag", || {
        interface! {
            struct NoClockIo() {
                flag: Input(Bool),
                out: Output(Bool),
            }
        }
        let c = Circuit::with_ports("NoClock", &NoClockIo::ports());
        let io = NoClockIo::bind(&c);
        ila::mark("flag", io.flag);
        io.out.connect(io.flag);
        c
    });
    assert!(design.verify());
    assert_eq!(table.names(), vec!["flag"]);
    let dir = TempDir::new("no-clock");
    let error = table.emit(dir.path()).unwrap_err();
    assert!(error.to_string().contains("clock"), "{error}");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}
