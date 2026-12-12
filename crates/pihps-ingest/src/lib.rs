//! Turns the raw PIHPS snapshot into daily price series in which every price is labelled.

pub mod clean;
pub mod error;
pub mod parse;

pub use error::IngestError;
