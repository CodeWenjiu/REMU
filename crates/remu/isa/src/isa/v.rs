//! V extension configuration: VLENB, vector register file, and CSR state layout.

use core::marker::PhantomData;

use crate::isa::reg::{VectorCsrFields, VectorCsrState, VrState};

/// V configuration tag: `VLENB` bytes per vector register, `S` = CSR state.
pub struct V<const VLENB: usize, S: VectorCsrState = ()>(PhantomData<S>);

impl<const VLENB: usize, S: VectorCsrState> Copy for V<VLENB, S> {}
impl<const VLENB: usize, S: VectorCsrState> Clone for V<VLENB, S> {
    fn clone(&self) -> Self {
        *self
    }
}

pub type NoV = V<0>;
pub type Zve32xZvl128b = V<16, VectorCsrFields>;

pub trait VConfig: 'static + Copy {
    /// VLEN/8 in bytes. 0 = no V extension; otherwise the vlenb CSR value.
    const VLENB: u32;

    type VrState: VrState;
    type CsrState: VectorCsrState;
}

impl<const VLENB: usize, S: VectorCsrState + 'static> VConfig for V<VLENB, S>
where
    [u8; VLENB]: Default,
{
    const VLENB: u32 = VLENB as u32;
    type VrState = [[u8; VLENB]; 32];
    type CsrState = S;
}
