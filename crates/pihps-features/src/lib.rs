//! Builds model features and targets from the processed price table.
//!
//! [`build_features`] is the only way to get them: training, backtesting and serving all
//! call it, so no second implementation can drift away from the first.
//!
//! The rule that everything here obeys: a feature of the origin day `t` uses only prices
//! dated `t` or earlier.

mod calendar;
pub mod error;
mod input;
mod price;
mod target;
#[cfg(test)]
mod test_table;

use pihps_core::{Horizon, ProvinceId};
use polars::prelude::{
    DataFrame, DataType, Expr, IntoLazy, JoinArgs, JoinType, MaintainOrderJoin, col, lit,
};

pub use error::FeatureError;

/// How many days before the origin the oldest price used by a feature lies. A table
/// covering the origin and this many days before it is enough to serve a forecast.
pub const LOOKBACK_DAYS: u16 = 364;

/// What identifies a row, and the price its features and targets are relative to.
const ORIGIN_COLUMNS: [&str; 5] = ["commodity", "province", "date", "target_date", "last_price"];

/// One output row per input row, in the same order: the row as a forecast origin.
///
/// `prices` is the table written by `pihps-ingest`. Within each series its rows must be
/// consecutive days. A feature that needs a missing price is null; see [`complete_rows`].
/// The newest rows have features but no targets.
pub fn build_features(prices: &DataFrame, horizon: Horizon) -> Result<DataFrame, FeatureError> {
    input::check(prices)?;
    let calendar = calendar::features(prices, horizon)?;

    let mut computed = price::features(horizon)?;
    computed.extend(target::targets(horizon)?);
    computed.extend(ProvinceId::all().map(province_flag));
    computed.push(col("price_clean").alias("last_price"));

    let keep_row_order = JoinArgs {
        maintain_order: MaintainOrderJoin::Left,
        ..JoinArgs::new(JoinType::Left)
    };
    let output = ORIGIN_COLUMNS
        .map(str::to_owned)
        .into_iter()
        .chain(feature_columns())
        .chain(target::NAMES.map(str::to_owned));
    let features = prices
        .clone()
        .lazy()
        .with_columns(computed)
        .join(
            calendar.lazy(),
            [col("date")],
            [col("date")],
            keep_row_order,
        )
        .select(output.map(col).collect::<Vec<_>>())
        .collect()?;
    Ok(features)
}

/// The names of the features, in the order models receive them. They do not depend on the
/// data or the horizon.
pub fn feature_columns() -> Vec<String> {
    let mut names = price::names();
    names.extend(calendar::NAMES.map(str::to_owned));
    names.extend(ProvinceId::all().map(province_column));
    names
}

/// Only the rows a model can use: those with a last price and every feature. Their targets
/// may still be null.
pub fn complete_rows(features: &DataFrame) -> Result<DataFrame, FeatureError> {
    let mut required = feature_columns();
    required.push("last_price".to_owned());
    Ok(features.drop_nulls(Some(&required))?)
}

fn province_column(province: ProvinceId) -> String {
    format!("province_{province}")
}

/// 1 for rows of `province`, 0 for all others.
fn province_flag(province: ProvinceId) -> Expr {
    col("province")
        .eq(lit(province.as_str()))
        .cast(DataType::Float64)
        .alias(province_column(province))
}
