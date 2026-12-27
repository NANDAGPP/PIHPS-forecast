//! Serves the forecasts over HTTP.
//!
//! All forecasts are computed once at startup, because the newest prices only change when
//! the service is restarted with new data. A request is then a lookup.

pub mod forecasts;
mod observed;
mod routes;
mod server;
pub mod site;

pub use forecasts::{ForecastTable, StartupError};
pub use observed::ObservedPrices;
pub use routes::{Service, router};
pub use server::serve;
pub use site::Site;
