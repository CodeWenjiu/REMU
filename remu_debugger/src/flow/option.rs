use clap::builder::styling;
use remu_harness::HarnessOption;
use remu_isa::isa::IsaSpec;
use remu_types::{DifftestRef, Platform};
use std::path::PathBuf;

#[derive(clap::Parser, Debug, Clone)]
#[command(
    author,
    version,
    about,
    styles = styling::Styles::styled()
    .header(styling::AnsiColor::Green.on_default().bold())
    .usage(styling::AnsiColor::Green.on_default().bold())
    .literal(styling::AnsiColor::Blue.on_default().bold())
    .placeholder(styling::AnsiColor::Cyan.on_default())
)]
pub struct DebuggerOption {
    /// Harness Option
    #[command(flatten)]
    pub sim: HarnessOption,

    /// ISA Option
    #[arg(long, default_value = "riscv32i")]
    pub isa: IsaSpec,

    /// Platform (DUT simulator): remu, spike, nzea
    #[arg(long, default_value = "remu")]
    pub platform: Platform,

    /// Difftest Option
    #[arg(long, value_name = "REF")]
    pub difftest: Option<DifftestRef>,

    /// One processor per occurrence. `--node ELF` loads an image; a bare
    /// `--node` starts it without one. Memory/device options are shared.
    #[arg(
        long = "node",
        value_name = "ELF",
        num_args = 0..=1,
        default_missing_value = "",
        value_parser = parse_node_spec
    )]
    pub node: Vec<NodeSpec>,

    /// Batch mode: run --startup commands (or stdin until EOF), then quit.
    /// No implicit `continue`; use `continue` or `step N` in --startup to execute the program.
    #[arg(long)]
    pub batch: bool,

    /// Startup sequence: commands run at startup (tokens joined with spaces; e.g. --startup '{' state reg pc write 0x1000 '}').
    /// In `--batch` mode, executes the sequence then `quit`s; otherwise runs the sequence then drops into REPL.
    #[arg(long = "startup", value_name = "TOKEN", num_args = 1..)]
    pub startup: Vec<String>,
}

/// One simulated processor: its image, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeSpec {
    pub elf: Option<PathBuf>,
}

fn parse_node_spec(s: &str) -> Result<NodeSpec, String> {
    if s.is_empty() {
        return Ok(NodeSpec { elf: None });
    }
    let path = PathBuf::from(s);
    if path.is_file() {
        Ok(NodeSpec { elf: Some(path) })
    } else {
        Err(format!("File Does Not Exist or It is Not a File: '{s}'"))
    }
}

impl DebuggerOption {
    /// One harness option per `--node`; without `--node`, one processor with
    /// no image (the pre-multi-node default).
    pub(crate) fn harness_options(&self) -> Vec<HarnessOption> {
        if self.node.is_empty() {
            return vec![self.sim.clone()];
        }
        self.node
            .iter()
            .map(|node| {
                let mut opt = self.sim.clone();
                opt.sim.state.bus.elf = node.elf.clone();
                opt
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    const A: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    const B: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/lib.rs");

    #[test]
    fn node_options_expand_one_per_spec() {
        let opt = DebuggerOption::try_parse_from([
            "remu_debugger", "--node", A, "--node", B,
        ])
        .unwrap();

        let options = opt.harness_options();
        assert_eq!(options.len(), 2);
        assert_eq!(options[0].sim.state.bus.elf, Some(PathBuf::from(A)));
        assert_eq!(options[1].sim.state.bus.elf, Some(PathBuf::from(B)));
    }

    #[test]
    fn bare_node_adds_a_processor_without_an_image() {
        let opt = DebuggerOption::try_parse_from([
            "remu_debugger", "--node", A, "--node", "--node", B,
        ])
        .unwrap();

        assert_eq!(
            opt.node,
            vec![
                NodeSpec {
                    elf: Some(PathBuf::from(A))
                },
                NodeSpec { elf: None },
                NodeSpec {
                    elf: Some(PathBuf::from(B))
                },
            ]
        );
        let options = opt.harness_options();
        assert_eq!(options.len(), 3);
        assert_eq!(options[1].sim.state.bus.elf, None);
    }

    #[test]
    fn no_node_flag_creates_one_empty_processor() {
        let opt = DebuggerOption::try_parse_from(["remu_debugger"]).unwrap();

        let options = opt.harness_options();
        assert_eq!(options.len(), 1);
        assert_eq!(options[0].sim.state.bus.elf, None);
    }

    #[test]
    fn elf_flag_is_gone() {
        assert!(DebuggerOption::try_parse_from(["remu_debugger", "--elf", A]).is_err());
    }
}
