//! The models, and the one way to fit and apply them.

use std::fmt;

use forust_ml::objective::ObjectiveType;
use forust_ml::{GradientBooster, Matrix};
use pihps_core::config::{GbmConfig, ModelsConfig};
use serde::{Deserialize, Serialize};

use crate::ridge::Ridge;
use crate::{FeatureMatrix, ModelError};

const SEASONAL_NAIVE_FEATURE: &str = "seasonal_naive_364";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelKind {
    /// The price stays the same.
    Naive,
    /// The price returns to what it was 52 weeks before the target date.
    SeasonalNaive,
    Ridge,
    Gbm,
}

impl ModelKind {
    pub const ALL: [Self; 4] = [Self::Naive, Self::SeasonalNaive, Self::Ridge, Self::Gbm];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Naive => "naive",
            Self::SeasonalNaive => "seasonal_naive",
            Self::Ridge => "ridge",
            Self::Gbm => "gbm",
        }
    }

    /// Whether fitting does anything.
    pub fn is_learned(self) -> bool {
        matches!(self, Self::Ridge | Self::Gbm)
    }

    /// Learns from `features` and the log changes in `target`.
    pub fn fit(
        self,
        features: &FeatureMatrix,
        target: &[f64],
        config: &ModelsConfig,
    ) -> Result<Model, ModelError> {
        if features.rows() != target.len() {
            return Err(ModelError::TargetLength {
                rows: features.rows(),
                targets: target.len(),
            });
        }
        if target.is_empty() {
            return Err(ModelError::NoRows);
        }
        let estimator = match self {
            Self::Naive => Estimator::Naive,
            Self::SeasonalNaive => Estimator::SeasonalNaive,
            Self::Ridge => Estimator::Ridge(Ridge::fit(features, target, config.ridge_alpha)?),
            Self::Gbm => Estimator::Gbm(Box::new(fit_gbm(features, target, &config.gbm)?)),
        };
        Ok(Model {
            feature_names: features.names().to_vec(),
            estimator,
        })
    }
}

impl fmt::Display for ModelKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A fitted model. It only exists after fitting, so it can always predict.
#[derive(Serialize, Deserialize)]
pub struct Model {
    feature_names: Vec<String>,
    estimator: Estimator,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Estimator {
    Naive,
    SeasonalNaive,
    Ridge(Ridge),
    Gbm(Box<GradientBooster>),
}

impl Model {
    pub fn kind(&self) -> ModelKind {
        match self.estimator {
            Estimator::Naive => ModelKind::Naive,
            Estimator::SeasonalNaive => ModelKind::SeasonalNaive,
            Estimator::Ridge(_) => ModelKind::Ridge,
            Estimator::Gbm(_) => ModelKind::Gbm,
        }
    }

    /// One log change per row. The columns must be those the model was trained on, in the
    /// same order.
    pub fn predict(&self, features: &FeatureMatrix) -> Result<Vec<f64>, ModelError> {
        if features.names() != self.feature_names {
            return Err(ModelError::OtherFeatures);
        }
        match &self.estimator {
            Estimator::Naive => Ok(vec![0.0; features.rows()]),
            Estimator::SeasonalNaive => features
                .column(SEASONAL_NAIVE_FEATURE)
                .map(<[f64]>::to_vec)
                .ok_or_else(|| ModelError::MissingColumn(SEASONAL_NAIVE_FEATURE.to_owned())),
            Estimator::Ridge(ridge) => Ok(ridge.predict(features)),
            Estimator::Gbm(booster) => Ok(booster.predict(&as_matrix(features), true)),
        }
    }
}

/// Boosting starts from 0, the naive forecast, so every tree is a correction to it.
fn fit_gbm(
    features: &FeatureMatrix,
    target: &[f64],
    config: &GbmConfig,
) -> Result<GradientBooster, ModelError> {
    let mut booster = GradientBooster::default()
        .set_objective_type(ObjectiveType::SquaredLoss)
        .set_base_score(0.0)
        .set_initialize_base_score(false)
        .set_iterations(config.trees)
        .set_learning_rate(config.learning_rate)
        .set_max_depth(config.max_depth)
        .set_min_leaf_weight(config.min_leaf_weight)
        .set_l2(config.l2)
        .set_parallel(true);
    booster
        .fit_unweighted(&as_matrix(features), target, None)
        .map_err(|e| ModelError::Fit(e.to_string()))?;
    Ok(booster)
}

fn as_matrix(features: &FeatureMatrix) -> Matrix<'_, f64> {
    Matrix::new(features.values(), features.rows(), features.names().len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use polars::prelude::df;

    const ROWS: u32 = 2000;

    fn config() -> ModelsConfig {
        let default = include_str!("../../../configs/default.toml");
        pihps_core::Config::from_toml_str(default).unwrap().models
    }

    /// `x` and `z` vary independently; `constant` never changes.
    fn features() -> FeatureMatrix {
        let x: Vec<_> = (0..ROWS).map(|i| f64::from(i % 50) / 50.0).collect();
        let z: Vec<_> = (0..ROWS).map(|i| f64::from(i / 50) / 40.0).collect();
        let frame = df!(
            "x" => &x,
            "z" => &z,
            "constant" => vec![1.0; ROWS as usize],
            SEASONAL_NAIVE_FEATURE => &z,
        )
        .unwrap();
        let names = frame.get_column_names_owned();
        let names = names.iter().map(ToString::to_string).collect();
        FeatureMatrix::from_frame(&frame, names).unwrap()
    }

    /// A target computed from `x` and `z`.
    fn target(features: &FeatureMatrix, f: impl Fn(f64, f64) -> f64) -> Vec<f64> {
        let (x, z) = (features.column("x").unwrap(), features.column("z").unwrap());
        x.iter().zip(z).map(|(x, z)| f(*x, *z)).collect()
    }

    fn largest_error(predictions: &[f64], target: &[f64]) -> f64 {
        let errors = predictions.iter().zip(target).map(|(p, t)| (p - t).abs());
        errors.fold(0.0, f64::max)
    }

    #[test]
    fn baselines_ignore_the_target() {
        let features = features();
        let target = target(&features, |x, _| x);
        let naive = ModelKind::Naive.fit(&features, &target, &config()).unwrap();
        assert!(naive.predict(&features).unwrap().iter().all(|p| *p == 0.0));
        let seasonal = ModelKind::SeasonalNaive
            .fit(&features, &target, &config())
            .unwrap();
        let expected = features.column(SEASONAL_NAIVE_FEATURE).unwrap();
        assert_eq!(seasonal.predict(&features).unwrap(), expected);
    }

    #[test]
    fn ridge_recovers_a_linear_relation() {
        let features = features();
        let target = target(&features, |x, z| 0.3 + 2.0 * x - z);
        let config = ModelsConfig {
            ridge_alpha: 1e-6,
            ..config()
        };
        let model = ModelKind::Ridge.fit(&features, &target, &config).unwrap();
        assert!(largest_error(&model.predict(&features).unwrap(), &target) < 1e-6);
    }

    #[test]
    fn gbm_learns_a_step() {
        let features = features();
        let target = target(&features, |x, _| if x < 0.5 { -0.1 } else { 0.1 });
        let model = ModelKind::Gbm.fit(&features, &target, &config()).unwrap();
        assert!(largest_error(&model.predict(&features).unwrap(), &target) < 0.01);
    }

    #[test]
    fn every_model_survives_saving_and_is_reproducible() {
        let features = features();
        let target = target(&features, |x, z| x * z);
        for kind in ModelKind::ALL {
            let fit = || kind.fit(&features, &target, &config()).unwrap();
            let expected = fit().predict(&features).unwrap();
            assert_eq!(fit().predict(&features).unwrap(), expected, "{kind}");

            let json = serde_json::to_string(&fit()).unwrap();
            let loaded: Model = serde_json::from_str(&json).unwrap();
            assert_eq!(loaded.kind(), kind);
            assert_eq!(loaded.predict(&features).unwrap(), expected, "{kind}");
        }
    }

    #[test]
    fn mismatched_input_is_an_error() {
        let features = features();
        let target = target(&features, |x, _| x);
        let fit = |rows: &[usize], target: &[f64]| {
            ModelKind::Ridge.fit(&features.select(rows), target, &config())
        };
        assert!(matches!(fit(&[], &[]), Err(ModelError::NoRows)));
        assert!(matches!(
            fit(&[0, 1], &target[..1]),
            Err(ModelError::TargetLength { .. })
        ));

        let model = ModelKind::Ridge.fit(&features, &target, &config()).unwrap();
        let frame = df!("x" => [1.0]).unwrap();
        let other = FeatureMatrix::from_frame(&frame, vec!["x".to_owned()]).unwrap();
        assert!(matches!(
            model.predict(&other),
            Err(ModelError::OtherFeatures)
        ));
    }
}
