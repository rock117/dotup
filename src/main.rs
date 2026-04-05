mod cli;
mod config;
mod detector;
mod sync;

use anyhow::Result;
use clap::Parser;

fn main() -> Result<()> {
    let cli = cli::Cli::parse();
    cli::run(cli.command)?;
    Ok(())
}
