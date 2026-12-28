use nzea::{
    Circuit, Definition, Generator,
    Type::{Bool, Clock, UInt},
    Value, interface, mux_case, valid, when,
};
use rtl_common::fabric::{self, LiteBus};
use rtl_core::{Core, CoreConfig, CoreIo, signals};
use rtl_device::{BenchTimer, Clint};

mod subject;
mod tile;
pub use subject::{subject_designs, subject_dpi_sources};
pub use tile::SimTile;

const IBUS_USER: u32 = 4;
const DBUS_USER: u32 = 6;
const BUS_ID: u32 = 1;
const MTIP_BIT: u32 = 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SimCore {
    pub core: CoreConfig,
    pub clock_hz: u32,
}

impl SimCore {
    pub fn new(core: CoreConfig, clock_hz: u32) -> Self {
        Self { core, clock_hz }
    }
}

interface! {
    pub struct SimCoreIo(cfg: CoreConfig) {
        clock: Input(Clock),
        reset: Input(Bool),
        #[when(cfg.has_f)]
        fp_trace: Output(valid(signals::fp_trace(cfg))),
    }
}

impl Generator for SimCore {
    const NAME: &'static str = "NzeaCore";
    type Io<'a> = SimCoreIo<'a>;

    fn parameters(&self) -> CoreConfig {
        self.core
    }

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let width = self.core.width();
        let reset_n = !io.reset;

        let core = CoreIo::instance(&c.instance(
            "core",
            &Core(self.core).define_with_mmio(c, &rtl_platform::mmio_ranges(true)),
        ));
        match (io.fp_trace, core.fp_trace) {
            (Some(output), Some(trace)) => output.connect(trace),
            (None, None) => {}
            _ => unreachable!(),
        }
        core.clock.connect(io.clock);
        core.reset_n.connect(reset_n);

        let ibus = IbusDpiDevice::new(width, IBUS_USER, BUS_ID).instantiate(c, "ibus");
        ibus.clock.connect(io.clock);
        ibus.reset_n.connect(reset_n);
        fabric::connect_master_to_slave(core.ibus, ibus.bus, false);

        let dbus_dev = BusDpiDevice::new(width, DBUS_USER, BUS_ID).instantiate(c, "dbus");
        dbus_dev.clock.connect(io.clock);
        dbus_dev.reset_n.connect(reset_n);

        let debugger = Debugger(width).instantiate(c, "debugger");
        debugger.clock.connect(io.clock);
        debugger.reset_n.connect(reset_n);
        debugger.trace.connect(core.commit_msg);
        debugger.trap.connect(core.trap_report);

        let timer = BenchTimer::new(
            width,
            DBUS_USER,
            BUS_ID,
            rtl_platform::BENCH_TIMER_BASE,
            rtl_platform::BENCH_TIMER_SIZE,
        )
        .instantiate(c, "timer");
        timer.clock.connect(io.clock);
        timer.reset_n.connect(reset_n);

        let clint = Clint::new(
            width,
            DBUS_USER,
            BUS_ID,
            rtl_platform::CLINT_BASE,
            self.clock_hz,
            rtl_platform::TIME_HZ,
        )
        .instantiate(c, "clint");
        clint.clock.connect(io.clock);
        clint.reset_n.connect(reset_n);
        clint.time_reset_n.connect(c.uint(1, 1));

        let irq = clint
            .boundary
            .field("timer_interrupt")
            .mux(c.uint(u64::from(1u8 << MTIP_BIT), 32), c.uint(0, 32));
        core.irq.connect(irq);
        debugger.irq.connect(irq);

        let core_bus = LiteBus::bind(core.dbus);
        let dev_bus = LiteBus::bind(dbus_dev.bus);
        let timer_bus = LiteBus::bind(timer.bus);
        let clint_bus = LiteBus::bind(clint.bus);

        let addr = core_bus.addr();
        let timer_local = (addr - c.uint(rtl_platform::BENCH_TIMER_BASE, width)).bits(width - 1, 0);
        let timer_select = timer_local.lt_uint(rtl_platform::BENCH_TIMER_SIZE);
        let clint_local = (addr - c.uint(rtl_platform::CLINT_BASE, width)).bits(width - 1, 0);
        let clint_select = clint_local.lt_uint(rtl_platform::CLINT_SIZE);

        let domain = c.domain(io.clock, io.reset);
        let pending = domain.reg_init("pending", c.uint(0, 2));

        timer_bus
            .req
            .valid
            .connect(core_bus.req.valid & timer_select);
        clint_bus
            .req
            .valid
            .connect(core_bus.req.valid & clint_select);
        dev_bus
            .req
            .valid
            .connect(core_bus.req.valid & !timer_select & !clint_select);
        for req in [timer_bus.req, clint_bus.req, dev_bus.req] {
            fabric::copy_request_bits(req.bits, core_bus.req.bits, true);
        }

        let req_ready = mux_case(
            dev_bus.req.ready,
            &[
                (timer_select, timer_bus.req.ready),
                (clint_select, clint_bus.req.ready),
            ],
        );
        core_bus.req.ready.connect(req_ready);
        let req_fire = core_bus.req.valid & req_ready;

        timer_bus.resp.ready.connect(core_bus.resp.ready);
        clint_bus.resp.ready.connect(core_bus.resp.ready);
        dev_bus.resp.ready.connect(core_bus.resp.ready);

        let pending_timer = pending.eq_uint(1);
        let pending_clint = pending.eq_uint(2);
        let resp_valid = mux_case(
            dev_bus.resp.valid,
            &[
                (pending_timer, timer_bus.resp.valid),
                (pending_clint, clint_bus.resp.valid),
            ],
        );
        core_bus.resp.valid.connect(resp_valid);
        for field in ["data", "user", "id"] {
            let value = mux_case(
                dev_bus.resp.bits.field(field),
                &[
                    (pending_timer, timer_bus.resp.bits.field(field)),
                    (pending_clint, clint_bus.resp.bits.field(field)),
                ],
            );
            core_bus.resp.bits.field(field).connect(value);
        }

        when(resp_valid & core_bus.resp.ready, || {
            pending.connect(c.uint(0, 2));
        });
        when(req_fire, || {
            pending.connect(mux_case(
                c.uint(0, 2),
                &[(timer_select, c.uint(1, 2)), (clint_select, c.uint(2, 2))],
            ));
        });
    }
}

#[derive(Clone, Copy)]
struct IbusDpiDevice {
    width: u32,
    user_width: u32,
    id_width: u32,
}

impl IbusDpiDevice {
    fn new(width: u32, user_width: u32, id_width: u32) -> Self {
        Self {
            width,
            user_width,
            id_width,
        }
    }
}

interface! {
    struct IbusDpiDeviceIo(w: u32, user: u32, id: u32) {
        clock: Input(Clock),
        reset_n as "resetN": Input(Bool),
        bus: Input(rtl_common::signals::lite_bus(w, user, id, false)),
    }
}

impl Generator for IbusDpiDevice {
    const NAME: &'static str = "IbusDpiDevice";
    type Io<'a> = IbusDpiDeviceIo<'a>;

    fn parameters(&self) -> (u32, u32, u32) {
        (self.width, self.user_width, self.id_width)
    }

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let width = self.width;
        let domain = c.domain(io.clock, !io.reset_n);
        let resp_valid = domain.reg_init("respValid", c.uint(0, 1));
        let resp_data = domain.reg("respData", UInt(width));
        let resp_user = domain.reg("respUser", UInt(self.user_width));
        let resp_id = domain.reg("respId", UInt(self.id_width));
        let bus = LiteBus::bind(io.bus);
        let advance = !resp_valid | bus.resp.ready;
        let ready = (!resp_valid | advance) & io.reset_n;
        bus.req.ready.connect(ready);
        let fire = bus.req.valid & ready;
        let rdata = dpi_read(c, "NzeaDpiIbusRead", width, fire, bus.addr());
        when(fire, || {
            resp_valid.connect(c.uint(1, 1));
            resp_data.connect(rdata);
            resp_user.connect(bus.req_user());
            resp_id.connect(bus.req_id());
        })
        .otherwise(|| {
            when(resp_valid & advance, || {
                resp_valid.connect(c.uint(0, 1));
            });
        });
        bus.resp.valid.connect(resp_valid);
        bus.resp_data().connect(resp_data);
        bus.resp_user().connect(resp_user);
        bus.resp_id().connect(resp_id);
    }
}

#[derive(Clone, Copy)]
struct BusDpiDevice {
    width: u32,
    user_width: u32,
    id_width: u32,
}

impl BusDpiDevice {
    fn new(width: u32, user_width: u32, id_width: u32) -> Self {
        Self {
            width,
            user_width,
            id_width,
        }
    }
}

interface! {
    struct BusDpiDeviceIo(w: u32, user: u32, id: u32) {
        clock: Input(Clock),
        reset_n as "resetN": Input(Bool),
        bus: Input(rtl_common::signals::lite_bus(w, user, id, true)),
    }
}

impl Generator for BusDpiDevice {
    const NAME: &'static str = "BusDpiDevice";
    type Io<'a> = BusDpiDeviceIo<'a>;

    fn parameters(&self) -> (u32, u32, u32) {
        (self.width, self.user_width, self.id_width)
    }

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let width = self.width;
        let domain = c.domain(io.clock, !io.reset_n);
        let resp_valid = domain.reg_init("respValid", c.uint(0, 1));
        let resp_data = domain.reg("respData", UInt(width));
        let resp_user = domain.reg("respUser", UInt(self.user_width));
        let resp_id = domain.reg("respId", UInt(self.id_width));
        let bus = LiteBus::bind(io.bus);
        let advance = !resp_valid | bus.resp.ready;
        let ready = (!resp_valid | advance) & io.reset_n;
        bus.req.ready.connect(ready);
        let fire = bus.req.valid & ready;
        let is_read = !bus.wen();
        let rdata = dpi_read(c, "NzeaDpiBusRead", width, fire & is_read, bus.addr());
        dpi_write(
            c,
            width,
            io.clock,
            fire & bus.wen(),
            bus.addr(),
            bus.wdata(),
            bus.wstrb().pad(32),
        );
        when(fire, || {
            resp_valid.connect(c.uint(1, 1));
            resp_data.connect(is_read.mux(rdata, c.uint(0, width)));
            resp_user.connect(bus.req_user());
            resp_id.connect(bus.req_id());
        })
        .otherwise(|| {
            when(resp_valid & advance, || {
                resp_valid.connect(c.uint(0, 1));
            });
        });
        bus.resp.valid.connect(resp_valid);
        bus.resp_data().connect(resp_data);
        bus.resp_user().connect(resp_user);
        bus.resp_id().connect(resp_id);
    }
}

#[derive(Clone, Copy)]
struct Debugger(u32);

interface! {
    struct DebuggerIo(w: u32) {
        clock: Input(Clock),
        reset_n: Input(Bool),
        trace: Input(valid(signals::commit(w))),
        irq: Input(UInt(32)),
        trap: Input(valid(signals::trap(w))),
    }
}

impl Generator for Debugger {
    const NAME: &'static str = "Debugger";
    type Io<'a> = DebuggerIo<'a>;

    fn parameters(&self) -> u32 {
        self.0
    }

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let width = self.0;
        let domain = c.domain(io.clock, !io.reset_n);
        let last_irq = domain.reg_init("lastIrq", c.uint(0, 32));
        let irq_changed = io.irq.neq(last_irq);
        when(irq_changed, || {
            last_irq.connect(io.irq);
        });

        dpi_commit_trace(c, width, io.clock, io.trace);
        dpi_irq_lines(c, io.clock, irq_changed, io.irq);
        dpi_trap_state(c, width, io.clock, io.trap);
    }
}

interface! {
    struct DpiReadIo(width: u32) {
        enable: Input(Bool),
        addr: Input(UInt(width)),
        rdata: Output(UInt(width)),
    }
}

fn dpi_read_definition<'a>(c: &'a Circuit, module: &str, width: u32) -> Definition<'a> {
    let ports = DpiReadIo::ports(width);
    c.ext_module(module, module, &ports, &[])
}

fn dpi_read_instance<'a>(
    c: &'a Circuit,
    definition: &Definition<'_>,
    enable: Value<'a>,
    addr: Value<'a>,
) -> Value<'a> {
    let instance = DpiReadIo::instance(&c.instance("dpiRead", definition));
    instance.enable.connect(enable);
    instance.addr.connect(addr);
    instance.rdata
}

fn dpi_read<'a>(
    c: &'a Circuit,
    module: &str,
    width: u32,
    enable: Value<'a>,
    addr: Value<'a>,
) -> Value<'a> {
    let definition = dpi_read_definition(c, module, width);
    dpi_read_instance(c, &definition, enable, addr)
}

interface! {
    struct DpiWriteIo(width: u32) {
        clock: Input(Clock),
        enable: Input(Bool),
        addr: Input(UInt(width)),
        wdata: Input(UInt(width)),
        wstrb: Input(UInt(32)),
    }
}

fn dpi_write_definition<'a>(c: &'a Circuit, width: u32) -> Definition<'a> {
    let ports = DpiWriteIo::ports(width);
    c.ext_module("NzeaDpiBusWrite", "NzeaDpiBusWrite", &ports, &[])
}

fn dpi_write_instance<'a>(
    c: &'a Circuit,
    definition: &Definition<'_>,
    clock: Value<'a>,
    enable: Value<'a>,
    addr: Value<'a>,
    wdata: Value<'a>,
    wstrb: Value<'a>,
) {
    let instance = DpiWriteIo::instance(&c.instance("dpiWrite", definition));
    instance.clock.connect(clock);
    instance.enable.connect(enable);
    instance.addr.connect(addr);
    instance.wdata.connect(wdata);
    instance.wstrb.connect(wstrb);
}

fn dpi_write<'a>(
    c: &'a Circuit,
    width: u32,
    clock: Value<'a>,
    enable: Value<'a>,
    addr: Value<'a>,
    wdata: Value<'a>,
    wstrb: Value<'a>,
) {
    let definition = dpi_write_definition(c, width);
    dpi_write_instance(c, &definition, clock, enable, addr, wdata, wstrb);
}

interface! {
    struct DpiCommitTraceIo(width: u32) {
        clock: Input(Clock),
        enable: Input(Bool),
        next_pc: Input(UInt(width)),
        csr_valid: Input(Bool),
        csr_addr: Input(UInt(32)),
        csr_data: Input(UInt(width)),
        gpr_addr: Input(UInt(32)),
        gpr_data: Input(UInt(width)),
        is_mmio: Input(Bool),
    }
}

fn dpi_commit_trace<'a>(c: &'a Circuit, width: u32, clock: Value<'a>, trace: Value<'a>) {
    let bits = trace.field("bits");
    let ports = DpiCommitTraceIo::ports(width);
    let definition = c.ext_module("NzeaDpiCommitTrace", "NzeaDpiCommitTrace", &ports, &[]);
    let instance = DpiCommitTraceIo::instance(&c.instance("dpiCommitTrace", &definition));
    instance.clock.connect(clock);
    instance.enable.connect(trace.field("valid"));
    instance.next_pc.connect(bits.field("next_pc"));
    instance.csr_valid.connect(bits.field("csr_valid"));
    instance.csr_data.connect(bits.field("csr_data"));
    instance.is_mmio.connect(bits.field("is_mmio"));
    instance.csr_addr.connect(bits.field("csr_addr").pad(32));
    instance.gpr_addr.connect(bits.field("rd_index").pad(32));
    instance.gpr_data.connect(bits.field("rd_value"));
}

interface! {
    struct DpiIrqLinesIo() {
        clock: Input(Clock),
        enable: Input(Bool),
        bits: Input(UInt(32)),
    }
}

fn dpi_irq_lines<'a>(c: &'a Circuit, clock: Value<'a>, enable: Value<'a>, bits: Value<'a>) {
    let ports = DpiIrqLinesIo::ports();
    let definition = c.ext_module("NzeaDpiIrqLines", "NzeaDpiIrqLines", &ports, &[]);
    let instance = DpiIrqLinesIo::instance(&c.instance("dpiIrqLines", &definition));
    instance.clock.connect(clock);
    instance.enable.connect(enable);
    instance.bits.connect(bits);
}

interface! {
    struct DpiTrapStateIo(width: u32) {
        clock: Input(Clock),
        enable: Input(Bool),
        mepc: Input(UInt(width)),
        mcause: Input(UInt(width)),
        mstatus: Input(UInt(width)),
        is_mret: Input(Bool),
    }
}

fn dpi_trap_state<'a>(c: &'a Circuit, width: u32, clock: Value<'a>, trap: Value<'a>) {
    let ports = DpiTrapStateIo::ports(width);
    let definition = c.ext_module("NzeaDpiTrapState", "NzeaDpiTrapState", &ports, &[]);
    let instance = DpiTrapStateIo::instance(&c.instance("dpiTrapState", &definition));
    instance.clock.connect(clock);
    instance.enable.connect(trap.field("valid"));
    let bits = trap.field("bits");
    instance.mepc.connect(bits.field("mepc"));
    instance.mcause.connect(bits.field("mcause"));
    instance.mstatus.connect(bits.field("mstatus"));
    instance.is_mret.connect(bits.field("is_mret"));
}

/// `(filename, source)` pairs for the external DPI wrappers that [`SimCore`] references.
/// Compile these wrappers alongside the generated RTL.
pub fn dpi_sources(width: u32) -> Vec<(&'static str, String)> {
    let (msb, word) = match width {
        32 => ("31", "int"),
        64 => ("63", "longint"),
        _ => panic!("DPI sources are available for 32-bit and 64-bit cores, got {width}"),
    };
    let templates: [(&'static str, &'static str); 6] = [
        (
            "NzeaDpiIbusRead.sv",
            include_str!("../dpi/NzeaDpiIbusRead.sv"),
        ),
        (
            "NzeaDpiBusRead.sv",
            include_str!("../dpi/NzeaDpiBusRead.sv"),
        ),
        (
            "NzeaDpiBusWrite.sv",
            include_str!("../dpi/NzeaDpiBusWrite.sv"),
        ),
        (
            "NzeaDpiCommitTrace.sv",
            include_str!("../dpi/NzeaDpiCommitTrace.sv"),
        ),
        (
            "NzeaDpiIrqLines.sv",
            include_str!("../dpi/NzeaDpiIrqLines.sv"),
        ),
        (
            "NzeaDpiTrapState.sv",
            include_str!("../dpi/NzeaDpiTrapState.sv"),
        ),
    ];
    templates
        .into_iter()
        .map(|(name, template)| (name, template.replace("@MSB@", msb).replace("@WORD@", word)))
        .collect()
}

/// `(filename, source)` pairs for the DPI wrappers that [`SimTile`] references.
/// The tile uses the same imported ABI functions as [`SimCore`].
pub fn tile_dpi_sources(width: u32) -> Vec<(&'static str, String)> {
    let mut sources = dpi_sources(width);
    if width == 32 {
        sources.push((
            "NzeaDpiI2cRead.sv",
            include_str!("../dpi/NzeaDpiI2cRead.sv")
                .replace("@MSB@", "31")
                .replace("@WORD@", "int"),
        ));
    }
    sources
}
