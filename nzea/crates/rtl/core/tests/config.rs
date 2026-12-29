use rtl_core::{
    CoreConfig, CorePolicy,
    InstructionBuffer::{Coupled, FallThrough, Registered},
    Isa, Xlen,
    back::int::{AluStyle, MulStyle},
};

#[test]
fn extensions_compose_in_canonical_order() {
    for xlen in [Xlen::Rv32, Xlen::Rv64] {
        for has_m in [false, true] {
            for has_f in [false, true] {
                for has_c in [false, true] {
                    let isa = Isa {
                        xlen,
                        has_m,
                        has_f,
                        has_c,
                    };
                    let parsed = isa.to_string().parse::<Isa>();
                    if has_f && xlen == Xlen::Rv64 {
                        assert!(parsed.is_err());
                    } else {
                        assert_eq!(parsed.unwrap(), isa);
                    }
                }
            }
        }
    }
    for name in [
        "riscv32",
        "riscv32imm",
        "riscv32icm",
        "riscv64imf",
        "riscv32id",
    ] {
        assert!(name.parse::<Isa>().is_err(), "accepted {name}");
    }
}

fn config(isa: &str) -> CoreConfig {
    let isa = isa.parse().unwrap();
    CoreConfig {
        isa,
        policy: CorePolicy::BASELINE,
        reset_pc: 0x8000_0000,
    }
}

#[test]
fn instruction_alignment_and_buffering_are_independent() {
    for name in ["riscv32i", "riscv32ic", "riscv64im", "riscv64imc"] {
        let mut cfg = config(name);
        for buffer in [Coupled, Registered(2), FallThrough(4)] {
            cfg.policy.frontend.buffer = buffer;
            for pc in [0, 1, 2, 4, 0x1_0000_0000] {
                cfg.reset_pc = pc;
                let aligned = pc % 4 == 0 || (cfg.isa.has_c && pc % 2 == 0);
                let fits = cfg.width() == 64 || pc <= u64::from(u32::MAX);
                assert_eq!(cfg.validate().is_ok(), aligned && fits, "{cfg:?}");
            }
        }
    }
    let mut cfg = config("riscv32ic");
    for buffer in [Registered(0), Registered(3), FallThrough(0), FallThrough(1)] {
        cfg.policy.frontend.buffer = buffer;
        assert!(cfg.validate().is_err());
    }
}

#[test]
fn completion_and_store_capacity_match_their_consumers() {
    let mut cfg = config("riscv32im");
    for cq in [0, 1, 2, 3, 8, 16, 32] {
        for stores in [0, 1, 2, 3, 4] {
            cfg.policy.backend.cq_depth = cq;
            cfg.policy.memory.store_buffer_depth = stores;
            let valid =
                !matches!(cq, 1 | 3) && !matches!(stores, 1 | 3) && (stores == 0 || cq != 0);
            for has_f in [false, true] {
                cfg.isa.has_f = has_f;
                assert_eq!(
                    cfg.validate().is_ok(),
                    valid && !(has_f && cq == 32),
                    "{cfg:?}"
                );
            }
        }
    }
}

#[test]
fn fpga_mapping_keeps_the_arithmetic_preset_independent_of_storage() {
    let preset = CorePolicy::FPGA;
    assert_eq!(preset.implementation.alu, AluStyle::Carry);
    assert_eq!(preset.implementation.mul, MulStyle::Dsp);
    assert_eq!(preset.frontend, CorePolicy::BASELINE.frontend);
    assert_eq!(preset.memory, CorePolicy::BASELINE.memory);

    let mapped = CorePolicy::BASELINE.for_fpga();
    assert_eq!(mapped.implementation, preset.implementation);
    assert!(mapped.frontend.bpu.unwrap().btb_regs);
    assert!(!mapped.memory.format_in_lsu);
    assert_eq!(mapped.for_fpga(), mapped);
}
