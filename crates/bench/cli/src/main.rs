remu_macro::mod_prv!(collect, model, plot, svg);

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "bench", about = "Collect and plot benchmark scorecards")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
#[allow(clippy::large_enum_variant)]
enum Command {
    /// Turn a remu `stat json` document into an `nzea-bench/1` scorecard.
    Collect(collect::Args),
    /// Draw scorecards as SVG.
    Plot(plot::Args),
}

fn main() -> anyhow::Result<()> {
    match Cli::parse().command {
        Command::Collect(args) => collect::run(&args),
        Command::Plot(args) => plot::run(&args),
    }
}
