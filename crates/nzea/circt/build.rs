use std::env;

fn main() {
    for prefix in ["MLIR_INSTALL_PATH", "CIRCT_INSTALL_PATH"] {
        println!("cargo::rerun-if-env-changed={prefix}");
        if let Ok(path) = env::var(prefix) {
            println!("cargo::rustc-link-search=native={path}/lib");
        }
    }
    for library in ["MLIRCAPIIR", "CIRCTCAPIFIRRTL", "CIRCTCAPISV"] {
        println!("cargo::rustc-link-lib=dylib={library}");
    }
}
