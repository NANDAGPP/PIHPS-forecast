//! Proves that no feature can see the future, and that serving gets the same features as
//! training.

use std::sync::LazyLock;

use crate::common::fixture_prices;
use chrono::{Days, NaiveDate};
use pihps_core::Horizon;
use pihps_features::{LOOKBACK_DAYS, build_features, complete_rows, feature_columns};
use polars::prelude::{BooleanChunked, Column, DataFrame};
use proptest::prelude::*;

static PRICES: LazyLock<DataFrame> = LazyLock::new(fixture_prices);

const FIRST_DAY: NaiveDate = NaiveDate::from_ymd_opt(2022, 1, 1).unwrap();
const LAST_DAY: NaiveDate = NaiveDate::from_ymd_opt(2023, 6, 30).unwrap();

const STATUSES: [&str; 4] = ["observed", "carried_forward", "outlier", "missing"];

/// What happens to one day: its prices are multiplied, or removed if `factor` is `None`.
#[derive(Debug, Clone)]
struct Change {
    factor: Option<f64>,
    status: &'static str,
}

fn any_change() -> impl Strategy<Value = Change> {
    let factor = prop_oneof![9 => (0.2..5.0).prop_map(Some), 1 => Just(None)];
    let status = prop::sample::select(&STATUSES[..]);
    (factor, status).prop_map(|(factor, status)| Change { factor, status })
}

fn dates(frame: &DataFrame) -> Vec<NaiveDate> {
    let dates = frame.column("date").unwrap().date().unwrap();
    dates.as_date_iter().map(Option::unwrap).collect()
}

/// Changes every row dated `from` or later, cycling through `changes`.
fn rewrite_from(from: NaiveDate, changes: &[Change]) -> DataFrame {
    let dates = dates(&PRICES);
    let change_of = |row: usize| (dates[row] >= from).then(|| &changes[row % changes.len()]);
    let mut changed = PRICES.clone();
    for name in ["price", "price_clean"] {
        let prices = PRICES.column(name).unwrap().f64().unwrap();
        let prices: Vec<_> = prices
            .iter()
            .enumerate()
            .map(|(row, price)| match change_of(row) {
                Some(change) => Some(price? * change.factor?),
                None => price,
            })
            .collect();
        changed
            .with_column(Column::new(name.into(), prices))
            .unwrap();
    }
    let statuses = PRICES.column("status").unwrap().str().unwrap();
    let statuses: Vec<_> = statuses
        .iter()
        .enumerate()
        .map(|(row, status)| change_of(row).map_or(status, |change| Some(change.status)))
        .collect();
    changed
        .with_column(Column::new("status".into(), statuses))
        .unwrap();
    changed
}

/// The first feature that differs on a row dated up to `cutoff`, if there is one. Values
/// are compared as bits, so the comparison is exact.
fn changed_feature(before: &DataFrame, after: &DataFrame, cutoff: NaiveDate) -> Option<String> {
    let known: BooleanChunked = dates(before).into_iter().map(|d| d <= cutoff).collect();
    let [before, after] = [before, after].map(|frame| frame.filter(&known).unwrap());
    let bits = |frame: &DataFrame, name: &str| -> Vec<Option<u64>> {
        let values = frame.column(name).unwrap().f64().unwrap();
        values.iter().map(|v| v.map(f64::to_bits)).collect()
    };
    let mut columns = feature_columns();
    columns.push("last_price".to_owned());
    columns
        .into_iter()
        .find(|name| bits(&before, name) != bits(&after, name))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Whatever happens after the cutoff, the features of every origin up to it stay
    /// bit-for-bit the same.
    #[test]
    fn features_never_use_the_future(
        horizon in prop::sample::select(Horizon::all().to_vec()),
        // Late enough for rows that have every feature, a year after the start.
        days_before_the_end in 1_u64..180,
        // A prime number of changes, so that they line up with no weekly pattern.
        changes in prop::collection::vec(any_change(), 97),
    ) {
        let cutoff = LAST_DAY - Days::new(days_before_the_end);
        let before = build_features(&PRICES, horizon).unwrap();
        let rewritten = rewrite_from(cutoff + Days::new(1), &changes);
        let after = build_features(&rewritten, horizon).unwrap();
        prop_assert_eq!(changed_feature(&before, &after, cutoff), None);
    }
}

/// Guards the test above: if its comparison were broken, this one would fail.
#[test]
fn the_leakage_test_can_fail() {
    let cutoff = LAST_DAY - Days::new(30);
    let double = Change {
        factor: Some(2.0),
        status: "observed",
    };
    let before = build_features(&PRICES, Horizon::all()[0]).unwrap();
    let rewritten = rewrite_from(cutoff, &[double]);
    let after = build_features(&rewritten, Horizon::all()[0]).unwrap();

    let the_day_before = cutoff - Days::new(1);
    assert_eq!(changed_feature(&before, &after, the_day_before), None);
    assert_eq!(
        changed_feature(&before, &after, cutoff).as_deref(),
        Some("return_1")
    );
}

#[test]
fn short_history_gives_the_same_features() {
    let first_needed = LAST_DAY - Days::new(LOOKBACK_DAYS.into());
    assert!(first_needed > FIRST_DAY, "otherwise nothing is cut off");
    let recent: BooleanChunked = dates(&PRICES)
        .into_iter()
        .map(|date| date >= first_needed)
        .collect();
    let recent = PRICES.filter(&recent).unwrap();

    for horizon in Horizon::all() {
        let newest = |prices: &DataFrame| {
            let features = complete_rows(&build_features(prices, horizon).unwrap()).unwrap();
            let is_newest: BooleanChunked = dates(&features)
                .into_iter()
                .map(|d| d == LAST_DAY)
                .collect();
            features.filter(&is_newest).unwrap()
        };
        let (training, serving) = (newest(&PRICES), newest(&recent));
        assert_eq!(serving.height(), 48, "every series has complete features");
        for name in feature_columns() {
            let [expected, actual] =
                [&training, &serving].map(|f| f.column(&name).unwrap().f64().unwrap());
            for (expected, actual) in expected.iter().zip(actual.iter()) {
                // Not exact: rolling sums accumulate rounding along a longer history.
                let difference = (expected.unwrap() - actual.unwrap()).abs();
                assert!(difference < 1e-9, "{name}: {expected:?} {actual:?}");
            }
        }
    }
}
