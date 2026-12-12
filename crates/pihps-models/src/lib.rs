//! Baselines, ridge and gradient boosting behind one interface.
//!
//! Every model predicts a log change: `ln(price at the target date / last price)`. A
//! prediction of 0 is therefore the naive forecast "the price stays the same".

pub mod artifact;
pub mod error;
pub mod matrix;
pub mod model;
mod ridge;
pub mod shrink;

pub use error::ModelError;
pub use matrix::FeatureMatrix;
pub use model::{Model, ModelKind};
pub use shrink::ShrunkModel;
