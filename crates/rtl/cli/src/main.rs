mod cache;
mod design;
mod emit;
mod module;
mod policy;
mod target;

use cache::Cache;
use clap::{Parser, ValueEnum};
use emit::OutputArgs;
use nzea_macro::require;
use rtl_core::{CoreConfig, CorePolicy, Xlen};
use std::io;
use target::{DesignTarget, Target};

const DEFAULT_PC: u64 = 0x8000_0000;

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

impl Isa {
    fn xlen(self) -> Xlen {
        match self {
            Self::Riscv32i
            | Self::Riscv32im
            | Self::Riscv32imf
            | Self::Riscv32ic
            | Self::Riscv32imc
            | Self::Riscv32imfc => Xlen::Rv32,
            Self::Riscv64i | Self::Riscv64im | Self::Riscv64ic | Self::Riscv64imc => Xlen::Rv64,
        }
    }

    fn has_m(self) -> bool {
        matches!(
            self,
            Self::Riscv32im
                | Self::Riscv64im
                | Self::Riscv32imf
                | Self::Riscv32imc
                | Self::Riscv64imc
                | Self::Riscv32imfc
        )
    }

    fn has_c(self) -> bool {
        matches!(
            self,
            Self::Riscv32ic
                | Self::Riscv64ic
                | Self::Riscv32imc
                | Self::Riscv64imc
                | Self::Riscv32imfc
        )
    }

    fn core_config(self, policy: CorePolicy, reset_pc: u64) -> CoreConfig {
        CoreConfig {
            xlen: self.xlen(),
            policy,
            reset_pc,
            has_m: self.has_m(),
            has_c: self.has_c(),
            has_f: matches!(self, Self::Riscv32imf | Self::Riscv32imfc),
        }
    }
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
    #[command(flatten)]
    output: OutputArgs,
    #[arg(
        long,
        alias = "defaultPc",
        value_parser = address,
        help = format!("Processor reset PC (default: {DEFAULT_PC:#x})")
    )]
    default_pc: Option<u64>,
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
    #[arg(
        long,
        value_parser = Cache::parse_icache,
        value_name = "none|baseline|SxWxB:replacement:registers"
    )]
    icache: Option<Cache>,
    #[arg(
        long,
        value_parser = Cache::parse_dcache,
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
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

fn require_unset(options: &[(&str, bool)], requirement: &str) -> io::Result<()> {
    for &(flag, supplied) in options {
        require!(!supplied, invalid(format!("{flag} requires {requirement}")));
    }
    Ok(())
}

impl Args {
    fn validate_target(&self) -> io::Result<()> {
        if self.target != Target::Design(DesignTarget::Fpga) {
            require_unset(
                &[
                    ("--fast-boot", self.fast_boot),
                    ("--board", self.board.is_some()),
                    ("--clock-mhz", self.clock_mhz.is_some()),
                    ("--probes", self.probes.is_some()),
                ],
                "--target fpga",
            )?;
        }
        if self.target != Target::Design(DesignTarget::Tile) {
            require_unset(
                &[
                    ("--icache", self.icache.is_some()),
                    ("--dcache", self.dcache.is_some()),
                    ("--external-ram", self.external_ram),
                    ("--tcm", self.tcm.is_some()),
                ],
                "--target tile",
            )?;
        }
        if let Target::Module(_) = self.target {
            require!(
                self.default_pc.is_none(),
                invalid("--default-pc requires a processor target")
            );
            require_unset(
                &[
                    ("--clock-hz", self.clock_hz.is_some()),
                    ("--platform", self.platform.is_some()),
                ],
                "a design target",
            )?;
            require!(
                self.flow != Some(Flow::Verilator),
                invalid("--flow verilator requires a simulation design")
            );
        }
        Ok(())
    }
}

fn main() -> io::Result<()> {
    let args = Args::parse();
    args.validate_target()?;
    match args.target {
        Target::Design(target) => design::generate(target, args),
        Target::Module(target) => {
            module::generate(target, args.isa, args.policy.integer_only()?, &args.output)
        }
    }
}
