use std::path::{Path, PathBuf};
use std::process::ExitCode;

use super::run_app_cache::RunAppCache;
use crate::cli::{
    AppEnvArgs, AppSpec, BuildAppArgs, CheckAppArgs, PrintCmd, RunAppArgs, RunAppInvocation,
    RunRemuArgs, DEFAULT_TARGET,
};
use crate::disasm::infer_isa_from_elf_path;
use crate::paths::{app_package, cargo_target_dir, Paths, APP_ROOT};
use crate::platform::{Platform, PlatformConfig};
use crate::target::{
    artifact_dir_name, dev_mode_from_env, merge_cargo_target_rustflags,
    remu_tui_cargo_release_suffix, resolve_for_hal_dir, REMU_ISA_ENV,
};
use crate::util::shell_escape;

fn push_node_field(node: &mut String, key: &str, value: &str) {
    if !node.is_empty() {
        node.push(',');
    }
    node.push_str(key);
    node.push('=');
    if value.contains(',') || value.starts_with('"') || value.ends_with(char::is_whitespace) {
        node.push_str(&serde_json::to_string(value).expect("string is valid JSON"));
    } else {
        node.push_str(value);
    }
}

pub(crate) fn run(cmd: PrintCmd) -> ExitCode {
    match cmd {
        PrintCmd::RunApp(a) => print_run_app(a),
        PrintCmd::BuildApp(a) => print_build_app(a),
        PrintCmd::RunRemu(a) => print_run_remu(a),
        PrintCmd::CheckApp(a) => print_check_app(a),
        PrintCmd::AppEnv(a) => print_app_env(a),
    }
}

/// True when the platform is rcore (firmware + kernel injected, app runs in
/// U mode under the kernel).
pub(crate) fn is_rcore_platform(p: &crate::platform::Platform) -> bool {
    *p == crate::platform::Platform::Rcore
}

const RCORE_TARGET: &str = "riscv64im-unknown-none-elf";
const RCORE_USER_TARGET: &str = "rcore64";
const RCORE_FIRMWARE: &str = "rcore_firmware";
const RCORE_KERNEL: &str = "rcore_kernel";

/// The firmware and kernel use the built-in target. Only the user ELF uses the rcore ABI.
fn print_rcore_builds(ws: &Path, manifest_s: &str, app: &str) -> PathBuf {
    for pkg in [RCORE_FIRMWARE, RCORE_KERNEL] {
        println!(
            "cargo build -p {} --target {RCORE_TARGET} --release -Z build-std=core --features bare-metal --manifest-path {manifest_s}",
            shell_escape(pkg)
        );
    }
    let pkg = app_package(app);
    let user_target = ws
        .join(APP_ROOT)
        .join("rcore")
        .join(format!("{RCORE_USER_TARGET}.json"));
    let user_target_s = shell_escape(user_target.to_str().expect("utf-8"));
    println!(
        "cargo build -p {} --target {user_target_s} --release -Z build-std=core,alloc -Z json-target-spec --manifest-path {manifest_s}",
        shell_escape(&pkg)
    );
    cargo_target_dir(ws)
        .join(RCORE_USER_TARGET)
        .join("release")
        .join(pkg)
}

fn print_build_rcore(app: &str) -> ExitCode {
    let ws = Paths::from_env().workspace_canonical();
    let manifest_s = shell_escape(ws.join("Cargo.toml").to_str().expect("utf-8"));
    let elf = print_rcore_builds(&ws, &manifest_s, app);
    print_objdump(&elf);
    ExitCode::SUCCESS
}

/// `just run-app APP riscv64im --platform rcore`: build firmware + kernel +
/// user app, then run remu_tui with the kernel as the node ELF and the user
/// app as its `app` key (the rcore boot flow).
///
/// Bare run opens the TUI (no `--startup`) for debugging;
/// append `-- --batch --startup continue` for a non-interactive run.
fn print_run_rcore(inv: &RunAppInvocation, cli_args: &[String]) -> Result<(), String> {
    let (app, target) = single_app(&inv.apps, DEFAULT_TARGET, "rcore")?;
    check_rcore_platform(&app, &target)?;
    let paths = Paths::from_env();
    let ws = paths.workspace_canonical();
    let manifest = ws.join("Cargo.toml");
    let manifest_s = shell_escape(manifest.to_str().expect("utf-8"));

    if let Some(args) = &inv.apps[0].app_args {
        println!("$env.REMU_APP_ARGS = {}", shell_escape(args));
    }
    let app_path = print_rcore_builds(&ws, &manifest_s, &app);
    let images = cargo_target_dir(&ws).join(RCORE_TARGET).join("release");
    let firmware = images.join(RCORE_FIRMWARE);
    let kernel = images.join(RCORE_KERNEL);
    let firmware_s = firmware.to_str().expect("utf-8");
    let kernel_s = kernel.to_str().expect("utf-8");
    let app_s = app_path.to_str().expect("utf-8");
    let mut node = String::new();
    push_node_field(&mut node, "elf", kernel_s);
    push_node_field(&mut node, "firmware", firmware_s);
    push_node_field(&mut node, "app", app_s);
    push_node_field(&mut node, "isa", "riscv64im");
    push_node_field(&mut node, "platform", "remu");
    for path in crate::app_caps::app_dev_addons(&ws, &app)? {
        let path = path
            .to_str()
            .ok_or_else(|| format!("dev-addon path is not UTF-8: {}", path.display()))?;
        push_node_field(&mut node, "dev-addon", path);
    }
    if let Some(reference) = inv.apps[0].difftest.as_deref() {
        push_node_field(&mut node, "difftest", reference);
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

/// Emit the same Nushell environment defaults as the app launchers.
fn print_app_env(args: AppEnvArgs) -> ExitCode {
    let paths = Paths::from_env();
    let ws = paths.workspace_canonical();
    match crate::app_caps::app_env(&ws, &args.app) {
        Ok(vars) => {
            print!("{}", env_export_prefix(&vars));
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("xtask: {e}");
            ExitCode::from(1)
        }
    }
}

/// rcore runs the app in U mode under a `riscv64im` kernel+firmware; the
/// user app itself must be a `app_*` package and target riscv64im.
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

fn print_run_app(args: RunAppArgs) -> ExitCode {
    let inv = match args.parse() {
        Ok(inv) => inv,
        Err(e) => {
            eprintln!("xtask: {e}");
            return ExitCode::from(1);
        }
    };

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

    print!(
        "{}",
        env_export_prefix(&crate::app_caps::app_env(&ws, &app)?)
    );
    let runtime_args = inv.apps[0]
        .app_args
        .as_ref()
        .map(|args| format!(" -- {}", shell_escape(args)))
        .unwrap_or_default();
    let manifest = ws.join("Cargo.toml");
    let manifest_s = shell_escape(manifest.to_str().expect("utf-8"));
    let pkg = shell_escape(&app_package(&app));
    println!("cargo run --release --manifest-path {manifest_s} -p {pkg}{runtime_args}");
    Ok(())
}

fn print_run_qemu(inv: &RunAppInvocation) -> Result<(), String> {
    let (app, target) = single_app(&inv.apps, DEFAULT_TARGET, "qemu")?;
    let paths = Paths::from_env();
    let ws = paths.workspace_canonical();
    let hal = paths.hal_canonical();

    let (command, elf) =
        build_app_command(&ws, &hal, &app, &target, Platform::Qemu, Some(&inv.apps[0]))?;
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
fn print_run_remu_apps(inv: &RunAppInvocation, cli_args: &[String]) -> Result<(), String> {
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

    let mut cache = RunAppCache::new();
    let mut node_specs = Vec::with_capacity(specs.len());
    let mut runtime_env: Vec<(String, String)> = Vec::new();

    for (node, (spec, target)) in specs.iter().enumerate() {
        let app = spec.name.as_str();
        let (command, elf) = build_app_command(&ws, &hal, app, target, inv.platform, Some(spec))?;
        let elf = elf.to_str().ok_or("ELF path is not UTF-8")?;
        let app_env = crate::app_caps::app_env(&ws, app)?;
        let node_elf = cache.node_elf(node, elf, &command, target, &app_env)?;

        let resolved = resolve_for_hal_dir(target)?;
        let isa = match resolved.remu_isa {
            Some(isa) => isa,
            None => infer_isa_from_elf_path(elf),
        };
        let mut node_spec = String::new();
        push_node_field(&mut node_spec, "elf", &node_elf);
        push_node_field(&mut node_spec, "isa", &isa);
        if let Some(backend) = spec.backend.as_deref() {
            push_node_field(&mut node_spec, "platform", backend);
        }
        for opt in &spec.sim_opts {
            push_node_field(&mut node_spec, "sim-opt", opt);
        }
        for path in crate::app_caps::app_dev_addons(&ws, app)? {
            let path = path
                .to_str()
                .ok_or_else(|| format!("dev-addon path is not UTF-8: {}", path.display()))?;
            push_node_field(&mut node_spec, "dev-addon", path);
        }
        if let Some(reference) = spec.difftest.as_deref() {
            push_node_field(&mut node_spec, "difftest", reference);
        }
        node_specs.push(node_spec);

        for (name, value) in app_env {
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

    let target_dir = cargo_target_dir(&ws);
    let profile = if inv.dev { "debug" } else { "release" };
    let tui = target_dir.join(profile).join("remu_tui");
    let tui = tui.to_str().ok_or("non-UTF-8 host binary path")?;
    let env_prefix = env_export_prefix(&runtime_env);
    let manifest_s = shell_escape(ws.join("Cargo.toml").to_str().expect("utf-8"));
    let target_s = shell_escape(target_dir.to_str().expect("utf-8"));
    let rel = remu_tui_cargo_release_suffix(inv.dev);
    let host = format!(
        "{env_prefix}cargo build -p remu_tui{rel} --manifest-path {manifest_s} --target-dir {target_s}"
    );
    print!("{}", cache.build_script(tui, &host));
    println!("{env_prefix}^{} {nodes}{extra_s}", shell_escape(tui));
    Ok(())
}

fn env_export_prefix(vars: &[(String, String)]) -> String {
    vars.iter()
        .map(|(name, value)| {
            let value = crate::util::env_value(value);
            format!("$env.{name} = ($env.{name}? | default -e {value})\n")
        })
        .collect()
}

fn print_objdump(elf: &Path) {
    let elf_s = shell_escape(elf.to_str().expect("utf-8"));
    let asm_s = shell_escape(elf.with_extension("asm").to_str().expect("utf-8"));
    println!("try {{ ^rust-objdump -d {elf_s} out> {asm_s} }} catch {{ rm -f {asm_s} }}");
}

fn print_build_app(args: BuildAppArgs) -> ExitCode {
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
    let target_dir = ws.join("target").join(resolved.target_dir);
    let artifact_dir = artifact_dir_name(&resolved.triple_or_json);
    let pkg = app_package(app);
    let manifest = ws.join("Cargo.toml");

    let mut env_parts = vec![format!(
        "CARGO_TARGET_DIR: {}",
        shell_escape(target_dir.to_str().expect("utf-8 path"))
    )];
    if let Some(args) = spec.and_then(|s| s.app_args.as_deref()) {
        env_parts.push(format!("REMU_APP_ARGS: {}", shell_escape(args)));
    }
    if let Some(backend) = spec.and_then(|s| s.backend.as_deref()) {
        env_parts.push(format!("REMU_BACKEND: {}", shell_escape(backend)));
    }

    let mut rustflags = platform.rustflags();
    if let Some(features) = resolved.target_features {
        rustflags.push(format!("-C target-feature={features}"));
    }
    if !rustflags.is_empty() {
        let env_key = format!(
            "CARGO_TARGET_{}_RUSTFLAGS",
            resolved.triple_or_json.to_uppercase().replace('-', "_")
        );
        let mut flags = rustflags.join(" ");
        if resolved.target_features.is_some() {
            flags = merge_cargo_target_rustflags(&env_key, &flags);
        }
        env_parts.push(format!(
            "{}: {}",
            shell_escape(&env_key),
            shell_escape(&flags)
        ));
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
        "with-env {{ {} }} {{\n{env_prefix}cd {hal_s}\n^cargo build --release -p {pkg_s} --target {triple_s} -Z build-std=core,alloc --manifest-path {manifest_s}{json}\n}}",
        env_parts.join(", ")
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
    print_objdump(&elf_abs);

    let isa: String = std::env::var(REMU_ISA_ENV)
        .unwrap_or_else(|_| infer_isa_from_elf_path(elf_abs.to_str().expect("utf-8")));

    let paths = Paths::from_env();
    let manifest = paths.workspace_root.join("Cargo.toml");
    let manifest_s = shell_escape(manifest.to_str().expect("utf-8"));
    let mut node = String::new();
    push_node_field(&mut node, "elf", elf_abs.to_str().expect("utf-8"));
    push_node_field(&mut node, "isa", &isa);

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
