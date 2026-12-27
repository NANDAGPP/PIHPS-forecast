//! The HTTP interface.

use std::collections::BTreeSet;
use std::sync::Arc;

use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use chrono::{NaiveDate, Utc};
use pihps_core::{CommodityId, CoreError, Horizon, ProvinceId};
use serde::{Deserialize, Serialize};
use tower_http::trace::{DefaultMakeSpan, DefaultOnResponse, TraceLayer};
use tracing::Level;

use crate::forecasts::{Forecast, LookupError};
use crate::site::PAGE_FILE;
use crate::{ForecastTable, Site};

/// Everything the service answers with.
pub struct Service {
    pub table: ForecastTable,
    pub site: Site,
}

type Shared = State<Arc<Service>>;

pub fn router(service: Arc<Service>) -> Router {
    // One line per request: what was asked, the status and how long it took.
    let log_requests = TraceLayer::new_for_http()
        .make_span_with(DefaultMakeSpan::new().level(Level::INFO))
        .on_request(())
        .on_eos(())
        .on_response(DefaultOnResponse::new().level(Level::INFO));
    Router::new()
        .route("/", get(page))
        .route("/data/{*path}", get(page_data))
        .route("/forecast", get(forecast))
        .route("/health", get(health))
        .route("/metadata", get(metadata))
        .fallback(unknown_path)
        .layer(log_requests)
        .with_state(service)
}

async fn page(State(service): Shared) -> Result<Html<String>, ApiError> {
    let page = service.site.get(PAGE_FILE).ok_or_else(not_found)?;
    Ok(Html(page.to_owned()))
}

async fn page_data(
    State(service): Shared,
    Path(path): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let file = service.site.get(&format!("data/{path}"));
    let content = file.ok_or_else(not_found)?.to_owned();
    Ok(([(header::CONTENT_TYPE, "application/json")], content))
}

#[derive(Deserialize)]
struct ForecastQuery {
    commodity: String,
    province: String,
    horizon: u16,
}

#[derive(Serialize)]
struct ForecastResponse {
    #[serde(flatten)]
    forecast: Forecast,
    /// How old the newest price is today. A large number means the service needs new data.
    data_staleness_days: i64,
}

async fn forecast(
    State(service): Shared,
    query: Result<Query<ForecastQuery>, QueryRejection>,
) -> Result<Json<ForecastResponse>, ApiError> {
    let Query(query) = query?;
    let commodity: CommodityId = query.commodity.parse()?;
    let province: ProvinceId = query.province.parse()?;
    let horizon = Horizon::try_from(query.horizon)?;
    let forecast = service.table.get(commodity, province, horizon)?.clone();
    Ok(Json(ForecastResponse {
        data_staleness_days: staleness_days(forecast.origin_date),
        forecast,
    }))
}

#[derive(Serialize)]
struct Health {
    status: &'static str,
    forecasts: usize,
    last_price_date: NaiveDate,
    data_staleness_days: i64,
}

async fn health(State(service): Shared) -> Json<Health> {
    let table = &service.table;
    Json(Health {
        status: "ok",
        forecasts: table.len(),
        last_price_date: table.last_price_date(),
        data_staleness_days: staleness_days(table.last_price_date()),
    })
}

#[derive(Serialize)]
struct Metadata {
    commodities: BTreeSet<CommodityId>,
    provinces: Vec<ProvinceId>,
    horizons: [Horizon; 4],
}

async fn metadata(State(service): Shared) -> Json<Metadata> {
    Json(Metadata {
        commodities: service.table.commodities(),
        provinces: ProvinceId::all().collect(),
        horizons: Horizon::all(),
    })
}

async fn unknown_path() -> ApiError {
    not_found()
}

fn not_found() -> ApiError {
    ApiError {
        status: StatusCode::NOT_FOUND,
        message: "unknown path; try /, /forecast, /health or /metadata".to_owned(),
    }
}

fn staleness_days(date: NaiveDate) -> i64 {
    (Utc::now().date_naive() - date).num_days()
}

/// Sent as `{"error": "..."}`.
struct ApiError {
    status: StatusCode,
    message: String,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = serde_json::json!({ "error": self.message });
        (self.status, Json(body)).into_response()
    }
}

impl From<QueryRejection> for ApiError {
    fn from(rejection: QueryRejection) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message: rejection.body_text(),
        }
    }
}

impl From<CoreError> for ApiError {
    fn from(error: CoreError) -> Self {
        let status = match error {
            CoreError::UnknownCommodity(_) | CoreError::UnknownProvince { .. } => {
                StatusCode::NOT_FOUND
            }
            _ => StatusCode::BAD_REQUEST,
        };
        Self {
            status,
            message: error.to_string(),
        }
    }
}

impl From<LookupError> for ApiError {
    fn from(error: LookupError) -> Self {
        let status = match error {
            LookupError::NoModel { .. } => StatusCode::NOT_FOUND,
            LookupError::NoRecentPrice { .. } => StatusCode::UNPROCESSABLE_ENTITY,
        };
        Self {
            status,
            message: error.to_string(),
        }
    }
}
