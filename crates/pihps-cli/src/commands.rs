//! What each subcommand does.

use std::fs::{self, File};
use std::path::Path;
use std::time::Instant;

use anyhow::{Context, Result, ensure};
use pihps_api::ForecastTable;
use pihps_core::Config;
use pihps_eval::evaluate;
use pihps_eval::training::train_best;
use pihps_models::artifact::Artifacts;
use polars::prelude::{DataFrame, ParquetReader, SerReader};
use sha2::{Digest, Sha256};
use tracing_subscriber::EnvFilter;

use crate::report::Report;

pub fn ingest(config: &Config) -> Result<()> {
    let summary = pihps_ingest::run(config)?;
    println!("{summary}");
    println!("wrote {}", config.data.processed_path.display());
    Ok(())
}

pub fn backtest(config: &Config) -> Result<()> {
    let (prices, data_sha256) = read_prices(config)?;
    println!("evaluating every commodity and horizon, this takes some minutes");
    let start = Instant::now();
    let report = Report {
        data_sha256,
        protocol: config.evaluation.clone(),
        evaluations: evaluate(&prices, config)?,
    };
    report.save(&config.output.reports_dir)?;
    println!(
        "wrote {} after {:.0?}",
        config.output.reports_dir.display(),
        start.elapsed()
    );
    Ok(())
}

pub fn report(config: &Config, readme: Option<&Path>) -> Result<()> {
    let report = Report::load(&config.output.reports_dir)?;
    report.save(&config.output.reports_dir)?;
    if let Some(readme) = readme {
        report.update_readme(readme, &config.output.reports_dir)?;
        println!("updated {}", readme.display());
    }
    Ok(())
}

pub fn train(config: &Config) -> Result<()> {
    let (prices, data_sha256) = read_prices(config)?;
    let report = Report::load(&config.output.reports_dir)?;
    ensure!(
        report.data_sha256 == data_sha256,
        "the last backtest used other data; run `pihps backtest` first"
    );
    let models = train_best(&prices, &report.evaluations, config)?;
    for artifact in &models {
        println!(
            "{} at {}: {} (factor {})",
            artifact.commodity,
            artifact.horizon,
            artifact.model.model.kind(),
            artifact.model.factor
        );
    }
    let path = &config.output.artifacts_path;
    Artifacts {
        data_sha256,
        models,
    }
    .save(path)?;
    println!("wrote {}", path.display());
    Ok(())
}

pub fn serve(config: &Config, address: &str) -> Result<()> {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,tower_http=debug"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let (prices, _) = read_prices(config)?;
    let artifacts = Artifacts::load(&config.output.artifacts_path)
        .context("loading the models; run `pihps train` first")?;
    let table = ForecastTable::build(&prices, &artifacts, config.data.max_ffill_days)?;
    tokio::runtime::Runtime::new()?
        .block_on(pihps_api::serve(address, table))
        .with_context(|| format!("serving on {address}"))
}

/// The processed table and the hash of its file.
fn read_prices(config: &Config) -> Result<(DataFrame, String)> {
    let path = &config.data.processed_path;
    let context = || format!("reading {}; run `pihps ingest` first", path.display());
    let bytes = fs::read(path).with_context(context)?;
    let prices = ParquetReader::new(File::open(path)?)
        .finish()
        .with_context(context)?;
    let hash = Sha256::digest(&bytes);
    let hash = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok((prices, hash))
}
