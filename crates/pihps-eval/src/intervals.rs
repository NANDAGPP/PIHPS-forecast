//! Prediction intervals from past forecast errors (split conformal prediction).
//!
//! If 80% of last year's errors lay between two values, adding those values to today's
//! forecast gives an 80% interval. This works for any model, and the interval can be
//! lopsided, because prices jump up more often than they crash.

use chrono::{Days, NaiveDate};
use pihps_core::config::EvaluationConfig;
use serde::{Deserialize, Serialize};

use crate::backtest::Forecast;

/// What to add to a predicted log change to get the ends of its interval.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Offsets {
    /// The share of outcomes the interval should contain, such as 0.8.
    pub level: f64,
    pub lower: f64,
    pub upper: f64,
}

/// How good the intervals of one level turned out to be.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct IntervalQuality {
    pub level: f64,
    /// The share of outcomes the intervals did contain.
    pub coverage: f64,
    /// Mean Winkler score in IDR: the width, plus a penalty for every miss. Lower is
    /// better.
    pub winkler: f64,
}

/// The intervals that could be given on `day`, one per configured level. They use the
/// errors of forecasts made in the `calibration_days` before `day`, as far as their
/// outcome was known by then. Empty if there are none.
pub fn offsets_on(
    day: NaiveDate,
    forecasts: &[Forecast],
    model: usize,
    config: &EvaluationConfig,
) -> Vec<Offsets> {
    let start = day - Days::new(config.calibration_days.into());
    let mut errors: Vec<f64> = forecasts
        .iter()
        .filter(|f| f.origin > start && f.target_date <= day && !f.is_carried)
        .map(|f| f.actual - f.predictions[model])
        .collect();
    if errors.is_empty() {
        return Vec::new();
    }
    errors.sort_by(f64::total_cmp);
    let levels = config.interval_levels.iter();
    levels
        .map(|&level| Offsets {
            level,
            lower: quantile(&errors, (1.0 - level) / 2.0),
            upper: quantile(&errors, f64::midpoint(1.0, level)),
        })
        .collect()
}

/// Scores the intervals of `model`, recalibrated at every cutoff. The first
/// `calibration_days` after the first cutoff are not scored, as their history is too
/// short.
pub fn interval_quality(
    forecasts: &[Forecast],
    model: usize,
    config: &EvaluationConfig,
) -> Vec<IntervalQuality> {
    let Some(first) = forecasts.iter().map(|f| f.cutoff).min() else {
        return Vec::new();
    };
    let first_scored = first + Days::new(config.calibration_days.into());

    let mut scores = vec![Score::default(); config.interval_levels.len()];
    for fold in forecasts.chunk_by(|a, b| a.cutoff == b.cutoff) {
        let cutoff = fold[0].cutoff;
        if cutoff < first_scored {
            continue;
        }
        let offsets = offsets_on(cutoff, forecasts, model, config);
        for (score, offsets) in scores.iter_mut().zip(&offsets) {
            for forecast in fold.iter().filter(|f| !f.is_carried) {
                score.add(forecast, model, offsets);
            }
        }
    }
    let levels = config.interval_levels.iter();
    levels
        .zip(scores)
        .filter(|(_, score)| score.count > 0)
        .map(|(&level, score)| IntervalQuality {
            level,
            coverage: score.hits as f64 / score.count as f64,
            winkler: score.winkler / score.count as f64,
        })
        .collect()
}

#[derive(Clone, Default)]
struct Score {
    count: usize,
    hits: usize,
    winkler: f64,
}

impl Score {
    fn add(&mut self, forecast: &Forecast, model: usize, offsets: &Offsets) {
        // In log terms, where an unchanged price is exactly 0 and not a rounding error
        // away from the end of the interval.
        let error = forecast.actual - forecast.predictions[model];
        self.count += 1;
        self.hits += usize::from(offsets.lower <= error && error <= offsets.upper);

        let end = |offset: f64| forecast.last_price * (forecast.predictions[model] + offset).exp();
        let (lower, upper) = (end(offsets.lower), end(offsets.upper));
        let actual = forecast.actual_price();
        let miss = (lower - actual).max(actual - upper).max(0.0);
        self.winkler += upper - lower + 2.0 / (1.0 - offsets.level) * miss;
    }
}

/// Interpolates between the two nearest values. `sorted` must not be empty.
fn quantile(sorted: &[f64], share: f64) -> f64 {
    let position = share * (sorted.len() - 1) as f64;
    let (below, above) = (position.floor(), position.ceil());
    let weight = position - below;
    sorted[below as usize] * (1.0 - weight) + sorted[above as usize] * weight
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::tests::forecast;
    use rand::{RngExt, SeedableRng};
    use rand_chacha::ChaCha8Rng;

    fn config() -> EvaluationConfig {
        EvaluationConfig {
            initial_train_days: 1,
            refit_every_days: 50,
            calibration_days: 200,
            interval_levels: vec![0.8, 0.95],
        }
    }

    /// One forecast a day for 1,000 days, 7 days ahead, whose actual log change is drawn
    /// evenly from -0.1 to 0.1. Cutoffs are 50 days apart.
    fn uniform_errors() -> Vec<Forecast> {
        let mut rng = ChaCha8Rng::seed_from_u64(3);
        let start: NaiveDate = "2020-01-01".parse().unwrap();
        (0..1000)
            .map(|day| Forecast {
                origin: start + Days::new(day + 1),
                target_date: start + Days::new(day + 8),
                cutoff: start + Days::new(day / 50 * 50),
                actual: rng.random_range(-0.1..0.1),
                ..forecast("bali", 100.0, 100.0)
            })
            .collect()
    }

    #[test]
    fn quantiles_interpolate() {
        let sorted = [1.0, 2.0, 4.0];
        assert_eq!(quantile(&sorted, 0.0), 1.0);
        assert_eq!(quantile(&sorted, 0.75), 3.0);
        assert_eq!(quantile(&sorted, 1.0), 4.0);
    }

    #[test]
    fn coverage_is_close_to_the_promised_level() {
        for quality in interval_quality(&uniform_errors(), 0, &config()) {
            let gap = (quality.coverage - quality.level).abs();
            assert!(gap < 0.03, "{quality:?}");
        }
    }

    #[test]
    fn errors_not_known_yet_are_not_used() {
        let mut forecasts = uniform_errors();
        let day = forecasts[499].origin;
        let before = offsets_on(day, &forecasts, 0, &config());
        for forecast in &mut forecasts {
            if forecast.target_date > day {
                forecast.actual = 99.0;
            }
        }
        assert_eq!(offsets_on(day, &forecasts, 0, &config()), before);
        assert_eq!(before.len(), 2);
    }

    #[test]
    fn winkler_score_matches_a_calculation_by_hand() {
        let ln = |price: f64| (price / 100.0).ln();
        let offsets = Offsets {
            level: 0.8,
            lower: ln(90.0),
            upper: ln(120.0),
        };
        let mut score = Score::default();
        score.add(&forecast("bali", 100.0, 110.0), 0, &offsets);
        assert!((score.winkler - 30.0).abs() < 1e-9 && score.hits == 1);
        // 5 above the upper end costs 2 / 0.2 * 5 = 50 more.
        score.add(&forecast("bali", 100.0, 125.0), 0, &offsets);
        assert!((score.winkler - 110.0).abs() < 1e-9 && score.hits == 1);
    }
}
