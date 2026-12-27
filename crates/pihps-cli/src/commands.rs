//! What each subcommand does.

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::time::Instant;

use anyhow::{Context, Result, ensure};
use chrono::Utc;
use pihps_api::site::{Accuracy, HISTORY_DAYS};
use pihps_api::{ForecastTable, ObservedPrices, Service, Site};
use pihps_core::Config;
use pihps_core::files::replace_atomically;
use pihps_eval::evaluate;
use pihps_eval::training::train_best;
use pihps_models::artifact::Artifacts;
use polars::prelude::{DataFrame, ParquetReader, SerReader};
use sha2::{Digest, Sha256};
use tracing_subscriber::EnvFilter;

use crate::predictions::{self, Batch};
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
        let kind = artifact.model.model.kind();
        println!("{} at {}: {kind}", artifact.commodity, artifact.horizon);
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

pub fn predict(config: &Config) -> Result<()> {
    let (prices, _) = read_prices(config)?;
    let table = forecast_table(config, &prices)?;
    let batch = Batch::new(&table, Utc::now().date_naive())?;
    match batch.save(&config.output.predictions_dir)? {
        Some(path) => println!(
            "logged {} forecasts in {}",
            batch.predictions.len(),
            path.display()
        ),
        None => println!(
            "forecasts from the prices of {} are already logged",
            batch.last_price_date
        ),
    }
    Ok(())
}

pub fn score(config: &Config) -> Result<()> {
    let (prices, _) = read_prices(config)?;
    let table = forecast_table(config, &prices)?;
    println!("mean absolute error of logged forecasts, in IDR");
    for accuracy in accuracy_and_prices(config, &prices, &table)?.0 {
        let name = accuracy.commodity.english_name();
        let waiting = accuracy.waiting;
        let result = accuracy.live.map_or_else(
            || "nothing to compare yet".to_owned(),
            |live| {
                format!(
                    "model {:.0}, naive {:.0}, over {} forecasts",
                    live.model_mae, live.naive_mae, live.forecasts
                )
            },
        );
        println!(
            "{name} at {}: {result}; {waiting} waiting",
            accuracy.horizon
        );
    }
    Ok(())
}

pub fn export(config: &Config, dir: &Path) -> Result<()> {
    let site = service(config)?.site;
    for (name, content) in site.files() {
        let path = dir.join(name);
        replace_atomically(&path, |file| file.write_all(content.as_bytes()))
            .with_context(|| format!("writing {}", path.display()))?;
    }
    println!("wrote {} files to {}", site.files().count(), dir.display());
    Ok(())
}

pub fn serve(config: &Config, address: &str) -> Result<()> {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let service = service(config)?;
    tokio::runtime::Runtime::new()?
        .block_on(pihps_api::serve(address, service))
        .with_context(|| format!("serving on {address}"))
}

fn service(config: &Config) -> Result<Service> {
    let (prices, _) = read_prices(config)?;
    let table = forecast_table(config, &prices)?;
    let (accuracy, observed) = accuracy_and_prices(config, &prices, &table)?;
    let site = Site::build(&table, &observed, &accuracy)?;
    Ok(Service { table, site })
}

fn forecast_table(config: &Config, prices: &DataFrame) -> Result<ForecastTable> {
    let artifacts = Artifacts::load(&config.output.artifacts_path)
        .context("loading the models; run `pihps train` first")?;
    let table = ForecastTable::build(prices, &artifacts, config.data.max_ffill_days)?;
    Ok(table)
}

/// Also returns the published prices that the comparison and the chart need.
fn accuracy_and_prices(
    config: &Config,
    prices: &DataFrame,
    table: &ForecastTable,
) -> Result<(Vec<Accuracy>, ObservedPrices)> {
    let report = Report::load(&config.output.reports_dir)?;
    let logged = predictions::load(&config.output.predictions_dir)?;
    let last = table.last_price_date();
    let first_target = logged.iter().map(|forecast| forecast.target_date).min();
    let first = first_target.unwrap_or(last).min(last - HISTORY_DAYS);
    let observed = ObservedPrices::since(prices, first)?;
    let accuracy = predictions::accuracy(&report.evaluations, &logged, &observed, last);
    Ok((accuracy, observed))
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
