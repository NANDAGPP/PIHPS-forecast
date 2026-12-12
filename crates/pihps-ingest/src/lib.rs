//! Turns the raw PIHPS snapshot into daily price series in which every price is labelled.
//!
//! [`run`] does all of it. Its stages can be used on their own:
//!
//! 1. [`parse`]: raw files to reports
//! 2. [`clean`](mod@clean): reports to labelled daily series
//! 3. [`table`]: series to a parquet file

pub mod clean;
pub mod error;
pub mod parse;
mod pipeline;
pub mod table;

pub use error::IngestError;
pub use pipeline::{Summary, run};
