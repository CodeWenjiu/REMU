use clap::{ValueEnum, builder::PossibleValue};
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Target {
    Design(DesignTarget),
    Module(ModuleTarget),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(super) enum DesignTarget {
    Core,
    Tile,
    Subject,
    Fpga,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(super) enum ModuleTarget {
    Alu,
    Bru,
    Sysu,
    IntPath,
}

impl ValueEnum for Target {
    fn value_variants<'a>() -> &'a [Self] {
        static TARGETS: LazyLock<Vec<Target>> = LazyLock::new(|| {
            ModuleTarget::value_variants()
                .iter()
                .copied()
                .map(Target::Module)
                .chain(
                    DesignTarget::value_variants()
                        .iter()
                        .copied()
                        .map(Target::Design),
                )
                .collect()
        });
        &TARGETS
    }

    fn to_possible_value(&self) -> Option<PossibleValue> {
        match self {
            Self::Design(target) => target.to_possible_value(),
            Self::Module(target) => target.to_possible_value(),
        }
    }
}
