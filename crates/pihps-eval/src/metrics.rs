//! Error measures on the price scale.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::backtest::Forecast;

/// Averaged within each province first, then over provinces, so that a province with more
/// reports does not count more.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Errors {
    /// Mean absolute error in IDR.
    pub mae: f64,
    /// Mean absolute percentage error.
    pub mape: f64,
    /// Symmetric percentage error, between 0 and 200.
    pub smape: f64,
}

#[derive(Default)]
struct Sums {
    count: usize,
    absolute: f64,
    relative: f64,
    symmetric: f64,
}

/// `None` if there is nothing to average.
pub fn errors<'a>(
    forecasts: impl IntoIterator<Item = &'a Forecast>,
    model: usize,
) -> Option<Errors> {
    let mut provinces: BTreeMap<_, Sums> = BTreeMap::new();
    for forecast in forecasts {
        let (actual, predicted) = (forecast.actual_price(), forecast.predicted_price(model));
        let error = (predicted - actual).abs();
        let sums = provinces.entry(forecast.province).or_default();
        sums.count += 1;
        sums.absolute += error;
        sums.relative += error / actual;
        sums.symmetric += 2.0 * error / (actual + predicted);
    }
    if provinces.is_empty() {
        return None;
    }
    let average = |sum: fn(&Sums) -> f64| {
        let means = provinces.values().map(|s| sum(s) / s.count as f64);
        means.sum::<f64>() / provinces.len() as f64
    };
    Some(Errors {
        mae: average(|s| s.absolute),
        mape: 100.0 * average(|s| s.relative),
        smape: 100.0 * average(|s| s.symmetric),
    })
}

/// How much smaller the error is than that of naive: 0.1 means 10% smaller, a negative
/// number means worse. `None` if naive makes no error at all.
pub fn skill(mae: f64, naive_mae: f64) -> Option<f64> {
    (naive_mae > 0.0).then(|| 1.0 - mae / naive_mae)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::backtest::Forecast;

    /// A forecast of naive and of a model that predicts `predicted`, from a price of 100.
    pub(crate) fn forecast(province: &str, predicted: f64, actual: f64) -> Forecast {
        let date = |s: &str| s.parse().unwrap();
        let change = (predicted / 100.0_f64).ln();
        Forecast {
            province: province.parse().unwrap(),
            origin: date("2022-01-10"),
            target_date: date("2022-01-11"),
            cutoff: date("2022-01-01"),
            last_price: 100.0,
            actual: (actual / 100.0_f64).ln(),
            is_carried: false,
            predictions: [0.0, change, change, change],
        }
    }

    fn assert_close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
    }

    #[test]
    fn errors_match_a_calculation_by_hand() {
        let errors = errors(&[forecast("bali", 110.0, 125.0)], 1).unwrap();
        assert_close(errors.mae, 15.0);
        assert_close(errors.mape, 12.0);
        assert_close(errors.smape, 200.0 * 15.0 / 235.0);
    }

    #[test]
    fn provinces_count_equally() {
        let forecasts = [
            forecast("bali", 110.0, 100.0),
            forecast("bali", 110.0, 100.0),
            forecast("bali", 110.0, 100.0),
            forecast("aceh", 120.0, 100.0),
        ];
        assert_close(errors(&forecasts, 1).unwrap().mae, 15.0);
        assert_close(errors(&forecasts, 0).unwrap().mae, 0.0);
        assert_eq!(errors(&[], 0), None);
    }

    #[test]
    fn skill_is_relative_to_naive() {
        assert_close(skill(90.0, 100.0).unwrap(), 0.1);
        assert_close(skill(150.0, 100.0).unwrap(), -0.5);
        assert_eq!(skill(10.0, 0.0), None);
    }
}
