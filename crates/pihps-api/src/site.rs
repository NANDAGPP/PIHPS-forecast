//! The demo page and the data files it loads.
//!
//! Every file is made in advance. The service sends them from memory and `pihps export`
//! writes the same files to a folder, so the page works on any static host.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{Days, NaiveDate};
use pihps_core::{CommodityId, Horizon, ProvinceId};
use pihps_models::ModelKind;
use serde::Serialize;

use crate::forecasts::Forecast;
use crate::{ForecastTable, ObservedPrices, StartupError};

pub const PAGE_FILE: &str = "index.html";
const PAGE: &str = include_str!("../assets/index.html");

/// How much history the chart shows.
pub const HISTORY_DAYS: Days = Days::new(180);

/// How good the forecasts for one commodity and horizon are.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Accuracy {
    pub commodity: CommodityId,
    pub horizon: Horizon,
    /// The model that was best in the backtest, and is therefore served.
    pub model: ModelKind,
    /// Whether that model beat naive by more than luck explains.
    pub significant: bool,
    pub first_origin: NaiveDate,
    pub last_origin: NaiveDate,
    pub backtest: Comparison,
    /// Logged forecasts whose outcome is known. `None` until there is one.
    pub live: Option<Comparison>,
    /// Logged forecasts whose target date is still ahead of the newest price.
    pub waiting: usize,
}

/// A model and the naive forecast, judged on the same days.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Comparison {
    pub forecasts: usize,
    /// Mean absolute errors, in IDR.
    pub model_mae: f64,
    pub naive_mae: f64,
    pub coverage: Vec<Coverage>,
}

/// How often the actual price was inside the prediction interval.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Coverage {
    pub level: f64,
    pub share: f64,
}

#[derive(Serialize)]
struct Index<'a> {
    last_price_date: NaiveDate,
    horizons: BTreeSet<Horizon>,
    commodities: Vec<Named>,
    provinces: Vec<Named>,
    accuracy: &'a [Accuracy],
}

#[derive(Serialize)]
struct Named {
    id: &'static str,
    name: &'static str,
}

#[derive(Serialize)]
struct SeriesFile<'a> {
    history: Vec<(NaiveDate, f64)>,
    forecasts: Vec<&'a Forecast>,
}

/// The files, by path relative to the page.
#[derive(Debug)]
pub struct Site(BTreeMap<String, String>);

impl Site {
    pub fn build(
        table: &ForecastTable,
        observed: &ObservedPrices,
        accuracy: &[Accuracy],
    ) -> Result<Self, StartupError> {
        let mut series: BTreeMap<_, Vec<&Forecast>> = BTreeMap::new();
        for forecast in table.iter() {
            let key = (forecast.commodity, forecast.province);
            series.entry(key).or_default().push(forecast);
        }

        let index = Index {
            last_price_date: table.last_price_date(),
            horizons: table.iter().map(|forecast| forecast.horizon).collect(),
            commodities: table
                .commodities()
                .into_iter()
                .map(|commodity| Named {
                    id: commodity.as_str(),
                    name: commodity.english_name(),
                })
                .collect(),
            provinces: ProvinceId::all()
                .map(|province| Named {
                    id: province.as_str(),
                    name: province.name(),
                })
                .collect(),
            accuracy,
        };
        let mut files = BTreeMap::from([
            (PAGE_FILE.to_owned(), PAGE.to_owned()),
            ("data/index.json".to_owned(), serde_json::to_string(&index)?),
        ]);

        let first_day = table.last_price_date() - HISTORY_DAYS;
        for ((commodity, province), forecasts) in series {
            let file = SeriesFile {
                history: observed.from(commodity, province, first_day).collect(),
                forecasts,
            };
            files.insert(
                format!("data/{}/{}.json", commodity.as_str(), province.as_str()),
                serde_json::to_string(&file)?,
            );
        }
        Ok(Self(files))
    }

    pub fn get(&self, path: &str) -> Option<&str> {
        self.0.get(path).map(String::as_str)
    }

    pub fn files(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0
            .iter()
            .map(|(path, content)| (path.as_str(), content.as_str()))
    }
}
