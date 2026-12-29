remu_macro::mod_prv!(bufg, ddr3, xdc);

use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use crate::{BoardClock, BoardXdc, ClockOut, Clocks, XdcRegistry};

const DDR3_ADDR_WIDTH: usize = 15;
const DDR3_BA_WIDTH: usize = 3;
const DDR3_LEVEL_WIDTH: usize = 2;

pub fn emit(dir: &Path, core_mhz: f64) -> Result<(), Box<dyn std::error::Error>> {
    fs::create_dir_all(dir)?;

    let core = ClockOut::new(core_mhz, 0.0)?;
    let clk100 = ClockOut::new(100.0, 0.0)?;
    let taps = ClockOut::new(200.0, 0.0)?;
    let loads = ClockOut::new(200.0, 45.0)?;
    let command = ClockOut::new(400.0, 0.0)?;
    let device = ClockOut::new(400.0, 90.0)?;
    let capture = ClockOut::new(200.0, 180.0)?;

    let mut clocks = Clocks::new();
    clocks.request(core.clone());
    clocks.request(clk100.clone());
    for grid in [&taps, &loads, &command, &device, &capture] {
        clocks.request(grid.clone());
    }
    let core_pll = clocks
        .core_pll_if_needed(core.clone(), BoardClock::OSCILLATOR_MHZ)?
        .is_some();
    let materialized = clocks.materialize(BoardClock::OSCILLATOR_MHZ)?;
    if materialized.core.is_some() != core_pll {
        return Err("clock plan lost its core PLL".into());
    }

    let main_outputs = materialized
        .wizard
        .plan()
        .outputs()
        .iter()
        .map(|grid| clocks.output_name(grid))
        .collect::<Result<Vec<_>, _>>()?;
    let clk_core = clocks.output_name(&core)?;
    let clk100_name = clocks.output_name(&clk100)?;
    let clk_ddr_name = clocks.output_name(&loads)?;
    let taps_name = clocks.output_name(&taps)?;
    let command_name = clocks.output_name(&command)?;
    let device_name = clocks.output_name(&device)?;
    let capture_name = clocks.output_name(&capture)?;
    let core_output = materialized
        .core
        .as_ref()
        .map(|parameter| parameter.ip_name().to_string());

    let top = render_top(
        &main_outputs,
        core_output.as_deref(),
        [
            &clk100_name,
            &clk_core,
            &clk_ddr_name,
            &taps_name,
            &command_name,
            &device_name,
            &capture_name,
        ],
    );

    fs::write(dir.join("Top.sv"), top)?;

    let wrappers = [
        ("Bufg.sv", bufg::BUFG.to_string()),
        ("TopResetSync.sv", bufg::RESET_SYNC.to_string()),
        ("Ddr3IdelayCtrl.sv", ddr3::idelay_ctrl()),
        ("Ddr3DqPads.sv", ddr3::dq_pads()),
        ("Ddr3DqsPads.sv", ddr3::dqs_pads()),
        ("Ddr3CkPads.sv", ddr3::ck_pads()),
        ("Ddr3SdrPads15.sv", ddr3::sdr_pads(DDR3_ADDR_WIDTH)),
        ("Ddr3SdrPads3.sv", ddr3::sdr_pads(DDR3_BA_WIDTH)),
        ("Ddr3SdrPads1.sv", ddr3::sdr_pads(1)),
        ("Ddr3DmPads.sv", ddr3::dm_pads()),
        ("Ddr3LevelPads.sv", ddr3::level_pads()),
    ];
    for (name, text) in &wrappers {
        fs::write(dir.join(name), text)?;
    }

    let mut xdc_registry = XdcRegistry::new();
    BoardXdc::register(&mut xdc_registry);
    xdc::register(&mut xdc_registry);
    super::memory::register_clocked_xdc(&mut xdc_registry, core_pll.then_some(core_mhz));
    xdc_registry.write_all(dir)?;

    materialized.write_ips(dir)?;

    let mut filelist = Vec::with_capacity(wrappers.len() + 1);
    filelist.push("Top.sv");
    filelist.extend(wrappers.iter().map(|(name, _)| *name));
    append_filelist(dir, &filelist)?;

    Ok(())
}

fn render_top(
    main_outputs: &[String],
    core_output: Option<&str>,
    [
        clk100,
        clk_core,
        clk_ddr,
        taps_clk,
        command_clk,
        device_clk,
        capture_clk,
    ]: [&str; 7],
) -> String {
    let mut text = String::new();
    writeln!(
        text,
        "module Top(
  input         CLK_50M,
  output        LED1,
  output        LED2,
  input         RESET,
  output        UART_TX,
  output        DDR3_CK_P,
  output        DDR3_CK_N,
  output [{}:0] DDR3_ADDR,
  output [{}:0] DDR3_BA,
  output [{}:0] DDR3_DM,
  output        DDR3_RAS_N,
  output        DDR3_CAS_N,
  output        DDR3_WE_N,
  output        DDR3_CKE,
  output        DDR3_ODT,
  output        DDR3_RESET_N,
  inout  [{}:0] DDR3_DQ,
  inout  [{}:0] DDR3_DQS_P,
  inout  [{}:0] DDR3_DQS_N,
  input         UART_RX
);",
        DDR3_ADDR_WIDTH - 1,
        DDR3_BA_WIDTH - 1,
        ddr3::DM_WIDTH - 1,
        ddr3::DQ_WIDTH - 1,
        ddr3::DQS_WIDTH - 1,
        ddr3::DQS_WIDTH - 1,
    )
    .unwrap();
    writeln!(text).unwrap();

    writeln!(
        text,
        "  wire clk50_buf;
  wire board50_resetN;
  wire clk_wiz_0_locked;
  wire pll_locked;
  wire taps_ready;"
    )
    .unwrap();
    if core_output.is_some() {
        writeln!(text, "  wire clk_wiz_core_locked;").unwrap();
    }
    for output in main_outputs {
        writeln!(text, "  wire {output};").unwrap();
    }
    if let Some(output) = core_output {
        writeln!(text, "  wire clk_out1_{output};").unwrap();
    }
    writeln!(
        text,
        "  wire [{}:0] dq_in;
  wire [{}:0] dq_out;
  wire dq_oe;
  wire [{}:0] dqs_out;
  wire dqs_oe;
  wire [{}:0] ddr3_addr_levels;
  wire [{}:0] ddr3_ba_levels;
  wire [{}:0] ddr3_dm_levels;
  wire [{}:0] ddr3_ras_n_levels;
  wire [{}:0] ddr3_cas_n_levels;
  wire [{}:0] ddr3_we_n_levels;
  wire ddr3_cke_level;
  wire ddr3_odt_level;
  wire ddr3_reset_n_level;
  wire [{}:0] delay_tap;
  wire ddr_reset_n;
  wire ring_reset;
  assign ring_reset = ~ddr_reset_n;",
        ddr3::DQ_WORD_WIDTH - 1,
        ddr3::DQ_WORD_WIDTH - 1,
        ddr3::DQS_WORD_WIDTH - 1,
        DDR3_LEVEL_WIDTH * DDR3_ADDR_WIDTH - 1,
        DDR3_LEVEL_WIDTH * DDR3_BA_WIDTH - 1,
        4 * ddr3::DM_WIDTH - 1,
        DDR3_LEVEL_WIDTH - 1,
        DDR3_LEVEL_WIDTH - 1,
        DDR3_LEVEL_WIDTH - 1,
        ddr3::TAP_BITS - 1,
    )
    .unwrap();
    writeln!(text).unwrap();

    writeln!(
        text,
        "  Bufg clk50Buffer (
    .I (CLK_50M),
    .O (clk50_buf)
  );
  TopResetSync board50Sync (
    .clock (clk50_buf),
    .rawN  (RESET),
    .syncN (board50_resetN)
  );"
    )
    .unwrap();

    writeln!(
        text,
        "  clk_wiz_0 clockingWizard (
    .clk_in1  (CLK_50M),
    .reset    (~board50_resetN),
    .locked   (clk_wiz_0_locked),"
    )
    .unwrap();
    for (index, output) in main_outputs.iter().enumerate() {
        let comma = if index + 1 == main_outputs.len() {
            ""
        } else {
            ","
        };
        writeln!(text, "    .clk_out{} ({output}){comma}", index + 1).unwrap();
    }
    writeln!(text, "  );").unwrap();

    if let Some(output) = core_output {
        writeln!(
            text,
            "  clk_wiz_core corePll (
    .clk_in1  (clk50_buf),
    .reset    (~board50_resetN),
    .locked   (clk_wiz_core_locked),
    .clk_out1 (clk_out1_{output})
  );"
        )
        .unwrap();
        writeln!(
            text,
            "  assign pll_locked = clk_wiz_0_locked & clk_wiz_core_locked;"
        )
        .unwrap();
    } else {
        writeln!(text, "  assign pll_locked = clk_wiz_0_locked;").unwrap();
    }
    writeln!(text).unwrap();

    writeln!(
        text,
        "  Ddr3IdelayCtrl delayCtrl (
    .READY  (taps_ready),
    .refClk ({taps_clk}),
    .reset  (~RESET)
  );"
    )
    .unwrap();
    writeln!(text).unwrap();

    writeln!(
        text,
        "  BoardLogic boardLogic (
    .clk50        (clk50_buf),
    .clk100       ({clk100}),
    .clk_core     ({clk_core}),
    .clk_ddr      ({clk_ddr}),
    .reset_n      (RESET),
    .locked       (pll_locked),
    .taps_ready   (taps_ready),
    .rxd          (UART_RX),
    .DDR3_DQ_IN   (dq_in),
    .led1         (LED1),
    .led2         (LED2),
    .txd          (UART_TX),
    .DDR3_DQ_OUT  (dq_out),
    .DDR3_DQ_OE   (dq_oe),
    .DDR3_DQS_OUT (dqs_out),
    .DDR3_DQS_OE  (dqs_oe),
    .DDR3_ADDR    (ddr3_addr_levels),
    .DDR3_BA      (ddr3_ba_levels),
    .DDR3_DM      (ddr3_dm_levels),
    .DDR3_RAS_N   (ddr3_ras_n_levels),
    .DDR3_CAS_N   (ddr3_cas_n_levels),
    .DDR3_WE_N    (ddr3_we_n_levels),
    .DDR3_CKE     (ddr3_cke_level),
    .DDR3_ODT     (ddr3_odt_level),
    .DDR3_RESET_N (ddr3_reset_n_level),
    .delay_tap    (delay_tap),
    .ddr_reset_n  (ddr_reset_n)
  );"
    )
    .unwrap();
    writeln!(text).unwrap();

    writeln!(
        text,
        "  Ddr3DqPads dqPads (
    .DQ        (DDR3_DQ),
    .dqOut     (dq_out),
    .oe        (dq_oe),
    .tap       (delay_tap),
    .clk400    ({command_clk}),
    .clk200Inv ({capture_clk}),
    .clk400Dqs ({device_clk}),
    .clk200Dqs ({clk_ddr}),
    .ringReset (ring_reset),
    .dqIn      (dq_in)
  );
  Ddr3DqsPads dqsPads (
    .DQS_P     (DDR3_DQS_P),
    .DQS_N     (DDR3_DQS_N),
    .dqsOut    (dqs_out),
    .oe        (dqs_oe),
    .clk400    ({command_clk}),
    .clk200    ({taps_clk}),
    .ringReset (ring_reset)
  );
  Ddr3CkPads ckPads (
    .CK_P      (DDR3_CK_P),
    .CK_N      (DDR3_CK_N),
    .clk400Dqs ({device_clk})
  );
  Ddr3SdrPads15 addrPads (
    .pad       (DDR3_ADDR),
    .levels    (ddr3_addr_levels),
    .clk400    ({command_clk}),
    .clk200    ({taps_clk}),
    .ringReset (ring_reset)
  );
  Ddr3SdrPads3 baPads (
    .pad       (DDR3_BA),
    .levels    (ddr3_ba_levels),
    .clk400    ({command_clk}),
    .clk200    ({taps_clk}),
    .ringReset (ring_reset)
  );
  Ddr3SdrPads1 rasPads (
    .pad       (DDR3_RAS_N),
    .levels    (ddr3_ras_n_levels),
    .clk400    ({command_clk}),
    .clk200    ({taps_clk}),
    .ringReset (ring_reset)
  );
  Ddr3SdrPads1 casPads (
    .pad       (DDR3_CAS_N),
    .levels    (ddr3_cas_n_levels),
    .clk400    ({command_clk}),
    .clk200    ({taps_clk}),
    .ringReset (ring_reset)
  );
  Ddr3SdrPads1 wePads (
    .pad       (DDR3_WE_N),
    .levels    (ddr3_we_n_levels),
    .clk400    ({command_clk}),
    .clk200    ({taps_clk}),
    .ringReset (ring_reset)
  );
  Ddr3DmPads dmPads (
    .pad       (DDR3_DM),
    .levels    (ddr3_dm_levels),
    .clk400Dqs ({device_clk}),
    .clk200Dqs ({clk_ddr}),
    .ringReset (ring_reset)
  );
  Ddr3LevelPads ckePads (
    .pad    (DDR3_CKE),
    .level  (ddr3_cke_level),
    .clk400 ({command_clk})
  );
  Ddr3LevelPads odtPads (
    .pad    (DDR3_ODT),
    .level  (ddr3_odt_level),
    .clk400 ({command_clk})
  );
  Ddr3LevelPads resetNPads (
    .pad    (DDR3_RESET_N),
    .level  (ddr3_reset_n_level),
    .clk400 ({command_clk})
  );
endmodule
"
    )
    .unwrap();
    text
}

fn append_filelist(dir: &Path, names: &[&str]) -> std::io::Result<()> {
    let path = dir.join("filelist.f");
    let existing = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };
    let present: HashSet<&str> = existing.lines().collect();
    let mut additions = String::new();
    for name in names {
        if !present.contains(name) {
            additions.push_str(name);
            additions.push('\n');
        }
    }
    if additions.is_empty() && path.exists() {
        return Ok(());
    }
    let mut content = existing;
    if !content.is_empty() && !content.ends_with('\n') {
        content.push('\n');
    }
    content.push_str(&additions);
    fs::write(&path, content)
}
