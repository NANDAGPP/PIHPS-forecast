//! The error type shared by everything in `pihps-core`.

use std::path::PathBuf;

use chrono::NaiveDate;

/// Errors from catalog lookups, calendar queries and configuration.
///
/// Library crates expose typed errors (via `thiserror`) so callers can `match` on the
/// variant; binaries wrap them with context for the user.
#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error(
        "unknown commodity {0:?}; use an id like \"cabai_merah\" or a name like \"Cabai Merah\""
    )]
    UnknownCommodity(String),

    #[error("unknown PIHPS item code {0:?}; expected com_1 to com_21")]
    UnknownItemCode(String),

    #[error(
        "unknown province {input:?}; use an id like \"jawa_barat\" or a name like \"Jawa Barat\""
    )]
    UnknownProvince { input: String },

    #[error("unsupported horizon {0}; supported horizons are 1, 7, 14 and 28 days")]
    UnsupportedHorizon(u16),

    #[error(
        "date {0} needs an Islamic calendar event outside data/islamic_dates.csv; extend the table"
    )]
    OutsideCalendar(NaiveDate),

    #[error("invalid config: {0}")]
    InvalidConfig(String),

    #[error("invalid config: {0}")]
    ParseConfig(#[from] toml::de::Error),

    #[error("cannot read config {}: {source}", path.display())]
    ReadConfig {
        path: PathBuf,
        source: std::io::Error,
    },

    #[cfg(feature = "testutil")]
    #[error("cannot build synthetic data: {0}")]
    Synthetic(String),

    #[cfg(feature = "testutil")]
    #[error(transparent)]
    Io(#[from] std::io::Error),

    #[cfg(feature = "testutil")]
    #[error(transparent)]
    Xlsx(#[from] rust_xlsxwriter::XlsxError),

    #[cfg(feature = "testutil")]
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}
