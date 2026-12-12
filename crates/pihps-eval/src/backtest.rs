//! Replays history: fit at a cutoff, forecast the days after it, move on, repeat.

use chrono::{Days, NaiveDate};
use pihps_core::ProvinceId;
use pihps_core::config::{EvaluationConfig, ModelsConfig};
use pihps_models::{ModelError, ModelKind};

use crate::samples::Samples;
use crate::training::fit_at;

/// One forecast origin, with what every model said and what happened.
#[derive(Debug, Clone, PartialEq)]
pub struct Forecast {
    pub province: ProvinceId,
    pub origin: NaiveDate,
    pub target_date: NaiveDate,
    /// The last day the models knew anything about.
    pub cutoff: NaiveDate,
    pub last_price: f64,
    /// The actual log change.
    pub actual: f64,
    /// The target day is a holiday on which PIHPS repeated an old price.
    pub is_carried: bool,
    /// The predicted log change of each model, in the order of [`ModelKind::ALL`].
    pub predictions: [f64; ModelKind::ALL.len()],
}

impl Forecast {
    pub fn actual_price(&self) -> f64 {
        self.last_price * self.actual.exp()
    }

    /// `model` is an index into [`ModelKind::ALL`].
    pub fn predicted_price(&self, model: usize) -> f64 {
        self.last_price * self.predictions[model].exp()
    }

    pub fn absolute_error(&self, model: usize) -> f64 {
        (self.predicted_price(model) - self.actual_price()).abs()
    }
}

/// Everything the replay of one commodity and horizon produced.
#[derive(Debug, Clone)]
pub struct Backtest {
    pub forecasts: Vec<Forecast>,
    /// How strongly each model was trusted, averaged over the cutoffs; see
    /// [`ShrunkModel`](pihps_models::ShrunkModel).
    pub mean_factors: [f64; ModelKind::ALL.len()],
}

/// The days on which models are fitted again. The first one leaves `initial_train_days` of
/// origins before it; the last one has at least one origin after it.
pub fn cutoffs(origins: &[NaiveDate], config: &EvaluationConfig) -> Vec<NaiveDate> {
    let (Some(first), Some(last)) = (origins.iter().min(), origins.iter().max()) else {
        return Vec::new();
    };
    let mut cutoffs = Vec::new();
    let mut cutoff = *first + Days::new(config.initial_train_days.into());
    while cutoff < *last {
        cutoffs.push(cutoff);
        cutoff = cutoff + Days::new(config.refit_every_days.into());
    }
    cutoffs
}

/// Forecasts every origin after the first cutoff once, with the models of the latest
/// cutoff before it. Origins whose outcome is unknown are left out.
pub fn backtest(
    samples: &Samples,
    models: &ModelsConfig,
    evaluation: &EvaluationConfig,
) -> Result<Backtest, ModelError> {
    let cutoffs = cutoffs(&samples.origins, evaluation);
    let mut forecasts = Vec::new();
    let mut factor_sums = [0.0; ModelKind::ALL.len()];
    for &cutoff in &cutoffs {
        let until = cutoff + Days::new(evaluation.refit_every_days.into());
        let rows: Vec<usize> = (0..samples.len())
            .filter(|&row| samples.origins[row] > cutoff && samples.origins[row] <= until)
            .filter(|&row| samples.targets_incl_carried[row].is_some())
            .collect();
        let features = samples.features.select(&rows);

        let mut predictions = Vec::new();
        for (kind, factor_sum) in ModelKind::ALL.into_iter().zip(&mut factor_sums) {
            let model = fit_at(samples, cutoff, kind, models)?;
            *factor_sum += model.factor;
            predictions.push(model.predict(&features)?);
        }
        forecasts.extend(rows.iter().enumerate().filter_map(|(i, &row)| {
            Some(Forecast {
                province: samples.provinces[row],
                origin: samples.origins[row],
                target_date: samples.target_dates[row],
                cutoff,
                last_price: samples.last_prices[row],
                actual: samples.targets_incl_carried[row]?,
                is_carried: samples.targets[row].is_none(),
                predictions: std::array::from_fn(|model| predictions[model][i]),
            })
        }));
    }
    let folds = cutoffs.len().max(1) as f64;
    Ok(Backtest {
        forecasts,
        mean_factors: factor_sums.map(|sum| sum / folds),
    })
}
