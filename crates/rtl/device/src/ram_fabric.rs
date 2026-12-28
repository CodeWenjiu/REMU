use nzea::{
    Circuit, Definition, Generator, Port,
    Type::{Bool, Clock, UInt},
    bundle, interface,
};
use rtl_common::fabric::cdc::{LiteBusCdc, LiteBusCdcIo, LiteBusCdcParameter};
use rtl_common::fabric::{LiteBus, connect_decoupled};

const SYNC_STAGES: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RamFabricSlave {
    pub width: u32,
    pub bytes: u32,
    pub user_width: u32,
    pub id_width: u32,
}

impl RamFabricSlave {
    pub fn new(width: u32, bytes: u32, user_width: u32, id_width: u32) -> Self {
        let ram = Self {
            width,
            bytes,
            user_width,
            id_width,
        };
        ram.validate();
        ram
    }

    #[track_caller]
    pub fn validate(&self) {
        assert!(
            self.width >= 8 && self.width <= 64 && self.width.is_multiple_of(8),
            "width must be a whole number of bytes in 8..=64, got {}",
            self.width
        );
        let word_bytes = self.width / 8;
        assert!(
            word_bytes.is_power_of_two(),
            "width must be a power-of-two number of bytes, got {}",
            self.width
        );
        assert!(self.user_width >= 1, "user_width must be >= 1");
        assert!(self.id_width >= 1, "id_width must be >= 1");
        assert!(self.bytes > 0, "bytes must be positive");
        assert!(
            self.bytes.is_multiple_of(word_bytes),
            "bytes must be a whole number of words, got {}",
            self.bytes
        );
        let depth = self.bytes / word_bytes;
        assert!(
            depth >= 2 && depth.is_power_of_two(),
            "bytes must hold a power-of-two number of words (at least 2), got {depth}"
        );
        let addr_bits = word_bytes.ilog2() + depth.ilog2();
        assert!(
            addr_bits <= self.width,
            "memory window needs {addr_bits} address bits, bus has {}",
            self.width
        );
    }

    pub fn module_name(&self) -> String {
        "RamFabricSlave".to_string()
    }

    fn word_bytes(&self) -> u32 {
        self.width / 8
    }

    fn depth(&self) -> u32 {
        self.bytes / self.word_bytes()
    }
}

bundle! {
    pub struct RamPins() {
        clock: Clock,
    }
}

interface! {
    pub struct RamFabricSlaveIo(p: RamFabricSlave) {
        clock: Input(Clock),
        reset_n as "resetN": Input(Bool),
        bus: Input(rtl_common::signals::lite_bus(p.width, p.user_width, p.id_width, true)),
        boundary: Input(RamPins::ty()),
    }
}

#[derive(Clone, Copy)]
struct SyncRamStorage {
    width: u32,
    depth: u32,
    addr_width: u32,
    mask_width: u32,
}

interface! {
    struct SyncRamStorageIo(p: SyncRamStorage) {
        clock: Input(Clock),
        addr: Input(UInt(p.addr_width)),
        w_en: Input(Bool),
        w_data: Input(UInt(p.width)),
        w_mask: Input(UInt(p.mask_width)),
        r_data: Output(UInt(p.width)),
    }
}

impl SyncRamStorage {
    fn module_name(&self) -> String {
        format!(
            "SyncRam_dataWidth{}_depth{}_ports1rw_readUnderWriteReadFirst",
            self.width, self.depth
        )
    }
}

impl Generator for SyncRamStorage {
    const NAME: &'static str = "SyncRamStorage";

    fn ports(&self) -> Vec<Port<'static>> {
        assert!(self.width >= 8 && self.width.is_multiple_of(8));
        assert!(self.depth >= 2 && self.depth.is_power_of_two());
        SyncRamStorageIo::ports(*self)
    }

    fn architecture(&self, c: &Circuit) {
        let p = *self;
        let io = SyncRamStorageIo::bind(c);
        let domain = c.domain(io.clock, c.uint(0, 1));
        let word_bytes = p.width / 8;

        let ram = domain.sync_read_mem("mem", p.depth, UInt(8).vector(word_bytes));
        let data = c.wire("ramData", UInt(8).vector(word_bytes));
        let mask = c.wire("ramMask", Bool.vector(word_bytes));
        for lane in 0..word_bytes {
            let lo = lane * 8;
            data.index(lane).connect(io.w_data.bits(lo + 7, lo));
            mask.index(lane).connect(io.w_mask.bit(lane));
        }
        ram.writer.write_masked(io.addr, data, io.w_en, mask);
        let read_data = ram.reader.read(io.addr, c.uint(1, 1));

        let read_word = (0..word_bytes)
            .rev()
            .map(|lane| read_data.index(lane))
            .reduce(|hi, lo| hi.cat(lo))
            .expect("at least one byte lane");
        io.r_data.connect(read_word);
    }

    fn elaborate(&self) -> Circuit {
        let name = self.module_name();
        let circuit = Circuit::with_ports(&name, &self.ports());
        self.architecture(&circuit);
        circuit
    }

    fn define<'a>(&self, parent: &'a Circuit) -> Definition<'a> {
        let name = self.module_name();
        parent.define(&name, &self.ports(), |c| self.architecture(c))
    }
}

impl Generator for RamFabricSlave {
    const NAME: &'static str = "RamFabricSlave";

    fn ports(&self) -> Vec<Port<'static>> {
        self.validate();
        RamFabricSlaveIo::ports(*self)
    }

    fn architecture(&self, c: &Circuit) {
        let p = *self;
        p.validate();
        let io = RamFabricSlaveIo::bind(c);
        let boundary = io.boundary.field("clock");

        let cdc = c.instance(
            "cdc",
            &LiteBusCdc(LiteBusCdcParameter::new(
                p.width,
                p.width,
                p.user_width,
                p.id_width,
                SYNC_STAGES,
            ))
            .define(c),
        );
        let cdc_io = LiteBusCdcIo::instance(&cdc);
        cdc_io.near_clock.connect(io.clock);
        cdc_io.near_reset_n.connect(io.reset_n);
        cdc_io.far_clock.connect(boundary);
        cdc_io.far_reset_n.connect(io.reset_n);
        let bus = LiteBus::bind(io.bus);
        let near = LiteBus::bind(cdc_io.near);
        connect_decoupled(near.req, bus.req);
        // The RAM port presents the response one tile clock after capturing the CDC acknowledgement.
        let present = c
            .domain(io.clock, !io.reset_n)
            .reg_init("present", c.uint(0, 1));
        present.connect(near.resp.valid & !bus.resp.fire());
        bus.resp.valid.connect(present);
        bus.resp.bits.connect(near.resp.bits);
        near.resp.ready.connect(present & bus.resp.ready);

        let far_domain = c.domain(boundary, !io.reset_n);
        let far = LiteBus::bind(cdc_io.far);
        let req = far.req;
        let resp = far.resp;
        let width = p.width;
        let word_bytes = p.word_bytes();
        let depth = p.depth();
        let offset_bits = word_bytes.ilog2();
        let word_addr_bits = depth.ilog2();
        let addr_bits = word_addr_bits + offset_bits;

        let valid = far_domain.reg_init("valid", c.uint(0, 1));
        let write = far_domain.reg("write", Bool);
        let user = far_domain.reg("user", UInt(p.user_width));
        let id = far_domain.reg("id", UInt(p.id_width));
        let held_address = far_domain.reg("heldAddress", UInt(word_addr_bits));

        let address = req.bits.field("addr").bits(addr_bits - 1, offset_bits);
        let ready = io.reset_n & (!valid | resp.ready);
        let fire = req.valid & ready;
        let ram_addr = fire.mux(address, held_address);

        let memory = c.instance(
            "mem",
            &SyncRamStorage {
                width,
                depth,
                addr_width: word_addr_bits,
                mask_width: word_bytes,
            }
            .define(c),
        );
        let memory_io = SyncRamStorageIo::instance(&memory);
        memory_io.clock.connect(boundary);
        memory_io.addr.connect(ram_addr);
        memory_io.w_en.connect(fire & req.bits.field("wen"));
        memory_io.w_data.connect(req.bits.field("wdata"));
        memory_io.w_mask.connect(req.bits.field("wstrb"));

        req.ready.connect(ready);
        c.when(ready, || valid.connect(req.valid));
        c.when(fire, || {
            held_address.connect(address);
            write.connect(req.bits.field("wen"));
            user.connect(req.bits.field("user"));
            id.connect(req.bits.field("id"));
        });

        resp.valid.connect(valid);
        resp.bits
            .field("data")
            .connect(write.mux(c.uint(0, width), memory_io.r_data));
        resp.bits.field("user").connect(user);
        resp.bits.field("id").connect(id);
    }
}
