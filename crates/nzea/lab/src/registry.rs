use crate::generators::{
    alu::AluGen, reg_file::RegFileGen, shifter::ShifterGen, simple_cpu::SimpleCpuGen,
};
use crate::parameters::{ParamKind, ParamSpec, ParamValues};
use nzea::{Circuit, Generator};

pub(crate) struct Entry {
    pub(crate) name: &'static str,
    pub(crate) doc: &'static str,
    pub(crate) params: &'static [ParamSpec],
    pub(crate) submodules: &'static [&'static str],
    pub(crate) preserve_names: bool,
    pub(crate) build: fn(&ParamValues) -> Result<Circuit, String>,
}

const DATA_WIDTH: &[ParamSpec] = &[ParamSpec {
    name: "dataWidth",
    kind: ParamKind::Int,
    doc: "",
}];

const REG_FILE: &[ParamSpec] = &[
    ParamSpec {
        name: "dataWidth",
        kind: ParamKind::Int,
        doc: "",
    },
    ParamSpec {
        name: "addrWidth",
        kind: ParamKind::Int,
        doc: "",
    },
];

const CPU_SUBMODULES: &[&str] = &["alu", "reg_file", "shifter"];

pub(crate) fn all() -> Vec<Entry> {
    vec![
        Entry {
            name: "alu",
            doc: "8-operation combinational ALU (course interface)",
            params: DATA_WIDTH,
            submodules: &[],
            preserve_names: false,
            build: build_alu,
        },
        Entry {
            name: "reg_file",
            doc: "32x32 register file, 2R1W, x0 hardwired (course interface)",
            params: REG_FILE,
            submodules: &[],
            preserve_names: false,
            build: build_reg_file,
        },
        Entry {
            name: "shifter",
            doc: "left / logical-right / arithmetic-right shifter (course interface)",
            params: DATA_WIDTH,
            submodules: &[],
            preserve_names: false,
            build: build_shifter,
        },
        Entry {
            name: "simple_cpu",
            doc: "single-cycle RV32I (course interface)",
            params: DATA_WIDTH,
            submodules: CPU_SUBMODULES,
            preserve_names: true,
            build: build_simple_cpu,
        },
    ]
}

pub(crate) fn lookup(name: &str) -> Result<Entry, String> {
    let entries = all();
    let known = entries
        .iter()
        .map(|entry| entry.name)
        .collect::<Vec<_>>()
        .join(", ");
    entries
        .into_iter()
        .find(|entry| entry.name == name)
        .ok_or_else(|| format!("unknown generator '{name}'; known: {known}"))
}

fn build_alu(values: &ParamValues) -> Result<Circuit, String> {
    let data_width = values.int("dataWidth")?;
    Ok(AluGen::new(data_width)?.elaborate())
}

fn build_reg_file(values: &ParamValues) -> Result<Circuit, String> {
    let data_width = values.int("dataWidth")?;
    let addr_width = values.int("addrWidth")?;
    Ok(RegFileGen::new(data_width, addr_width)?.elaborate())
}

fn build_shifter(values: &ParamValues) -> Result<Circuit, String> {
    let data_width = values.int("dataWidth")?;
    Ok(ShifterGen::new(data_width)?.elaborate())
}

fn build_simple_cpu(values: &ParamValues) -> Result<Circuit, String> {
    let data_width = values.int("dataWidth")?;
    Ok(SimpleCpuGen::new(data_width)?.elaborate())
}
