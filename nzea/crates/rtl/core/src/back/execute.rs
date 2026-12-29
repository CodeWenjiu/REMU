use crate::{
    CoreConfig,
    back::{int::IntPath, mem::MemPath},
    signals,
};
use nzea::{
    Circuit, Domain, Generator,
    Type::{self, Bool, Clock, UInt},
    Value, bundle, interface, mux_1h, when,
};
use rtl_common::fabric::{LiteBus, LiteBusShape};
use rtl_common::stat::stats;

interface! {
    pub struct BackIo(cfg: CoreConfig) {
        #[clock]
        clock: Input(Clock),
        #[reset(active_low)]
        reset_n: Input(Bool),
        #[flatten]
        backend: Input(signals::BackendLink(cfg)),
        redirect: Output(signals::Flush(cfg.width())),
        dbus: Output(LiteBus(LiteBusShape::dbus(cfg.width()))),
        #[flatten]
        feedback: Output(signals::BranchFeedback(cfg)),
    }
}

pub struct Back<'a>(pub CoreConfig, pub &'a [rtl_common::fabric::AddrRange]);

impl Generator for Back<'_> {
    const NAME: &'static str = "Back";
    type Io<'a> = BackIo<'a>;

    fn parameters(&self) -> CoreConfig {
        self.0
    }

    fn validate_parameters(&self) {
        self.0.validate().expect("invalid core configuration");
    }

    #[nzea::named]
    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let execute_bypass = matches!(self.0.policy.backend.bypass, crate::BypassLevel::Execute);
        let commit_bypass = !matches!(self.0.policy.backend.bypass, crate::BypassLevel::None);
        let domain = c.current_domain();
        let int = IntPath::for_backend(self.0).instantiate_named(c, "int_0");
        let mem = MemPath(self.0, self.1).instantiate_named(c, "mem");
        int.mem_drained.connect(mem.drained);
        io.redirect.connect(int.redirect);
        io.feedback.connect(int.feedback);
        io.dbus.connect(mem.dbus);

        let int = int.path;
        let queue = mem.queue;
        let mem = mem.path;
        let moved = io.backend.moved;
        let flush = io.backend.flush.valid;
        let held = domain.reg_init_named("isexValid", c.uint(0, 1));
        let first = domain.reg_init_named("slotFirst", c.uint(0, 1));
        let slot = signals::Moved::view(domain.reg_named("isex", moved.bits.value().ty()));
        let pace = completion(domain, io, *slot, *int, *mem, *queue, self.0);
        let ready = (!flush & (!held | pace)).node("issueReady");
        moved.ready.connect(ready);
        held.connect(!flush & (moved.valid | (held & !pace)));
        first.connect(moved.valid & ready);
        when!(ready => slot.connect(moved.bits));

        // Use the payload enable, not fire: redirect can suppress valid on the operand path.
        let src = moved.bits.src;
        let offset = io
            .backend
            .mem_offset
            .as_sint()
            .pad(self.0.width())
            .as_uint();
        let mem_src = if self.0.policy.implementation.operand_isolation {
            let isolated = domain.reg(src.ty());
            when!(ready & moved.bits.backend => {
                isolated.index(0).connect(src.index(0));
                isolated.index(1).connect(offset);
                isolated.index(2).connect(src.index(2));
            });
            isolated
        } else {
            let shared = c.wire(src.ty());
            shared.connect(slot.src);
            shared.index(1).connect(domain.reg_enable(offset, ready));
            shared
        };

        let live = held & !flush;
        stats! {
            core.back.throughput("Retire throughput") {
                slot_busy("cycles the execute slot holds an unfinished uop") => live & !pace,
            }
        }
        let is_mem = slot.backend;
        for (issue, selected, operands) in
            [(int.issue, !is_mem, slot.src), (mem.issue, is_mem, mem_src)]
        {
            issue.valid.connect(live & selected);
            issue.first.connect(first & !flush & selected);
            let bits = issue.bits;
            bits.connect(slot);
            bits.src.connect(operands);
        }

        let rd = slot.rd_index;
        let execute_gate = c.uint(u64::from(execute_bypass), 1);
        offer(
            io.backend.forward.arf_offers.index(0),
            live & rd.or_reduce(),
            int.done & execute_gate,
            rd,
            int.result.data,
        );
        let csr = int.csr_offer;
        offer(
            io.backend.forward.csr_offers.index(0),
            live & csr.valid,
            execute_gate,
            csr.bits.csr_type,
            csr.bits.data,
        );
        io.backend
            .forward
            .commit_armed
            .connect(c.uint(u64::from(commit_bypass), 1));
    }
}

fn offer(out: Value<'_>, valid: Value<'_>, ready: Value<'_>, index: Value<'_>, data: Value<'_>) {
    let out = signals::Offer::bind(out);
    out.valid.connect(valid);
    out.armed.connect(valid & ready);
    out.index.connect(index);
    out.data.connect(data);
}

bundle! {
    struct Entry(width: u32, rd: Type, csr: Type, tag: Type, execute_bypass: bool) {
        next_pc: UInt(width),
        rd_index: rd,
        data: UInt(width),
        csr_type: csr,
        is_mmio: Bool,
        is_mret: Bool,
        #[when(execute_bypass)]
        owns_rd: Bool,
        done: Bool,
        valid: Bool,
        memory: Bool,
        tag: tag,
    }
}

#[nzea::named]
fn completion<'a>(
    domain: Domain<'a>,
    io: BackIo<'a>,
    slot: signals::Moved<'a>,
    int: super::int::IntFace<'a>,
    mem: super::mem::MemFace<'a>,
    queue: super::mem::QueueFace<'a>,
    cfg: CoreConfig,
) -> Value<'a> {
    let policy = cfg.policy;
    let c = domain.circuit();
    let depth = policy.backend.cq_depth;
    let execute_bypass = policy.backend.bypass == crate::BypassLevel::Execute;

    let execute_gate = c.uint(u64::from(execute_bypass), 1);
    let flush = io.backend.flush.valid;
    let retire = io.backend.retire;
    let rd = slot.rd_index;
    let is_mem = slot.backend;
    let tag = queue.req_tag;
    let resp = queue.resp;
    let answer = resp.bits;
    let complete = int.done | mem.done;
    let release = int.done | mem.slot_release;
    let signals::ExecResult {
        csr_type,
        data,
        next_pc,
        is_mmio,
        is_mret,
        csr_data,
    } = signals::ExecResult::bind(is_mem.mux(mem.result.value(), int.result.value()));

    if depth == 0 {
        let zero = c.uint(0, 1);
        queue.can_accept.connect(!zero);
        queue.irrevocable.connect(!zero);
        queue.flush_risk.connect(zero);
        queue.flush.connect(flush);
        retire.valid.connect(complete);
        retire.bits.rd_index.connect(rd);
        retire.bits.next_pc.connect(next_pc);
        retire.bits.data.connect(data);
        retire.bits.csr_type.connect(csr_type);
        retire.bits.csr_data.connect(csr_data);
        retire.bits.is_mmio.connect(is_mmio);
        retire.bits.is_mret.connect(is_mret);
        for (offers, width) in [
            (io.backend.forward.arf_offers, 5),
            (io.backend.forward.csr_offers, 3),
        ] {
            offer(offers.index(1), zero, zero, c.uint(0, width), data.zero());
        }
        return retire.fire();
    }
    let ptr_width = depth.ilog2();
    let entry_type = Entry::ty(
        data.width(),
        rd.ty(),
        csr_type.ty(),
        tag.ty(),
        execute_bypass,
    );
    let entries = domain.reg(entry_type.vector(depth));
    let head = domain.reg_init(c.uint(0, ptr_width));
    let tail = domain.reg_init(c.uint(0, ptr_width));
    let front = Entry::bind(entries.at(head));
    let mut full = c.uint(1, 1);
    let mut occupied = c.uint(0, 1);
    let mut risk = c.uint(0, 1);
    for i in 0..depth {
        let entry = Entry::bind(entries.index(i));
        let valid = entry.valid;
        full = full & valid;
        occupied = occupied | valid;
        risk = risk | (valid & entry.is_mret);
    }
    let can_accept = (!full | (front.done & !flush & retire.ready)).node("canAccept");
    queue.can_accept.connect(can_accept);
    queue.irrevocable.connect(!occupied);
    queue.flush_risk.connect(risk);
    queue.flush.connect(flush);

    let long = int.long;
    let release = if let Some(port) = long {
        port.ready.connect(can_accept);
        port.kill.connect(flush);
        port.tag.connect(tail);
        release | port.accepted
    } else {
        release
    };
    let push = (release & can_accept).node("pace");
    let retiring = front.valid & front.done & !flush;
    let pop = (retiring & retire.ready).node("pop");
    stats! {
        core.back.completion_queue.throughput("Retire throughput") {
            full("cycles the queue cannot take an entry") => !can_accept,
            busy("cycles the queue holds an instruction") => occupied,
            blocked("cycles the head waits for its value") => front.valid & !front.done & !flush,
        }
    }
    let one = c.uint(1, 1);
    when!(pop => head.connect((head + one).bits(ptr_width - 1, 0)));
    when! {
        flush => tail.connect(head),
        push => tail.connect((tail + one).bits(ptr_width - 1, 0)),
    }

    let csr_values = if policy.backend.per_entry_csr {
        domain.reg(UInt(data.width()).vector(depth))
    } else {
        domain.reg_enable(csr_data, complete & can_accept & csr_type.or_reduce())
    };
    let csr_at = |index| {
        if policy.backend.per_entry_csr {
            csr_values.at(index)
        } else {
            csr_values
        }
    };
    if let (Some(commit), Some(push_store)) = (queue.commit_store, queue.store_push) {
        let stores = domain.reg(Bool.vector(depth));
        commit.connect(pop & stores.at(head));
        when!(push => stores.at(tail).connect(push_store));
    }
    let matches_load =
        |entry: Entry<'a>| entry.valid & !entry.done & entry.memory & entry.tag.eq(answer.tag);
    let format = queue.offset.map(|offset| {
        let op = super::mem::operation(slot.op, data.width());
        let payload = offset.cat(op);
        let formats = domain.reg(payload.ty().vector(depth));
        // The LSU keeps each load tag unique until its response is accepted.
        let select = (0..depth)
            .rev()
            .map(|i| matches_load(Entry::bind(entries.index(i))))
            .reduce(|high, low| high.cat(low))
            .unwrap();
        let choices: Vec<_> = (0..depth).map(|i| formats.index(i)).collect();
        let selected = mux_1h(select, &choices);
        let offset = selected.bits(selected.width() - 1, op.width());
        let op = selected.bits(op.width() - 1, 0);
        (
            formats,
            payload,
            super::mem::load_word(answer.data, offset, op),
        )
    });
    let load_data = format.map_or(answer.data, |(_, _, value)| value);
    retire.valid.connect(retiring);
    retire.bits.next_pc.connect(front.next_pc);
    retire.bits.rd_index.connect(front.rd_index);
    retire.bits.data.connect(front.data);
    retire.bits.csr_type.connect(front.csr_type);
    retire.bits.csr_data.connect(csr_at(head));
    retire.bits.is_mmio.connect(front.is_mmio);
    retire.bits.is_mret.connect(front.is_mret);

    let keep = io.reset_n & !flush;
    for i in 0..depth {
        let entry = Entry::bind(entries.index(i));
        let index = c.uint(u64::from(i), ptr_width);
        let at_tail = tail.eq(index);
        let allocate = push & at_tail;
        let remove = pop & head.eq(index);
        let load_hit = resp.valid & matches_load(entry);
        let (hit, value) = if let Some(port) = long {
            let result = port.result;
            let bits = result.bits;
            let int_hit =
                result.valid & entry.valid & !entry.done & !entry.memory & bits.tag.eq(index);
            (load_hit | int_hit, entry.memory.mux(load_data, bits.data))
        } else {
            (load_hit, load_data)
        };

        // The tail payload may be staged speculatively. Only allocation makes it visible.
        let writable = at_tail & (!entry.valid | (entry.done & retire.ready));
        when!(writable => {
            entry.next_pc.connect(next_pc);
            entry.rd_index.connect(rd);
            entry.csr_type.connect(csr_type);
            entry.is_mmio.connect(is_mmio);
            entry.is_mret.connect(is_mret);
            entry.memory.connect(is_mem);
            entry.tag.connect(tag);
            if policy.backend.per_entry_csr {
                csr_values.index(i).connect(csr_data);
            }
            if let Some((formats, payload, _)) = format {
                formats.index(i).connect(payload);
            }
        });
        when! {
            hit => entry.data.connect(value),
            writable => entry.data.connect(data),
        }
        entry
            .done
            .connect(io.reset_n & (hit | allocate.mux(complete, entry.done)));
        entry
            .valid
            .connect(keep & (allocate | (entry.valid & !remove)));
        let producer = if let Some(owner) = entry.owns_rd {
            let superseded = push & entry.rd_index.eq(rd);
            let retained = owner & !remove & !superseded;
            owner.connect(keep & allocate.mux(rd.or_reduce(), retained));
            owner
        } else {
            entry.valid & entry.rd_index.or_reduce()
        };

        offer(
            io.backend.forward.arf_offers.index(i + 1),
            producer,
            entry.done & execute_gate,
            entry.rd_index,
            entry.data,
        );
        offer(
            io.backend.forward.csr_offers.index(i + 1),
            entry.valid & entry.csr_type.or_reduce(),
            entry.done & execute_gate,
            entry.csr_type,
            csr_at(index),
        );
    }
    push
}
