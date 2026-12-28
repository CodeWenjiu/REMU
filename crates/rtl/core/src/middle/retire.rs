use super::{CsrRead, FpContext, MiddleIo, Writeback};
use nzea::{Decoupled, Domain, Type::Bool, Value, mux_tree};

pub(super) fn writeback<'a>(
    domain: Domain<'a>,
    io: MiddleIo<'a>,
    retire: Decoupled<'a>,
    wb: Writeback<'a>,
    read_code: Value<'a>,
    fp: Option<FpContext<'a>>,
    has_c: bool,
) -> CsrRead<'a> {
    let c = domain.circuit();
    let bits = wb.bits;
    let code = bits.field("csr_type");
    let data = bits.field("csr_data");
    let w = data.width();
    let zero = c.uint(0, w);
    let mstatus = domain.reg_init("mstatus", c.uint(0x1800, w));
    let mtvec = domain.reg_init("mtvec", zero);
    let mepc = domain.reg_init("mepc", zero);
    let mcause = domain.reg_init("mcause", zero);
    let mscratch = domain.reg_init("mscratch", zero);
    let mie = domain.reg_init("mie", zero);
    let mip = io.irq.pad(w);
    let stored = mux_tree(
        read_code,
        &[zero, mstatus, mtvec, mepc, mcause, mscratch, mie, mip],
    );
    let commit_hit = wb.valid & code.or_reduce() & code.eq(read_code);

    let status_code = c.uint(1, 3);
    let mie_code = c.uint(6, 3);
    let writing = |kind| wb.valid & code.eq(kind);
    let writing_mtvec = writing(c.uint(2, 3));
    let committed = writing(status_code).mux(data, mstatus);
    let status_bits = match fp {
        Some(fp) => fp.dirty.mux(committed | c.uint(0x8000_6000, w), committed),
        None => committed,
    };
    let fp_enabled = fp.map(|_| mstatus.bits(14, 13).or_reduce());
    let next_mie = writing(mie_code).mux(data, mie);
    mtvec.connect(writing_mtvec.mux(data, mtvec));
    mscratch.connect(writing(c.uint(5, 3)).mux(data, mscratch));
    mie.connect(next_mie);

    let enabled = domain.reg("timerEnabled", Bool);
    let is_mret = bits.field("is_mret");
    let returning = wb.valid & is_mret;
    let take_irq = wb.valid & enabled & io.irq.bit(7) & !is_mret;
    let fault = fp.map_or(c.uint(0, 1), |fp| fp.fault);
    let fault_epc = fp.map_or(zero, |fp| fp.fault_epc);
    let redirect = take_irq | returning;
    let trap_valid = fault | take_irq;
    let flush_valid = fault | redirect;
    let cleared = status_bits & !c.uint(0x1888, w);
    let trap_status = cleared | c.uint(0x1800, w) | status_bits.bit(3).mux(c.uint(0x80, w), zero);
    let return_status = cleared | c.uint(0x1880, w) | status_bits.bit(7).mux(c.uint(8, w), zero);
    let next_status = returning.mux(return_status, trap_valid.mux(trap_status, status_bits));
    mstatus.connect(next_status);

    // EX/WB captures both commits' enables, but samples the device line only at commit.
    let incoming_code = retire.bits.field("csr_type");
    let incoming_data = retire.bits.field("csr_data");
    let global = incoming_code
        .eq(status_code)
        .mux(incoming_data.bit(3), next_status.bit(3));
    let timer = incoming_code
        .eq(mie_code)
        .mux(incoming_data.bit(7), next_mie.bit(7));
    c.when(retire.valid, || enabled.connect(global & timer));

    let next_pc = bits.field("next_pc");
    let epc_mask = !c.uint(if has_c { 1 } else { 3 }, w);
    let trap_epc = fault.mux(fault_epc, next_pc) & epc_mask;
    let mtip_cause = c.uint((1u64 << (w - 1)) | 7, w);
    let trap_cause = fault.mux(c.uint(2, w), mtip_cause);
    mepc.connect(trap_valid.mux(trap_epc, writing(c.uint(3, 3)).mux(data, mepc)));
    mcause.connect(trap_valid.mux(trap_cause, writing(c.uint(4, 3)).mux(data, mcause)));
    let target = |value: Value<'a>| {
        let base = value & !c.uint(3, w);
        let vector = (base + c.uint(4 * 7, w)).bits(w - 1, 0);
        (value.bits(1, 0).eq(c.uint(1, 2)) & !fault).mux(vector, base)
    };
    let trap_target = writing_mtvec.mux(target(data), target(mtvec));
    let restart = take_irq.mux(trap_target, mepc);
    let flush_next = fault.mux(trap_target, restart);
    io.flush.field("valid").connect(flush_valid);
    io.flush.field("next_pc").connect(flush_next);

    io.trap_report
        .field("valid")
        .connect(trap_valid | returning);
    let report = io.trap_report.field("bits");
    report.field("mepc").connect(trap_valid.mux(trap_epc, mepc));
    report
        .field("mcause")
        .connect(trap_valid.mux(trap_cause, mcause));
    report
        .field("mstatus")
        .connect(trap_valid.mux(trap_status, returning.mux(return_status, mstatus)));
    report.field("is_mret").connect(returning);

    io.commit.field("valid").connect(wb.valid);
    let trace = io.commit.field("bits");
    let addresses = [0, 0x300, 0x305, 0x341, 0x342, 0x340, 0x304, 0x344].map(|a| c.uint(a, 12));
    trace
        .field("next_pc")
        .connect(redirect.mux(restart, next_pc));
    trace.field("rd_index").connect(bits.field("rd_index"));
    trace.field("rd_value").connect(bits.field("data"));
    trace.field("is_mmio").connect(bits.field("is_mmio"));
    trace.field("csr_valid").connect(code.or_reduce());
    trace.field("csr_addr").connect(mux_tree(code, &addresses));
    trace.field("csr_data").connect(data);

    CsrRead {
        data: commit_hit.mux(data, stored),
        commit_hit,
        fp_enabled,
        flush_valid,
        fp,
    }
}
