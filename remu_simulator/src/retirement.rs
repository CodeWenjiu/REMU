use remu_isa::isa::reg::IntoAllUsize;
use remu_types::{DifftestGroup, DifftestMismatchItem, DifftestRegGroup};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FpTrace {
    pub write: Option<(u8, u32)>,
    pub dirty: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Retirement {
    pub retired: bool,
    pub pc: u32,
    pub inst: u32,
    pub gpr: Option<(u8, u64)>,
    pub fp: Option<FpTrace>,
    pub trap: Option<u32>,
}

impl Retirement {
    pub fn diff(&self, dut: &Self, out: &mut Vec<DifftestMismatchItem>) {
        let mut check = |name: &str, a: u32, b: u32| {
            if a != b {
                out.push(DifftestMismatchItem {
                    group: DifftestGroup::Reg(DifftestRegGroup::Fpr),
                    name: name.into(),
                    ref_val: a.into_all(),
                    dut_val: b.into_all(),
                });
            }
        };
        let (a, b) = (self, dut);
        check("commit.valid", a.retired as u32, b.retired as u32);
        check("commit.pc", a.pc, b.pc);
        check("commit.inst", a.inst, b.inst);
        check(
            "commit.rd",
            a.gpr.map_or(0, |v| v.0.into()),
            b.gpr.map_or(0, |v| v.0.into()),
        );
        if let (Some((_, x)), Some((_, y))) = (a.gpr, b.gpr) {
            check("commit.data", x as u32, y as u32);
        }
        check(
            "trap.valid",
            a.trap.is_some() as u32,
            b.trap.is_some() as u32,
        );
        if let (Some(x), Some(y)) = (a.trap, b.trap) {
            check("trap.cause", x, y);
        }
        match (a.fp, b.fp) {
            (_, Some(_)) if !b.retired => check("fp.unexpected", 0, 1),
            (Some(x), Some(y)) => {
                check(
                    "fp.write",
                    x.write.is_some() as u32,
                    y.write.is_some() as u32,
                );
                if let (Some((rd, data)), Some((actual, value))) = (x.write, y.write) {
                    check("fp.rd", rd.into(), actual.into());
                    check("fp.data", data, value);
                }
                check("fp.dirty", x.dirty as u32, y.dirty as u32);
            }
            (None, Some(_)) => check("fp.unexpected", 0, 1),
            (Some(_), None) => check("fp.missing", 1, 0),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compare_integer_write_even_when_register_values_match() {
        let expected = Retirement {
            retired: true,
            gpr: Some((7, 0)),
            ..Default::default()
        };
        for (gpr, field) in [
            (None, "commit.rd"),
            (Some((6, 0)), "commit.rd"),
            (Some((7, 1)), "commit.data"),
        ] {
            let mut diff = Vec::new();
            expected.diff(&Retirement { gpr, ..expected }, &mut diff);
            assert_eq!(diff.len(), 1);
            assert_eq!(diff[0].name, field);
        }
    }

    #[test]
    fn locate_corrupt_and_lost_records() {
        let mut reference = Retirement {
            retired: true,
            pc: 0x80000004,
            inst: 0xf0028053,
            ..Default::default()
        };
        reference.fp = Some(FpTrace {
            write: Some((0, 0x7f800123)),
            dirty: true,
        });
        let check = |dut: &Retirement, name: &str| {
            let mut diff = Vec::new();
            reference.diff(dut, &mut diff);
            assert_eq!(diff.len(), 1);
            assert_eq!(diff[0].name, name);
        };
        let mut dut = reference;
        dut.fp.as_mut().unwrap().write = Some((0, 0x7f800122));
        check(&dut, "fp.data");
        dut.fp.as_mut().unwrap().write = Some((1, 0x7f800123));
        check(&dut, "fp.rd");
        dut.fp.as_mut().unwrap().write = None;
        check(&dut, "fp.write");
        dut.fp = None;
        check(&dut, "fp.missing");
        let mut diff = Vec::new();
        dut.diff(&reference, &mut diff);
        assert_eq!(diff[0].name, "fp.unexpected");
        dut = reference;
        dut.fp.as_mut().unwrap().dirty = false;
        check(&dut, "fp.dirty");
        dut = reference;
        dut.retired = false;
        diff.clear();
        reference.diff(&dut, &mut diff);
        assert!(diff.iter().any(|v| v.name == "fp.unexpected"));
    }
}
