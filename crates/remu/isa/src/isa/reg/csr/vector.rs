//! Vector extension CSR state: presence and storage interface.
//! Only declares the storage interface; actual CSR read/write logic lives in remu_state/reg/riscv.

/// State for vector CSRs. When the V extension is absent, use `()` (zero size).
/// When present, use [`VectorCsrFields`]. Read/write semantics (masks, vcsr
/// composition) are implemented in the state layer.
pub trait VectorCsrState: Default + Clone + std::fmt::Debug {
    fn vstart(&self) -> u32;
    fn vxsat(&self) -> u32;
    fn vxrm(&self) -> u32;
    fn vcsr(&self) -> u32;
    fn vl(&self) -> u32;
    fn vtype(&self) -> u32;

    fn set_vstart(&mut self, v: u32);
    fn set_vxsat(&mut self, v: u32);
    fn set_vxrm(&mut self, v: u32);
    fn set_vcsr(&mut self, v: u32);
    fn set_vl(&mut self, v: u32);
    fn set_vtype(&mut self, v: u32);
}

impl VectorCsrState for () {
    #[inline(always)]
    fn vstart(&self) -> u32 {
        0
    }
    #[inline(always)]
    fn vxsat(&self) -> u32 {
        0
    }
    #[inline(always)]
    fn vxrm(&self) -> u32 {
        0
    }
    #[inline(always)]
    fn vcsr(&self) -> u32 {
        0
    }
    #[inline(always)]
    fn vl(&self) -> u32 {
        0
    }
    #[inline(always)]
    fn vtype(&self) -> u32 {
        0
    }

    #[inline(always)]
    fn set_vstart(&mut self, _: u32) {}
    #[inline(always)]
    fn set_vxsat(&mut self, _: u32) {}
    #[inline(always)]
    fn set_vxrm(&mut self, _: u32) {}
    #[inline(always)]
    fn set_vcsr(&mut self, _: u32) {}
    #[inline(always)]
    fn set_vl(&mut self, _: u32) {}
    #[inline(always)]
    fn set_vtype(&mut self, _: u32) {}
}

/// Vector CSR storage when the V extension is present.
#[derive(Clone, Copy)]
pub struct VectorCsrFields {
    pub vstart: u32,
    pub vxsat: u32,
    pub vxrm: u32,
    pub vcsr: u32,
    pub vl: u32,
    pub vtype: u32,
}

impl Default for VectorCsrFields {
    fn default() -> Self {
        Self {
            vstart: 0,
            vxsat: 0,
            vxrm: 0,
            vcsr: 0,
            vl: 0,
            vtype: 0x8000_0000, // vill=1 until vsetvli
        }
    }
}

impl std::fmt::Debug for VectorCsrFields {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VectorCsrFields")
            .field("vstart", &self.vstart)
            .field("vxsat", &self.vxsat)
            .field("vxrm", &self.vxrm)
            .field("vcsr", &self.vcsr)
            .field("vl", &self.vl)
            .field("vtype", &self.vtype)
            .finish()
    }
}

impl VectorCsrState for VectorCsrFields {
    #[inline(always)]
    fn vstart(&self) -> u32 {
        self.vstart
    }
    #[inline(always)]
    fn vxsat(&self) -> u32 {
        self.vxsat
    }
    #[inline(always)]
    fn vxrm(&self) -> u32 {
        self.vxrm
    }
    #[inline(always)]
    fn vcsr(&self) -> u32 {
        self.vcsr
    }
    #[inline(always)]
    fn vl(&self) -> u32 {
        self.vl
    }
    #[inline(always)]
    fn vtype(&self) -> u32 {
        self.vtype
    }

    #[inline(always)]
    fn set_vstart(&mut self, v: u32) {
        self.vstart = v;
    }
    #[inline(always)]
    fn set_vxsat(&mut self, v: u32) {
        self.vxsat = v;
    }
    #[inline(always)]
    fn set_vxrm(&mut self, v: u32) {
        self.vxrm = v;
    }
    #[inline(always)]
    fn set_vcsr(&mut self, v: u32) {
        self.vcsr = v;
    }
    #[inline(always)]
    fn set_vl(&mut self, v: u32) {
        self.vl = v;
    }
    #[inline(always)]
    fn set_vtype(&mut self, v: u32) {
        self.vtype = v;
    }
}
