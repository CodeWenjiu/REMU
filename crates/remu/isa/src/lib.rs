remu_macro::mod_pub!(isa);
remu_macro::mod_prv!(wordlen);
pub use wordlen::{MachineWord, WordOps, Xlen};

use std::fmt::Display;

/// Union type for difftest comparison — holds any RISC-V machine word size.
#[derive(Debug, Clone)]
pub enum AllUsize {
    U8(u8),
    U16(u16),
    U32(u32),
    U64(u64),
    U128(u128),
}

impl Display for AllUsize {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AllUsize::U8(v) => write!(f, "0x{:02x}", v),
            AllUsize::U16(v) => write!(f, "0x{:04x}", v),
            AllUsize::U32(v) => write!(f, "0x{:08x}", v),
            AllUsize::U64(v) => write!(f, "0x{:016x}", v),
            AllUsize::U128(v) => write!(f, "0x{:032x}", v),
        }
    }
}
