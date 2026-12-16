use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::cli::{
    AppEnvArgs, AppSpec, BuildAppArgs, CheckAppArgs, PrintCmd, RunAppArgs, RunAppInvocation,
    RunRemuArgs, DEFAULT_TARGET,
};
use crate::disasm::infer_isa_from_elf_path;
use crate::paths::Paths;
use crate::platform::{Platform, PlatformConfig};
use crate::target::{
    artifact_dir_name, cargo_target_dir_subdir, dev_mode_from_env, merge_cargo_target_rustflags,
    remu_tui_cargo_release_suffix, resolve_for_hal_dir, resolve_for_workspace_root, REMU_ISA_ENV,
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
// and passed to remu_tui via `--app`.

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
/// user app, then run remu_tui with the kernel as the node ELF and the user
/// app as its `app` key (the rcore boot flow).
///
/// Bare run drops into the interactive REPL (no `--startup`), for debugging;
/// append `-- --batch --startup continue` for a non-interactive run.
fn print_run_rcore(
    inv: &RunAppInvocation,
    cli_args: &[String],
) -> Result<(), String> {
    let (app, target) = single_app(&inv.apps, DEFAULT_TARGET, "rcore")?;
    check_rcore_platform(&app, &target)?;
    let paths = Paths::from_env();
    let ws = paths.workspace_canonical();
    let manifest = ws.join("Cargo.toml");
    let manifest_s = shell_escape(manifest.to_str().expect("utf-8"));

    if let Some(args) = &inv.apps[0].app_args {
        println!("export REMU_APP_ARGS={}", shell_escape(args));
    }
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
    let firmware_s = firmware.to_str().expect("utf-8");
    let kernel_s = kernel.to_str().expect("utf-8");
    let app_path = target_dir.join(format!("remu_app_{app}"));
    let app_s = app_path.to_str().expect("utf-8");
    let mut node = format!(
        "elf={kernel_s},firmware={firmware_s},app={app_s},isa=riscv64im,platform=remu"
    );
    for path in crate::app_caps::app_dev_addons(&ws, &app)? {
        let path = path
            .to_str()
            .ok_or_else(|| format!("dev-addon path is not UTF-8: {}", path.display()))?;
        node.push_str(&format!(",dev-addon={path}"));
    }
    if let Some(reference) = inv.apps[0].difftest.as_deref() {
        node.push_str(&format!(",difftest={reference}"));
    }

    let rel = remu_tui_cargo_release_suffix(inv.dev);
    let env_prefix = env_export_prefix(&crate::app_caps::app_env(&ws, &app)?);
    print!(
        "{env_prefix}cargo run -p remu_tui{rel} --manifest-path {manifest_s} -- --node {}",
        shell_escape(&node)
    );
    for arg in cli_args.iter().filter(|a| a.as_str() != "--") {
        print!(" {}", shell_escape(arg));
    }
    println!();

    Ok(())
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
fn check_rcore_platform(app: &str, target: &str) -> Result<(), String> {
    if target != RCORE_TARGET && target != "riscv64im" {
        return Err(format!(
            "rcore platform requires target `riscv64im` (got `{target}`): \
             the kernel/firmware are built for {RCORE_TARGET}"
        ));
    }
    let paths = Paths::from_env();
    let ws = paths.workspace_canonical();
    crate::app_caps::validate_app_target(&ws, app, "riscv64im")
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
    let inv = match args.parse() {
        Ok(inv) => inv,
        Err(e) => {
            eprintln!("xtask: {e}");
            return ExitCode::from(1);
        }
    };

    // The output is eval'd by the caller: stop at the first failed build.
    println!("set -e");
    let cli_args = inv.forwarded_cli_args();

    let result = match inv.platform {
        Platform::Remu => print_run_remu_apps(&inv, &cli_args),
        Platform::Rcore => print_run_rcore(&inv, &cli_args),
        Platform::Host => print_run_host(&inv),
        Platform::Qemu => print_run_qemu(&inv),
        Platform::Spike => print_run_spike(&inv),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xtask: {e}");
            ExitCode::from(1)
        }
    }
}


fn single_app(
    apps: &[AppSpec],
    default_target: &str,
    platform: &str,
) -> Result<(String, String), String> {
    let [app] = apps else {
        return Err(format!("--platform {platform} supports exactly one app"));
    };
    Ok((app.name.clone(), app.target(default_target)))
}

fn print_run_host(inv: &RunAppInvocation) -> Result<(), String> {
    let (app, _target) = single_app(&inv.apps, DEFAULT_TARGET, "host")?;
    let paths = Paths::from_env();
    let ws = paths.workspace_canonical();
    crate::app_caps::validate_app_target(&ws, &app, "host")?;

    for var in env_exports(&ws, &app)? {
        println!("export {var}");
    }
    let runtime_args = inv.apps[0]
        .app_args
        .as_ref()
        .map(|args| format!(" -- {args}"))
        .unwrap_or_default();
    let manifest = ws.join("Cargo.toml");
    let manifest_s = shell_escape(manifest.to_str().expect("utf-8"));
    println!(
        "cargo run --release --manifest-path {manifest_s} -p remu_app_{app}{runtime_args}"
    );
    Ok(())
}

fn print_run_qemu(inv: &RunAppInvocation) -> Result<(), String> {
    let (app, target) = single_app(&inv.apps, DEFAULT_TARGET, "qemu")?;
    let paths = Paths::from_env();
    let ws = paths.workspace_canonical();
    let hal = paths.hal_canonical();

    let (command, elf) = build_app_command(
        &ws,
        &hal,
        &app,
        &target,
        Platform::Qemu,
        Some(&inv.apps[0]),
    )?;
    println!("{command}");
    print_objdump(&elf);
    let elf = elf
        .to_str()
        .ok_or_else(|| "ELF path is not UTF-8".to_string())?;
    println!(
        "qemu-system-riscv32 -M virt -m 256M -nographic -bios none -kernel {}",
        shell_escape(elf)
    );
    Ok(())
}

fn print_run_spike(inv: &RunAppInvocation) -> Result<(), String> {
    let (app, target) = single_app(&inv.apps, DEFAULT_TARGET, "spike")?;
    let paths = Paths::from_env();
    let ws = paths.workspace_canonical();
    let hal = paths.hal_canonical();

    let (command, elf) = build_app_command(
        &ws,
        &hal,
        &app,
        &target,
        Platform::Spike,
        Some(&inv.apps[0]),
    )?;
    println!("{command}");
    print_objdump(&elf);
    let elf = elf
        .to_str()
        .ok_or_else(|| "ELF path is not UTF-8".to_string())?;
    println!(
        "spike --real-time-clint --isa {} -m0x80000000:0x08000000 {}",
        shell_escape(&spike_isa(&target)),
        shell_escape(elf)
    );
    Ok(())
}

fn spike_isa(target: &str) -> String {
    match target.strip_prefix("riscv") {
        Some(rest) => format!("RV{rest}"),
        None => target.to_string(),
    }
    .to_ascii_uppercase()
}

/// Build every app, then print one `remu_tui` invocation with one `--node` per
/// app. Each node spec is self-contained; recipe flags are process-global.
fn print_run_remu_apps(
    inv: &RunAppInvocation,
    cli_args: &[String],
) -> Result<(), String> {
    let paths = Paths::from_env();
    let ws = paths.workspace_canonical();
    let hal = paths.hal_canonical();

    // Validate every app before printing a single build command, so a bad app
    // name never leaves a half-executed build script behind.
    let mut specs = Vec::with_capacity(inv.apps.len());
    for spec in &inv.apps {
        let app = spec.name.as_str();
        let target = spec.target(DEFAULT_TARGET);
        if crate::app_caps::app_manifest(&ws, app).is_none() {
            let hint = if app
                .strip_prefix("riscv")
                .and_then(|rest| rest.as_bytes().first())
                .is_some_and(|b| b.is_ascii_digit())
            {
                format!("\n  targets are per-CPU keys, e.g. `hello_world,target={app}`")
            } else {
                String::new()
            };
            return Err(format!("no such app `{app}`{hint}"));
        }
        crate::app_caps::validate_app_target(&ws, app, &target)?;
        specs.push((spec, target));
    }

    let mut node_specs = Vec::with_capacity(specs.len());
    let mut runtime_env: Vec<(String, String)> = Vec::new();

    for (node, (spec, target)) in specs.iter().enumerate() {
        let app = spec.name.as_str();
        let (command, elf) = build_app_command(&ws, &hal, app, target, inv.platform, Some(spec))?;
        println!("{command}");
        print_objdump(&elf);

        let elf_s = elf
            .to_str()
            .ok_or_else(|| "ELF path is not UTF-8".to_string())?;
        let file_name = elf
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| format!("ELF path is not UTF-8: {}", elf.display()))?;
        let node_elf = elf.with_file_name(format!("{file_name}.node{node}"));
        let node_elf_s = node_elf
            .to_str()
            .ok_or_else(|| "ELF path is not UTF-8".to_string())?;
        println!("cp -f {elf_s} {}", shell_escape(node_elf_s));

        let resolved = resolve_for_workspace_root(&ws, target)?;
        let isa = match resolved.remu_isa {
            Some(isa) => isa,
            None => infer_isa_from_elf_path(elf_s),
        };
        let mut node_spec = format!("elf={node_elf_s},isa={isa}");
        if let Some(backend) = spec.backend.as_deref() {
            node_spec.push_str(&format!(",platform={backend}"));
        }
        for opt in &spec.sim_opts {
            node_spec.push_str(&format!(",sim-opt={opt}"));
        }
        for path in crate::app_caps::app_dev_addons(&ws, app)? {
            let path = path
                .to_str()
                .ok_or_else(|| format!("dev-addon path is not UTF-8: {}", path.display()))?;
            node_spec.push_str(&format!(",dev-addon={path}"));
        }
        if let Some(reference) = spec.difftest.as_deref() {
            node_spec.push_str(&format!(",difftest={reference}"));
        }
        node_specs.push(node_spec);

        for (name, value) in crate::app_caps::app_env(&ws, app)? {
            if !runtime_env.iter().any(|(n, _)| *n == name) {
                runtime_env.push((name, value));
            }
        }
    }

    let extra_s = if cli_args.is_empty() {
        String::new()
    } else {
        format!(
            " {}",
            cli_args
                .iter()
                .map(|s| shell_escape(s))
                .collect::<Vec<_>>()
                .join(" ")
        )
    };

    let nodes = node_specs
        .iter()
        .map(|spec| format!("--node {}", shell_escape(spec)))
        .collect::<Vec<_>>()
        .join(" ");

    let manifest = ws.join("Cargo.toml");
    let manifest_s = shell_escape(manifest.to_str().expect("utf-8"));
    let rel = remu_tui_cargo_release_suffix(inv.dev);
    let env_prefix = env_export_prefix(&runtime_env);
    println!(
        "{env_prefix}cargo run -p remu_tui{rel} --manifest-path {manifest_s} -- {nodes}{extra_s}"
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
    // The output is eval'd by the caller: stop at the first failed build.
    println!("set -e");

    // rcore platform: firmware + kernel + user app (U mode) all built.
    if is_rcore_platform(&args.platform) {
        if let Err(e) = check_rcore_platform(&args.app, &args.target) {
            eprintln!("xtask: {e}");
            return ExitCode::from(1);
        }
        return print_build_rcore(&args.app);
    }
    let paths = Paths::from_env();
    let hal = paths.hal_canonical();
    let ws = paths.workspace_canonical();
    match build_app_command(&ws, &hal, &args.app, &args.target, args.platform, None) {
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
    spec: Option<&AppSpec>,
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
    if let Some(args) = spec.and_then(|s| s.app_args.as_deref()) {
        env_parts.push(format!("REMU_APP_ARGS={}", shell_escape(args)));
    }
    if let Some(backend) = spec.and_then(|s| s.backend.as_deref()) {
        env_parts.push(format!("REMU_BACKEND={}", shell_escape(backend)));
    }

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

    let paths = Paths::from_env();
    let manifest = paths.workspace_root.join("Cargo.toml");
    let manifest_s = shell_escape(manifest.to_str().expect("utf-8"));
    let node = format!("elf={},isa={isa}", elf_abs.display());

    let rel = remu_tui_cargo_release_suffix(dev_mode_from_env());
    print!(
        "cargo run -p remu_tui{rel} --manifest-path {manifest_s} -- --node {}",
        shell_escape(&node)
    );

    for arg in args.remu_tui_args {
        print!(" {}", shell_escape(&arg));
    }
    println!();

    ExitCode::SUCCESS
}
