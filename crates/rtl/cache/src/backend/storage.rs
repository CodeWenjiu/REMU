use nzea::{Domain, Type::UInt, Value, mux_tree, when};

use super::CacheBackendInputs;
use crate::config::{CacheConfig, CacheParameter};
use crate::lookup::addr_view;
use crate::replace::WaySelect;

fn delay_write<'a>(domain: Domain<'a>, name: &str, write: WaySelect<'a>) -> WaySelect<'a> {
    let valid = domain.reg_init(&format!("{name}En"), write.valid.zero());
    let set = domain.reg(&format!("{name}Set"), write.set.ty());
    let way = domain.reg(&format!("{name}Way"), write.way.ty());
    valid.connect(write.valid);
    set.connect(write.set);
    way.connect(write.way);
    WaySelect { valid, set, way }
}

struct WayBitArray<'a> {
    bits: Value<'a>,
    domain: Domain<'a>,
    sets: u32,
    ways: u32,
}

impl<'a> WayBitArray<'a> {
    fn new(domain: Domain<'a>, cfg: &CacheConfig, name: &str) -> Self {
        Self {
            bits: domain.reg(name, UInt(cfg.ways).vector(cfg.sets)),
            domain,
            sets: cfg.sets,
            ways: cfg.ways,
        }
    }

    fn read(&self, set: Value<'a>) -> Vec<Value<'a>> {
        let row = self.bits.at(set);
        (0..self.ways).map(|way| row.bit(way)).collect()
    }

    fn write(&self, name: &str, select: WaySelect<'a>, value: Value<'a>, masks: &[Value<'a>]) {
        let c = self.domain.circuit();
        let cmd = delay_write(self.domain, name, select);
        let data = self.domain.reg_init(&format!("{name}Val"), value.zero());
        data.connect(value);
        let mask = mux_tree(cmd.way, masks);
        when(cmd.valid, || {
            for s in 0..self.sets {
                when(cmd.set.eq_uint(s as u64), || {
                    let bits = self.bits.index(s);
                    bits.connect(data.mux(bits | mask, bits & !mask));
                });
            }
        });
        let zero = c.uint(0, self.ways);
        when(self.domain.reset(), || {
            for s in 0..self.sets {
                self.bits.index(s).connect(zero);
            }
        });
    }
}

pub(super) struct CacheStorage<'a> {
    pub rows: Vec<Value<'a>>,
    pub valid: Vec<Value<'a>>,
    pub dirty: Vec<Value<'a>>,
}

impl<'a> CacheStorage<'a> {
    pub(super) fn new(
        domain: Domain<'a>,
        parameter: &CacheParameter,
        inp: &CacheBackendInputs<'a>,
        install: WaySelect<'a>,
        installed_row: Value<'a>,
    ) -> Self {
        let c = domain.circuit();
        let cfg = &parameter.config;
        let read_set = addr_view(parameter, inp.rd_addr).set;
        let write = WaySelect {
            valid: install.valid | inp.wr_valid,
            set: install.valid.mux(install.set, inp.wr_set),
            way: install.valid.mux(install.way, inp.wr_way),
        };
        let data = install.valid.mux(installed_row, inp.wr_data);
        let cmd = delay_write(domain, "wrCmd", write);
        let row = domain.reg_enable("wrRow", data, write.valid);
        let row_width = cfg.row_width(parameter.addr_width);
        let mut rows = Vec::with_capacity(cfg.ways as usize);
        for w in 0..cfg.ways {
            let ram = domain.mem(&format!("rows{w}"), cfg.sets, UInt(row_width));
            let enabled = cmd.valid & cmd.way.eq_uint(w as u64);
            ram.writer.write(cmd.set, row, enabled);
            rows.push(ram.reader.read(read_set, inp.rd_en));
        }

        let one = c.uint(1, cfg.ways);
        let masks: Vec<_> = (0..cfg.ways)
            .map(|w| one.shl_fixed(c.uint(w as u64, cfg.way_bits())))
            .collect();
        let valids = WayBitArray::new(domain, cfg, "valids");
        let valid = valids.read(read_set);
        valids.write("vdWr", install, install.valid.one(), &masks);

        let dirt = WayBitArray::new(domain, cfg, "dirt");
        let dirty = dirt.read(read_set);
        let dirty_write = WaySelect {
            valid: install.valid | (inp.wr_valid & inp.wr_dirty),
            ..write
        };
        dirt.write("dtWr", dirty_write, !install.valid, &masks);
        Self { rows, valid, dirty }
    }
}
