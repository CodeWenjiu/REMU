use crate::{
    Args, DEFAULT_PC, Flow, Isa,
    cache::Cache,
    emit::{OutputArgs, write_sources},
    invalid,
    target::DesignTarget,
};
use clap::ValueEnum;
use nzea::Generator;
use nzea_macro::require;
use rtl_cache::{CacheAccess, CacheConfig};
use rtl_core::{NzeaCore, Xlen};
use rtl_fpga::ila::with_probes;
use rtl_sim::{
    SimCore, SimTile, dpi_sources, subject_designs, subject_dpi_sources, tile_dpi_sources,
};
use rtl_tile::{Memory, NzeaTile};
use serde_json::json;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

fn subject(output: &OutputArgs, clock_hz: u32) -> io::Result<()> {
    let dir = output
        .out_dir
        .as_deref()
        .ok_or_else(|| invalid("subject requires split output"))?;
    let (modules, stats) = rtl_common::stat::with_stats(|| subject_designs(clock_hz));
    let mut files = String::new();
    let mut trace: Option<nzea_trace::Trace> = None;
    for (name, design) in modules {
        output.emit_rtl(name, &design)?;
        match &mut trace {
            Some(all) => all.merge(design.trace())?,
            None => trace = Some(design.trace()),
        }
        files.push_str(&std::fs::read_to_string(dir.join("filelist.f"))?);
    }
    trace
        .ok_or_else(|| invalid("no subject designs"))?
        .write(dir)?;
    std::fs::write(dir.join("filelist.f"), files)?;
    stats.emit(dir, "BenchTimer")?;
    write_sources(dir, subject_dpi_sources())
}

fn append_hardfloat(dir: &Path) -> io::Result<()> {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/src/fp/hardfloat.nu");
    let status = Command::new("nu")
        .arg("-n")
        .arg(script)
        .arg(dir.join("FpIssue.sv"))
        .status()?;
    if !status.success() {
        return Err(io::Error::other(format!(
            "HardFloat assembly failed: {status}"
        )));
    }
    writeln!(
        std::fs::OpenOptions::new()
            .append(true)
            .open(dir.join("filelist.f"))?,
        "FpIssue.sv"
    )
}

fn clock_hz(args: &Args, board: bool) -> io::Result<u32> {
    if !board {
        return Ok(args.clock_hz.unwrap_or(50_000_000));
    }
    let mhz = args
        .clock_mhz
        .unwrap_or_else(|| f64::from(args.clock_hz.unwrap_or(100_000_000)) / 1e6);
    require!(
        (10.0..=800.0).contains(&mhz) && (mhz * 1000.0 - (mhz * 1000.0).round()).abs() <= 1e-6,
        invalid("invalid board frequency; use a whole number of kHz")
    );
    Ok((mhz * 1e6).round() as u32)
}

pub(super) fn generate(target: DesignTarget, args: Args) -> io::Result<()> {
    let isa = args.isa.to_possible_value().unwrap();
    let name = isa.get_name();
    let target_value = target.to_possible_value().unwrap();
    let target_name = target_value.get_name();
    let board = target == DesignTarget::Fpga;
    let sim = args.flow.map_or(
        matches!(target, DesignTarget::Core | DesignTarget::Tile) && !args.external_ram,
        |f| f == Flow::Verilator,
    );
    let clock_hz = clock_hz(&args, board)?;
    if sim {
        require!(
            !board && !args.external_ram,
            invalid("DPI requires a core or tile without external RAM")
        );
    }
    if sim || matches!(target, DesignTarget::Tile | DesignTarget::Subject) {
        require!(
            clock_hz >= rtl_platform::TIME_HZ,
            invalid("clock must be at least the 10 MHz CLINT rate")
        );
    }
    let board_name = args.board.as_deref().unwrap_or("lxb_artix7");
    let platform = if board {
        board_name
    } else {
        args.platform.as_deref().unwrap_or("yosys")
    };
    let mut output = args.output;
    if output.out_dir.is_none() && !output.stdout && !output.bytecode {
        output.out_dir = Some(
            if (args.workspace_layout || args.platform.is_some()) && !args.fast_boot {
                PathBuf::from("build")
                    .join(target_name)
                    .join(platform)
                    .join(name)
            } else if target == DesignTarget::Subject {
                PathBuf::from("build/rust/subject-rtl")
            } else {
                let suffix = if args.fast_boot {
                    "-fast-boot"
                } else if sim {
                    "-sim"
                } else {
                    ""
                };
                PathBuf::from("build/rust")
                    .join(name)
                    .join(format!("{target_name}{suffix}"))
            },
        );
    }
    if target == DesignTarget::Subject {
        args.policy.integer_only()?.validate(false, false)?;
        require!(
            matches!(args.isa, Isa::Riscv32i) && args.flow != Some(Flow::Yosys),
            invalid("subject is a split RV32I Verilator boundary")
        );
        return subject(&output, clock_hz);
    }

    let policy = args.policy.resolve(target, args.isa)?;
    let core = args
        .isa
        .core_config(policy, args.default_pc.unwrap_or(DEFAULT_PC));
    if board || core.has_f {
        require!(
            output.out_dir.is_some(),
            invalid("FPGA and HardFloat output require --out-dir for companion files")
        );
    }
    if !sim && (board || target == DesignTarget::Tile) {
        require!(
            core.xlen == Xlen::Rv32,
            invalid("hardware tile requires RV32 for UART")
        );
    }
    let alignment = if core.has_c { 2 } else { 4 };
    require!(
        core.reset_pc.is_multiple_of(alignment)
            && core.reset_pc <= (u64::MAX >> (64 - core.width())),
        invalid("reset PC must fit XLEN and respect instruction alignment")
    );
    let (icache, dcache) = if target == DesignTarget::Tile {
        let resolve = |flag: &str, cache: Cache| {
            cache
                .resolve(core.width())
                .map_err(|error| invalid(format!("{flag}: {error}")))
        };
        (
            resolve("--icache", args.icache.unwrap_or(Cache::ICACHE))?,
            resolve("--dcache", args.dcache.unwrap_or(Cache::DCACHE))?,
        )
    } else {
        (None, None)
    };
    let tcm = args.tcm.unwrap_or(false);
    let boot_baud = if args.fast_boot {
        clock_hz / 64
    } else {
        rtl_platform::LINE_HZ
    };
    let elaborate = || {
        with_probes(args.probes.as_deref().unwrap_or(""), || match target {
            DesignTarget::Subject => unreachable!(),
            DesignTarget::Core if sim => SimCore::new(core, clock_hz).elaborate(),
            DesignTarget::Fpga => rtl_fpga::BoardLogic {
                core,
                clock_hz,
                boot_baud,
            }
            .elaborate(),
            DesignTarget::Core => NzeaCore(core).elaborate(),
            DesignTarget::Tile if sim => SimTile {
                core,
                clock_hz,
                icache,
                dcache,
                tcm,
            }
            .elaborate(),
            DesignTarget::Tile => NzeaTile {
                core,
                clock_hz,
                icache,
                dcache,
                tcm,
                memory: if args.external_ram {
                    Memory::External {
                        bytes: 512 * 1024 * 1024,
                    }
                } else {
                    Memory::Local
                },
            }
            .elaborate(),
        })
    };
    let ((design, probes), stats) = if sim && output.out_dir.is_some() {
        rtl_common::stat::with_stats(elaborate)
    } else {
        (elaborate(), rtl_common::stat::StatTable::default())
    };
    output.emit(target_name, &design)?;
    if output.bytecode {
        return Ok(());
    }
    if let Some(dir) = &output.out_dir {
        if core.has_f {
            append_hardfloat(dir)?;
        }
        if board {
            rtl_fpga::pads::emit(dir, f64::from(clock_hz) / 1e6)
                .map_err(|e| io::Error::other(e.to_string()))?;
            probes.emit(dir)?;
        }
    }
    if sim {
        let sources = if target == DesignTarget::Tile {
            tile_dpi_sources(core.width())
        } else {
            dpi_sources(core.width())
        };
        if let Some(dir) = &output.out_dir {
            stats.emit(
                dir,
                if target == DesignTarget::Tile {
                    SimTile::NAME
                } else {
                    SimCore::NAME
                },
            )?;
            write_sources(dir, sources)?;
        } else {
            for (_, source) in sources {
                writeln!(io::stdout().lock(), "{source}")?;
            }
        }
    }
    if let Some(dir) = output.out_dir {
        if !sim && !board {
            let top = if target == DesignTarget::Tile {
                NzeaTile::NAME
            } else {
                NzeaCore::NAME
            };
            let schema = dir.join(format!("{top}{}", rtl_common::stat::FILE_SUFFIX));
            if let Err(error) = std::fs::remove_file(schema)
                && error.kind() != io::ErrorKind::NotFound
            {
                return Err(error);
            }
        }
        let cache = |config: CacheConfig| {
            let (access, write_policy) = match config.access {
                CacheAccess::ReadOnly => ("ReadOnly", None),
                CacheAccess::ReadWrite(policy) => ("ReadWrite", Some(format!("{policy:?}"))),
            };
            json!({
                "sets": config.sets, "ways": config.ways, "lineBytes": config.line_bytes,
                "replacement": format!("{:?}", config.replacement),
                "access": access, "writePolicy": write_policy,
            })
        };
        let mut resolved = json!({
            "generator": "nzea-rust", "target": target_name,
            "isa": name, "defaultPc": core.reset_pc,
            "clockHz": clock_hz, "flow": if sim { "verilator" } else { "yosys" },
            "keepPorts": output.keep_ports,
            "alu": format!("{:?}", policy.alu),
            "mul": core.has_m.then(|| format!("{:?}", policy.mul)),
            "div": core.has_m.then(|| format!("{:?}", policy.div)),
            "bypass": format!("{:?}", policy.bypass),
            "lsqDepth": policy.lsq_depth,
            "platform": platform,
            "profile": args.policy.profile_name(),
            "power": if policy.operand_isolation { "isolate" } else { "none" },
            "csrPath": if policy.per_entry_csr { "per-entry" } else { "sideband" },
            "mem": format!("sb{}:{}", policy.store_buffer_depth, if policy.lsu_format_in_lsu { "lsu" } else { "cq" }),
            "fpu": if policy.pipelined_fpu { "pipelined" } else { "serial" },
            "issue": "single",
            "front": if policy.ibuf_depth == 0 { "coupled".to_owned() } else { format!("ibuf{}", policy.ibuf_depth) },
            "bpu": args.policy.resolved_bpu(policy.bpu),
        });
        if target == DesignTarget::Tile || board {
            resolved["icache"] = json!(icache.map(cache));
            resolved["dcache"] = json!(dcache.map(cache));
            resolved["tcm"] = json!(tcm);
            resolved["externalRam"] = json!(board || args.external_ram);
        }
        if board {
            resolved["board"] = json!(board_name);
            resolved["bootBaud"] = json!(boot_baud);
            resolved["probes"] = json!(args.probes.as_deref().unwrap_or_default());
        }
        let mut file = std::fs::File::create(dir.join("resolved-config.json"))?;
        serde_json::to_writer_pretty(&mut file, &resolved)?;
        writeln!(file)?;
    }
    Ok(())
}
