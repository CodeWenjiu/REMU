use crate::CoreConfig;
use nzea::{
    Field,
    Type::{self, Bool, Bundle, UInt},
    valid,
};

use rtl_common::signals::fields;

pub fn fp_trace(cfg: CoreConfig) -> Type {
    assert_eq!(cfg.width(), 32, "FpTrace is RV32-only");
    fields([
        ("write", Bool),
        ("rd", UInt(5)),
        ("data", UInt(32)),
        ("fcsr", UInt(8)),
        ("dirty", Bool),
    ])
}

pub fn flush(w: u32) -> Type {
    fields([("valid", Bool), ("next_pc", UInt(w))])
}

pub fn bp_update(cfg: CoreConfig) -> Type {
    let w = cfg.width();
    let mut bits = vec![
        Field::aligned("pc", UInt(w)),
        Field::aligned("taken", Bool),
        Field::aligned("target", UInt(w)),
        Field::aligned("pht_count", UInt(2)),
    ];
    if cfg
        .policy
        .bpu
        .is_some_and(|b| b.target_policy != crate::TargetPolicy::Shared)
    {
        bits.push(Field::aligned("conditional", Bool));
    }
    if cfg.policy.bpu.and_then(|b| b.ras_depth).is_some() {
        bits.extend([
            Field::aligned("push", Bool),
            Field::aligned("pop", Bool),
            Field::aligned("link", UInt(w)),
        ]);
    }
    valid(Bundle(bits))
}

pub fn decoded(cfg: CoreConfig) -> Type {
    let w = cfg.width();
    let mut members = vec![
        Field::aligned("pc", UInt(w)),
        Field::aligned("next_pc", UInt(w)),
        Field::aligned("pht_count", UInt(2)),
        Field::aligned("imm", UInt(w)),
        Field::aligned("rd_index", UInt(5)),
        Field::aligned("rs1_index", UInt(5)),
        Field::aligned("rs2_index", UInt(5)),
        Field::aligned("srcs", UInt(9)),
        Field::aligned("backend", Bool),
        Field::aligned("op", UInt(cfg.op_width())),
        Field::aligned("csr_code", UInt(3)),
    ];
    if cfg.has_c {
        members.push(Field::aligned("is_rvc", Bool));
    }
    if cfg.has_f {
        members.extend([
            Field::aligned("fp_op", UInt(crate::fp::OP_WIDTH)),
            Field::aligned("fp_inst", UInt(32)),
        ]);
    }
    Bundle(members)
}

pub fn moved(cfg: CoreConfig) -> Type {
    let w = cfg.width();
    let mut members = vec![
        ("pc", UInt(w)),
        ("next_pc", UInt(w)),
        ("pht_count", UInt(2)),
        ("backend", Bool),
        ("op", UInt(cfg.op_width())),
        ("rd_index", UInt(5)),
        ("jalr_pop", Bool),
        ("csr_type", UInt(3)),
        ("src", UInt(w).vector(3)),
    ];
    if cfg.has_c {
        members.push(("is_rvc", Bool));
    }
    Bundle(
        members
            .into_iter()
            .map(|(name, ty)| Field::aligned(name, ty))
            .collect(),
    )
}

pub fn result(w: u32) -> Type {
    fields([
        ("data", UInt(w)),
        ("next_pc", UInt(w)),
        ("csr_type", UInt(3)),
        ("csr_data", UInt(w)),
        ("is_mmio", Bool),
        ("is_mret", Bool),
    ])
}

pub fn retire(w: u32) -> Type {
    fields([
        ("next_pc", UInt(w)),
        ("rd_index", UInt(5)),
        ("data", UInt(w)),
        ("csr_type", UInt(3)),
        ("csr_data", UInt(w)),
        ("is_mmio", Bool),
        ("is_mret", Bool),
    ])
}

pub fn forward(cfg: CoreConfig) -> Type {
    let w = cfg.width();
    let depth = cfg.policy.lsq_depth;
    assert!(
        depth == 0 || (depth >= 2 && depth.is_power_of_two()),
        "lsq depth must be zero or a power of two of at least 2"
    );
    let offers = |index| {
        fields([
            ("valid", Bool),
            ("armed", Bool),
            ("index", UInt(index)),
            ("data", UInt(w)),
        ])
        .vector(depth.max(1) + 1)
    };
    fields([
        ("arf_offers", offers(5)),
        ("csr_offers", offers(3)),
        ("commit_armed", Bool),
    ])
}

pub fn commit(w: u32) -> Type {
    fields([
        ("next_pc", UInt(w)),
        ("rd_index", UInt(5)),
        ("rd_value", UInt(w)),
        ("is_mmio", Bool),
        ("csr_valid", Bool),
        ("csr_addr", UInt(12)),
        ("csr_data", UInt(w)),
    ])
}

pub fn trap(w: u32) -> Type {
    fields([
        ("mepc", UInt(w)),
        ("mcause", UInt(w)),
        ("mstatus", UInt(w)),
        ("is_mret", Bool),
    ])
}
