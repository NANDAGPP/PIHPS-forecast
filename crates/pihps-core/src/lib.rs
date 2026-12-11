//! Shared domain types, calendar, configuration and synthetic test data for PIHPS forecasting.

pub mod calendar;
pub mod catalog;
pub mod config;
pub mod error;
pub mod horizon;

pub use catalog::{CommodityId, Level, ProvinceId, SeriesKey};
pub use config::Config;
pub use error::CoreError;
pub use horizon::Horizon;
