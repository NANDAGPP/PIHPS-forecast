//! The whole ingest step, and a summary of what it did.

use std::collections::HashSet;
use std::fmt;

use chrono::NaiveDate;
use pihps_core::Config;

use crate::IngestError;
use crate::clean::{CleanSeries, Status, clean};
use crate::parse::{Report, read_snapshot};
use crate::table::{to_frame, write_parquet};

/// How many days got each label. Counts calendar days, so weekends are part of `missing`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    pub series: usize,
    pub observed: usize,
    pub carried_forward: usize,
    pub outliers: usize,
    pub missing: usize,
    pub first: NaiveDate,
    pub last: NaiveDate,
}

impl Summary {
    /// `None` if there are no days to summarise.
    pub fn of(series: &[CleanSeries]) -> Option<Self> {
        let days = || series.iter().flat_map(|s| &s.days);
        let count = |status| days().filter(|day| day.status == status).count();
        Some(Self {
            series: series.len(),
            observed: count(Status::Observed),
            carried_forward: count(Status::CarriedForward),
            outliers: count(Status::Outlier),
            missing: count(Status::Missing),
            first: days().map(|day| day.date).min()?,
            last: days().map(|day| day.date).max()?,
        })
    }
}

impl fmt::Display for Summary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} series from {} to {}: {} observed, {} carried forward, {} outliers, {} missing",
            self.series,
            self.first,
            self.last,
            self.observed,
            self.carried_forward,
            self.outliers,
            self.missing
        )
    }
}

/// Reads the snapshot, cleans the configured commodities and writes the processed table.
pub fn run(config: &Config) -> Result<Summary, IngestError> {
    let reports = read_snapshot(&config.data.raw_dir)?;
    require_enough_items(&reports, config.holiday.min_items)?;
    let series = clean(&reports, config);
    for &commodity in &config.data.commodities {
        if !series.iter().any(|s| s.key.commodity == commodity) {
            return Err(IngestError::MissingCommodity(commodity));
        }
    }
    let summary =
        Summary::of(&series).ok_or_else(|| IngestError::NoData(config.data.raw_dir.clone()))?;
    write_parquet(&mut to_frame(&series)?, &config.data.processed_path)?;
    Ok(summary)
}

/// With fewer items, no province could ever be recognised as repeating its prices, and
/// holidays would silently pass as observations.
fn require_enough_items(reports: &[Report], needed: usize) -> Result<(), IngestError> {
    let items: HashSet<_> = reports.iter().map(|r| r.key.commodity).collect();
    let found = items.len();
    if found < needed {
        return Err(IngestError::TooFewItems { found, needed });
    }
    Ok(())
}
