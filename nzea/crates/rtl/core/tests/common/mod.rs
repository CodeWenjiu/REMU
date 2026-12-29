use nzea::Generator;
use rtl_core::Xlen;

fn reference_port_renames(rtl: &str) -> String {
    let header = rtl.split_once(");").expect("missing module header").0;
    let ports = header
        .lines()
        .map(|line| line.split("//").next().unwrap())
        .flat_map(|line| line.split(|c: char| !c.is_ascii_alphanumeric() && c != '_'))
        .collect::<std::collections::HashSet<_>>();
    [
        ("resetN", "reset_n"),
        ("memDrained", "mem_drained"),
        ("in_op", "input_op"),
        ("in_opA", "input_a"),
        ("in_opB", "input_b"),
        ("in_base", "input_base"),
        ("in_offset", "input_offset"),
        ("in_rs1", "input_rs1"),
        ("in_rs2", "input_rs2"),
        ("in_predNextPc", "input_predicted"),
        ("in_fallThrough", "input_fall_through"),
        ("in_fallMismatch", "input_fall_mismatch"),
        ("in_jalrSum", "input_jalr_sum"),
        ("nextPc", "next_pc"),
        ("in_csrRdata", "input_old"),
        ("in_csrType", "input_csr_type"),
    ]
    .into_iter()
    .filter(|(old, _)| ports.contains(old))
    .map(|(old, new)| format!("rename {old} {new}; "))
    .collect()
}

pub(super) fn check<G: Generator>(build: fn(Xlen) -> G) {
    let root = std::path::PathBuf::from(
        std::env::var_os("NZEA_CARRY_REFERENCE")
            .expect("set NZEA_CARRY_REFERENCE to the reference RTL directory"),
    );
    let name = G::NAME;
    for xlen in [Xlen::Rv32, Xlen::Rv64] {
        let width = xlen.width();
        let reference = root.join(format!("rv{width}i-carry"));
        let dir = nzea_test::lower(&build(xlen).elaborate(), name);
        let mut modules = vec![name];
        let proof = if name == "IntPath" {
            modules.extend(["Alu", "Bru", "Sysu"]);
            "-tempinduct -seq 1 -maxsteps 2 -set-init-zero"
        } else {
            ""
        };
        for module in modules {
            let file = reference.join(format!("{module}.sv"));
            std::fs::copy(&file, dir.path().join(format!("reference_{module}.sv")))
                .unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        }
        let top = std::fs::read_to_string(reference.join(format!("{name}.sv"))).unwrap();
        let renames = reference_port_renames(&top);
        let script = format!(
            "read_verilog -sv reference_*.sv; prep -top {name} -flatten;
             cd {name}; {renames}cd ..; rename {name} gold; design -stash ref;
             read_verilog -sv design.sv; prep -top {name} -flatten; design -copy-from ref gold;
             miter -equiv -flatten -make_outputs gold {name} miter; hierarchy -top miter;
             opt -full; techmap; opt -full;
             sat -verify {proof} -prove trigger 0 -show-inputs -show-outputs miter"
        );
        nzea_test::run("yosys", &["-p", &script], dir.path());
    }
}
