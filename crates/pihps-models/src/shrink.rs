//! Shrinks learned forecasts towards naive.
//!
//! Food prices often do not move at all. A model trained on squared error still predicts a
//! small change every day, which costs more than it gains. So a forecast is multiplied by
//! a factor between 0 (naive) and 1 (the model unchanged) that worked best on recent data
//! the model had not seen.

use serde::{Deserialize, Serialize};

use crate::{FeatureMatrix, Model, ModelError};

/// Candidate factors are 0, 1/STEPS, 2/STEPS, ..., 1.
const STEPS: u8 = 10;

/// A model whose predictions are multiplied by a fixed factor.
#[derive(Serialize, Deserialize)]
pub struct ShrunkModel {
    pub model: Model,
    pub factor: f64,
}

impl ShrunkModel {
    pub fn predict(&self, features: &FeatureMatrix) -> Result<Vec<f64>, ModelError> {
        let mut predictions = self.model.predict(features)?;
        for prediction in &mut predictions {
            *prediction *= self.factor;
        }
        Ok(predictions)
    }
}

/// One validation row.
#[derive(Debug, Clone, Copy)]
pub struct Validation {
    pub last_price: f64,
    /// Log changes.
    pub predicted: f64,
    pub actual: f64,
}

/// The factor with the smallest mean absolute price error. Ties, and an empty `rows`, go to
/// the smaller factor: without evidence, the forecast stays naive.
pub fn best_factor(rows: &[Validation]) -> f64 {
    let error = |factor: f64| -> f64 {
        rows.iter()
            .map(|row| {
                let change = (factor * row.predicted).exp() - row.actual.exp();
                row.last_price * change.abs()
            })
            .sum()
    };
    let mut best = (0.0, error(0.0));
    for step in 1..=STEPS {
        let factor = f64::from(step) / f64::from(STEPS);
        let error = error(factor);
        if error < best.1 {
            best = (factor, error);
        }
    }
    best.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::{RngExt, SeedableRng};
    use rand_chacha::ChaCha8Rng;

    /// 500 rows in which the price really changes by `share` of the prediction.
    fn rows(share: f64) -> Vec<Validation> {
        let mut rng = ChaCha8Rng::seed_from_u64(1);
        (0..500)
            .map(|_| {
                let predicted = rng.random_range(-0.1..0.1);
                Validation {
                    last_price: 10_000.0,
                    predicted,
                    actual: share * predicted,
                }
            })
            .collect()
    }

    #[test]
    fn factor_matches_how_much_of_the_prediction_comes_true() {
        for share in [0.0, 0.3, 1.0] {
            assert!((best_factor(&rows(share)) - share).abs() < 1e-12);
        }
    }

    #[test]
    fn predictions_in_the_wrong_direction_are_dropped() {
        assert_eq!(best_factor(&rows(-1.0)), 0.0);
    }

    #[test]
    fn without_evidence_the_forecast_stays_naive() {
        assert_eq!(best_factor(&[]), 0.0);
    }
}
