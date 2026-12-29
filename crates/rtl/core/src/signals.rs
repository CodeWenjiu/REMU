use crate::{BpuConfig, CoreConfig, TargetPolicy};
use nzea::{
    BundleView,
    Type::{self, Bool, UInt},
    Valid, bundle,
};

bundle! {
    pub struct FpTrace(cfg: CoreConfig) {
        write: Bool,
        rd: UInt(5),
        data: UInt({
            assert_eq!(cfg.width(), 32, "FpTrace is RV32-only");
            cfg.width()
        }),
        fcsr: UInt(8),
        dirty: Bool,
    }
}

bundle! {
    pub struct Flush(w: u32) {
        valid: Bool,
        next_pc: UInt(w),
    }
}

bundle! {
    pub struct BpUpdate(w: u32, bpu: Option<BpuConfig>) {
        pc: UInt(w),
        taken: Bool,
        target: UInt(w),
        pht_count: UInt(2),
        #[when(bpu.is_some_and(|b| b.target_policy != TargetPolicy::Shared))]
        conditional: Bool,
        #[when(bpu.and_then(|b| b.ras_depth).is_some())]
        push: Bool,
        #[when(bpu.and_then(|b| b.ras_depth).is_some())]
        pop: Bool,
        #[when(bpu.and_then(|b| b.ras_depth).is_some())]
        link: UInt(w),
    }
}

pub type Update<'a> = BundleView<'a, Valid<'a, BundleView<'a, BpUpdate<'a>>>>;

bundle! {
    pub struct BranchFeedback(cfg: CoreConfig) {
        bp_update: Valid(BpUpdate(cfg.width(), cfg.policy.bpu)),
        resolution: Valid(Bool),
    }
}

bundle! {
    pub struct Decoded(cfg: CoreConfig) {
        pc: UInt(cfg.width()),
        next_pc: UInt(cfg.width()),
        pht_count: UInt(2),
        imm: UInt(cfg.width()),
        rd_index: UInt(5),
        rs1_index: UInt(5),
        rs2_index: UInt(5),
        srcs: UInt(9),
        backend: Bool,
        op: UInt(cfg.op_width()),
        csr_code: UInt(3),
        #[when(cfg.has_c)]
        is_rvc: Bool,
        #[when(cfg.has_f)]
        fp_op: UInt(crate::fp::OP_WIDTH),
        #[when(cfg.has_f)]
        fp_inst: UInt(32),
    }
}

bundle! {
    pub struct Moved(w: u32, op_width: u32, has_c: bool) {
        pc: UInt(w),
        next_pc: UInt(w),
        pht_count: UInt(2),
        backend: Bool,
        op: UInt(op_width),
        rd_index: UInt(5),
        jalr_pop: Bool,
        csr_type: UInt(3),
        src: UInt(w).vector(3),
        #[when(has_c)]
        is_rvc: Bool,
    }
}

bundle! {
    pub struct Issue(w: u32, op_width: u32, has_c: bool) {
        valid: Bool,
        first: Bool,
        bits: Moved(w, op_width, has_c),
    }
}

bundle! {
    pub struct ExecResult(w: u32) {
        data: UInt(w),
        next_pc: UInt(w),
        csr_type: UInt(3),
        csr_data: UInt(w),
        is_mmio: Bool,
        is_mret: Bool,
    }
}

bundle! {
    pub struct Retire(w: u32) {
        next_pc: UInt(w),
        rd_index: UInt(5),
        data: UInt(w),
        csr_type: UInt(3),
        csr_data: UInt(w),
        is_mmio: Bool,
        is_mret: Bool,
    }
}

bundle! {
    pub struct Offer(w: u32, index_width: u32) {
        valid: Bool,
        armed: Bool,
        index: UInt(index_width),
        data: UInt(w),
    }
}

fn offers(cfg: CoreConfig, index_width: u32) -> Type {
    let depth = cfg.policy.lsq_depth;
    assert!(
        depth == 0 || (depth >= 2 && depth.is_power_of_two()),
        "lsq depth must be zero or a power of two of at least 2"
    );
    Offer::ty(cfg.width(), index_width).vector(depth.max(1) + 1)
}

bundle! {
    pub struct Forward(cfg: CoreConfig) {
        arf_offers: offers(cfg, 5),
        csr_offers: offers(cfg, 3),
        commit_armed: Bool,
    }
}

bundle! {
    pub struct BackendLink(cfg: CoreConfig) {
        moved: Decoupled(Moved(cfg.width(), cfg.op_width(), cfg.has_c)),
        mem_offset: UInt(12),
        flush: Flush(cfg.width()),
        retire: Flipped(Decoupled(Retire(cfg.width()))),
        forward: Flipped(Forward(cfg)),
    }
}

bundle! {
    pub struct Commit(w: u32) {
        next_pc: UInt(w),
        rd_index: UInt(5),
        rd_value: UInt(w),
        is_mmio: Bool,
        csr_valid: Bool,
        csr_addr: UInt(12),
        csr_data: UInt(w),
    }
}

bundle! {
    pub struct Trap(w: u32) {
        mepc: UInt(w),
        mcause: UInt(w),
        mstatus: UInt(w),
        is_mret: Bool,
    }
}
