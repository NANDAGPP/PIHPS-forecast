//! The `pihps` command.

mod commands;
mod report;

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use pihps_core::Config;

/// Forecasts daily Indonesian food prices.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// All settings of the pipeline.
    #[arg(long, global = true, default_value = "configs/default.toml")]
    config: PathBuf,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Turn the raw snapshot into the processed price table.
    Ingest,
    /// Evaluate every model by walking forward through history, and write the report.
    Backtest,
    /// Write the report again from the results of the last backtest.
    Report {
        /// Also update the results section of this Markdown file.
        #[arg(long)]
        readme: Option<PathBuf>,
    },
    /// Train the best model of the last backtest for each commodity and horizon.
    Train,
    /// Answer forecast requests over HTTP.
    Serve {
        #[arg(long, default_value = "127.0.0.1:8080")]
        address: String,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let config = load_config(&cli.config)?;
    match cli.command {
        Command::Ingest => commands::ingest(&config),
        Command::Backtest => commands::backtest(&config),
        Command::Report { readme } => commands::report(&config, readme.as_deref()),
        Command::Train => commands::train(&config),
        Command::Serve { address } => commands::serve(&config, &address),
    }
}

fn load_config(path: &Path) -> Result<Config> {
    Config::load(path).with_context(|| format!("loading the settings in {}", path.display()))
}
