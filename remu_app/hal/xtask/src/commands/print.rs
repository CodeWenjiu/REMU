use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::cli::{AppEnvArgs, BuildAppArgs, CheckAppArgs, PrintCmd, RunAppArgs, RunRemuArgs};
use crate::disasm::infer_isa_from_elf_path;
use crate::paths::Paths;
use crate::platform::{Platform, PlatformConfig};
use crate::target::{
    artifact_dir_name, cargo_target_dir_subdir, merge_cargo_target_rustflags,
    remu_cli_cargo_release_suffix, resolve_for_hal_dir, resolve_for_workspace_root, REMU_ISA_ENV,
    ZVE32_TARGET_RUSTFLAGS,
};
use crate::util::shell_escape;

pub(crate) fn run(cmd: PrintCmd) -> ExitCode {
    match cmd {
        PrintCmd::RunApp(a) => print_run_app(a),
        PrintCmd::BuildApp(a) => print_build_app(a),
        PrintCmd::RunRemu(a) => print_run_remu(a),
        PrintCmd::CheckApp(a) => print_check_app(a),
        PrintCmd::AppEnv(a) => print_app_env(a),
    }
}

// ── rcore platform (`just run-app … --platform rcore`) ───────────────────
//
// rcore is a *platform*, not an app: the M-mode firmware and S-mode kernel
// are injected by these recipes; the app itself is an ordinary `remu_app_*`
// package built as a U-mode program (its own linker.ld, base 0x8040_0000)
// and passed to remu_cli via `--app`.

/// True when the platform is rcore (firmware + kernel injected, app runs in
/// U mode under the kernel).
pub(crate) fn is_rcore_platform(p: &crate::platform::Platform) -> bool {
    *p == crate::platform::Platform::Rcore
}

/// rcore OS images: kernel + firmware, both built for the built-in
/// `riscv64im-unknown-none-elf` target; the user program uses the custom
/// `rcore64.json` target (`target_os = "rcore"`) so the U-mode app does not
/// drag in riscv-rt / remu_hal_embedded (M-mode runtime).
const RCORE_TARGET: &str = "riscv64im-unknown-none-elf";
const RCORE_CRATES: [&str; 2] = ["remu_firmware", "rcore_kernel"];
/// Custom target for U-mode user programs (see remu_app/bins/rcore/rcore64.json).
const RCORE_USER_TARGET: &str = "rcore64";

/// Build the two rcore platform images (firmware + kernel).
fn print_rcore_builds(manifest_s: &str) {
    for pkg in RCORE_CRATES {
        println!(
            "cargo build -p {} --target {RCORE_TARGET} --release -Z build-std=core --features bare-metal --manifest-path {manifest_s}",
            shell_escape(pkg)
        );
    }
}

/// Path of the built user ELF for `app` (custom rcore target dir).
fn rcore_app_elf(ws: &std::path::Path, app: &str) -> String {
    let target_dir = ws.join("target").join(RCORE_USER_TARGET).join("release");
    let elf = target_dir.join(format!("remu_app_{}", app));
    shell_escape(elf.to_str().expect("utf-8"))
}

/// `just build-app APP riscv64im --platform rcore`: build firmware + kernel +
/// the user program (as a U-mode image).
fn print_build_rcore(app: &str) -> ExitCode {
    let paths = Paths::from_env();
    let ws = paths.workspace_canonical();
    let manifest = ws.join("Cargo.toml");
    let manifest_s = shell_escape(manifest.to_str().expect("utf-8"));
    print_rcore_builds(&manifest_s);
    // The user app builds for the custom rcore target (target_os = "rcore",
    // its own linker.ld via remu_hal_rcore, base 0x8040_0000). This avoids
    // riscv-rt entirely for U-mode apps; the `#[remu_hal::entry]` macro and
    // the HAL's rcore arm take care of the rest.
    let pkg = format!("remu_app_{}", app);
    let user_target = ws
        .join("remu_app/bins/rcore")
        .join(format!("{RCORE_USER_TARGET}.json"));
    let user_target_s = shell_escape(user_target.to_str().expect("utf-8"));
    println!(
        "cargo build -p {} --target {user_target_s} --release -Z build-std=core,alloc -Z json-target-spec --manifest-path {manifest_s}",
        shell_escape(&pkg)
    );
    let elf = rcore_app_elf(&ws, app);
    println!("rust-objdump -d {elf} > {elf}.asm || true");
    ExitCode::SUCCESS
}

/// `just run-app APP riscv64im --platform rcore`: build firmware + kernel +
/// user app, then run remu_cli with `--firmware` + `--node` + `--app` (the
/// rcore boot flow).
///
/// Bare run drops into the interactive REPL (no `--startup`), for debugging;
/// append `-- --batch --startup continue` for a non-interactive run.
fn print_run_rcore(args: &RunAppArgs) -> ExitCode {
    let app = &args.apps[0];
    let paths = Paths::from_env();
    let ws = paths.workspace_canonical();
    let manifest = ws.join("Cargo.toml");
    let manifest_s = shell_escape(manifest.to_str().expect("utf-8"));

    print_rcore_builds(&manifest_s);
    let pkg = format!("remu_app_{app}");
    let user_target = ws
        .join("remu_app/bins/rcore")
        .join(format!("{RCORE_USER_TARGET}.json"));
    let user_target_s = shell_escape(user_target.to_str().expect("utf-8"));
    println!(
        "cargo build -p {} --target {user_target_s} --release -Z build-std=core,alloc -Z json-target-spec --manifest-path {manifest_s}",
        shell_escape(&pkg)
    );

    // The user program ELF lands under target/<rcore64>/release.
    let target_dir = ws.join("target").join(RCORE_USER_TARGET).join("release");
    let firmware = ws
        .join("target")
        .join(RCORE_TARGET)
        .join("release")
        .join("remu_firmware");
    let kernel = ws
        .join("target")
        .join(RCORE_TARGET)
        .join("release")
        .join("rcore_kernel");
    let firmware_s = shell_escape(firmware.to_str().expect("utf-8"));
    let kernel_s = shell_escape(kernel.to_str().expect("utf-8"));
    let app_s = shell_escape(
        target_dir
            .join(format!("remu_app_{app}"))
            .to_str()
            .expect("utf-8"),
    );

    let rel = remu_cli_cargo_release_suffix();
    let env = match env_exports(&ws, app) {
        Ok(vars) => vars,
        Err(e) => {
            eprintln!("xtask: {e}");
            return ExitCode::from(1);
        }
    };
    let env_prefix = if env.is_empty() {
        String::new()
    } else {
        format!("export {}; ", env.join("; export "))
    };
    print!(
        "{env_prefix}cargo run -p remu_cli{rel} --manifest-path {manifest_s} -- --firmware {firmware_s} --node {kernel_s} --app {app_s} --isa riscv64im --platform remu"
    );
    // `just` forwards the user's `--` separator verbatim into `remu_cli_args`;
    // it is meaningless to remu_cli (each arg is already shell-delimited), so
    // drop it before forwarding.
    let mut remu_cli_args = args.remu_cli_args.clone();
    if let Err(e) = append_dev_addons(&ws, app, &mut remu_cli_args) {
        eprintln!("xtask: {e}");
        return ExitCode::from(1);
    }
    for arg in remu_cli_args.iter().filter(|a| a.as_str() != "--") {
        print!(" {}", shell_escape(arg));
    }
    println!();

    ExitCode::SUCCESS
}

/// Validation-only subcommand (prints nothing on success): usable from scripts
/// that build without xtask, e.g. `just run-app --platform host`.
fn print_check_app(args: CheckAppArgs) -> ExitCode {
    let paths = Paths::from_env();
    let ws = paths.workspace_canonical();
    match crate::app_caps::validate_app_target(&ws, &args.app, &args.target) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xtask: {e}");
            ExitCode::from(1)
        }
    }
}

/// `just run-app --platform host` eval hook: print the shell exports the
/// app's manifest asks for; nothing when the app declares none. A value the
/// caller already set wins.
fn print_app_env(args: AppEnvArgs) -> ExitCode {
    let paths = Paths::from_env();
    let ws = paths.workspace_canonical();
    match env_exports(&ws, &args.app) {
        Ok(vars) => {
            for var in vars {
                println!("export {var}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("xtask: {e}");
            ExitCode::from(1)
        }
    }
}

/// rcore runs the app in U mode under a `riscv64im` kernel+firmware; the
/// user app itself must be a `remu_app_*` package and target riscv64im.
fn check_rcore_platform(args: &RunAppArgs) -> Result<(), String> {
    if args.target != RCORE_TARGET && args.target != "riscv64im" {
        return Err(format!(
            "xtask: rcore platform requires target `riscv64im` (got `{}`): \
             the kernel/firmware are built for {RCORE_TARGET}",
            args.target
        ));
    }
    let paths = Paths::from_env();
    let ws = paths.workspace_canonical();
    crate::app_caps::validate_app_target(&ws, &args.apps[0], "riscv64im")
}

/// Append the app's `[package.metadata.remu] dev-addons` to the remu CLI
/// arguments as absolute `--dev-addon` paths.
fn append_dev_addons(ws: &Path, app: &str, args: &mut Vec<String>) -> Result<(), String> {
    for path in crate::app_caps::app_dev_addons(ws, app)? {
        let path = path
            .to_str()
            .ok_or_else(|| format!("dev-addon path is not UTF-8: {}", path.display()))?;
        args.push("--dev-addon".to_string());
        args.push(path.to_string());
    }
    Ok(())
}

/// Export fragments for the app's `[package.metadata.remu] env`: a value the
/// caller already set wins, so an explicit `FOO=... just run-app` still
/// overrides the manifest.
fn env_exports(ws: &Path, app: &str) -> Result<Vec<String>, String> {
    Ok(crate::app_caps::app_env(ws, app)?
        .into_iter()
        .map(|(name, value)| format!("{name}=\"${{{name}:-{value}}}\""))
        .collect())
}

fn print_run_app(args: RunAppArgs) -> ExitCode {
    // rcore platform: firmware + kernel injected, app runs in U mode.
    if is_rcore_platform(&args.platform) {
        if args.apps.len() != 1 {
            eprintln!("xtask: --platform rcore supports exactly one app");
            return ExitCode::from(1);
        }
        if let Err(e) = check_rcore_platform(&args) {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
        return print_run_rcore(&args);
    }
    if args.platform != Platform::Remu {
        eprintln!("xtask: run-app supports --platform remu or rcore");
        return ExitCode::from(1);
    }
    match print_run_remu_apps(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xtask: {e}");
            ExitCode::from(1)
        }
    }
}

/// Build every app, then print one `remu_cli` invocation with one `--node` per
/// app. All nodes share the target/ISA and the union of app device/env config.
fn print_run_remu_apps(args: &RunAppArgs) -> Result<(), String> {
    let paths = Paths::from_env();
    let ws = paths.workspace_canonical();
    let hal = paths.hal_canonical();
    let resolved = resolve_for_workspace_root(&ws, &args.target)?;

    // Validate every app before printing a single build command, so a bad app
    // name never leaves a half-executed build script behind.
    for app in &args.apps {
        if crate::app_caps::app_manifest(&ws, app).is_none() {
            let hint = if app
                .strip_prefix("riscv")
                .and_then(|rest| rest.as_bytes().first())
                .is_some_and(|b| b.is_ascii_digit())
            {
                format!("\n  did you mean `--target {app}`?")
            } else {
                String::new()
            };
            return Err(format!("no such app `{app}`{hint}"));
        }
        crate::app_caps::validate_app_target(&ws, app, &args.target)?;
    }

    let mut elfs = Vec::new();
    let mut dev_addons: Vec<PathBuf> = Vec::new();
    let mut runtime_env: Vec<(String, String)> = Vec::new();

    for app in &args.apps {
        let (command, elf) = build_app_command(&ws, &hal, app, &args.target, args.platform)?;
        println!("{command}");
        print_objdump(&elf);
        for path in crate::app_caps::app_dev_addons(&ws, app)? {
            if !dev_addons.contains(&path) {
                dev_addons.push(path);
            }
        }
        for (name, value) in crate::app_caps::app_env(&ws, app)? {
            if !runtime_env.iter().any(|(n, _)| *n == name) {
                runtime_env.push((name, value));
            }
        }
        elfs.push(elf);
    }

    let isa = match resolved.remu_isa {
        Some(isa) => isa,
        None => infer_isa_from_elf_path(
            elfs[0]
                .to_str()
                .ok_or_else(|| "ELF path is not UTF-8".to_string())?,
        ),
    };

    let mut extra: Vec<String> = Vec::new();
    for path in &dev_addons {
        let path = path
            .to_str()
            .ok_or_else(|| format!("dev-addon path is not UTF-8: {}", path.display()))?;
        extra.push("--dev-addon".to_string());
        extra.push(path.to_string());
    }
    extra.extend(args.remu_cli_args.iter().cloned());
    let extra_s = if extra.is_empty() {
        String::new()
    } else {
        format!(
            " {}",
            extra
                .iter()
                .map(|s| shell_escape(s))
                .collect::<Vec<_>>()
                .join(" ")
        )
    };

    let nodes = elfs
        .iter()
        .map(|elf| {
            Ok(format!(
                "--node {}",
                shell_escape(
                    elf.to_str()
                        .ok_or_else(|| "ELF path is not UTF-8".to_string())?
                )
            ))
        })
        .collect::<Result<Vec<_>, String>>()?
        .join(" ");

    let manifest = ws.join("Cargo.toml");
    let manifest_s = shell_escape(manifest.to_str().expect("utf-8"));
    let rel = remu_cli_cargo_release_suffix();
    let env_prefix = env_export_prefix(&runtime_env);
    let isa_s = shell_escape(&isa);
    println!(
        "{env_prefix}cargo run -p remu_cli{rel} --manifest-path {manifest_s} -- {nodes} --isa {isa_s}{extra_s}"
    );
    Ok(())
}

fn env_export_prefix(vars: &[(String, String)]) -> String {
    if vars.is_empty() {
        return String::new();
    }
    let exports: Vec<String> = vars
        .iter()
        .map(|(name, value)| format!("{name}=\"${{{name}:-{value}}}\""))
        .collect();
    format!("export {}; ", exports.join("; export "))
}

fn print_objdump(elf: &Path) {
    let elf_s = shell_escape(elf.to_str().expect("utf-8"));
    let asm_s = shell_escape(elf.with_extension("asm").to_str().expect("utf-8"));
    println!("rust-objdump -d {elf_s} > {asm_s} || true");
}

fn print_build_app(args: BuildAppArgs) -> ExitCode {
    // rcore platform: firmware + kernel + user app (U mode) all built.
    if is_rcore_platform(&args.platform) {
        if let Err(e) = check_rcore_platform(&RunAppArgs {
            apps: vec![args.app.clone()],
            target: args.target.clone(),
            platform: args.platform,
            remu_cli_args: vec![],
        }) {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
        return print_build_rcore(&args.app);
    }
    let paths = Paths::from_env();
    let hal = paths.hal_canonical();
    let ws = paths.workspace_canonical();
    match build_app_command(&ws, &hal, &args.app, &args.target, args.platform) {
        Ok((command, elf)) => {
            println!("{command}");
            print_objdump(&elf);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("xtask: {e}");
            ExitCode::from(1)
        }
    }
}

/// One `cargo build` command for `app`, plus the ELF path it produces.
fn build_app_command(
    ws: &Path,
    hal: &Path,
    app: &str,
    target: &str,
    platform: Platform,
) -> Result<(String, PathBuf), String> {
    let resolved = resolve_for_hal_dir(target)?;
    crate::app_caps::validate_app_target(ws, app, target)?;
    let sub = cargo_target_dir_subdir(resolved.zve);
    let target_dir = ws.join("target").join(sub);
    let artifact_dir = artifact_dir_name(&resolved.triple_or_json);
    let pkg = format!("remu_app_{app}");
    let manifest = ws.join("Cargo.toml");

    let mut env_parts = vec![format!(
        "CARGO_TARGET_DIR={}",
        shell_escape(target_dir.to_str().expect("utf-8 path"))
    )];

    let rustflags_parts: Vec<String> = platform.rustflags();
    let platform_env_key = if rustflags_parts.is_empty() {
        None
    } else {
        Some(format!(
            "CARGO_TARGET_{}_RUSTFLAGS",
            resolved.triple_or_json.to_uppercase().replace('-', "_")
        ))
    };

    // When the platform and Zve flags share one env key, emit a single merged
    // value: two assignments would let the second clobber the first.
    if let Some(env_k) = resolved.zve_cargo_rustflags_env {
        let flags = if platform_env_key.as_deref() == Some(env_k) {
            format!("{} {}", rustflags_parts.join(" "), ZVE32_TARGET_RUSTFLAGS)
        } else {
            ZVE32_TARGET_RUSTFLAGS.to_string()
        };
        env_parts.push(format!(
            "{}={}",
            env_k,
            shell_escape(&merge_cargo_target_rustflags(env_k, &flags))
        ));
    }
    if let Some(env_key) = platform_env_key {
        if resolved.zve_cargo_rustflags_env != Some(env_key.as_str()) {
            env_parts.push(format!(
                "{}={}",
                env_key,
                shell_escape(&rustflags_parts.join(" "))
            ));
        }
    }

    let json = if resolved.needs_json_target_spec {
        " -Z json-target-spec"
    } else {
        ""
    };

    let hal_s = shell_escape(hal.to_str().expect("utf-8"));
    let manifest_s = shell_escape(manifest.to_str().expect("utf-8"));
    let pkg_s = shell_escape(&pkg);
    let triple_s = shell_escape(&resolved.triple_or_json);
    let env_prefix = env_export_prefix(&crate::app_caps::app_env(ws, app)?);

    let command = format!(
        "({env_prefix}cd {hal_s} && env {} cargo build --release -p {pkg_s} --target {triple_s} -Z build-std=core,alloc --manifest-path {manifest_s}{json})",
        env_parts.join(" ")
    );
    let elf = target_dir.join(&artifact_dir).join("release").join(&pkg);
    Ok((command, elf))
}

fn print_run_remu(args: RunRemuArgs) -> ExitCode {
    let elf_path = &args.elf_path;
    if !elf_path.is_file() {
        eprintln!("print run-remu: ELF not found: {}", elf_path.display());
        return ExitCode::from(1);
    }

    let elf_abs: PathBuf = elf_path
        .canonicalize()
        .unwrap_or_else(|_| elf_path.to_path_buf());
    let elf_s = shell_escape(elf_abs.to_str().expect("utf-8"));
    let asm = elf_abs.with_extension("asm");
    let asm_s = shell_escape(asm.to_str().expect("utf-8"));

    println!("rust-objdump -d {elf_s} > {asm_s} || true");

    let isa: String = std::env::var(REMU_ISA_ENV)
        .unwrap_or_else(|_| infer_isa_from_elf_path(elf_abs.to_str().expect("utf-8")));
    let isa_s = shell_escape(&isa);

    let paths = Paths::from_env();
    let manifest = paths.workspace_root.join("Cargo.toml");
    let manifest_s = shell_escape(manifest.to_str().expect("utf-8"));

    let rel = remu_cli_cargo_release_suffix();
    print!(
        "cargo run -p remu_cli{rel} --manifest-path {manifest_s} -- --node {elf_s} --isa {isa_s}"
    );

    for arg in args.remu_cli_args {
        print!(" {}", shell_escape(&arg));
    }
    println!();

    ExitCode::SUCCESS
}
