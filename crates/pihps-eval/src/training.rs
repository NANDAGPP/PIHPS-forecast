//! Fits a model with only what was known on a given day.

use chrono::{Days, NaiveDate};
use pihps_core::config::ModelsConfig;
use pihps_models::shrink::{Validation, best_factor};
use pihps_models::{Model, ModelError, ModelKind, ShrunkModel};

use crate::samples::Samples;

/// The rows whose target was already published at `cutoff`.
///
/// The target date decides, not the origin: at h = 28, the outcome of a forecast made the
/// day before the cutoff is still four weeks in the future.
pub fn known_at(samples: &Samples, cutoff: NaiveDate) -> Vec<usize> {
    (0..samples.len())
        .filter(|&row| samples.targets[row].is_some() && samples.target_dates[row] <= cutoff)
        .collect()
}

/// Trains on everything known at `cutoff`. Learned models are also shrunk towards naive,
/// by a factor chosen on the last `shrinkage_days` before the cutoff.
pub fn fit_at(
    samples: &Samples,
    cutoff: NaiveDate,
    kind: ModelKind,
    config: &ModelsConfig,
) -> Result<ShrunkModel, ModelError> {
    let known = known_at(samples, cutoff);
    if !kind.is_learned() {
        let model = fit_rows(samples, &known, kind, config)?;
        return Ok(ShrunkModel { model, factor: 1.0 });
    }

    let split = cutoff - Days::new(config.shrinkage_days.into());
    let earlier = known_at(samples, split);
    let recent: Vec<usize> = known
        .iter()
        .copied()
        .filter(|&row| samples.origins[row] > split)
        .collect();
    let trial = fit_rows(samples, &earlier, kind, config)?;
    let factor = best_factor(&validation_rows(samples, &recent, &trial)?);

    // At factor 0 the forecast is naive whatever the model says, so a second fit is wasted.
    let model = if factor == 0.0 {
        trial
    } else {
        fit_rows(samples, &known, kind, config)?
    };
    Ok(ShrunkModel { model, factor })
}

fn fit_rows(
    samples: &Samples,
    rows: &[usize],
    kind: ModelKind,
    config: &ModelsConfig,
) -> Result<Model, ModelError> {
    let targets: Vec<f64> = rows
        .iter()
        .filter_map(|&row| samples.targets[row])
        .collect();
    kind.fit(&samples.features.select(rows), &targets, config)
}

fn validation_rows(
    samples: &Samples,
    rows: &[usize],
    model: &Model,
) -> Result<Vec<Validation>, ModelError> {
    let predictions = model.predict(&samples.features.select(rows))?;
    Ok(rows
        .iter()
        .zip(predictions)
        .filter_map(|(&row, predicted)| {
            Some(Validation {
                last_price: samples.last_prices[row],
                predicted,
                actual: samples.targets[row]?,
            })
        })
        .collect())
}
