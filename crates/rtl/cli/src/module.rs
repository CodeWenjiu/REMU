use crate::{DEFAULT_PC, Isa, emit::OutputArgs, policy, target::ModuleTarget};
use clap::ValueEnum;
use nzea::Generator;
use rtl_config::cli::DesignOptions;
use rtl_core::{
    CoreConfig, CorePolicy,
    back::int::{Alu, AluStyle, Bru, IntPath, Sysu},
};
use std::io;

pub(super) fn generate(
    target: ModuleTarget,
    isa: Isa,
    options: &DesignOptions,
    output: &OutputArgs,
) -> io::Result<()> {
    let integer = options.policy.integer_only()?;
    policy::validate_integer(
        integer,
        matches!(target, ModuleTarget::Alu | ModuleTarget::IntPath),
        (target == ModuleTarget::IntPath).then_some(isa),
    )?;
    let xlen = isa.xlen;
    let design = match target {
        ModuleTarget::Alu => Alu(xlen)
            .with_style(integer.alu.unwrap_or(AluStyle::Carry))
            .elaborate(),
        ModuleTarget::Bru => Bru(xlen).elaborate(),
        ModuleTarget::Sysu => Sysu(xlen).elaborate(),
        ModuleTarget::IntPath => {
            let mut policy = CorePolicy::BASELINE;
            policy.implementation.pc_step = rtl_core::PcStep::Native;
            policy.implementation.alu = AluStyle::Carry;
            policy::apply_integer(integer, &mut policy.implementation);
            IntPath::for_config(CoreConfig {
                isa,
                policy,
                reset_pc: DEFAULT_PC,
            })
            .elaborate()
        }
    };
    output.emit(
        target.to_possible_value().unwrap().get_name(),
        &design,
        options.keep_ports,
    )
}
