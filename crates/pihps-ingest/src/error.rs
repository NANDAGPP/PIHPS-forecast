//! What can go wrong while ingesting the snapshot.

use std::path::PathBuf;

use chrono::NaiveDate;
use pihps_core::{CommodityId, SeriesKey};
use polars::error::PolarsError;

/// Every problem with a raw file names that file, so it can be found among thousands.
#[derive(Debug, thiserror::Error)]
pub enum IngestError {
    #[error("cannot read {}: {source}", path.display())]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },

    #[error("{} is not a PIHPS response: {source}", path.display())]
    Json {
        path: PathBuf,
        source: serde_json::Error,
    },

    #[error("{} holds prices of market type {price_type_id}, expected 1 (traditional)", path.display())]
    WrongMarket { path: PathBuf, price_type_id: u32 },

    #[error("{} is for the unknown item {code:?}", path.display())]
    UnknownItem { path: PathBuf, code: String },

    #[error("{} has a row for the unknown region {name:?}", path.display())]
    UnknownRegion { path: PathBuf, name: String },

    #[error("{} has the column {text:?} for {region}, expected a date like 31/12/2022", path.display())]
    BadDate {
        path: PathBuf,
        region: String,
        text: String,
    },

    #[error("{} has the unreadable price {text:?} for {region} on {date}", path.display())]
    BadPrice {
        path: PathBuf,
        region: String,
        date: NaiveDate,
        text: String,
    },

    #[error("two different prices for {} in {} on {date}", key.commodity, key.province)]
    Conflict { key: SeriesKey, date: NaiveDate },

    #[error("no prices found in {}; run scripts/fetch_data.sh", .0.display())]
    NoData(PathBuf),

    #[error("the snapshot has no prices for {0}, which is in data.commodities")]
    MissingCommodity(CommodityId),

    #[error(
        "the snapshot has {found} items, but detecting holidays needs at least {needed} \
         (holiday.min_items)"
    )]
    TooFewItems { found: usize, needed: usize },

    #[error("cannot build the price table: {0}")]
    Table(#[from] PolarsError),

    #[error("cannot write {}: {source}", path.display())]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
}
