use nzea::{
    Circuit, Decoupled, Definition, Generator, Port,
    Type::{Bool, Clock, UInt},
    interface, mux_tree,
};
use rtl_common::arith::{ceil_log2, const_uint, sub_wrap};

const BANK_WORDS: usize = 16;
const INDEX_WIDTH: u32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeripheralBusParameter {
    pub width: u32,
    pub user_width: u32,
    pub id_width: u32,
    pub clock_hz: u32,
    pub device_hz: u32,
    pub device_cycles: u32,
}

impl PeripheralBusParameter {
    pub fn new(
        width: u32,
        user_width: u32,
        id_width: u32,
        clock_hz: u32,
        device_hz: u32,
        device_cycles: u32,
    ) -> Self {
        let parameter = Self {
            width,
            user_width,
            id_width,
            clock_hz,
            device_hz,
            device_cycles,
        };
        parameter.validate();
        parameter
    }

    #[track_caller]
    pub fn validate(&self) {
        assert!(
            self.width >= 8 && self.width.is_multiple_of(8),
            "width must be a whole number of bytes and at least 8, got {}",
            self.width
        );
        assert!(self.user_width >= 1, "user_width must be >= 1");
        assert!(self.id_width >= 1, "id_width must be >= 1");
        assert!(self.clock_hz >= 1, "clock_hz must be >= 1");
        assert!(self.device_hz >= 1, "device_hz must be >= 1");
        assert!(
            self.clock_hz.is_multiple_of(self.device_hz),
            "device_hz {} must divide clock_hz {}",
            self.device_hz,
            self.clock_hz
        );
        assert!(self.device_cycles >= 1, "device_cycles must be >= 1");
    }

    pub fn step_cycles(&self) -> u32 {
        self.clock_hz / self.device_hz
    }

    pub fn access_cycles(&self) -> u32 {
        self.step_cycles()
            .checked_mul(self.device_cycles)
            .expect("peripheral access cycles overflow")
    }
}

interface! {
    pub struct PeripheralBusIo(p: PeripheralBusParameter) {
        clock: Input(Clock),
        reset_n as "resetN": Input(Bool),
        bus: Input(rtl_common::signals::lite_bus(p.width, p.user_width, p.id_width, true)),
    }
}

pub struct PeripheralBus(pub PeripheralBusParameter);

impl PeripheralBus {
    pub fn new(
        width: u32,
        user_width: u32,
        id_width: u32,
        clock_hz: u32,
        device_hz: u32,
        device_cycles: u32,
    ) -> Self {
        Self(PeripheralBusParameter::new(
            width,
            user_width,
            id_width,
            clock_hz,
            device_hz,
            device_cycles,
        ))
    }

    pub fn module_name(&self) -> String {
        format!(
            "PeripheralBus_d{}x{}",
            self.0.device_hz, self.0.device_cycles
        )
    }
}

impl Generator for PeripheralBus {
    const NAME: &'static str = "PeripheralBus";

    fn ports(&self) -> Vec<Port<'static>> {
        self.0.validate();
        PeripheralBusIo::ports(self.0)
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
        let io = PeripheralBusIo::bind(c);
        let domain = c.domain(io.clock, !io.reset_n);
        let width = p.width;
        let lanes = width / 8;
        let word_offset_bits = ceil_log2(lanes);
        let access_cycles = p.access_cycles();
        let count_width = ceil_log2(
            access_cycles
                .checked_add(1)
                .expect("peripheral access cycles overflow"),
        );

        let zero = c.uint(0, width);
        let bank: [_; BANK_WORDS] =
            std::array::from_fn(|index| domain.reg_init(&format!("bank{index}"), zero));
        let busy = domain.reg_init("busy", c.uint(0, 1));
        let zero_count = c.uint(0, count_width);
        let remain = domain.reg_init("remain", zero_count);
        let resp_data = domain.reg("respData", UInt(width));
        let resp_user = domain.reg("respUser", UInt(p.user_width));
        let resp_id = domain.reg("respId", UInt(p.id_width));

        let req = Decoupled::bind(io.bus.field("req"));
        let resp = Decoupled::bind(io.bus.field("resp"));
        let ready = !busy;
        req.ready.connect(ready);
        let fire = req.valid & ready;

        let word_addr = req
            .bits
            .field("addr")
            .bits(INDEX_WIDTH + word_offset_bits - 1, word_offset_bits);
        let wdata = req.bits.field("wdata");
        let wstrobes = req.bits.field("wstrb");
        let held = mux_tree(word_addr, &bank);

        let mut lanes_written = Vec::with_capacity(lanes as usize);
        for lane in 0..lanes {
            let hi = (lane + 1) * 8 - 1;
            let lo = lane * 8;
            let strobed = wstrobes.bit(lane).eq(c.uint(1, 1));
            lanes_written.push(strobed.mux(wdata.bits(hi, lo), held.bits(hi, lo)));
        }
        let merged = lanes_written
            .into_iter()
            .rev()
            .reduce(|hi, lo| hi.cat(lo))
            .expect("at least one byte lane");

        let remain_init = const_uint(c, u64::from(access_cycles - 1), count_width);
        let one_count = c.uint(1, count_width);
        c.when(fire, || {
            busy.connect(c.uint(1, 1));
            remain.connect(remain_init);
            resp_data.connect(held);
            resp_user.connect(req.bits.field("user"));
            resp_id.connect(req.bits.field("id"));
            c.when(req.bits.field("wen"), || {
                for (index, reg) in bank.iter().enumerate() {
                    c.when(word_addr.eq(c.uint(index as u64, INDEX_WIDTH)), || {
                        (*reg).connect(merged);
                    });
                }
            });
        })
        .otherwise(|| {
            c.when(busy, || {
                c.when(remain.eq(zero_count), || {
                    c.when(resp.ready, || {
                        busy.connect(c.uint(0, 1));
                    });
                })
                .otherwise(|| {
                    remain.connect(sub_wrap(remain, one_count, count_width));
                });
            });
        });

        resp.valid.connect(busy & remain.eq(zero_count));
        resp.bits.field("data").connect(resp_data);
        resp.bits.field("user").connect(resp_user);
        resp.bits.field("id").connect(resp_id);
    }
}
