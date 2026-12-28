use crate::{
    CoreConfig,
    back::{int::IntPath, mem::MemPath},
    signals,
};
use nzea::{
    Circuit, Decoupled, Domain, Generator, Port,
    Type::{self, Bool, Clock, UInt},
    Value, bundle, decoupled, interface,
};

interface! {
    pub struct BackIo(cfg: CoreConfig) {
        clock: Input(Clock),
        reset_n as "resetN": Input(Bool),
        moved: Input(decoupled(signals::moved(cfg))),
        mem_offset: Input(UInt(12)),
        flush: Input(signals::flush(cfg.width())),
        redirect: Output(signals::flush(cfg.width())),
        retire: Output(decoupled(signals::retire(cfg.width()))),
        forward: Output(signals::forward(cfg)),
        dbus: Output(rtl_common::signals::dbus(cfg.width())),
        bp_update: Output(signals::bp_update(cfg)),
        resolution: Output(nzea::valid(Bool)),
    }
}

pub struct Back<'a>(pub CoreConfig, pub &'a [rtl_common::fabric::AddrRange]);

impl Generator for Back<'_> {
    const NAME: &'static str = "Back";

    fn ports(&self) -> Vec<Port<'static>> {
        BackIo::ports(self.0)
    }

    fn architecture(&self, c: &Circuit) {
        let execute_bypass = matches!(self.0.policy.bypass, crate::BypassLevel::Execute);
        let commit_bypass = !matches!(self.0.policy.bypass, crate::BypassLevel::None);
        let io = BackIo::bind(c);
        let domain = c.domain(io.clock, !io.reset_n);
        let int = c.instance("int", &IntPath::for_backend(self.0).define(c));
        let mem = c.instance("mem", &MemPath(self.0, self.1).define(c));
        for unit in [&int, &mem] {
            unit.signal("clock").connect(io.clock);
            unit.signal("resetN").connect(io.reset_n);
        }
        int.signal("memDrained").connect(mem.signal("drained"));
        io.redirect.connect(int.signal("redirect"));
        io.bp_update.connect(int.signal("bp_update"));
        io.resolution.connect(int.signal("resolution"));
        let dbus = mem.signal("dbus");
        for (source, sink) in [
            (dbus.field("req"), io.dbus.field("req")),
            (io.dbus.field("resp"), dbus.field("resp")),
        ] {
            let source = Decoupled::bind(source);
            let sink = Decoupled::bind(sink);
            sink.valid.connect(source.valid);
            sink.bits.connect(source.bits);
            source.ready.connect(sink.ready);
        }

        let int = int.signal("path");
        let queue = mem.signal("queue");
        let mem = mem.signal("path");
        let moved = Decoupled::bind(io.moved);
        let flush = io.flush.field("valid");
        let held = domain.reg_init("isexValid", c.uint(0, 1));
        let first = domain.reg_init("slotFirst", c.uint(0, 1));
        let slot = domain.reg("isex", moved.bits.ty());
        let pace = completion(domain, io, slot, int, mem, queue, self.0);
        let ready = (!flush & (!held | pace)).node("issueReady");
        moved.ready.connect(ready);
        held.connect(!flush & (moved.valid | (held & !pace)));
        first.connect(moved.valid & ready);
        c.when(ready, || slot.connect(moved.bits));

        // Use the payload enable, not fire: redirect can suppress valid on the operand path.
        let src = moved.bits.field("src");
        let offset = io.mem_offset.as_sint().pad(self.0.width()).as_uint();
        let mem_src = if self.0.policy.operand_isolation {
            let isolated = domain.reg("memSrc", src.ty());
            c.when(ready & moved.bits.field("backend"), || {
                isolated.index(0).connect(src.index(0));
                isolated.index(1).connect(offset);
                isolated.index(2).connect(src.index(2));
            });
            isolated
        } else {
            let shared = c.wire("memSrc", src.ty());
            shared.connect(slot.field("src"));
            shared
                .index(1)
                .connect(domain.reg_enable("memOffset", offset, ready));
            shared
        };

        let live = held & !flush;
        if rtl_common::stat::active() {
            let stats = rtl_common::stat::StatScope::root()
                .child("core")
                .child("back");
            let region = rtl_common::stat::StatRegion::new("throughput", "Retire throughput");
            stats
                .stat(
                    c,
                    io.clock,
                    io.reset_n,
                    "slot_busy",
                    &region,
                    "cycles the execute slot holds an unfinished uop",
                )
                .inc(live & !pace);
        }
        let is_mem = slot.field("backend");
        for (path, selected, operands) in
            [(int, !is_mem, slot.field("src")), (mem, is_mem, mem_src)]
        {
            let issue = path.field("issue");
            issue.field("valid").connect(live & selected);
            issue.field("first").connect(first & !flush & selected);
            let bits = issue.field("bits");
            bits.connect(slot);
            bits.field("src").connect(operands);
        }

        let rd = slot.field("rd_index");
        let execute_gate = c.uint(u64::from(execute_bypass), 1);
        offer(
            io.forward.field("arf_offers").index(0),
            live & rd.or_reduce(),
            int.field("done") & execute_gate,
            rd,
            int.field("result").field("data"),
        );
        let csr = int.field("csr_offer");
        offer(
            io.forward.field("csr_offers").index(0),
            live & csr.field("valid"),
            execute_gate,
            csr.field("bits").field("csr_type"),
            csr.field("bits").field("data"),
        );
        io.forward
            .field("commit_armed")
            .connect(c.uint(u64::from(commit_bypass), 1));
    }
}

fn offer(out: Value<'_>, valid: Value<'_>, ready: Value<'_>, index: Value<'_>, data: Value<'_>) {
    out.field("valid").connect(valid);
    out.field("armed").connect(valid & ready);
    out.field("index").connect(index);
    out.field("data").connect(data);
}

bundle! {
    struct Entry(width: u32, rd: Type, csr: Type, tag: Type) {
        next_pc: UInt(width),
        rd_index: rd,
        data: UInt(width),
        csr_type: csr,
        is_mmio: Bool,
        is_mret: Bool,
        owns_rd as "ownsRd": Bool,
        done: Bool,
        valid: Bool,
        memory: Bool,
        tag: tag,
    }
}

fn completion<'a>(
    domain: Domain<'a>,
    io: BackIo<'a>,
    slot: Value<'a>,
    int: Value<'a>,
    mem: Value<'a>,
    queue: Value<'a>,
    cfg: CoreConfig,
) -> Value<'a> {
    let policy = cfg.policy;
    let c = domain.circuit();
    let depth = policy.lsq_depth;
    let execute_bypass = policy.bypass == crate::BypassLevel::Execute;

    let execute_gate = c.uint(u64::from(execute_bypass), 1);
    let flush = io.flush.field("valid");
    let retire = Decoupled::bind(io.retire);
    let rd = slot.field("rd_index");
    let is_mem = slot.field("backend");
    let tag = queue.field("reqTag");
    let resp = queue.field("resp");
    let answer = resp.field("bits");
    let complete = int.field("done") | mem.field("done");
    let release = int.field("done") | mem.field("slotRelease");
    let int_result = int.field("result");
    let mem_result = mem.field("result");
    let result = |name: &str| is_mem.mux(mem_result.field(name), int_result.field(name));
    let csr_type = result("csr_type");
    let data = result("data");
    let next_pc = result("next_pc");
    let is_mmio = result("is_mmio");
    let is_mret = result("is_mret");

    if depth == 0 {
        let zero = c.uint(0, 1);
        queue.field("canAccept").connect(!zero);
        queue.field("irrevocable").connect(!zero);
        queue.field("flushRisk").connect(zero);
        queue.field("flush").connect(flush);
        retire.valid.connect(complete);
        retire.bits.field("rd_index").connect(rd);
        for field in [
            "next_pc", "data", "csr_type", "csr_data", "is_mmio", "is_mret",
        ] {
            retire.bits.field(field).connect(result(field));
        }
        for (field, width) in [("arf_offers", 5), ("csr_offers", 3)] {
            offer(
                io.forward.field(field).index(1),
                zero,
                zero,
                c.uint(0, width),
                c.uint(0, data.width()),
            );
        }
        return retire.fire();
    }
    let ptr_width = depth.ilog2();
    let entry_type = Entry::ty(data.width(), rd.ty(), csr_type.ty(), tag.ty());
    let entries = domain.reg("entries", entry_type.vector(depth));
    let head = domain.reg_init("head", c.uint(0, ptr_width));
    let tail = domain.reg_init("tail", c.uint(0, ptr_width));
    let front = Entry::bind(entries.at(head));
    let mut full = c.uint(1, 1);
    let mut occupied = c.uint(0, 1);
    let mut risk = c.uint(0, 1);
    for i in 0..depth {
        let entry = entries.index(i);
        let valid = entry.field("valid");
        full = full & valid;
        occupied = occupied | valid;
        risk = risk | (valid & entry.field("is_mret"));
    }
    let can_accept = (!full | (front.done & !flush & retire.ready)).node("canAccept");
    queue.field("canAccept").connect(can_accept);
    queue.field("irrevocable").connect(!occupied);
    queue.field("flushRisk").connect(risk);
    queue.field("flush").connect(flush);

    let long = cfg.has_m.then(|| int.field("long"));
    let release = if let Some(port) = long {
        port.field("ready").connect(can_accept);
        port.field("kill").connect(flush);
        port.field("tag").connect(tail);
        release | port.field("accepted")
    } else {
        release
    };
    let push = (release & can_accept).node("pace");
    let retiring = front.valid & front.done & !flush;
    let pop = (retiring & retire.ready).node("pop");
    if rtl_common::stat::active() {
        let stats = rtl_common::stat::StatScope::root()
            .child("core")
            .child("back")
            .child("completion_queue");
        let region = rtl_common::stat::StatRegion::new("throughput", "Retire throughput");
        for (name, event, doc) in [
            ("full", !can_accept, "cycles the queue cannot take an entry"),
            ("busy", occupied, "cycles the queue holds an instruction"),
            (
                "blocked",
                front.valid & !front.done & !flush,
                "cycles the head waits for its value",
            ),
        ] {
            stats
                .stat(c, io.clock, io.reset_n, name, &region, doc)
                .inc(event);
        }
    }
    let one = c.uint(1, 1);
    c.when(pop, || head.connect((head + one).bits(ptr_width - 1, 0)));
    c.when(flush, || tail.connect(head))
        .elsewhen(push, || tail.connect((tail + one).bits(ptr_width - 1, 0)));

    let csr_values = if policy.per_entry_csr {
        domain.reg("entryCsrData", UInt(data.width()).vector(depth))
    } else {
        domain.reg_enable(
            "sidebandCsrData",
            result("csr_data"),
            complete & can_accept & csr_type.or_reduce(),
        )
    };
    let csr_at = |index| {
        if policy.per_entry_csr {
            csr_values.at(index)
        } else {
            csr_values
        }
    };
    let buffered =
        (policy.store_buffer_depth > 0).then(|| domain.reg("bufferedStore", Bool.vector(depth)));
    if let Some(stores) = buffered {
        queue.field("commitStore").connect(pop & stores.at(head));
        c.when(push, || stores.at(tail).connect(queue.field("storePush")));
    }
    let format = (!policy.lsu_format_in_lsu).then(|| {
        let op_width = if data.width() == 64 { 11 } else { 8 };
        let offsets = domain.reg("loadOffset", queue.field("offset").ty().vector(depth));
        let ops = domain.reg("loadOp", UInt(op_width).vector(depth));
        (offsets, ops, slot.field("op").bits(op_width - 1, 0))
    });
    retire.valid.connect(retiring);
    retire.bits.field("next_pc").connect(front.next_pc);
    retire.bits.field("rd_index").connect(front.rd_index);
    retire.bits.field("data").connect(front.data);
    retire.bits.field("csr_type").connect(front.csr_type);
    retire.bits.field("csr_data").connect(csr_at(head));
    retire.bits.field("is_mmio").connect(front.is_mmio);
    retire.bits.field("is_mret").connect(front.is_mret);

    let keep = io.reset_n & !flush;
    for i in 0..depth {
        let entry = Entry::bind(entries.index(i));
        let index = c.uint(u64::from(i), ptr_width);
        let at_tail = tail.eq(index);
        let allocate = push & at_tail;
        let remove = pop & head.eq(index);
        let superseded = push & entry.rd_index.eq(rd);
        let waiting = entry.valid & !entry.done;
        let load_hit =
            resp.field("valid") & waiting & entry.memory & entry.tag.eq(answer.field("tag"));
        let word = answer.field("data");
        let load_data = if let Some((offsets, ops, _)) = format {
            super::mem::load_word(c, word, offsets.index(i), ops.index(i))
        } else {
            word
        };
        let (hit, value) = if let Some(port) = long {
            let result = port.field("result");
            let bits = result.field("bits");
            let int_hit =
                result.field("valid") & waiting & !entry.memory & bits.field("tag").eq(index);
            (
                load_hit | int_hit,
                entry.memory.mux(load_data, bits.field("data")),
            )
        } else {
            (load_hit, load_data)
        };

        // The tail payload may be staged speculatively. Only allocation makes it visible.
        let writable = at_tail & (!entry.valid | (entry.done & retire.ready));
        c.when(writable, || {
            entry.next_pc.connect(next_pc);
            entry.rd_index.connect(rd);
            entry.csr_type.connect(csr_type);
            entry.is_mmio.connect(is_mmio);
            entry.is_mret.connect(is_mret);
            entry.memory.connect(is_mem);
            entry.tag.connect(tag);
            if policy.per_entry_csr {
                csr_values.index(i).connect(result("csr_data"));
            }
            if let Some((offsets, ops, op)) = format {
                offsets.index(i).connect(queue.field("offset"));
                ops.index(i).connect(op);
            }
        });
        c.when(hit, || entry.data.connect(value))
            .elsewhen(writable, || entry.data.connect(data));
        entry
            .done
            .connect(io.reset_n & (hit | allocate.mux(complete, entry.done)));
        entry
            .valid
            .connect(keep & (allocate | (entry.valid & !remove)));
        let retained = entry.owns_rd & !remove & !superseded;
        entry
            .owns_rd
            .connect(keep & allocate.mux(rd.or_reduce(), retained));

        offer(
            io.forward.field("arf_offers").index(i + 1),
            entry.owns_rd,
            entry.done & execute_gate,
            entry.rd_index,
            entry.data,
        );
        offer(
            io.forward.field("csr_offers").index(i + 1),
            entry.valid & entry.csr_type.or_reduce(),
            entry.done & execute_gate,
            entry.csr_type,
            csr_at(index),
        );
    }
    push
}
