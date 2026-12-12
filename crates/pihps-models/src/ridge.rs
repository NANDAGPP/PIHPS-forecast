//! Linear regression with an L2 penalty.

use serde::{Deserialize, Serialize};
use smartcore::linalg::basic::arrays::Array;
use smartcore::linalg::basic::matrix::DenseMatrix;
use smartcore::linear::ridge_regression::{RidgeRegression, RidgeRegressionParameters};

use crate::{FeatureMatrix, ModelError};

/// Only the fitted numbers are kept, so a saved model does not depend on the library.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ridge {
    intercept: f64,
    coefficients: Vec<f64>,
}

impl Ridge {
    /// Features are standardised with the mean and deviation of these training rows.
    pub fn fit(features: &FeatureMatrix, target: &[f64], alpha: f64) -> Result<Self, ModelError> {
        let columns = features.names().len();
        let matrix = DenseMatrix::new(features.rows(), columns, features.values().to_vec(), true)
            .map_err(|e| ModelError::Fit(e.to_string()))?;
        let parameters = RidgeRegressionParameters::default()
            .with_alpha(alpha)
            .with_normalize(true);
        let fitted = RidgeRegression::fit(&matrix, &target.to_vec(), parameters)
            .map_err(|e| ModelError::Fit(e.to_string()))?;
        Ok(Self {
            intercept: *fitted.intercept(),
            coefficients: fitted.coefficients().iterator(0).copied().collect(),
        })
    }

    pub fn predict(&self, features: &FeatureMatrix) -> Vec<f64> {
        let mut predictions = vec![self.intercept; features.rows()];
        for (column, coefficient) in features.columns().zip(&self.coefficients) {
            for (prediction, value) in predictions.iter_mut().zip(column) {
                *prediction += coefficient * value;
            }
        }
        predictions
    }
}
