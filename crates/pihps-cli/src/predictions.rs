//! The log of forecasts, and what became of them.
//!
//! A forecast is logged before its target date and never changed afterwards. Its error can
//! therefore not be flattered by hindsight, unlike that of a backtest.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use chrono::NaiveDate;
use pihps_api::forecasts::Forecast;
use pihps_api::site::{Accuracy, Comparison, Coverage};
use pihps_api::{ForecastTable, ObservedPrices};
use pihps_core::files::replace_atomically;
use pihps_eval::Evaluation;
use serde::{Deserialize, Serialize};

use crate::report::is_significant_win;

/// All forecasts made from the same newest prices.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Batch {
    /// The day the forecasts were made, in UTC.
    pub made_on: NaiveDate,
    pub last_price_date: NaiveDate,
    pub predictions: Vec<Forecast>,
}

impl Batch {
    /// Leaves out forecasts for `made_on` or earlier: their outcome may already be known.
    pub fn new(table: &ForecastTable, made_on: NaiveDate) -> Result<Self> {
        let predictions: Vec<_> = table
            .iter()
            .filter(|forecast| forecast.target_date > made_on)
            .cloned()
            .collect();
        let last_price_date = table.last_price_date();
        if predictions.is_empty() {
            bail!("the newest price is from {last_price_date}, so every target date has passed");
        }
        Ok(Self {
            made_on,
            last_price_date,
            predictions,
        })
    }

    /// Writes the batch as `<last_price_date>.json`. Returns `None`, and leaves the file
    /// alone, if forecasts from these prices are already logged.
    pub fn save(&self, dir: &Path) -> Result<Option<PathBuf>> {
        let path = dir.join(format!("{}.json", self.last_price_date));
        if path.exists() {
            return Ok(None);
        }
        // One forecast per line, so that git shows them as text.
        let lines: Vec<String> = self
            .predictions
            .iter()
            .map(serde_json::to_string)
            .collect::<Result<_, _>>()?;
        let json = format!(
            "{{\n\"made_on\": \"{}\",\n\"last_price_date\": \"{}\",\n\"predictions\": [\n{}\n]\n}}\n",
            self.made_on,
            self.last_price_date,
            lines.join(",\n")
        );
        replace_atomically(&path, |file| file.write_all(json.as_bytes()))
            .with_context(|| format!("writing {}", path.display()))?;
        Ok(Some(path))
    }
}

/// Every logged forecast. A missing folder is an empty log.
pub fn load(dir: &Path) -> Result<Vec<Forecast>> {
    let mut logged = Vec::new();
    if !dir.exists() {
        return Ok(logged);
    }
    for entry in fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let path = entry?.path();
        if path
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            let context = || format!("reading {}", path.display());
            let json = fs::read_to_string(&path).with_context(context)?;
            let batch: Batch = serde_json::from_str(&json).with_context(context)?;
            logged.extend(batch.predictions);
        }
    }
    Ok(logged)
}

/// The backtest and the log side by side, per commodity and horizon.
pub fn accuracy(
    evaluations: &[Evaluation],
    logged: &[Forecast],
    observed: &ObservedPrices,
    last_price_date: NaiveDate,
) -> Vec<Accuracy> {
    let of_evaluation = |evaluation: &Evaluation| {
        let served = evaluation.best_model()?;
        let naive = evaluation.models.first()?;
        let same_target: Vec<_> = logged
            .iter()
            .filter(|f| f.commodity == evaluation.commodity && f.horizon == evaluation.horizon)
            .collect();
        Some(Accuracy {
            commodity: evaluation.commodity,
            horizon: evaluation.horizon,
            model: served.model,
            significant: is_significant_win(served),
            first_origin: evaluation.first_origin,
            last_origin: evaluation.last_origin,
            backtest: Comparison {
                forecasts: evaluation.forecasts,
                model_mae: served.errors.mae,
                naive_mae: naive.errors.mae,
                coverage: served
                    .intervals
                    .iter()
                    .map(|quality| Coverage {
                        level: quality.level,
                        share: quality.coverage,
                    })
                    .collect(),
            },
            live: compare(&same_target, observed),
            waiting: same_target
                .iter()
                .filter(|f| f.target_date > last_price_date)
                .count(),
        })
    };
    evaluations.iter().filter_map(of_evaluation).collect()
}

/// Judges the forecasts whose target day has a genuine report, like the backtest does.
/// Weekends and holidays have none and never count.
fn compare(logged: &[&Forecast], observed: &ObservedPrices) -> Option<Comparison> {
    let known: Vec<(&Forecast, f64)> = logged
        .iter()
        .filter_map(|f| Some((*f, observed.on(f.commodity, f.province, f.target_date)?)))
        .collect();
    let (first, _) = known.first()?;
    let mean = |value: &dyn Fn(&Forecast, f64) -> f64| {
        known
            .iter()
            .map(|(f, actual)| value(f, *actual))
            .sum::<f64>()
            / known.len() as f64
    };
    let coverage = first.intervals.iter().map(|interval| {
        let is_inside = |f: &Forecast, actual: f64| {
            let same_level = f.intervals.iter().find(|i| i.level == interval.level);
            let inside = same_level.is_some_and(|i| (i.lower..=i.upper).contains(&actual));
            f64::from(u8::from(inside))
        };
        Coverage {
            level: interval.level,
            share: mean(&is_inside),
        }
    });
    Some(Comparison {
        forecasts: known.len(),
        model_mae: mean(&|f, actual| (actual - f.forecast).abs()),
        naive_mae: mean(&|f, actual| (actual - f.last_price).abs()),
        coverage: coverage.collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use polars::prelude::df;

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    /// From 1000 on 1 June: the model expects 1100, and 1050 to 1200 with 80% confidence.
    fn forecast(province: &str, horizon: u16, target_date: &str) -> Forecast {
        serde_json::from_value(serde_json::json!({
            "commodity": "cabai_merah_keriting",
            "province": province,
            "origin_date": "2026-06-01",
            "last_price": 1000.0,
            "horizon_days": horizon,
            "target_date": target_date,
            "forecast": 1100.0,
            "intervals": [{ "level": 0.8, "lower": 1050.0, "upper": 1200.0 }],
            "model": { "name": "gbm", "shrinkage_factor": 0.3, "trained_until": "2026-06-01" },
        }))
        .unwrap()
    }

    fn batch() -> Batch {
        Batch {
            made_on: day("2026-06-01"),
            last_price_date: day("2026-06-01"),
            predictions: vec![forecast("aceh", 7, "2026-06-08")],
        }
    }

    #[test]
    fn a_logged_batch_is_never_changed() {
        let dir = tempfile::tempdir().unwrap();
        let path = batch().save(dir.path()).unwrap().unwrap();
        assert_eq!(load(dir.path()).unwrap(), batch().predictions);

        let before = fs::read(&path).unwrap();
        let mut later = batch();
        later.made_on = day("2026-06-02");
        later.predictions[0].forecast = 1.0;
        assert_eq!(later.save(dir.path()).unwrap(), None);
        assert_eq!(fs::read(&path).unwrap(), before);
    }

    #[test]
    fn a_missing_log_is_empty() {
        assert!(load(Path::new("no/such/folder")).unwrap().is_empty());
    }

    #[test]
    fn only_genuine_reports_on_the_target_day_are_compared() {
        // Aceh: 1080 is 20 from the model, 80 from naive, inside the interval.
        // Bali: 1300 is 200 from the model, 300 from naive, outside.
        // Riau repeated a holiday price, Jambi reported nothing: neither counts.
        let prices = df!(
            "date" => vec![day("2026-06-08"); 3],
            "commodity" => ["cabai_merah_keriting"; 3],
            "province" => ["aceh", "bali", "riau"],
            "price" => [1080.0, 1300.0, 1000.0],
            "status" => ["observed", "observed", "carried_forward"],
        )
        .unwrap();
        let observed = ObservedPrices::since(&prices, day("2026-06-01")).unwrap();
        let logged =
            ["aceh", "bali", "riau", "jambi"].map(|province| forecast(province, 7, "2026-06-08"));

        let logged: Vec<_> = logged.iter().collect();
        let result = compare(&logged, &observed).unwrap();
        assert_eq!(result.forecasts, 2);
        assert_eq!((result.model_mae, result.naive_mae), (110.0, 190.0));
        assert_eq!(
            result.coverage,
            [Coverage {
                level: 0.8,
                share: 0.5
            }]
        );
        assert_eq!(compare(&logged[2..], &observed), None);
    }
}
