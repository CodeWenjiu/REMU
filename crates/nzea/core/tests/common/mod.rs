use nzea::Generator;
use nzea_core::Xlen;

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
        let script = format!(
            "read_verilog -sv reference_*.sv; prep -top {name} -flatten; rename {name} gold; design -stash ref;
             read_verilog -sv design.sv; prep -top {name} -flatten; design -copy-from ref gold;
             miter -equiv -flatten -make_outputs gold {name} miter; hierarchy -top miter;
             opt -full; techmap; opt -full;
             sat -verify {proof} -prove trigger 0 -show-inputs -show-outputs miter"
        );
        nzea_test::run("yosys", &["-p", &script], dir.path());
    }
}
