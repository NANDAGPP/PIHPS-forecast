//! Features computed from past prices.
//!
//! All of them are differences of log prices, so a province where everything costs twice
//! as much gets the same features and can share a model.

use std::f64::consts::E;

use pihps_core::Horizon;
use polars::prelude::{Expr, PolarsResult, RollingOptionsFixedWindow, col, lit};

use crate::LOOKBACK_DAYS;

const RETURN_LAGS: [u16; 5] = [1, 7, 14, 28, 91];
const MEAN_WINDOWS: [usize; 3] = [7, 28, 91];
const VOLATILITY_WINDOWS: [usize; 2] = [7, 28];
/// 52 weeks rather than 365 days, so the day of the week matches.
const YEAR_DAYS: u16 = LOOKBACK_DAYS;

/// The features in the order [`features`] returns them.
pub(crate) fn names() -> Vec<String> {
    let returns = RETURN_LAGS.map(|lag| format!("return_{lag}"));
    let means = MEAN_WINDOWS.map(|window| format!("vs_mean_{window}"));
    let volatilities = VOLATILITY_WINDOWS.map(|window| format!("volatility_{window}"));
    let others = ["vs_provinces", "year_ago", "seasonal_naive_364"].map(str::to_owned);
    [&returns[..], &means, &volatilities, &others].concat()
}

/// One named expression per feature, for a table whose series are consecutive days.
pub(crate) fn features(horizon: Horizon) -> PolarsResult<Vec<Expr>> {
    let mut features = Vec::new();
    for lag in RETURN_LAGS {
        let change = log_price() - days_ago(log_price(), lag);
        features.push(per_series(change)?.alias(format!("return_{lag}")));
    }
    for window in MEAN_WINDOWS {
        let mean = col("price_clean").rolling_mean(complete_window(window));
        let distance = log_price() - mean.log(lit(E));
        features.push(per_series(distance)?.alias(format!("vs_mean_{window}")));
    }
    for window in VOLATILITY_WINDOWS {
        let daily_return = log_price() - days_ago(log_price(), 1);
        let deviation = daily_return.rolling_std(complete_window(window));
        features.push(per_series(deviation)?.alias(format!("volatility_{window}")));
    }

    let national = log_price().median().over([col("commodity"), col("date")])?;
    features.push((log_price() - national).alias("vs_provinces"));

    let year_ago = log_price() - days_ago(log_price(), YEAR_DAYS);
    features.push(per_series(year_ago)?.alias("year_ago"));

    // The price one year before the target date. No horizon reaches a year, so it is
    // always in the past.
    let seasonal = days_ago(log_price(), YEAR_DAYS - horizon.days()) - log_price();
    features.push(per_series(seasonal)?.alias("seasonal_naive_364"));
    Ok(features)
}

pub(crate) fn log_price() -> Expr {
    col("price_clean").log(lit(E))
}

/// Evaluates `expression` within each series, so nothing crosses from one into another.
pub(crate) fn per_series(expression: Expr) -> PolarsResult<Expr> {
    expression.over([col("commodity"), col("province")])
}

/// Rows are consecutive days, so a lag in rows is a lag in days.
fn days_ago(expression: Expr, days: u16) -> Expr {
    expression.shift(lit(i64::from(days)))
}

/// The `days` rows up to and including the current one; null if any of them is null.
fn complete_window(days: usize) -> RollingOptionsFixedWindow {
    RollingOptionsFixedWindow {
        window_size: days,
        min_periods: days,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use crate::build_features;
    use crate::test_table::{CHILI, RICE, Row, assert_close, series, table, value};
    use pihps_core::Horizon;
    use polars::prelude::DataFrame;

    const START: &str = "2022-01-01";
    const EXACT: f64 = 1e-9;

    /// Features at the shortest horizon, for columns that do not depend on it.
    fn features(rows: &[Row]) -> DataFrame {
        build_features(&table(rows), Horizon::all()[0]).unwrap()
    }

    /// 1% growth a day, in log terms.
    fn steady_growth(days: i32) -> impl Iterator<Item = f64> {
        (0..days).map(|day| 1000.0 * (0.01 * f64::from(day)).exp())
    }

    #[test]
    fn features_of_steady_growth() {
        let prices = table(&series(CHILI, "aceh", START, steady_growth(400)));
        for horizon in Horizon::all() {
            let frame = build_features(&prices, horizon).unwrap();
            let last = |column: &str| value(&frame, column, 399);

            for lag in [1, 7, 14, 28, 91] {
                assert_close(last(&format!("return_{lag}")), 0.01 * f64::from(lag), EXACT);
            }
            for window in [7, 28, 91] {
                let days = (0..window).map(|j| (-0.01 * f64::from(j)).exp());
                let mean = days.sum::<f64>() / f64::from(window);
                assert_close(last(&format!("vs_mean_{window}")), -mean.ln(), EXACT);
            }
            assert_close(last("volatility_7"), 0.0, EXACT);
            assert_close(last("volatility_28"), 0.0, EXACT);
            assert_close(last("year_ago"), 3.64, EXACT);
            let seasonal = 0.01 * (f64::from(horizon.days()) - 364.0);
            assert_close(last("seasonal_naive_364"), seasonal, EXACT);
            assert_close(last("last_price"), 1000.0 * 3.99_f64.exp(), 1e-6);
        }
    }

    #[test]
    fn volatility_is_a_sample_standard_deviation() {
        // Returns alternate between +2% and -2%.
        let prices = (0..40).map(|day| {
            if day % 2 == 0 {
                1000.0
            } else {
                1000.0 * 0.02_f64.exp()
            }
        });
        let frame = features(&series(CHILI, "aceh", START, prices));
        assert_close(value(&frame, "volatility_7", 39), 0.021_380_9, 1e-6);
    }

    #[test]
    fn provinces_are_compared_with_their_median() {
        let rows = [
            series(CHILI, "aceh", START, [1000.0; 3]),
            series(CHILI, "bali", START, [2000.0; 3]),
            series(CHILI, "riau", START, [4000.0; 3]),
            series(RICE, "aceh", START, [50.0; 3]),
        ]
        .concat();
        let frame = features(&rows);
        let expected = [-2.0_f64.ln(), 0.0, 2.0_f64.ln(), 0.0];
        for (series, expected) in expected.into_iter().enumerate() {
            assert_close(value(&frame, "vs_provinces", 3 * series), expected, EXACT);
        }
    }

    #[test]
    fn early_rows_lack_long_features() {
        let frame = features(&series(CHILI, "aceh", START, steady_growth(400)));
        for (column, first_row) in [
            ("return_1", 1),
            ("return_7", 7),
            ("return_91", 91),
            ("vs_mean_7", 6),
            ("vs_mean_91", 90),
            ("volatility_7", 7),
            ("volatility_28", 28),
            ("year_ago", 364),
            // One day less, because the horizon is 1.
            ("seasonal_naive_364", 363),
        ] {
            assert_eq!(value(&frame, column, first_row - 1), None, "{column}");
            assert!(value(&frame, column, first_row).is_some(), "{column}");
        }
    }

    #[test]
    fn windows_touching_a_gap_are_null() {
        let mut rows = series(CHILI, "aceh", START, steady_growth(40));
        rows[20].price = None;
        let frame = features(&rows);
        for row in 20..=26 {
            assert_eq!(value(&frame, "vs_mean_7", row), None, "row {row}");
        }
        assert!(value(&frame, "vs_mean_7", 19).is_some());
        assert!(value(&frame, "vs_mean_7", 27).is_some());
        assert_eq!(value(&frame, "return_7", 27), None);
        // Days 20 and 21 have no return, so the first clean window covers 22 to 28.
        assert_eq!(value(&frame, "volatility_7", 27), None);
        assert!(value(&frame, "volatility_7", 28).is_some());
    }

    #[test]
    fn output_keeps_the_input_rows() {
        let rows = [
            series(RICE, "riau", START, steady_growth(5)),
            series(CHILI, "bali", START, steady_growth(4)),
            series(CHILI, "aceh", "2023-05-01", steady_growth(6)),
        ]
        .concat();
        let input = table(&rows);
        let output = features(&rows);
        let keys = ["commodity", "province", "date"];
        assert!(
            output
                .select(keys)
                .unwrap()
                .equals(&input.select(keys).unwrap())
        );
        let all = output.column("last_price").unwrap().f64().unwrap();
        assert!(all.iter().eq(rows.iter().map(|r| r.price)));
    }
}
