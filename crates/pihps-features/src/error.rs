//! What can go wrong while building features.

use chrono::NaiveDate;
use polars::error::PolarsError;

#[derive(Debug, thiserror::Error)]
pub enum FeatureError {
    /// Lags count rows, so a skipped or repeated day would silently shift every one.
    #[error("{series}: the row dated {date} does not follow the day before it")]
    NotConsecutive { series: String, date: NaiveDate },

    #[error(transparent)]
    Polars(#[from] PolarsError),
}
