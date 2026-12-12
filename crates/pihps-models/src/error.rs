//! What can go wrong while fitting or applying a model.

use std::path::PathBuf;

use polars::error::PolarsError;

#[derive(Debug, thiserror::Error)]
pub enum ModelError {
    #[error("column {0:?} contains a null; models cannot handle missing features")]
    Null(String),

    #[error("{rows} rows of features but {targets} targets")]
    TargetLength { rows: usize, targets: usize },

    #[error("no rows to fit a model on")]
    NoRows,

    #[error("the features differ from those the model was trained on")]
    OtherFeatures,

    #[error("the features lack the column {0:?}")]
    MissingColumn(String),

    #[error("fitting failed: {0}")]
    Fit(String),

    #[error("{}: {source}", path.display())]
    File {
        path: PathBuf,
        source: std::io::Error,
    },

    #[error(transparent)]
    Polars(#[from] PolarsError),
}
