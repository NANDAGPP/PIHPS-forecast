//! Walk-forward evaluation.
//!
//! 1. [`samples`]: the rows a model can learn from or be scored on
//! 2. [`training`]: fitting a model with only what was known at a cutoff
//! 3. [`backtest`](mod@backtest): doing that repeatedly through time
//! 4. [`metrics`], [`significance`], [`intervals`]: judging the forecasts
//! 5. [`evaluation`]: all of it, for every commodity and horizon

pub mod backtest;
pub mod error;
pub mod evaluation;
pub mod intervals;
pub mod metrics;
pub mod samples;
pub mod significance;
pub mod training;

pub use error::EvalError;
pub use evaluation::{Evaluation, evaluate};
