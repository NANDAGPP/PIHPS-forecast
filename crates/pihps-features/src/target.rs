//! What a model learns to predict: the log change from the origin to the target date.

use std::f64::consts::E;

use pihps_core::Horizon;
use polars::prelude::{Expr, NULL, PolarsResult, col, lit, when};

use crate::price::{log_price, per_series};

pub(crate) const NAMES: [&str; 2] = ["target", "target_incl_carried"];

/// `target` exists only where the target day has a genuine report. Models are trained and
/// scored on it. `target_incl_carried` also accepts repeated holiday prices, to report how
/// much leaving them out matters.
pub(crate) fn targets(horizon: Horizon) -> PolarsResult<[Expr; 2]> {
    let is = |status: &str| col("status").eq(lit(status));
    let [target, incl_carried] = NAMES;
    Ok([
        change_to(is("observed"), horizon)?.alias(target),
        change_to(is("observed").or(is("carried_forward")), horizon)?.alias(incl_carried),
    ])
}

/// The log change to the published price on the target day, if that day is `accepted`.
fn change_to(accepted: Expr, horizon: Horizon) -> PolarsResult<Expr> {
    let price = when(accepted).then(col("price")).otherwise(lit(NULL));
    let days_ahead = -i64::from(horizon.days());
    per_series(price.log(lit(E)).shift(lit(days_ahead)) - log_price())
}

#[cfg(test)]
mod tests {
    use crate::test_table::{CHILI, RICE, assert_close, series, table, value};
    use crate::{build_features, complete_rows};
    use pihps_core::Horizon;

    #[test]
    fn target_needs_an_observed_price() {
        for (status, is_target, is_target_incl_carried) in [
            ("observed", true, true),
            ("carried_forward", false, true),
            ("outlier", false, false),
            ("missing", false, false),
        ] {
            let mut rows = series(CHILI, "aceh", "2022-01-01", [1000.0, 1100.0]);
            rows[1].status = status;
            let frame = build_features(&table(&rows), Horizon::all()[0]).unwrap();

            let growth = 1.1_f64.ln();
            for (column, present) in [
                ("target", is_target),
                ("target_incl_carried", is_target_incl_carried),
            ] {
                match value(&frame, column, 0) {
                    Some(target) if present => assert_close(Some(target), growth, 1e-12),
                    other => assert!(other.is_none() && !present, "{status} {column}: {other:?}"),
                }
            }
        }
    }

    #[test]
    fn newest_rows_have_features_but_no_target() {
        let prices = || (0..400).map(|day| 1000.0 + f64::from(day));
        let rows = [
            series(RICE, "aceh", "2022-01-01", prices()),
            series(CHILI, "aceh", "2022-01-01", prices()),
        ]
        .concat();
        for horizon in Horizon::all() {
            let frame = build_features(&table(&rows), horizon).unwrap();
            let newest = 400 - usize::from(horizon.days());
            for first_row in [0, 400] {
                for column in ["target", "target_incl_carried"] {
                    let target = |day| value(&frame, column, first_row + day);
                    assert!(target(newest - 1).is_some(), "{column}, h = {horizon}");
                    assert!((newest..400).all(|day| target(day).is_none()));
                }
            }
            // 364 days of history are needed, so 36 origins remain in each series.
            let complete = complete_rows(&frame).unwrap();
            assert_eq!(complete.height(), 2 * 36);
            assert_eq!(value(&complete, "last_price", 35), Some(1399.0));
        }
    }
}
