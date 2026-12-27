//! Every forecast that can be made from the newest prices.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{Days, NaiveDate};
use pihps_core::{CommodityId, CoreError, Horizon, ProvinceId};
use pihps_features::{FeatureError, build_features, complete_rows, feature_columns};
use pihps_models::artifact::{Artifact, Artifacts};
use pihps_models::{FeatureMatrix, ModelError, ModelKind};
use polars::error::PolarsError;
use polars::prelude::{BooleanChunked, DataFrame};
use serde::{Deserialize, Serialize};

/// Why the service cannot start.
#[derive(Debug, thiserror::Error)]
pub enum StartupError {
    #[error("there are no prices to forecast from")]
    NoPrices,

    #[error(transparent)]
    Core(#[from] CoreError),

    #[error(transparent)]
    Features(#[from] FeatureError),

    #[error(transparent)]
    Model(#[from] ModelError),

    #[error(transparent)]
    Polars(#[from] PolarsError),

    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

/// Why a valid request has no forecast.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum LookupError {
    #[error(
        "there is no model for {commodity} at {horizon}; GET /metadata lists what is available"
    )]
    NoModel {
        commodity: CommodityId,
        horizon: Horizon,
    },

    #[error("{commodity} in {province} has no recent price to forecast from")]
    NoRecentPrice {
        commodity: CommodityId,
        province: ProvinceId,
    },
}

/// Prices are in IDR per unit, rounded to whole rupiah.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Forecast {
    pub commodity: CommodityId,
    pub province: ProvinceId,
    /// The day of the newest price.
    pub origin_date: NaiveDate,
    pub last_price: f64,
    #[serde(rename = "horizon_days")]
    pub horizon: Horizon,
    pub target_date: NaiveDate,
    pub forecast: f64,
    pub intervals: Vec<Interval>,
    pub model: ServedModel,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Interval {
    /// The share of outcomes the interval should contain.
    pub level: f64,
    pub lower: f64,
    pub upper: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ServedModel {
    pub name: ModelKind,
    /// How far a learned model is trusted: 0 gives the last price, 1 the model's own
    /// forecast. Absent for the baselines, which have nothing to shrink.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shrinkage_factor: Option<f64>,
    pub trained_until: NaiveDate,
}

/// All forecasts, by what is asked for.
#[derive(Debug)]
pub struct ForecastTable {
    forecasts: BTreeMap<(CommodityId, ProvinceId, Horizon), Forecast>,
    models: BTreeSet<(CommodityId, Horizon)>,
    last_price_date: NaiveDate,
}

impl ForecastTable {
    /// `prices` is the table written by `pihps-ingest`. Series whose newest price is more
    /// than `max_age_days` older than the newest of all get no forecast.
    pub fn build(
        prices: &DataFrame,
        artifacts: &Artifacts,
        max_age_days: u32,
    ) -> Result<Self, StartupError> {
        let last_price_date = prices
            .column("date")?
            .date()?
            .as_date_iter()
            .flatten()
            .max()
            .ok_or(StartupError::NoPrices)?;
        let oldest_allowed = last_price_date - Days::new(max_age_days.into());

        let mut forecasts = BTreeMap::new();
        for artifact in &artifacts.models {
            for forecast in newest_forecasts(prices, artifact)? {
                if forecast.origin_date >= oldest_allowed {
                    let key = (forecast.commodity, forecast.province, artifact.horizon);
                    forecasts.insert(key, forecast);
                }
            }
        }
        Ok(Self {
            forecasts,
            models: artifacts
                .models
                .iter()
                .map(|artifact| (artifact.commodity, artifact.horizon))
                .collect(),
            last_price_date,
        })
    }

    pub fn get(
        &self,
        commodity: CommodityId,
        province: ProvinceId,
        horizon: Horizon,
    ) -> Result<&Forecast, LookupError> {
        if !self.models.contains(&(commodity, horizon)) {
            return Err(LookupError::NoModel { commodity, horizon });
        }
        self.forecasts
            .get(&(commodity, province, horizon))
            .ok_or(LookupError::NoRecentPrice {
                commodity,
                province,
            })
    }

    /// By commodity, province and horizon.
    pub fn iter(&self) -> impl Iterator<Item = &Forecast> {
        self.forecasts.values()
    }

    /// The commodities that have a model.
    pub fn commodities(&self) -> BTreeSet<CommodityId> {
        self.models
            .iter()
            .map(|(commodity, _)| *commodity)
            .collect()
    }

    pub fn last_price_date(&self) -> NaiveDate {
        self.last_price_date
    }

    pub fn len(&self) -> usize {
        self.forecasts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.forecasts.is_empty()
    }
}

/// One forecast per province, from its newest day with every feature.
fn newest_forecasts(
    prices: &DataFrame,
    artifact: &Artifact,
) -> Result<Vec<Forecast>, StartupError> {
    let names = prices.column("commodity")?.str()?;
    let wanted: BooleanChunked = names
        .iter()
        .map(|name| name == Some(artifact.commodity.as_str()))
        .collect();
    let features = build_features(&prices.filter(&wanted)?, artifact.horizon)?;
    let newest = newest_rows(&complete_rows(&features)?)?;

    let matrix = FeatureMatrix::from_frame(&newest, feature_columns())?;
    let kind = artifact.model.model.kind();
    let predictions = artifact.model.predict(&matrix)?;
    let provinces = newest.column("province")?.str()?;
    let origins = newest.column("date")?.date()?;
    let last_prices = newest.column("last_price")?.f64()?;

    let mut forecasts = Vec::new();
    let rows = provinces
        .iter()
        .zip(origins.as_date_iter())
        .zip(last_prices.iter())
        .zip(predictions);
    for (((province, origin), last_price), change) in rows {
        // `complete_rows` leaves no nulls in these columns.
        let (Some(province), Some(origin_date), Some(last_price)) = (province, origin, last_price)
        else {
            continue;
        };
        let price_after = |change: f64| (last_price * change.exp()).round();
        forecasts.push(Forecast {
            commodity: artifact.commodity,
            province: province.parse()?,
            origin_date,
            last_price,
            horizon: artifact.horizon,
            target_date: origin_date + Days::new(artifact.horizon.days().into()),
            forecast: price_after(change),
            intervals: artifact
                .intervals
                .iter()
                .map(|offsets| Interval {
                    level: offsets.level,
                    lower: price_after(change + offsets.lower),
                    upper: price_after(change + offsets.upper),
                })
                .collect(),
            model: ServedModel {
                name: kind,
                shrinkage_factor: kind.is_learned().then_some(artifact.model.factor),
                trained_until: artifact.trained_until,
            },
        });
    }
    Ok(forecasts)
}

/// The last row of each province.
fn newest_rows(features: &DataFrame) -> Result<DataFrame, PolarsError> {
    let provinces = features.column("province")?.str()?;
    let mut last_rows = BTreeMap::new();
    for (row, province) in provinces.iter().enumerate() {
        last_rows.insert(province, row);
    }
    let last_rows: BTreeSet<usize> = last_rows.into_values().collect();
    let is_last: BooleanChunked = (0..features.height())
        .map(|row| last_rows.contains(&row))
        .collect();
    features.filter(&is_last)
}
