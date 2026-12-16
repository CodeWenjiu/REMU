use super::IntoAllUsize;
use super::{RegAccess, RegDiff};
use crate::AllUsize;

pub trait FpState:
    'static + Default + Copy + PartialEq + std::fmt::Debug + RegAccess<Item = u32> + RegDiff
{
    const ENABLED: bool;
    fn bank(&self) -> &FpRegs;
    fn bank_mut(&mut self) -> &mut FpRegs;
}

impl FpState for () {
    const ENABLED: bool = false;
    fn bank(&self) -> &FpRegs {
        unreachable!("F extension disabled")
    }
    fn bank_mut(&mut self) -> &mut FpRegs {
        unreachable!("F extension disabled")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FpRegs {
    regs: [u32; 32],
    pub fcsr: u8,
}

impl FpState for FpRegs {
    const ENABLED: bool = true;
    fn bank(&self) -> &Self {
        self
    }
    fn bank_mut(&mut self) -> &mut Self {
        self
    }
}

impl RegAccess for FpRegs {
    type Item = u32;
    fn raw_read(&self, idx: usize) -> u32 {
        self.regs[idx]
    }
    fn raw_write(&mut self, idx: usize, value: u32) {
        self.regs[idx] = value;
    }
}

impl RegDiff for FpRegs {
    fn diff(r: &Self, d: &Self) -> Vec<(String, AllUsize, AllUsize)> {
        let mut out = vec![];
        let mut check = |name: &str, a: u32, b: u32| {
            if a != b {
                out.push((name.to_owned(), a.into_all(), b.into_all()));
            }
        };
        check("frm", (r.fcsr >> 5).into(), (d.fcsr >> 5).into());
        check("fflags", (r.fcsr & 31).into(), (d.fcsr & 31).into());
        for (i, (&expected, &actual)) in r.regs.iter().zip(&d.regs).enumerate() {
            if expected != actual {
                check(&format!("f{i}"), expected, actual);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compare_architectural_fp_state() {
        let mut reference = FpRegs::default();
        reference.raw_write(0, 0x7f800123);
        assert!(FpRegs::diff(&reference, &reference).is_empty());
        let check = |dut: &FpRegs, name: &str| {
            let diff = FpRegs::diff(&reference, dut);
            assert_eq!(diff.len(), 1);
            assert_eq!(diff[0].0, name);
        };
        let mut dut = reference;
        dut.fcsr ^= 1;
        check(&dut, "fflags");
        dut.fcsr = 32;
        check(&dut, "frm");
        dut = reference;
        dut.raw_write(0, 0x7fc00123);
        check(&dut, "f0");
    }
}
