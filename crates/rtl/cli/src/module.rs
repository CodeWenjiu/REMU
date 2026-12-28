use crate::{DEFAULT_PC, Isa, emit::OutputArgs, policy::IntegerArgs, target::ModuleTarget};
use clap::ValueEnum;
use nzea::Generator;
use rtl_core::{
    CorePolicy,
    back::int::{Alu, AluStyle, Bru, IntPath, Sysu},
};
use std::io;

pub(super) fn generate(
    target: ModuleTarget,
    isa: Isa,
    integer: &IntegerArgs,
    output: &OutputArgs,
) -> io::Result<()> {
    integer.validate(
        matches!(target, ModuleTarget::Alu | ModuleTarget::IntPath),
        target == ModuleTarget::IntPath && isa.has_m(),
    )?;
    let xlen = isa.xlen();
    let design = match target {
        ModuleTarget::Alu => Alu(xlen)
            .with_style(integer.alu.unwrap_or(AluStyle::Carry))
            .elaborate(),
        ModuleTarget::Bru => Bru(xlen).elaborate(),
        ModuleTarget::Sysu => Sysu(xlen).elaborate(),
        ModuleTarget::IntPath => {
            let mut policy = CorePolicy {
                alu: AluStyle::Carry,
                ..CorePolicy::BASELINE
            };
            integer.apply(&mut policy);
            if isa.has_c() {
                policy.bpu = None;
            }
            IntPath::for_config(isa.core_config(policy, DEFAULT_PC)).elaborate()
        }
    };
    output.emit(target.to_possible_value().unwrap().get_name(), &design)
}
