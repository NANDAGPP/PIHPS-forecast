//! Evaluates models on synthetic prices, where the truth is known.

// Clippy's `allow-unwrap-in-tests` does not reach helper functions of integration tests.
#![allow(clippy::unwrap_used)]

use std::collections::HashSet;
use std::sync::LazyLock;

use chrono::{Days, NaiveDate};
use pihps_core::synthetic::fixtures::fixture_spec;
use pihps_core::synthetic::prices::{SyntheticSpec, generate_daily};
use pihps_core::{CommodityId, Config, Horizon};
use pihps_eval::backtest::{backtest, cutoffs};
use pihps_eval::evaluate;
use pihps_eval::samples::Samples;
use pihps_eval::training::{fit_at, train_best};
use pihps_models::ModelKind;
use polars::prelude::{DataFrame, df};

const CHILI: &str = "cabai_merah_keriting";

/// Chili in 12 provinces, 2018 to 2023, without gaps. The price has a yearly season and
/// rises before Lebaran, so part of every change can be predicted.
static PRICES: LazyLock<DataFrame> = LazyLock::new(|| {
    let spec = SyntheticSpec {
        start: "2018-01-01".parse().unwrap(),
        end: "2023-12-31".parse().unwrap(),
        items: vec![CHILI.parse().unwrap()],
        ..fixture_spec().unwrap()
    };
    let (mut dates, mut provinces, mut prices) = (Vec::new(), Vec::new(), Vec::new());
    for series in generate_daily(&spec).unwrap() {
        for (date, price) in series.prices {
            dates.push(date);
            provinces.push(series.key.province.as_str());
            prices.push(price);
        }
    }
    let rows = dates.len();
    df!(
        "date" => dates,
        "commodity" => vec![CHILI; rows],
        "province" => provinces,
        "price" => &prices,
        "price_clean" => &prices,
        "status" => vec!["observed"; rows],
    )
    .unwrap()
});

/// The default settings, scaled down so that the tests are quick.
fn config() -> Config {
    let default = include_str!("../../../configs/default.toml");
    let mut config = Config::from_toml_str(default).unwrap();
    config.data.commodities = vec![chili()];
    config.models.gbm.trees = 20;
    config.evaluation.refit_every_days = 365;
    config
}

fn chili() -> CommodityId {
    CHILI.parse().unwrap()
}

fn horizon(days: u16) -> Horizon {
    days.try_into().unwrap()
}

fn samples(days: u16) -> Samples {
    Samples::build(&PRICES, chili(), horizon(days)).unwrap()
}

#[test]
fn models_never_learn_from_outcomes_after_the_cutoff() {
    let samples = samples(28);
    let cutoff: NaiveDate = "2021-06-30".parse().unwrap();
    let mut rewritten = samples.clone();
    let mut changed = 0;
    for row in 0..samples.len() {
        if samples.target_dates[row] > cutoff {
            rewritten.targets[row] = Some(5.0);
            changed += usize::from(samples.origins[row] <= cutoff);
        }
    }
    assert_eq!(
        changed,
        12 * 28,
        "origins before the cutoff, outcomes after"
    );

    for kind in ModelKind::ALL {
        let predict = |samples: &Samples| {
            let model = fit_at(samples, cutoff, kind, &config().models).unwrap();
            (model.factor, model.predict(&samples.features).unwrap())
        };
        assert!(predict(&samples) == predict(&rewritten), "{kind}");
    }
}

#[test]
fn every_origin_after_the_first_cutoff_is_forecast_once() {
    let (samples, config) = (samples(7), config());
    let cutoffs = cutoffs(&samples.origins, &config.evaluation);
    let first_origin = samples.origins.iter().min().unwrap();
    assert_eq!(cutoffs[0], *first_origin + Days::new(730));

    let forecasts = backtest(&samples, &config.models, &config.evaluation)
        .unwrap()
        .forecasts;
    let keys: HashSet<_> = forecasts.iter().map(|f| (f.province, f.origin)).collect();
    assert_eq!(keys.len(), forecasts.len());
    let expected = (0..samples.len())
        .filter(|&row| samples.origins[row] > cutoffs[0] && samples.targets[row].is_some());
    assert_eq!(forecasts.len(), expected.count());
    for forecast in &forecasts {
        let age = (forecast.origin - forecast.cutoff).num_days();
        assert!((1..=365).contains(&age));
    }
}

#[test]
fn ridge_finds_the_pattern_that_naive_misses() {
    let mut config = config();
    config.horizons = vec![horizon(28)];
    let results = evaluate(&PRICES, &config).unwrap();
    assert_eq!(results.len(), 1);
    let [naive, _, ridge, _] = &results[0].models[..] else {
        panic!("four models expected");
    };
    assert_eq!(naive.skill, Some(0.0));
    assert_eq!(naive.p_value, Some(1.0));
    assert!(ridge.skill.unwrap() > 0.1, "{ridge:?}");
    assert!(ridge.p_value.unwrap() < 0.05, "{ridge:?}");
    assert!(results[0].best_model().unwrap().skill >= ridge.skill);
    for quality in &ridge.intervals {
        assert!(
            (quality.coverage - quality.level).abs() < 0.1,
            "{quality:?}"
        );
    }

    let best = results[0].best_model().unwrap();
    let trained = train_best(&PRICES, &results, &config).unwrap();
    assert_eq!(trained.len(), 1);
    assert_eq!(trained[0].model.model.kind(), best.model);
    assert_eq!(trained[0].trained_until, "2023-12-31".parse().unwrap());
    assert_eq!(trained[0].intervals, best.latest_offsets);
}

#[test]
fn too_little_history_is_an_error() {
    let mut config = config();
    config.evaluation.initial_train_days = 5000;
    let error = evaluate(&PRICES, &config).unwrap_err();
    assert!(error.to_string().contains(CHILI), "{error}");
}
