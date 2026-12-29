use std::io::Write;

// Make memory.x visible to the linker for RISC-V bare-metal builds.
// -L adds our dir so -Tmemory.x (from config) finds memory.x; link.x from riscv-rt.
fn main() {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    println!("cargo:rustc-link-search={manifest}");
    for p in xtask::Platform::names() {
        println!("cargo::rustc-check-cfg=cfg(platform_{p})");
    }
    // Custom `target_os = "rcore"` (rcore64.json) used by U-mode user programs.
    println!("cargo::rustc-check-cfg=cfg(target_os, values(\"rcore\"))");

    let out_dir = std::env::var("OUT_DIR").unwrap();
    let out_dir = std::path::Path::new(&out_dir);
    println!("cargo:rustc-link-search={}", out_dir.display());
    std::fs::write(
        out_dir.join("remu-ram.x"),
        format!(
            "MEMORY {{ RAM (rwx) : ORIGIN = {:#x}, LENGTH = {:#x} }}\n",
            remu_platform::RAM_BASE,
            remu_platform::RAM_SIZE,
        ),
    )
    .unwrap();

    let app_args = std::env::var("REMU_APP_ARGS").unwrap_or_default();
    let path = out_dir.join("app_args_data.rs");
    let mut f = std::fs::File::create(&path).unwrap();

    let bytes: Vec<u8> = app_args
        .as_bytes()
        .iter()
        .copied()
        .chain(std::iter::once(0))
        .take(remu_platform::APP_ARGS_MAX)
        .collect();

    write!(f, "&[").unwrap();
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 {
            write!(f, ", ").unwrap();
        }
        write!(f, "0x{b:02x}u8").unwrap();
    }
    writeln!(f, "]").unwrap();

    println!("cargo:rerun-if-env-changed=REMU_APP_ARGS");
}
