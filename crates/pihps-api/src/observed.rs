//! The prices PIHPS really published, for the chart and for judging past forecasts.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use pihps_core::{CommodityId, ProvinceId};
use polars::prelude::DataFrame;

use crate::StartupError;

/// Genuine reports only: no repeated holiday prices, typos or filled gaps.
#[derive(Debug, Default)]
pub struct ObservedPrices(BTreeMap<(CommodityId, ProvinceId), BTreeMap<NaiveDate, f64>>);

impl ObservedPrices {
    /// The reports from `first` onwards. `prices` is the table written by `pihps-ingest`.
    pub fn since(prices: &DataFrame, first: NaiveDate) -> Result<Self, StartupError> {
        let dates = prices.column("date")?.date()?;
        let commodities = prices.column("commodity")?.str()?;
        let provinces = prices.column("province")?.str()?;
        let values = prices.column("price")?.f64()?;
        let statuses = prices.column("status")?.str()?;

        let mut observed = Self::default();
        let rows = dates
            .as_date_iter()
            .zip(commodities.iter())
            .zip(provinces.iter())
            .zip(values.iter())
            .zip(statuses.iter());
        for ((((date, commodity), province), price), status) in rows {
            let (Some(date), Some(commodity), Some(province), Some(price), Some("observed")) =
                (date, commodity, province, price, status)
            else {
                continue;
            };
            if date >= first {
                let series = (commodity.parse()?, province.parse()?);
                observed.0.entry(series).or_default().insert(date, price);
            }
        }
        Ok(observed)
    }

    /// `None` if PIHPS published no price that day.
    pub fn on(&self, commodity: CommodityId, province: ProvinceId, date: NaiveDate) -> Option<f64> {
        self.0.get(&(commodity, province))?.get(&date).copied()
    }

    /// Oldest first.
    pub fn from(
        &self,
        commodity: CommodityId,
        province: ProvinceId,
        first: NaiveDate,
    ) -> impl Iterator<Item = (NaiveDate, f64)> {
        self.0
            .get(&(commodity, province))
            .into_iter()
            .flat_map(move |series| series.range(first..))
            .map(|(date, price)| (*date, *price))
    }
}
