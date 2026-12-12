//! The rows of one commodity and horizon that models can learn from or be scored on.

use chrono::NaiveDate;
use pihps_core::{CommodityId, Horizon, ProvinceId};
use pihps_features::{build_features, complete_rows, feature_columns};
use pihps_models::{FeatureMatrix, ModelError};
use polars::prelude::{BooleanChunked, DataFrame};

use crate::EvalError;

/// One entry per usable forecast origin, in every list.
#[derive(Debug, Clone)]
pub struct Samples {
    pub features: FeatureMatrix,
    pub provinces: Vec<ProvinceId>,
    pub origins: Vec<NaiveDate>,
    pub target_dates: Vec<NaiveDate>,
    pub last_prices: Vec<f64>,
    /// The log change to the target date, where that day has a genuine report.
    pub targets: Vec<Option<f64>>,
    /// The same, but also where PIHPS repeated an old price on a holiday.
    pub targets_incl_carried: Vec<Option<f64>>,
}

impl Samples {
    /// Takes the processed table of all commodities.
    pub fn build(
        prices: &DataFrame,
        commodity: CommodityId,
        horizon: Horizon,
    ) -> Result<Self, EvalError> {
        let names = prices.column("commodity")?.str()?;
        let selected: BooleanChunked = names
            .iter()
            .map(|name| name == Some(commodity.as_str()))
            .collect();
        let features = build_features(&prices.filter(&selected)?, horizon)?;
        let complete = complete_rows(&features)?;

        let required = |name: &str| {
            let values = complete.column(name)?.f64()?.iter();
            let values: Option<Vec<f64>> = values.collect();
            values.ok_or_else(|| EvalError::from(ModelError::Null(name.to_owned())))
        };
        let optional =
            |name: &str| Ok::<_, EvalError>(complete.column(name)?.f64()?.iter().collect());
        let provinces = complete.column("province")?.str()?;
        Ok(Self {
            features: FeatureMatrix::from_frame(&complete, feature_columns())?,
            provinces: provinces
                .iter()
                .flatten()
                .map(str::parse)
                .collect::<Result<_, _>>()?,
            origins: dates(&complete, "date")?,
            target_dates: dates(&complete, "target_date")?,
            last_prices: required("last_price")?,
            targets: optional("target")?,
            targets_incl_carried: optional("target_incl_carried")?,
        })
    }

    pub fn len(&self) -> usize {
        self.origins.len()
    }

    pub fn is_empty(&self) -> bool {
        self.origins.is_empty()
    }
}

fn dates(frame: &DataFrame, name: &str) -> Result<Vec<NaiveDate>, EvalError> {
    let dates = frame.column(name)?.date()?;
    Ok(dates.as_date_iter().flatten().collect())
}
