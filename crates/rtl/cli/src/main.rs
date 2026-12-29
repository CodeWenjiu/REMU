remu_macro::mod_prv!(cache, design, emit, module, policy, target);

use clap::{Parser, ValueEnum};
use emit::OutputArgs;
use remu_macro::require;
use rtl_config::cli::{DesignOptions, require_unset};
use rtl_core::Isa;
use std::io;
use target::{DesignTarget, Target};

const DEFAULT_PC: u64 = rtl_platform::RAM_BASE;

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
    #[command(flatten)]
    design: DesignOptions,
    #[arg(
        long,
        default_value = "riscv32i",
        help = "riscv32i or riscv64i, optionally followed by m, f (RV32 only), c in that order"
    )]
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
    #[arg(
        long,
        alias = "clockMHz",
        conflicts_with = "clock_hz",
        help = "lxb_artix7 core frequency in MHz"
    )]
    clock_mhz: Option<f64>,
    #[arg(
        long,
        help = "Generate an FPGA simulation dump with 64 core cycles per boot UART bit"
    )]
    fast_boot: bool,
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

impl Args {
    fn validate_target(&self) -> io::Result<()> {
        self.design.validate_target(match self.target {
            Target::Design(target) => Some(target),
            Target::Module(_) => None,
        })?;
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
            require!(
                !self.external_ram,
                invalid("--external-ram requires --target tile")
            );
        }
        if let Target::Module(_) = self.target {
            require!(
                self.default_pc.is_none(),
                invalid("--default-pc requires a processor target")
            );
            require_unset(
                &[
                    ("--clock-hz", self.design.clock_hz.is_some()),
                    ("--platform", self.design.platform.is_some()),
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
        Target::Module(target) => module::generate(target, args.isa, &args.design, &args.output),
    }
}
