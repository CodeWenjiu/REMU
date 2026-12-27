use crate::signals;
use nzea::{
    Circuit, Definition, Port,
    Type::{Bool, Clock, UInt},
    Value, interface,
};

pub const OP_WIDTH: u32 = 5;
pub const OP_NONE: u32 = 31;
pub const OP_FLW: u32 = 24;
pub const OP_FSW: u32 = 25;

interface! {
    pub struct FpIssueIo() {
        clock: Input(Clock),
        reset_n as "resetN": Input(Bool),
        flush: Input(Bool),
        valid: Input(Bool),
        drained: Input(Bool),
        csr_busy as "csrBusy": Input(Bool),
        issue: Input(Bool),
        commit: Input(Bool),
        enabled: Input(Bool),
        outstanding: Input(UInt(5)),
        op: Input(UInt(OP_WIDTH)),
        inst: Input(UInt(32)),
        rs1: Input(UInt(32)),
        csr_source as "csrSource": Input(UInt(32)),
        wb: Input(UInt(32)),
        ready: Output(Bool),
        illegal: Output(Bool),
        compute: Output(Bool),
        store: Output(Bool),
        csr: Output(Bool),
        value: Output(UInt(32)),
        store_data as "storeData": Output(UInt(32)),
        old_csr as "oldCsr": Output(UInt(32)),
        dirty: Output(Bool),
        trace_valid as "traceValid": Output(Bool),
        trace_write as "traceWrite": Output(Bool),
        trace_rd as "traceRd": Output(UInt(5)),
        trace_csr as "traceCsr": Output(UInt(8)),
    }
}

pub struct FpIssue;

pub fn define(c: &Circuit, pipelined: bool) -> Definition<'_> {
    c.ext_module(
        "FpIssue",
        "FpIssue",
        &FpIssueIo::ports(),
        &[("PIPELINE", u32::from(pipelined))],
    )
}

#[derive(Clone, Copy)]
pub struct FpTrace<'a> {
    pub valid: Value<'a>,
    pub write: Value<'a>,
    pub rd: Value<'a>,
    pub data: Value<'a>,
    pub fcsr: Value<'a>,
    pub dirty: Value<'a>,
}

impl<'a> FpTrace<'a> {
    #[track_caller]
    pub fn bind(value: Value<'a>) -> Self {
        let bits = value.field("bits");
        Self {
            valid: value.field("valid"),
            write: bits.field("write"),
            rd: bits.field("rd"),
            data: bits.field("data"),
            fcsr: bits.field("fcsr"),
            dirty: bits.field("dirty"),
        }
    }
}

pub fn ports(ports: &mut Vec<Port<'static>>, cfg: crate::CoreConfig) {
    if cfg.has_f {
        ports.push(Port::Output(
            "fp_trace",
            nzea::valid(signals::fp_trace(cfg)),
        ));
    }
}
