//! Sends requests to the router, without opening a port.

// Clippy's `allow-unwrap-in-tests` does not reach helper functions of integration tests.
#![allow(clippy::unwrap_used)]

use std::sync::{Arc, LazyLock};

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use chrono::NaiveDate;
use pihps_api::site::HISTORY_DAYS;
use pihps_api::{ForecastTable, ObservedPrices, Service, Site, router};
use pihps_core::synthetic::fixtures::fixture_spec;
use pihps_core::synthetic::prices::generate_daily;
use pihps_core::{CommodityId, Config, Horizon};
use pihps_eval::samples::Samples;
use pihps_eval::training::fit_at;
use pihps_models::ModelKind;
use pihps_models::artifact::{Artifact, Artifacts, Offsets};
use polars::prelude::{DataFrame, df};
use serde_json::{Value, json};
use tower::ServiceExt;

const CHILI: &str = "cabai_merah_keriting";
const LAST_DAY: &str = "2023-06-30";
const MAX_AGE_DAYS: u32 = 14;

/// Four items in twelve provinces. Lampung stopped reporting in May.
static PRICES: LazyLock<DataFrame> = LazyLock::new(|| {
    let stopped: NaiveDate = "2023-05-01".parse().unwrap();
    let (mut dates, mut commodities) = (Vec::new(), Vec::new());
    let (mut provinces, mut prices) = (Vec::new(), Vec::new());
    for series in generate_daily(&fixture_spec().unwrap()).unwrap() {
        for (date, price) in series.prices {
            if series.key.province.as_str() == "lampung" && date > stopped {
                break;
            }
            dates.push(date);
            commodities.push(series.key.commodity.as_str());
            provinces.push(series.key.province.as_str());
            prices.push(price);
        }
    }
    let status = vec!["observed"; dates.len()];
    df!(
        "date" => dates,
        "commodity" => commodities,
        "province" => provinces,
        "price" => &prices,
        "price_clean" => &prices,
        "status" => status,
    )
    .unwrap()
});

fn chili() -> CommodityId {
    CHILI.parse().unwrap()
}

/// A ridge model for chili a week ahead, and nothing else.
fn artifact() -> Artifact {
    let default = include_str!("../../../configs/default.toml");
    let mut config = Config::from_toml_str(default).unwrap().models;
    config.shrinkage_days = 30;
    let horizon = Horizon::try_from(7).unwrap();
    let samples = Samples::build(&PRICES, chili(), horizon).unwrap();
    let trained_until = LAST_DAY.parse().unwrap();
    Artifact {
        commodity: chili(),
        horizon,
        trained_until,
        model: fit_at(&samples, trained_until, ModelKind::Ridge, &config).unwrap(),
        intervals: vec![Offsets {
            level: 0.8,
            lower: -0.1,
            upper: 0.2,
        }],
    }
}

static SERVICE: LazyLock<Arc<Service>> = LazyLock::new(|| {
    let artifacts = Artifacts {
        data_sha256: String::new(),
        models: vec![artifact()],
    };
    let table = ForecastTable::build(&PRICES, &artifacts, MAX_AGE_DAYS).unwrap();
    let first_day = table.last_price_date() - HISTORY_DAYS;
    let observed = ObservedPrices::since(&PRICES, first_day).unwrap();
    let site = Site::build(&table, &observed, &[]).unwrap();
    Arc::new(Service { table, site })
});

async fn get_text(uri: &str) -> (StatusCode, String) {
    let request = Request::get(uri).body(Body::empty()).unwrap();
    let response = router(SERVICE.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    (status, String::from_utf8(body.to_vec()).unwrap())
}

async fn get(uri: &str) -> (StatusCode, Value) {
    let (status, body) = get_text(uri).await;
    (status, serde_json::from_str(&body).unwrap())
}

// Polars refuses to run inside a single-threaded runtime.
#[tokio::test(flavor = "multi_thread")]
async fn forecast_equals_what_the_evaluation_code_predicts() {
    let (status, body) =
        get("/forecast?commodity=cabai_merah_keriting&province=jawa_barat&horizon=7").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["origin_date"], LAST_DAY);
    assert_eq!(body["target_date"], "2023-07-07");
    assert_eq!(body["model"]["name"], "ridge");
    assert!(body["model"]["shrinkage_factor"].is_number());

    let artifact = artifact();
    let samples = Samples::build(&PRICES, chili(), artifact.horizon).unwrap();
    let row = (0..samples.len())
        .find(|&row| {
            samples.provinces[row].as_str() == "jawa_barat"
                && samples.origins[row] == artifact.trained_until
        })
        .unwrap();
    let change = artifact
        .model
        .predict(&samples.features.select(&[row]))
        .unwrap()[0];
    let last_price = samples.last_prices[row];
    let price = |change: f64| json!((last_price * change.exp()).round());
    assert_eq!(body["last_price"], json!(last_price));
    assert_eq!(body["forecast"], price(change));
    assert_eq!(
        body["intervals"],
        json!([{ "level": 0.8, "lower": price(change - 0.1), "upper": price(change + 0.2) }])
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn errors_have_a_status_and_an_explanation() {
    for (query, expected, explanation) in [
        (
            "commodity=kopi&province=bali&horizon=7",
            StatusCode::NOT_FOUND,
            "kopi",
        ),
        (
            "commodity=cabai_merah_keriting&province=atlantis&horizon=7",
            StatusCode::NOT_FOUND,
            "atlantis",
        ),
        // Known to the catalog, but without a model.
        (
            "commodity=gula_pasir_lokal&province=aceh&horizon=7",
            StatusCode::NOT_FOUND,
            "/metadata",
        ),
        (
            "commodity=cabai_merah_keriting&province=aceh&horizon=5",
            StatusCode::BAD_REQUEST,
            "1, 7, 14 and 28",
        ),
        (
            "commodity=cabai_merah_keriting&province=aceh&horizon=soon",
            StatusCode::BAD_REQUEST,
            "horizon",
        ),
        (
            "commodity=cabai_merah_keriting&province=aceh",
            StatusCode::BAD_REQUEST,
            "horizon",
        ),
        (
            "commodity=cabai_merah_keriting&province=aceh&horizon=28",
            StatusCode::NOT_FOUND,
            "no model",
        ),
        // Its newest price is two months old.
        (
            "commodity=cabai_merah_keriting&province=lampung&horizon=7",
            StatusCode::UNPROCESSABLE_ENTITY,
            "no recent price",
        ),
        // Never reported.
        (
            "commodity=cabai_merah_keriting&province=papua&horizon=7",
            StatusCode::UNPROCESSABLE_ENTITY,
            "no recent price",
        ),
    ] {
        let (status, body) = get(&format!("/forecast?{query}")).await;
        assert_eq!(status, expected, "{query}");
        let message = body["error"].as_str().unwrap();
        assert!(message.contains(explanation), "{query}: {message}");
    }
    assert_eq!(get("/prices").await.0, StatusCode::NOT_FOUND);
}

#[tokio::test(flavor = "multi_thread")]
async fn health_and_metadata_describe_the_service() {
    let (status, health) = get("/health").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(health["status"], "ok");
    assert_eq!(health["forecasts"], 11, "12 provinces, one without news");
    assert_eq!(health["last_price_date"], LAST_DAY);

    let (status, metadata) = get("/metadata").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(metadata["commodities"], json!([CHILI]));
    assert_eq!(metadata["provinces"].as_array().unwrap().len(), 34);
    assert_eq!(metadata["horizons"], json!([1, 7, 14, 28]));
}

#[tokio::test(flavor = "multi_thread")]
async fn page_gets_the_same_forecast_as_the_api() {
    let (status, page) = get_text("/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(page.starts_with("<!doctype html>"));

    let (_, index) = get("/data/index.json").await;
    assert_eq!(index["last_price_date"], LAST_DAY);
    assert_eq!(index["horizons"], json!([7]));
    assert_eq!(index["commodities"][0]["name"], "Curly red chili");

    let (status, series) = get("/data/cabai_merah_keriting/jawa_barat.json").await;
    assert_eq!(status, StatusCode::OK);
    let history = series["history"].as_array().unwrap();
    assert_eq!(history.last().unwrap()[0], LAST_DAY);
    assert!(history[0][0].as_str().unwrap() >= "2023-01-01", "180 days");

    let (_, mut forecast) =
        get("/forecast?commodity=cabai_merah_keriting&province=jawa_barat&horizon=7").await;
    forecast
        .as_object_mut()
        .unwrap()
        .remove("data_staleness_days");
    assert_eq!(series["forecasts"], json!([forecast]));

    // No recent price, so no file; and nothing outside the site can be read.
    for path in ["cabai_merah_keriting/lampung.json", "../index.html", "x"] {
        let (status, _) = get(&format!("/data/{path}")).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
}

#[test]
fn model_trained_on_other_features_stops_the_start() {
    let mut json = serde_json::to_value(artifact()).unwrap();
    json["model"]["model"]["feature_names"][0] = json!("renamed");
    let artifacts = Artifacts {
        data_sha256: String::new(),
        models: vec![serde_json::from_value(json).unwrap()],
    };
    let error = ForecastTable::build(&PRICES, &artifacts, MAX_AGE_DAYS).unwrap_err();
    assert!(error.to_string().contains("features differ"), "{error}");
}
