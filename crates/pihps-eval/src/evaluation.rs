//! Evaluates every model for every commodity and horizon.

use std::cmp::Ordering;

use chrono::NaiveDate;
use pihps_core::calendar::{idul_fitri_offset, is_ramadan};
use pihps_core::{CommodityId, Config, CoreError, Horizon};
use pihps_models::ModelKind;
use pihps_models::artifact::Offsets;
use polars::prelude::DataFrame;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::EvalError;
use crate::backtest::{Backtest, Forecast, backtest};
use crate::intervals::{IntervalQuality, interval_quality, offsets_on};
use crate::metrics::{Errors, errors, skill};
use crate::samples::Samples;
use crate::significance::{diebold_mariano, loss_differences};

/// The position of naive in [`ModelKind::ALL`].
const NAIVE: usize = 0;
/// Prices stay unusual for about this long after Idul Fitri.
const DAYS_AFTER_IDUL_FITRI: i32 = 14;

/// The results for one commodity and horizon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Evaluation {
    pub commodity: CommodityId,
    pub horizon: Horizon,
    /// Number of forecasts scored, over all provinces.
    pub forecasts: usize,
    pub first_origin: NaiveDate,
    pub last_origin: NaiveDate,
    /// In the order of [`ModelKind::ALL`].
    pub models: Vec<ModelEvaluation>,
}

/// The results of one model. Skill is the reduction of the mean absolute error relative to
/// naive. Unless stated otherwise, only days with a genuine report count.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelEvaluation {
    pub model: ModelKind,
    #[serde(flatten)]
    pub errors: Errors,
    pub skill: Option<f64>,
    /// Probability of a difference from naive this large if there were none.
    pub p_value: Option<f64>,
    /// With the days on which PIHPS repeated old prices.
    pub skill_incl_carried: Option<f64>,
    /// For target dates in Ramadan or the two weeks after Idul Fitri.
    pub skill_lebaran: Option<f64>,
    /// For all other target dates.
    pub skill_rest_of_year: Option<f64>,
    /// Mean shrinkage factor; 0 means the model was never trusted.
    pub mean_factor: f64,
    pub intervals: Vec<IntervalQuality>,
    /// For the intervals of new forecasts, from the latest errors.
    pub latest_offsets: Vec<Offsets>,
}

impl Evaluation {
    /// The model with the smallest error. Ties go to the simplest.
    pub fn best_model(&self) -> Option<&ModelEvaluation> {
        self.models.iter().min_by(|a, b| {
            let order = a.errors.mae.partial_cmp(&b.errors.mae);
            order.unwrap_or(Ordering::Equal)
        })
    }
}

/// `prices` is the table written by `pihps-ingest`. Results come in the order of the
/// configured commodities, then horizons.
pub fn evaluate(prices: &DataFrame, config: &Config) -> Result<Vec<Evaluation>, EvalError> {
    let horizons = &config.horizons;
    let jobs: Vec<_> = config
        .data
        .commodities
        .iter()
        .flat_map(|&commodity| horizons.iter().map(move |&horizon| (commodity, horizon)))
        .collect();
    jobs.into_par_iter()
        .map(|(commodity, horizon)| {
            let samples = Samples::build(prices, commodity, horizon)?;
            let backtest = backtest(&samples, &config.models, &config.evaluation)?;
            judge(commodity, horizon, &backtest, config)
        })
        .collect()
}

fn judge(
    commodity: CommodityId,
    horizon: Horizon,
    backtest: &Backtest,
    config: &Config,
) -> Result<Evaluation, EvalError> {
    let all = &backtest.forecasts;
    let observed: Vec<&Forecast> = all.iter().filter(|f| !f.is_carried).collect();
    let too_short = || EvalError::TooShort { commodity, horizon };
    let first_origin = observed.iter().map(|f| f.origin).min();
    let last_origin = observed.iter().map(|f| f.origin).max();
    let last_known = all.iter().map(|f| f.target_date).max();
    let last_known = last_known.ok_or_else(too_short)?;

    let (mut lebaran, mut rest_of_year) = (Vec::new(), Vec::new());
    for forecast in &observed {
        if is_lebaran_season(forecast.target_date)? {
            lebaran.push(*forecast);
        } else {
            rest_of_year.push(*forecast);
        }
    }

    let models = ModelKind::ALL
        .into_iter()
        .enumerate()
        .map(|(index, model)| {
            let differences = loss_differences(observed.iter().copied(), index, NAIVE);
            Some(ModelEvaluation {
                model,
                errors: errors(observed.iter().copied(), index)?,
                skill: skill_of(&observed, index),
                p_value: diebold_mariano(&differences, horizon.days()),
                skill_incl_carried: skill_of(&all.iter().collect::<Vec<_>>(), index),
                skill_lebaran: skill_of(&lebaran, index),
                skill_rest_of_year: skill_of(&rest_of_year, index),
                mean_factor: backtest.mean_factors[index],
                intervals: interval_quality(all, index, &config.evaluation),
                latest_offsets: offsets_on(last_known, all, index, &config.evaluation),
            })
        })
        .collect::<Option<Vec<_>>>();
    Ok(Evaluation {
        commodity,
        horizon,
        forecasts: observed.len(),
        first_origin: first_origin.ok_or_else(too_short)?,
        last_origin: last_origin.ok_or_else(too_short)?,
        models: models.ok_or_else(too_short)?,
    })
}

fn skill_of(forecasts: &[&Forecast], model: usize) -> Option<f64> {
    let mae = |model| Some(errors(forecasts.iter().copied(), model)?.mae);
    skill(mae(model)?, mae(NAIVE)?)
}

fn is_lebaran_season(date: NaiveDate) -> Result<bool, CoreError> {
    let just_after = (-DAYS_AFTER_IDUL_FITRI..=0).contains(&idul_fitri_offset(date)?);
    Ok(just_after || is_ramadan(date)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lebaran_season_is_ramadan_and_two_weeks_after() {
        // Ramadan 2023 began on 23 March, Idul Fitri was on 22 April.
        for (date, expected) in [
            ("2023-03-22", false),
            ("2023-03-23", true),
            ("2023-04-22", true),
            ("2023-05-06", true),
            ("2023-05-07", false),
        ] {
            let is_season = is_lebaran_season(date.parse().unwrap()).unwrap();
            assert_eq!(is_season, expected, "{date}");
        }
    }
}
