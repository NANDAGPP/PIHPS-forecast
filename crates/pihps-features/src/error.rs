//! What can go wrong while building features.

use chrono::NaiveDate;
use pihps_core::CoreError;
use polars::error::PolarsError;

#[derive(Debug, thiserror::Error)]
pub enum FeatureError {
    /// Lags count rows, so a skipped or repeated day would silently shift every one.
    #[error("{series}: the row dated {date} does not follow the day before it")]
    NotConsecutive { series: String, date: NaiveDate },

    /// A province the catalog does not know, or a target date its calendar does not cover.
    #[error(transparent)]
    Core(#[from] CoreError),

    #[error(transparent)]
    Polars(#[from] PolarsError),
}
