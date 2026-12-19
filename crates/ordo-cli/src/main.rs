//! The `ordo` binary.

use clap::Parser;

/// ordo: local pipelines and approved blocks.
#[derive(Parser)]
#[command(name = "ordo", version, about)]
struct Cli {}

fn main() {
    let _ = Cli::parse();
}
