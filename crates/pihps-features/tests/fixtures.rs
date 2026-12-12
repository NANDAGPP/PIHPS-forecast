//! Builds features from the committed fixtures, through the real ingest code.

// Clippy's `allow-unwrap-in-tests` does not reach helper functions of integration tests.
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::{HashMap, HashSet};

use chrono::NaiveDate;
use common::{fixture_dir, fixture_prices};
use pihps_core::Horizon;
use pihps_core::synthetic::faults::FaultKind;
use pihps_core::synthetic::fixtures::read_fixture_manifest;
use pihps_features::{build_features, complete_rows, feature_columns};
use polars::prelude::{DataFrame, DataType};

/// Every row as (commodity, province, target date), with both targets.
type Targets = HashMap<(String, String, NaiveDate), (Option<f64>, Option<f64>)>;

fn targets(frame: &DataFrame) -> Targets {
    let text = |name: &str| frame.column(name).unwrap().str().unwrap();
    let number = |name: &str| frame.column(name).unwrap().f64().unwrap();
    let dates = frame.column("target_date").unwrap().date().unwrap();
    (0..frame.height())
        .zip(dates.as_date_iter())
        .map(|(row, date)| {
            let key = (
                text("commodity").get(row).unwrap().to_owned(),
                text("province").get(row).unwrap().to_owned(),
                date.unwrap(),
            );
            let target = number("target").get(row);
            (key, (target, number("target_incl_carried").get(row)))
        })
        .collect()
}

#[test]
fn faults_are_never_targets() {
    let manifest = read_fixture_manifest(&fixture_dir()).unwrap();
    for horizon in Horizon::all() {
        let frame = build_features(&fixture_prices(), horizon).unwrap();
        let targets = targets(&frame);
        for fault in &manifest {
            let key = (
                fault.commodity.to_string(),
                fault.province.to_string(),
                fault.date,
            );
            let (target, incl_carried) = targets[&key];
            assert_eq!(target, None, "{fault:?}");
            let carried = fault.kind == FaultKind::CarriedForward;
            assert_eq!(incl_carried.is_some(), carried, "{fault:?}");
        }
    }
}

#[test]
fn feature_columns_match_the_output() {
    let names = feature_columns();
    assert_eq!(names.len(), 53);
    assert_eq!(names.iter().collect::<HashSet<_>>().len(), 53);

    for horizon in Horizon::all() {
        let frame = build_features(&fixture_prices(), horizon).unwrap();
        let columns: Vec<_> = frame
            .get_column_names()
            .iter()
            .map(ToString::to_string)
            .collect();
        let others = ["commodity", "province", "date", "target_date", "last_price"];
        assert_eq!(columns[..5], others);
        assert_eq!(columns[5..58], names);
        assert_eq!(columns[58..], ["target", "target_incl_carried"]);
        for name in &names {
            assert_eq!(frame.column(name).unwrap().dtype(), &DataType::Float64);
        }
    }
}

#[test]
fn every_row_belongs_to_its_own_province() {
    let frame = build_features(&fixture_prices(), Horizon::all()[0]).unwrap();
    let provinces = frame.column("province").unwrap().str().unwrap();
    let flags: Vec<_> = feature_columns()
        .into_iter()
        .filter_map(|name| {
            let flags = frame.column(&name).unwrap().f64().unwrap().clone();
            Some((name.strip_prefix("province_")?.to_owned(), flags))
        })
        .collect();
    assert_eq!(flags.len(), 34);
    for row in 0..frame.height() {
        for (province, flag) in &flags {
            let expected = f64::from(provinces.get(row) == Some(province));
            assert_eq!(flag.get(row), Some(expected));
        }
    }
}

#[test]
fn complete_rows_have_finite_features() {
    for horizon in Horizon::all() {
        let frame = build_features(&fixture_prices(), horizon).unwrap();
        let complete = complete_rows(&frame).unwrap();
        assert!(complete.height() > 0 && complete.height() < frame.height());
        for name in feature_columns() {
            let column = complete.column(&name).unwrap().f64().unwrap();
            let finite = column.iter().all(|v| v.is_some_and(f64::is_finite));
            assert!(finite, "{name}");
        }
    }
}
