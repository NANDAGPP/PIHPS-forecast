//! Cleans the committed fixtures and checks the result against their fault manifest.

// Clippy's `allow-unwrap-in-tests` does not reach helper functions of integration tests.
#![allow(clippy::unwrap_used)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use pihps_core::synthetic::faults::FaultKind;
use pihps_core::synthetic::fixtures::read_fixture_manifest;
use pihps_core::{Config, SeriesKey};
use pihps_ingest::clean::{CleanSeries, Status, clean};
use pihps_ingest::parse::read_snapshot;

const DEFAULT_CONFIG: &str = include_str!("../../../configs/default.toml");

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

fn cleaned_fixtures() -> Vec<CleanSeries> {
    let mut config = Config::from_toml_str(DEFAULT_CONFIG).unwrap();
    // The fixtures only hold 4 of the 21 items.
    config.holiday.min_items = 4;
    clean(&read_snapshot(&fixture_dir().join("raw")).unwrap(), &config)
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
