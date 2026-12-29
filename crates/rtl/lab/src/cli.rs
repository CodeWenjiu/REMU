use std::fs;
use std::path::{Path, PathBuf};

use crate::{
    elaborate,
    parameters::ParamValues,
    ports,
    registry::{self, Entry},
    temp::TempDir,
};

pub(crate) fn run(args: Vec<String>) -> Result<(), String> {
    match args.as_slice() {
        [command] if command.as_str() == "list" => list(),
        [command, name, rest @ ..] if command.as_str() == "describe" => describe(name, rest),
        [command, name, rest @ ..] if command.as_str() == "gen" => generate(name, rest),
        [command, name, rest @ ..] if command.as_str() == "export" => export(name, rest),
        _ => {
            usage();
            Ok(())
        }
    }
}

fn usage() {
    println!(
        "usage:\n  lab list\n  lab describe <name> [--param value ...]\n  lab gen <name> --out <dir> [--param value ...]\n  lab export <name> --dest <dir> [--param value ...]\n"
    );
}

fn list() -> Result<(), String> {
    for entry in registry::all() {
        println!("{:<12} {}", entry.name, entry.doc);
    }
    Ok(())
}

fn describe(name: &str, rest: &[String]) -> Result<(), String> {
    let entry = registry::lookup(name)?;
    println!("{} — {}", entry.name, entry.doc);
    println!("params:");
    for param in entry.params {
        println!(
            "  {:<12} {:<6} {}",
            param.name,
            param.kind.name(),
            param.doc
        );
    }
    if !entry.submodules.is_empty() {
        println!("submodules: {}", entry.submodules.join(", "));
    }
    let values = ParamValues::parse(rest)?;
    let missing: Vec<&str> = entry
        .params
        .iter()
        .map(|param| param.name)
        .filter(|name| !values.contains(name))
        .collect();
    if !missing.is_empty() {
        println!("give {} to see the ports", missing.join(", "));
        return Ok(());
    }
    let dir = TempDir::new(entry.name)?;
    let circuit = (entry.build)(&values)?;
    elaborate::dump(&circuit, entry.name, dir.path(), entry.preserve_names)?;
    println!("ports:");
    let file = dir.path().join(format!("{}.sv", entry.name));
    let text = fs::read_to_string(&file)
        .map_err(|error| format!("cannot read {}: {error}", file.display()))?;
    for port in ports::parse(&text) {
        println!(
            "  {:<12} {:<4} {:>4}",
            port.name,
            port.dir.name(),
            port.width
        );
    }
    Ok(())
}

fn generate(name: &str, rest: &[String]) -> Result<(), String> {
    let entry = registry::lookup(name)?;
    let values = ParamValues::parse(rest)?;
    require_params(&entry, &values)?;
    let out = match values.get("out") {
        Some(text) => resolve_path(text)?,
        None => default_dir(entry.name)?,
    };
    let circuit = (entry.build)(&values)?;
    elaborate::dump(&circuit, entry.name, &out, entry.preserve_names)?;
    check_module(&entry, &out)?;
    println!("generated {} -> {}", entry.name, out.display());
    Ok(())
}

fn export(name: &str, rest: &[String]) -> Result<(), String> {
    let entry = registry::lookup(name)?;
    let values = ParamValues::parse(rest)?;
    require_params(&entry, &values)?;
    let dest = match values.get("dest") {
        Some(text) => resolve_path(text)?,
        None => default_dir(entry.name)?,
    };
    let stage = TempDir::new(entry.name)?;
    let circuit = (entry.build)(&values)?;
    elaborate::dump(&circuit, entry.name, stage.path(), entry.preserve_names)?;
    check_module(&entry, stage.path())?;
    fs::create_dir_all(&dest)
        .map_err(|error| format!("cannot create {}: {error}", dest.display()))?;
    let mut written = Vec::new();
    let entries = fs::read_dir(stage.path())
        .map_err(|error| format!("cannot list {}: {error}", stage.path().display()))?;
    for item in entries {
        let item =
            item.map_err(|error| format!("cannot list {}: {error}", stage.path().display()))?;
        let path = item.path();
        if path.is_file() && path.extension().and_then(|ext| ext.to_str()) == Some("sv") {
            let stem = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .ok_or_else(|| format!("invalid file name {}", path.display()))?;
            let target = dest.join(format!("{stem}.v"));
            fs::copy(&path, &target).map_err(|error| {
                format!(
                    "cannot copy {} to {}: {error}",
                    path.display(),
                    target.display()
                )
            })?;
            written.push(target);
        }
    }
    written.sort();
    println!("exported {} -> {}", entry.name, dest.display());
    for path in written {
        let relative = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        println!("  {relative}");
    }
    Ok(())
}

fn require_params(entry: &Entry, values: &ParamValues) -> Result<(), String> {
    let missing: Vec<&str> = entry
        .params
        .iter()
        .map(|param| param.name)
        .filter(|name| !values.contains(name))
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "missing {} (try 'lab describe {}')",
            missing.join(", "),
            entry.name
        ))
    }
}

fn resolve_path(text: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(text);
    if path.is_absolute() {
        Ok(path)
    } else {
        std::env::current_dir()
            .map(|directory| directory.join(path))
            .map_err(|error| format!("cannot resolve '{text}': {error}"))
    }
}

fn default_dir(name: &str) -> Result<PathBuf, String> {
    std::env::current_dir()
        .map(|directory| directory.join("build").join("lab").join(name))
        .map_err(|error| format!("cannot resolve build/lab/{name}: {error}"))
}

fn check_module(entry: &Entry, out: &Path) -> Result<(), String> {
    let file = out.join(format!("{}.sv", entry.name));
    if !file.exists() {
        return Err(format!("no {} after elaboration", file.display()));
    }
    let text = fs::read_to_string(&file)
        .map_err(|error| format!("cannot read {}: {error}", file.display()))?;
    if ports::parse(&text).is_empty() {
        return Err(format!("{} has no parsable port list", file.display()));
    }
    Ok(())
}
