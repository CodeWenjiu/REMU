use bus::{BusDpiDevice, IbusDpiDevice};
use nzea::{
    Circuit, Definition, Generator,
    Type::{Bool, Clock, UInt},
    Value, interface, link, when,
};
use rtl_core::{Core, CoreConfig, signals};
use rtl_device::{BenchTimer, Clint};

remu_macro::mod_prv!(bus, delay, subject, tile);
pub use delay::{LiteBusDelay, LiteBusDelayIo};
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
        #[clock]
        clock: Input(Clock),
        #[reset(active_high)]
        reset: Input(Bool),
        #[when(cfg.isa.has_f)]
        fp_trace: Output(Valid(signals::FpTrace(cfg))),
    }
}

impl Generator for SimCore {
    const NAME: &'static str = "NzeaCore";
    type Io<'a> = SimCoreIo<'a>;

    fn parameters(&self) -> CoreConfig {
        self.core
    }

    fn validate_parameters(&self) {
        self.core
            .validate()
            .expect("invalid simulated core configuration");
    }

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let width = self.core.width();
        let core = Core(self.core, &rtl_platform::mmio_ranges(true)).instantiate(c);
        let ibus = IbusDpiDevice::new(width, IBUS_USER, BUS_ID).instantiate_named(c, "ibus");
        let dbus_dev = BusDpiDevice::new(width, DBUS_USER, BUS_ID).instantiate_named(c, "dbus");
        let debugger = Debugger(width).instantiate(c);
        link! {
            io.fp_trace := core.fp_trace;
            ibus.bus := core.ibus;
            debugger.trace := core.commit_msg;
            debugger.trap := core.trap_report;
        }

        let timer = BenchTimer::new(
            width,
            DBUS_USER,
            BUS_ID,
            rtl_platform::BENCH_TIMER_BASE,
            rtl_platform::BENCH_TIMER_SIZE,
        )
        .instantiate_named(c, "timer");

        let clint = Clint::new(
            width,
            DBUS_USER,
            BUS_ID,
            rtl_platform::CLINT_BASE,
            self.clock_hz,
            rtl_platform::TIME_HZ,
        )
        .instantiate(c);
        clint.time_reset_n.connect(c.uint(1, 1));

        let irq = clint
            .boundary
            .timer_interrupt
            .mux(c.uint(u64::from(1u8 << MTIP_BIT), 32), c.uint(0, 32));
        core.irq.connect(irq);
        debugger.irq.connect(irq);

        bus::route_data(core.dbus, dbus_dev.bus, timer.bus, clint.bus);
    }
}

#[derive(Clone, Copy)]
struct Debugger(u32);

interface! {
    struct DebuggerIo(w: u32) {
        #[clock]
        clock: Input(Clock),
        #[reset(active_low)]
        reset_n: Input(Bool),
        trace: Input(Valid(signals::Commit(w))),
        irq: Input(UInt(32)),
        trap: Input(Valid(signals::Trap(w))),
    }
}

impl Generator for Debugger {
    const NAME: &'static str = "Debugger";
    type Io<'a> = DebuggerIo<'a>;

    fn parameters(&self) -> u32 {
        self.0
    }

    #[nzea::named]
    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let width = self.0;
        let last_irq = c.reg_init(c.uint(0, 32));
        let irq_changed = io.irq.neq(last_irq);
        when!(irq_changed => last_irq.connect(io.irq));

        dpi_commit_trace(c, width, io.clock, io.trace.valid, *io.trace.bits);
        dpi_irq_lines(c, io.clock, irq_changed, io.irq);
        dpi_trap_state(c, width, io.clock, io.trap.valid, *io.trap.bits);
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

fn dpi_commit_trace<'a>(
    c: &'a Circuit,
    width: u32,
    clock: Value<'a>,
    enable: Value<'a>,
    bits: signals::Commit<'a>,
) {
    let ports = DpiCommitTraceIo::ports(width);
    let definition = c.ext_module("NzeaDpiCommitTrace", "NzeaDpiCommitTrace", &ports, &[]);
    let instance = DpiCommitTraceIo::instance(&c.instance("dpiCommitTrace", &definition));
    instance.clock.connect(clock);
    instance.enable.connect(enable);
    instance.next_pc.connect(bits.next_pc);
    instance.csr_valid.connect(bits.csr_valid);
    instance.csr_data.connect(bits.csr_data);
    instance.is_mmio.connect(bits.is_mmio);
    instance.csr_addr.connect(bits.csr_addr.pad(32));
    instance.gpr_addr.connect(bits.rd_index.pad(32));
    instance.gpr_data.connect(bits.rd_value);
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

fn dpi_trap_state<'a>(
    c: &'a Circuit,
    width: u32,
    clock: Value<'a>,
    enable: Value<'a>,
    bits: signals::Trap<'a>,
) {
    let ports = DpiTrapStateIo::ports(width);
    let definition = c.ext_module("NzeaDpiTrapState", "NzeaDpiTrapState", &ports, &[]);
    let instance = DpiTrapStateIo::instance(&c.instance("dpiTrapState", &definition));
    instance.clock.connect(clock);
    instance.enable.connect(enable);
    instance.mepc.connect(bits.mepc);
    instance.mcause.connect(bits.mcause);
    instance.mstatus.connect(bits.mstatus);
    instance.is_mret.connect(bits.is_mret);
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
