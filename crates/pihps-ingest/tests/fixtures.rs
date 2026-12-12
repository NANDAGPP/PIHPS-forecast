//! Cleans the committed fixtures and checks the result against their fault manifest.

// Clippy's `allow-unwrap-in-tests` does not reach helper functions of integration tests.
#![allow(clippy::unwrap_used)]

use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use pihps_core::synthetic::faults::FaultKind;
use pihps_core::synthetic::fixtures::read_fixture_manifest;
use pihps_core::{Config, SeriesKey};
use pihps_ingest::IngestError;
use pihps_ingest::clean::{CleanSeries, Status, clean};
use pihps_ingest::parse::read_snapshot;
use pihps_ingest::table::to_frame;
use polars::prelude::{AnyValue, DataType, ParquetReader, SerReader};

const DEFAULT_CONFIG: &str = include_str!("../../../configs/default.toml");

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

fn fixture_config() -> Config {
    let mut config = Config::from_toml_str(DEFAULT_CONFIG).unwrap();
    // The fixtures only hold 4 of the 21 items.
    config.holiday.min_items = 4;
    config.data.raw_dir = fixture_dir().join("raw");
    config
}

fn cleaned_fixtures() -> Vec<CleanSeries> {
    let config = fixture_config();
    clean(&read_snapshot(&config.data.raw_dir).unwrap(), &config)
}

#[test]
fn every_manifest_fault_gets_its_status() {
    let mut expected: HashMap<(SeriesKey, NaiveDate), Status> = HashMap::new();
    for fault in read_fixture_manifest(&fixture_dir()).unwrap() {
        let key = SeriesKey {
            commodity: fault.commodity,
            province: fault.province,
        };
        let status = match fault.kind {
            FaultKind::Missing | FaultKind::LongGap => Status::Missing,
            FaultKind::TypoTimes10 => Status::Outlier,
            FaultKind::CarriedForward => Status::CarriedForward,
        };
        expected.insert((key, fault.date), status);
    }

    let cleaned = cleaned_fixtures();
    assert_eq!(cleaned.len(), 4 * 12);
    for series in &cleaned {
        for day in &series.days {
            let without_fault = match day.price {
                Some(_) => Status::Observed,
                None => Status::Missing,
            };
            let expected = expected
                .remove(&(series.key, day.date))
                .unwrap_or(without_fault);
            assert_eq!(day.status, expected, "{:?} on {}", series.key, day.date);
        }
    }
    assert!(expected.is_empty(), "never reached: {expected:?}");
}

#[test]
fn isolated_quiet_province_stays_observed() {
    let quiet_day: NaiveDate = "2023-03-15".parse().unwrap();
    let cleaned = cleaned_fixtures();
    let lampung = cleaned
        .iter()
        .filter(|s| s.key.province.as_str() == "lampung");
    let mut checked = 0;
    for series in lampung {
        let index = series
            .days
            .iter()
            .position(|d| d.date == quiet_day)
            .unwrap();
        assert_eq!(series.days[index].price, series.days[index - 1].price);
        assert_eq!(series.days[index].status, Status::Observed);
        checked += 1;
    }
    assert_eq!(checked, 4);
}

#[test]
fn parquet_round_trips_with_the_documented_schema() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = fixture_config();
    // The folder does not exist yet, as after a fresh clone.
    config.data.processed_path = dir.path().join("processed/prices.parquet");
    let summary = pihps_ingest::run(&config).unwrap();

    let file = File::open(&config.data.processed_path).unwrap();
    let frame = ParquetReader::new(file).finish().unwrap();
    let schema: Vec<_> = frame
        .schema()
        .iter()
        .map(|(name, dtype)| (name.to_string(), dtype.clone()))
        .collect();
    let documented = [
        ("date", DataType::Date),
        ("commodity", DataType::String),
        ("province", DataType::String),
        ("price", DataType::Float64),
        ("price_clean", DataType::Float64),
        ("status", DataType::String),
    ];
    assert_eq!(
        schema,
        documented.map(|(name, dtype)| (name.to_owned(), dtype))
    );
    assert!(frame.equals_missing(&to_frame(&cleaned_fixtures()).unwrap()));

    assert_eq!(summary.series, 48);
    let labelled = summary.observed + summary.carried_forward + summary.outliers + summary.missing;
    assert_eq!(labelled, frame.height());
    assert_eq!((summary.carried_forward, summary.outliers), (200, 9));
    assert_eq!(summary.first, "2022-01-03".parse().unwrap());
    assert_eq!(summary.last, "2023-06-30".parse().unwrap());
}

#[test]
fn rows_match_the_cleaned_days() {
    let cleaned = cleaned_fixtures();
    let series = &cleaned[1];
    let frame = to_frame(&cleaned[..2]).unwrap();
    // The last day of the second series.
    let last = frame.height() - 1;
    let row: Vec<_> = frame
        .columns()
        .iter()
        .map(|c| c.get(last).unwrap())
        .collect();
    let day = series.days[series.days.len() - 1];

    let days_since_1970 = (day.date - NaiveDate::default()).num_days();
    assert_eq!(row[0], AnyValue::Date(days_since_1970.try_into().unwrap()));
    assert_eq!(row[1], AnyValue::String(series.key.commodity.as_str()));
    assert_eq!(row[2], AnyValue::String(series.key.province.as_str()));
    assert_eq!(row[3], AnyValue::Float64(day.price.unwrap()));
    assert_eq!(row[4], AnyValue::Float64(day.price_clean.unwrap()));
    assert_eq!(row[5], AnyValue::String("observed"));
}

#[test]
fn configured_commodity_without_prices_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = fixture_config();
    config.data.processed_path = dir.path().join("prices.parquet");
    let absent = "gula_pasir_lokal".parse().unwrap();
    config.data.commodities.push(absent);

    let error = pihps_ingest::run(&config).unwrap_err();
    assert!(matches!(error, IngestError::MissingCommodity(c) if c == absent));
    assert!(!config.data.processed_path.exists());
}

#[test]
fn too_few_items_for_the_holiday_rule_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = fixture_config();
    config.data.processed_path = dir.path().join("prices.parquet");
    config.holiday.min_items = 5;

    let error = pihps_ingest::run(&config).unwrap_err();
    assert!(matches!(
        error,
        IngestError::TooFewItems {
            found: 4,
            needed: 5
        }
    ));
}
