//! Is a model really better than naive, or was it lucky?

use std::collections::BTreeMap;

use chrono::NaiveDate;
use statrs::distribution::{ContinuousCDF, StudentsT};

use crate::backtest::Forecast;

/// The daily loss of `model` minus that of `baseline`, averaged over the provinces that
/// day. Provinces move together, so counting them separately would overstate the evidence.
pub fn loss_differences<'a>(
    forecasts: impl IntoIterator<Item = &'a Forecast>,
    model: usize,
    baseline: usize,
) -> Vec<f64> {
    let mut days: BTreeMap<NaiveDate, (f64, usize)> = BTreeMap::new();
    for forecast in forecasts {
        let difference = forecast.absolute_error(model) - forecast.absolute_error(baseline);
        let (sum, count) = days.entry(forecast.origin).or_default();
        *sum += difference;
        *count += 1;
    }
    let means = days.values().map(|(sum, count)| sum / *count as f64);
    means.collect()
}

/// Two-sided p-value of the Diebold-Mariano test that the mean difference is zero, with the
/// small-sample correction of Harvey, Leybourne and Newbold.
///
/// Forecasts `horizon` days ahead overlap, so their errors are correlated up to
/// `horizon - 1` days; the variance accounts for that. `None` when there are too few days,
/// or when the estimated variance is not positive and the test says nothing.
pub fn diebold_mariano(differences: &[f64], horizon: u16) -> Option<f64> {
    let count = differences.len() as f64;
    let h = f64::from(horizon);
    if differences.is_empty() {
        return None;
    }
    if differences.iter().all(|d| *d == 0.0) {
        return Some(1.0);
    }

    let mean = differences.iter().sum::<f64>() / count;
    let autocovariance = |lag: usize| {
        let pairs = differences.iter().zip(differences.iter().skip(lag));
        pairs.map(|(a, b)| (a - mean) * (b - mean)).sum::<f64>() / count
    };
    let overlap: f64 = (1..usize::from(horizon)).map(autocovariance).sum();
    let variance_of_mean = (autocovariance(0) + 2.0 * overlap) / count;
    let correction = (count + 1.0 - 2.0 * h + h * (h - 1.0) / count) / count;
    if variance_of_mean <= 0.0 || correction <= 0.0 {
        return None;
    }

    let statistic = mean / variance_of_mean.sqrt() * correction.sqrt();
    let distribution = StudentsT::new(0.0, 1.0, count - 1.0).ok()?;
    Some(2.0 * distribution.sf(statistic.abs()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::tests::forecast;
    use rand::SeedableRng;
    use rand_chacha::ChaCha8Rng;
    use rand_distr::{Distribution, Normal};

    fn assert_close(actual: f64, expected: f64, tolerance: f64) {
        assert!((actual - expected).abs() < tolerance, "{actual}");
    }

    #[test]
    fn one_step_test_matches_a_calculation_by_hand() {
        // Mean 2, variance 2 (dividing by n), so DM = 2 / sqrt(2/5) = 3.1623. The
        // correction sqrt(4/5) gives 2.8284, and t with 4 degrees of freedom p = 0.0474.
        let p = diebold_mariano(&[0.0, 1.0, 2.0, 3.0, 4.0], 1).unwrap();
        assert_close(p, 0.0474, 1e-4);
    }

    #[test]
    fn sign_does_not_matter() {
        let differences = [0.3, -0.1, 0.4, 0.2, -0.2, 0.5, 0.1, 0.3];
        let negated = differences.map(|d| -d);
        assert_eq!(
            diebold_mariano(&differences, 2),
            diebold_mariano(&negated, 2)
        );
    }

    #[test]
    fn equal_forecasts_are_not_different() {
        assert_eq!(diebold_mariano(&[0.0; 50], 7), Some(1.0));
    }

    #[test]
    fn too_few_days_are_inconclusive() {
        assert_eq!(diebold_mariano(&[], 1), None);
        assert_eq!(diebold_mariano(&[1.0, 2.0, 1.5], 28), None);
    }

    /// Share of 2,000 simulated comparisons without a real difference that come out
    /// significant. Errors overlap like those of forecasts `horizon` days ahead.
    fn false_alarms(horizon: u16) -> f64 {
        let mut rng = ChaCha8Rng::seed_from_u64(7);
        let noise = Normal::new(0.0, 1.0).unwrap();
        let alarms = (0..2000)
            .filter(|_| {
                let shocks: Vec<f64> = (0..500).map(|_| noise.sample(&mut rng)).collect();
                let overlapping = shocks.windows(horizon.into());
                let differences: Vec<f64> = overlapping.map(|w| w.iter().sum()).collect();
                diebold_mariano(&differences, horizon).is_some_and(|p| p < 0.05)
            })
            .count();
        alarms as f64 / 2000.0
    }

    #[test]
    fn false_alarms_stay_near_five_percent() {
        assert_close(false_alarms(1), 0.05, 0.02);
        assert_close(false_alarms(7), 0.05, 0.03);
    }

    #[test]
    fn provinces_are_averaged_per_day() {
        let mut forecasts = [
            forecast("bali", 110.0, 100.0),
            forecast("aceh", 120.0, 100.0),
            forecast("aceh", 100.0, 130.0),
        ];
        forecasts[2].origin = "2022-01-11".parse().unwrap();
        let differences = loss_differences(&forecasts, 1, 0);
        assert_eq!(differences.len(), 2);
        assert_close(differences[0], 15.0, 1e-9);
        assert_close(differences[1], 0.0, 1e-9);
    }
}
