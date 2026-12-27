mod cache;
mod policy;

use cache::Cache;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use clap::{Parser, ValueEnum};
use nzea::Generator;
use nzea_cache::CacheConfig;
use nzea_core::{
    CoreConfig, NzeaCore, Xlen,
    back::int::{Alu, Bru, IntPath, Sysu},
};
use nzea_fpga::ila::with_probes;
use nzea_sim::{
    SimCore, SimTile, dpi_sources, subject_designs, subject_dpi_sources, tile_dpi_sources,
};
use nzea_tile::{Memory, NzeaTile};
use serde_json::json;

#[derive(Clone, Copy, ValueEnum)]
enum Isa {
    Riscv32i,
    Riscv64i,
    Riscv32im,
    Riscv64im,
    Riscv32imf,
    Riscv32ic,
    Riscv64ic,
    Riscv32imc,
    Riscv64imc,
    Riscv32imfc,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Target {
    Alu,
    Bru,
    Sysu,
    IntPath,
    Core,
    Tile,
    Subject,
    Fpga,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Flow {
    Yosys,
    Verilator,
}

fn address(s: &str) -> Result<u64, std::num::ParseIntError> {
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16),
        None => s.parse(),
    }
}

#[derive(Parser)]
#[command(about = "Elaborate nzea RTL directly through CIRCT")]
struct Args {
    #[arg(long, value_enum, default_value = "core")]
    target: Target,
    #[arg(long, value_parser = ["yosys", "fpga"])]
    platform: Option<String>,
    #[arg(long, hide = true)]
    workspace_layout: bool,
    #[arg(long, value_enum, default_value = "riscv32i")]
    isa: Isa,
    #[arg(
        long,
        value_enum,
        help = "Default: verilator for core and tile, yosys for hardware and leaves"
    )]
    flow: Option<Flow>,
    #[arg(long, value_parser = ["lxb_artix7"])]
    board: Option<String>,
    #[arg(
        long,
        conflicts_with = "bytecode",
        help = "Retain internal ports for hierarchical RTL testbenches"
    )]
    keep_ports: bool,
    #[arg(long, conflicts_with_all = ["out_dir", "bytecode"], help = "Print one SystemVerilog file without sidecar artifacts")]
    stdout: bool,
    #[arg(long, alias="defaultPc", value_parser=address, default_value="0x80000000")]
    default_pc: u64,
    #[arg(long, alias = "clockHz", conflicts_with = "clock_mhz")]
    clock_hz: Option<u32>,
    #[arg(long, alias = "clockMHz", help = "lxb_artix7 core frequency in MHz")]
    clock_mhz: Option<f64>,
    #[arg(
        long,
        conflicts_with = "out_dir",
        help = "Generate a separate FPGA simulation dump with 64 core cycles per boot UART bit"
    )]
    fast_boot: bool,
    #[command(flatten)]
    policy: policy::PolicyArgs,
    #[arg(long, value_name = "none|baseline|SxWxB:replacement:registers")]
    icache: Option<Cache>,
    #[arg(
        long,
        value_name = "none|baseline|write-back|SxWxB:replacement:registers[:wt|wb]"
    )]
    dcache: Option<Cache>,
    #[arg(long, action=clap::ArgAction::Set)]
    tcm: Option<bool>,
    #[arg(
        long,
        help = "Expose the 512 MiB RAM window instead of instantiating 128 KiB of local RAM"
    )]
    external_ram: bool,
    #[arg(long, help = "Comma-separated FPGA probe globs")]
    probes: Option<String>,
    #[arg(
        long,
        alias = "outDir",
        help = "Split RTL directory (default for full designs: build/rust/<isa>/<target>[-sim])"
    )]
    out_dir: Option<PathBuf>,
    #[arg(
        long,
        conflicts_with = "out_dir",
        help = "Write binary MLIR to stdout instead of running firtool"
    )]
    bytecode: bool,
}

fn lower(bytes: &[u8], dir: Option<&Path>, keep_ports: bool) -> io::Result<()> {
    let mut firtool = Command::new("firtool");
    firtool.args([
        "--format=mlir",
        "--disable-all-randomization",
        "--strip-debug-info",
        "--lowering-options=disallowLocalVariables,disallowPackedArrays,noAlwaysComb",
    ]);
    if keep_ports {
        firtool.arg("--disable-opt");
    }
    if let Some(dir) = dir {
        std::fs::create_dir_all(dir)?;
        firtool.args(["--split-verilog", "-o"]).arg(dir);
    }
    let mut child = firtool.stdin(Stdio::piped()).spawn()?;
    let write = child.stdin.take().unwrap().write_all(bytes);
    let status = child.wait()?;
    if !status.success() {
        return Err(io::Error::other(format!("firtool failed: {status}")));
    }
    write
}

fn write_sources(dir: &Path, sources: Vec<(&str, String)>) -> io::Result<()> {
    let mut list = std::fs::OpenOptions::new()
        .append(true)
        .open(dir.join("filelist.f"))?;
    for (name, source) in sources {
        std::fs::write(dir.join(name), source)?;
        writeln!(list, "{name}")?;
    }
    Ok(())
}

fn subject(dir: &Path, clock_hz: u32, keep_ports: bool) -> io::Result<()> {
    let (modules, stats) = nzea_rtl::stat::with_stats(|| subject_designs(clock_hz));
    let mut files = String::new();
    for (name, design) in modules {
        if !design.verify() {
            return Err(io::Error::other(format!(
                "CIRCT verification failed for {name}"
            )));
        }
        lower(&design.bytecode(), Some(dir), keep_ports)?;
        files.push_str(&std::fs::read_to_string(dir.join("filelist.f"))?);
    }
    std::fs::write(dir.join("filelist.f"), files)?;
    stats.emit(dir, "BenchTimer")?;
    write_sources(dir, subject_dpi_sources())
}

fn main() -> io::Result<()> {
    let mut args = Args::parse();
    let isa = args.isa.to_possible_value().unwrap();
    let name = isa.get_name();
    let xlen = match args.isa {
        Isa::Riscv32i
        | Isa::Riscv32im
        | Isa::Riscv32imf
        | Isa::Riscv32ic
        | Isa::Riscv32imc
        | Isa::Riscv32imfc => Xlen::Rv32,
        Isa::Riscv64i | Isa::Riscv64im | Isa::Riscv64ic | Isa::Riscv64imc => Xlen::Rv64,
    };
    let has_m = matches!(
        args.isa,
        Isa::Riscv32im
            | Isa::Riscv64im
            | Isa::Riscv32imf
            | Isa::Riscv32imc
            | Isa::Riscv64imc
            | Isa::Riscv32imfc
    );
    let has_c = matches!(
        args.isa,
        Isa::Riscv32ic | Isa::Riscv64ic | Isa::Riscv32imc | Isa::Riscv64imc | Isa::Riscv32imfc
    );
    let policy = args.policy.resolve(args.target, has_m, has_c)?;
    let core = CoreConfig {
        xlen,
        policy,
        reset_pc: args.default_pc,
        has_m,
        has_c,
        has_f: matches!(args.isa, Isa::Riscv32imf | Isa::Riscv32imfc),
    };
    let full_design = matches!(args.target, Target::Core | Target::Tile | Target::Fpga);
    let sim = args.flow.map_or(
        matches!(args.target, Target::Core | Target::Tile) && !args.external_ram,
        |f| f == Flow::Verilator,
    );
    let board_name = args.board.as_deref().unwrap_or("lxb_artix7");
    let platform = if args.target == Target::Fpga {
        board_name
    } else {
        args.platform.as_deref().unwrap_or("yosys")
    };
    if (args.workspace_layout || args.platform.is_some())
        && !args.fast_boot
        && (full_design || args.target == Target::Subject)
        && args.out_dir.is_none()
        && !args.stdout
        && !args.bytecode
    {
        args.out_dir = Some(
            PathBuf::from("build")
                .join(args.target.to_possible_value().unwrap().get_name())
                .join(platform)
                .join(name),
        );
    }
    if full_design && args.out_dir.is_none() && !args.stdout && !args.bytecode {
        let target = args.target.to_possible_value().unwrap();
        let suffix = if args.fast_boot {
            "-fast-boot"
        } else if sim {
            "-sim"
        } else {
            ""
        };
        args.out_dir = Some(
            PathBuf::from("build/rust")
                .join(isa.get_name())
                .join(format!("{}{suffix}", target.get_name())),
        );
    }
    let invalid = |s| io::Error::new(io::ErrorKind::InvalidInput, s);
    let board = args.target == Target::Fpga;
    let fp = core.has_f && full_design;
    if !board && args.fast_boot {
        return Err(invalid("--fast-boot requires --target fpga"));
    }
    if !board && args.board.is_some() {
        return Err(invalid("--board requires --target fpga"));
    }
    if (board || fp) && args.out_dir.is_none() {
        return Err(invalid(
            "FPGA and HardFloat output require --out-dir for companion files",
        ));
    }
    if !board && args.clock_mhz.is_some() {
        return Err(invalid("--clock-mhz requires --target fpga"));
    }
    let clock_hz = if board {
        let mhz = args
            .clock_mhz
            .unwrap_or_else(|| f64::from(args.clock_hz.unwrap_or(100_000_000)) / 1e6);
        if !mhz.is_finite()
            || !(10.0..=800.0).contains(&mhz)
            || (mhz * 1000.0 - (mhz * 1000.0).round()).abs() > 1e-6
        {
            return Err(invalid(
                "invalid board frequency; use a whole number of kHz",
            ));
        }
        (mhz * 1e6).round() as u32
    } else {
        args.clock_hz.unwrap_or(50_000_000)
    };
    if sim
        && (!matches!(args.target, Target::Core | Target::Tile | Target::Subject)
            || args.external_ram)
    {
        return Err(invalid("DPI requires a core or tile without external RAM"));
    }
    if !board && args.probes.is_some() {
        return Err(invalid("--probes requires --target fpga"));
    }
    if args.target != Target::Tile
        && (args.icache.is_some()
            || args.dcache.is_some()
            || args.external_ram
            || args.tcm.is_some())
    {
        return Err(invalid(
            "cache, TCM and external RAM options require --target tile",
        ));
    }
    if !sim && (board || args.target == Target::Tile) && xlen != Xlen::Rv32 {
        return Err(invalid("hardware tile requires RV32 for UART"));
    }
    if (sim || matches!(args.target, Target::Tile | Target::Subject))
        && clock_hz < nzea_platform::TIME_HZ
    {
        return Err(invalid("clock must be at least the 10 MHz CLINT rate"));
    }
    if args.target == Target::Subject {
        if args.bytecode
            || args.stdout
            || !matches!(args.isa, Isa::Riscv32i)
            || args.flow == Some(Flow::Yosys)
        {
            return Err(invalid("subject is a split RV32I Verilator boundary"));
        }
        return subject(
            args.out_dir
                .as_deref()
                .unwrap_or(Path::new("build/rust/subject-rtl")),
            clock_hz,
            args.keep_ports,
        );
    }
    let alignment = if core.has_c { 2 } else { 4 };
    if !core.reset_pc.is_multiple_of(alignment) || core.reset_pc > (u64::MAX >> (64 - core.width()))
    {
        return Err(invalid(
            "reset PC must fit XLEN and respect instruction alignment",
        ));
    }
    let default_cache = if args.target == Target::Tile {
        Cache::BASELINE
    } else {
        Cache::NONE
    };
    let icache = args
        .icache
        .unwrap_or(default_cache)
        .resolve(core.width(), true)
        .map_err(io::Error::other)?;
    let dcache = args
        .dcache
        .unwrap_or(default_cache)
        .resolve(core.width(), false)
        .map_err(io::Error::other)?;
    let tcm = args.tcm.unwrap_or(false);
    let boot_baud = if args.fast_boot {
        clock_hz / 64
    } else {
        nzea_platform::LINE_HZ
    };
    let elaborate = || {
        with_probes(args.probes.as_deref().unwrap_or(""), || match args.target {
            Target::Subject => unreachable!(),
            Target::Alu => Alu(xlen).with_style(policy.alu).elaborate(),
            Target::Bru => Bru(xlen).elaborate(),
            Target::Sysu => Sysu(xlen).elaborate(),
            Target::IntPath => IntPath::for_config(core).elaborate(),
            Target::Core if sim => SimCore::new(core, clock_hz).elaborate(),
            Target::Fpga => nzea_fpga::BoardLogic {
                core,
                clock_hz,
                boot_baud,
            }
            .elaborate(),
            Target::Core => NzeaCore(core).elaborate(),
            Target::Tile if sim => SimTile {
                core,
                clock_hz,
                icache,
                dcache,
                tcm,
            }
            .elaborate(),
            Target::Tile => NzeaTile {
                core,
                clock_hz,
                icache,
                dcache,
                tcm,
                memory: if args.external_ram {
                    Memory::External {
                        bytes: 512 * 1024 * 1024,
                    }
                } else {
                    Memory::Local
                },
            }
            .elaborate(),
        })
    };
    let ((design, probes), stats) = if sim && args.out_dir.is_some() {
        nzea_rtl::stat::with_stats(elaborate)
    } else {
        (elaborate(), nzea_rtl::stat::StatTable::default())
    };
    if !design.verify() {
        return Err(io::Error::other("CIRCT verification failed"));
    }
    let bytes = design.bytecode();
    if args.bytecode {
        return io::stdout().lock().write_all(&bytes);
    }
    lower(&bytes, args.out_dir.as_deref(), args.keep_ports)?;
    if let Some(dir) = &args.out_dir {
        if fp {
            let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../core/src/fp/hardfloat.nu");
            let status = Command::new("nu")
                .arg("-n")
                .arg(script)
                .arg(dir.join("FpIssue.sv"))
                .status()?;
            if !status.success() {
                return Err(io::Error::other(format!(
                    "HardFloat assembly failed: {status}"
                )));
            }
            writeln!(
                std::fs::OpenOptions::new()
                    .append(true)
                    .open(dir.join("filelist.f"))?,
                "FpIssue.sv"
            )?;
        }
        if board {
            nzea_fpga::pads::emit(dir, f64::from(clock_hz) / 1e6)
                .map_err(|e| io::Error::other(e.to_string()))?;
            probes.emit(dir)?;
        }
    }
    if sim {
        let sources = if args.target == Target::Tile {
            tile_dpi_sources(core.width())
        } else {
            dpi_sources(core.width())
        };
        if let Some(dir) = &args.out_dir {
            stats.emit(
                dir,
                if args.target == Target::Tile {
                    SimTile::NAME
                } else {
                    SimCore::NAME
                },
            )?;
            write_sources(dir, sources)?;
        } else {
            for (_, source) in sources {
                writeln!(io::stdout().lock(), "{source}")?;
            }
        }
    }
    if let Some(dir) = args.out_dir.filter(|_| full_design) {
        if !sim && !board {
            let top = if args.target == Target::Tile {
                NzeaTile::NAME
            } else {
                NzeaCore::NAME
            };
            let schema = dir.join(format!("{top}{}", nzea_rtl::stat::FILE_SUFFIX));
            if let Err(error) = std::fs::remove_file(schema)
                && error.kind() != io::ErrorKind::NotFound
            {
                return Err(error);
            }
        }
        let cache = |config: CacheConfig| {
            json!({
                "sets": config.sets, "ways": config.ways, "lineBytes": config.line_bytes,
                "replacement": format!("{:?}", config.replacement),
                "writePolicy": format!("{:?}", config.write_policy),
            })
        };
        let mut resolved = json!({
            "generator": "nzea-rust", "target": args.target.to_possible_value().unwrap().get_name(),
            "isa": name, "defaultPc": core.reset_pc,
            "clockHz": clock_hz, "flow": if sim { "verilator" } else { "yosys" },
            "keepPorts": args.keep_ports,
            "alu": format!("{:?}", policy.alu),
            "mul": has_m.then(|| format!("{:?}", policy.mul)),
            "div": has_m.then(|| format!("{:?}", policy.div)),
            "bypass": format!("{:?}", policy.bypass),
            "lsqDepth": policy.lsq_depth,
            "platform": platform,
            "profile": args.policy.profile_name(),
            "power": if policy.operand_isolation { "isolate" } else { "none" },
            "csrPath": if policy.per_entry_csr { "per-entry" } else { "sideband" },
            "mem": format!("sb{}:{}", policy.store_buffer_depth, if policy.lsu_format_in_lsu { "lsu" } else { "cq" }),
            "fpu": if policy.pipelined_fpu { "pipelined" } else { "serial" },
            "issue": "single",
            "front": if policy.ibuf_depth == 0 { "coupled".to_owned() } else { format!("ibuf{}", policy.ibuf_depth) },
            "bpu": args.policy.resolved_bpu(policy.bpu),
        });
        if args.target == Target::Tile || board {
            resolved["icache"] = json!(icache.map(cache));
            resolved["dcache"] = json!(dcache.map(cache));
            resolved["tcm"] = json!(tcm);
            resolved["externalRam"] = json!(board || args.external_ram);
        }
        if board {
            resolved["board"] = json!(board_name);
            resolved["bootBaud"] = json!(boot_baud);
            resolved["probes"] = json!(args.probes.as_deref().unwrap_or_default());
        }
        let mut file = std::fs::File::create(dir.join("resolved-config.json"))?;
        serde_json::to_writer_pretty(&mut file, &resolved)?;
        writeln!(file)?;
    }
    Ok(())
}
