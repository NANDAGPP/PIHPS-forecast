//! Small processed-price tables for unit tests.

use chrono::NaiveDate;
use polars::prelude::{DataFrame, df};

/// One row of the processed table. `price` fills both `price` and `price_clean`.
#[derive(Clone)]
pub struct Row {
    pub commodity: &'static str,
    pub province: &'static str,
    pub date: NaiveDate,
    pub price: Option<f64>,
    pub status: &'static str,
}

pub const CHILI: &str = "cabai_merah_keriting";
pub const RICE: &str = "beras_kualitas_medium_i";

pub fn date(text: &str) -> NaiveDate {
    text.parse().unwrap()
}

/// One observed price per day, from `start` on.
pub fn series(
    commodity: &'static str,
    province: &'static str,
    start: &str,
    prices: impl IntoIterator<Item = f64>,
) -> Vec<Row> {
    date(start)
        .iter_days()
        .zip(prices)
        .map(|(date, price)| Row {
            commodity,
            province,
            date,
            price: Some(price),
            status: "observed",
        })
        .collect()
}

pub fn table(rows: &[Row]) -> DataFrame {
    let price: Vec<_> = rows.iter().map(|r| r.price).collect();
    df!(
        "date" => rows.iter().map(|r| r.date).collect::<Vec<_>>(),
        "commodity" => rows.iter().map(|r| r.commodity).collect::<Vec<_>>(),
        "province" => rows.iter().map(|r| r.province).collect::<Vec<_>>(),
        "price" => &price,
        "price_clean" => &price,
        "status" => rows.iter().map(|r| r.status).collect::<Vec<_>>(),
    )
    .unwrap()
}

/// The number in one cell; `None` for null.
pub fn value(frame: &DataFrame, column: &str, row: usize) -> Option<f64> {
    frame.column(column).unwrap().f64().unwrap().get(row)
}

pub fn assert_close(actual: Option<f64>, expected: f64, tolerance: f64) {
    let close = actual.is_some_and(|a| (a - expected).abs() <= tolerance);
    assert!(close, "expected {expected}, got {actual:?}");
}
