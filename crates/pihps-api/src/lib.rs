//! Serves the forecasts over HTTP.
//!
//! All forecasts are computed once at startup, because the newest prices only change when
//! the service is restarted with new data. A request is then a lookup.

pub mod forecasts;
mod routes;
mod server;

pub use forecasts::{ForecastTable, StartupError};
pub use routes::router;
pub use server::serve;
