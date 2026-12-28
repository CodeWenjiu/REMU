use nzea::{
    Circuit, Decoupled, Definition, Generator, Port,
    Type::{Bool, Clock, UInt},
    interface,
};
use rtl_common::arith::ceil_log2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalRamParameter {
    pub width: u32,
    pub user_width: u32,
    pub id_width: u32,
    pub bytes: u32,
}

impl LocalRamParameter {
    pub fn new(width: u32, user_width: u32, id_width: u32, bytes: u32) -> Self {
        let parameter = Self {
            width,
            user_width,
            id_width,
            bytes,
        };
        parameter.validate();
        parameter
    }

    #[track_caller]
    pub fn validate(&self) {
        assert!(
            self.width == 32 || self.width == 64,
            "width must be 32 or 64, got {}",
            self.width
        );
        assert!(self.user_width >= 1, "user_width must be >= 1");
        assert!(self.id_width >= 1, "id_width must be >= 1");
        assert!(
            self.bytes >= self.width / 4 && self.bytes.is_power_of_two(),
            "bytes must be a power of two and at least {}, got {}",
            self.width / 4,
            self.bytes
        );
    }
}

interface! {
    pub struct LocalRamIo(p: LocalRamParameter) {
        clock: Input(Clock),
        reset_n as "resetN": Input(Bool),
        bus: Input(rtl_common::signals::lite_bus(p.width, p.user_width, p.id_width, true)),
    }
}

pub struct LocalRam(pub LocalRamParameter);

impl LocalRam {
    pub fn new(width: u32, user_width: u32, id_width: u32, bytes: u32) -> Self {
        Self(LocalRamParameter::new(width, user_width, id_width, bytes))
    }

    pub fn module_name(&self) -> String {
        format!("LocalRam_{}_{}", self.0.width, self.0.bytes)
    }
}

impl Generator for LocalRam {
    const NAME: &'static str = "LocalRam";

    fn ports(&self) -> Vec<Port<'static>> {
        self.0.validate();
        LocalRamIo::ports(self.0)
    }

    fn elaborate(&self) -> Circuit {
        let circuit = Circuit::with_ports(&self.module_name(), &self.ports());
        self.architecture(&circuit);
        circuit
    }

    fn define<'a>(&self, parent: &'a Circuit) -> Definition<'a> {
        let name = self.module_name();
        parent.define(&name, &self.ports(), |c| self.architecture(c))
    }

    fn architecture(&self, c: &Circuit) {
        let p = self.0;
        p.validate();
        let io = LocalRamIo::bind(c);
        let domain = c.domain(io.clock, !io.reset_n);
        let width = p.width;
        let word_bytes = width / 8;
        let depth = p.bytes / word_bytes;
        let offset_bits = ceil_log2(word_bytes);
        let addr_bits = ceil_log2(p.bytes);
        let word_addr_bits = addr_bits - offset_bits;

        let ram = domain.sync_read_mem("ram", depth, UInt(8).vector(word_bytes));
        let req = Decoupled::bind(io.bus.field("req"));
        let resp = Decoupled::bind(io.bus.field("resp"));
        let valid = domain.reg_init("valid", c.uint(0, 1));
        let write = domain.reg("write", Bool);
        let user = domain.reg("user", UInt(p.user_width));
        let id = domain.reg("id", UInt(p.id_width));
        let held_address = domain.reg("heldAddress", UInt(word_addr_bits));

        let address = req.bits.field("addr").bits(addr_bits - 1, offset_bits);
        let ready = io.reset_n & (!valid | resp.ready);
        let fire = req.valid & ready;
        let ram_addr = fire.mux(address, held_address);
        let read_data = ram.reader.read(ram_addr, c.uint(1, 1));

        let data = c.wire("ramData", UInt(8).vector(word_bytes));
        let mask = c.wire("ramMask", Bool.vector(word_bytes));
        let wdata = req.bits.field("wdata");
        let wstrb = req.bits.field("wstrb");
        for lane in 0..word_bytes {
            let lo = lane * 8;
            data.index(lane).connect(wdata.bits(lo + 7, lo));
            mask.index(lane).connect(wstrb.bit(lane));
        }
        ram.writer
            .write_masked(ram_addr, data, fire & req.bits.field("wen"), mask);

        c.when(ready, || valid.connect(req.valid));
        c.when(fire, || {
            held_address.connect(address);
            write.connect(req.bits.field("wen"));
            user.connect(req.bits.field("user"));
            id.connect(req.bits.field("id"));
        });

        let read_word = (0..word_bytes)
            .rev()
            .map(|lane| read_data.index(lane))
            .reduce(|hi, lo| hi.cat(lo))
            .expect("at least one byte lane");

        req.ready.connect(ready);
        resp.valid.connect(valid);
        resp.bits
            .field("data")
            .connect(write.mux(c.uint(0, width), read_word));
        resp.bits.field("user").connect(user);
        resp.bits.field("id").connect(id);
    }
}
