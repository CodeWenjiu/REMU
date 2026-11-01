//! Vector register file (v0–v31): `[[u8; VLENB]; 32]`, zero-sized for `VLENB = 0`.

use crate::AllUsize;

use super::RegDiff;

/// Vector register file state. `VLENB` is the bytes per register; the impl for
/// `[[u8; 0]; 32]` is the zero-sized "no V" layout.
pub trait VrState: Default + Clone + std::fmt::Debug + RegDiff {
    /// Read register `idx` (0..32) as slice of VLENB bytes.
    fn raw_read(&self, idx: usize) -> &[u8];

    /// Write register `idx` from `data` (len must be VLENB).
    fn raw_write(&mut self, idx: usize, data: &[u8]);

    /// Contiguous bytes of the whole register file (32 * VLENB). Empty when no V.
    fn raw_bytes(&self) -> &[u8];
}

impl<const VLENB: usize> VrState for [[u8; VLENB]; 32]
where
    [u8; VLENB]: Default,
{
    #[inline(always)]
    fn raw_read(&self, idx: usize) -> &[u8] {
        &self[idx]
    }

    #[inline(always)]
    fn raw_write(&mut self, idx: usize, data: &[u8]) {
        self[idx].copy_from_slice(data);
    }

    #[inline(always)]
    fn raw_bytes(&self) -> &[u8] {
        let ptr = self[0].as_ptr();
        unsafe { core::slice::from_raw_parts(ptr, 32 * VLENB) }
    }
}

impl<const VLENB: usize> RegDiff for [[u8; VLENB]; 32]
where
    [u8; VLENB]: Default,
{
    fn diff(ref_this: &Self, dut: &Self) -> Vec<(String, AllUsize, AllUsize)> {
        (0..32)
            .filter_map(|i| {
                let (r, d) = (ref_this.raw_read(i), dut.raw_read(i));
                if r != d {
                    let (rv, dv) = if VLENB <= 16 {
                        let mut rb = [0u8; 16];
                        let mut db = [0u8; 16];
                        rb[..r.len()].copy_from_slice(r);
                        db[..d.len()].copy_from_slice(d);
                        (
                            AllUsize::U128(u128::from_le_bytes(rb)),
                            AllUsize::U128(u128::from_le_bytes(db)),
                        )
                    } else {
                        (AllUsize::U64(0), AllUsize::U64(0))
                    };
                    Some((format!("v{i}"), rv, dv))
                } else {
                    None
                }
            })
            .collect()
    }
}
