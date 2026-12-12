//! What can go wrong during an evaluation.

use pihps_core::{CommodityId, CoreError, Horizon};
use pihps_features::FeatureError;
use pihps_models::ModelError;
use polars::error::PolarsError;

#[derive(Debug, thiserror::Error)]
pub enum EvalError {
    #[error(
        "{commodity} at {horizon} has too little history: no forecast origin is left after \
         the initial training period"
    )]
    TooShort {
        commodity: CommodityId,
        horizon: Horizon,
    },

    #[error(transparent)]
    Core(#[from] CoreError),

    #[error(transparent)]
    Features(#[from] FeatureError),

    #[error(transparent)]
    Model(#[from] ModelError),

    #[error(transparent)]
    Polars(#[from] PolarsError),
}
