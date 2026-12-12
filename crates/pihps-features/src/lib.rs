//! Builds model features and targets from the processed price table.
//!
//! [`build_features`] is the only way to get them: training, backtesting and serving all
//! call it, so no second implementation can drift away from the first.
//!
//! The rule that everything here obeys: a feature of the origin day `t` uses only prices
//! dated `t` or earlier.

pub mod error;
mod input;
mod price;
#[cfg(test)]
mod test_table;

use pihps_core::Horizon;
use polars::prelude::{DataFrame, IntoLazy, col};

pub use error::FeatureError;

/// How many days before the origin the oldest price used by a feature lies. A table
/// covering the origin and this many days before it is enough to serve a forecast.
pub const LOOKBACK_DAYS: u16 = 364;

/// One output row per input row, in the same order: the row as a forecast origin.
///
/// `prices` is the table written by `pihps-ingest`. Within each series its rows must be
/// consecutive days. A feature that needs a missing price is null.
pub fn build_features(prices: &DataFrame, horizon: Horizon) -> Result<DataFrame, FeatureError> {
    input::check(prices)?;

    let mut columns = vec![
        col("commodity"),
        col("province"),
        col("date"),
        col("price_clean").alias("last_price"),
    ];
    columns.extend(price::features(horizon)?);
    Ok(prices.clone().lazy().select(columns).collect()?)
}
