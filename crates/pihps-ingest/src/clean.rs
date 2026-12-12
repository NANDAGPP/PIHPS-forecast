//! Labels every calendar day of a series and fills short gaps.
//!
//! Every rule only looks backwards: the result for a day depends on reports up to that
//! day, so the same decision can be made on the day itself and no feature built on
//! `price_clean` can see the future.

use std::collections::{BTreeMap, HashSet, VecDeque};

use chrono::NaiveDate;
use pihps_core::config::{HolidayConfig, OutlierConfig};
use pihps_core::{Config, ProvinceId, SeriesKey};

use crate::parse::Report;

/// What a day's published price is worth.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Status {
    /// A genuine report. The only kind a model may be scored on.
    Observed,
    /// A holiday on which PIHPS repeated the previous price.
    CarriedForward,
    /// Too far from the recent prices to be anything but a typo.
    Outlier,
    /// No price was published.
    Missing,
}

impl Status {
    /// The name used in the processed data.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Observed => "observed",
            Self::CarriedForward => "carried_forward",
            Self::Outlier => "outlier",
            Self::Missing => "missing",
        }
    }
}

/// One calendar day of a series.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Day {
    pub date: NaiveDate,
    /// The price exactly as PIHPS published it.
    pub price: Option<f64>,
    /// The last observed price, if it is recent enough. On an observed day, that day's.
    pub price_clean: Option<f64>,
    pub status: Status,
}

/// Every calendar day from the first to the last report of one series.
#[derive(Debug, Clone, PartialEq)]
pub struct CleanSeries {
    pub key: SeriesKey,
    pub days: Vec<Day>,
}

/// Cleans the series of the configured commodities. `reports` must be sorted by series,
/// then date, and should cover all items: the holiday rule looks at every one of them.
pub fn clean(reports: &[Report], config: &Config) -> Vec<CleanSeries> {
    let repeated = repeated_holidays(reports, &config.holiday);
    by_series(reports)
        .filter(|series| config.data.commodities.contains(&series[0].key.commodity))
        .map(|series| CleanSeries {
            key: series[0].key,
            days: clean_series(series, &repeated, config),
        })
        .collect()
}

/// Non-empty slices, one per series.
fn by_series(reports: &[Report]) -> impl Iterator<Item = &[Report]> {
    reports.chunk_by(|a, b| a.key == b.key)
}

/// What one province reported on one day.
#[derive(Default)]
struct Activity {
    items: usize,
    /// Items with the same price as in their previous report.
    unchanged: usize,
}

impl Activity {
    /// Nothing moved, across enough items for that to mean something.
    fn is_frozen(&self, min_items: usize) -> bool {
        self.items >= min_items && self.unchanged == self.items
    }
}

/// The province-days that only repeat old prices.
///
/// One frozen province may simply be a quiet market. Many on the same day are a holiday.
fn repeated_holidays(
    reports: &[Report],
    config: &HolidayConfig,
) -> HashSet<(ProvinceId, NaiveDate)> {
    let mut activity: BTreeMap<NaiveDate, BTreeMap<ProvinceId, Activity>> = BTreeMap::new();
    for series in by_series(reports) {
        let mut previous = None;
        for report in series {
            let provinces = activity.entry(report.date).or_default();
            let province = provinces.entry(report.key.province).or_default();
            province.items += 1;
            province.unchanged += usize::from(previous == Some(report.price));
            previous = Some(report.price);
        }
    }

    let mut repeated = HashSet::new();
    for (date, provinces) in activity {
        let frozen: Vec<ProvinceId> = provinces
            .iter()
            .filter(|(_, activity)| activity.is_frozen(config.min_items))
            .map(|(province, _)| *province)
            .collect();
        let needed = config.min_province_share * provinces.len() as f64;
        if frozen.len() as f64 >= needed {
            repeated.extend(frozen.into_iter().map(|province| (province, date)));
        }
    }
    repeated
}

/// `reports` is one series, not empty.
fn clean_series(
    reports: &[Report],
    repeated: &HashSet<(ProvinceId, NaiveDate)>,
    config: &Config,
) -> Vec<Day> {
    let (first_date, last_date) = (reports[0].date, reports[reports.len() - 1].date);
    let max_fill_days = i64::from(config.data.max_ffill_days);

    let mut reports = reports.iter().peekable();
    let mut outliers = OutlierDetector::new(&config.outlier);
    let mut last_observed = None;
    first_date
        .iter_days()
        .take_while(|date| *date <= last_date)
        .map(|date| {
            let report = reports.next_if(|report| report.date == date);
            let status = match report {
                None => Status::Missing,
                Some(r) if repeated.contains(&(r.key.province, date)) => Status::CarriedForward,
                Some(r) if outliers.is_outlier(r.price) => Status::Outlier,
                Some(r) => {
                    outliers.observe(r.price);
                    last_observed = Some((date, r.price));
                    Status::Observed
                }
            };
            let price_clean = last_observed
                .filter(|(seen, _)| (date - *seen).num_days() <= max_fill_days)
                .map(|(_, price)| price);
            Day {
                date,
                price: report.map(|r| r.price),
                price_clean,
                status,
            }
        })
        .collect()
}

/// Compares a price with the median of the observed prices just before it.
struct OutlierDetector<'a> {
    config: &'a OutlierConfig,
    /// The last `config.window` observed prices.
    recent: VecDeque<f64>,
}

impl<'a> OutlierDetector<'a> {
    fn new(config: &'a OutlierConfig) -> Self {
        Self {
            config,
            recent: VecDeque::with_capacity(config.window),
        }
    }

    /// Always false until a full window has been observed.
    fn is_outlier(&self, price: f64) -> bool {
        if self.recent.len() < self.config.window {
            return false;
        }
        let usual = median(self.recent.iter().copied().collect());
        let ratio = price / usual;
        ratio > self.config.max_ratio || ratio < 1.0 / self.config.max_ratio
    }

    /// Outliers must not be passed here, or they would shift the median.
    fn observe(&mut self, price: f64) {
        if self.recent.len() == self.config.window {
            self.recent.pop_front();
        }
        self.recent.push_back(price);
    }
}

/// `values` must not be empty.
fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    if values.len().is_multiple_of(2) {
        f64::midpoint(values[middle - 1], values[middle])
    } else {
        values[middle]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pihps_core::CommodityId;
    use proptest::prelude::*;

    const DEFAULT_CONFIG: &str = include_str!("../../../configs/default.toml");

    fn default_config() -> Config {
        Config::from_toml_str(DEFAULT_CONFIG).unwrap()
    }

    fn key(commodity: &str, province: &str) -> SeriesKey {
        SeriesKey {
            commodity: commodity.parse().unwrap(),
            province: province.parse().unwrap(),
        }
    }

    fn start() -> NaiveDate {
        "2024-01-01".parse().unwrap()
    }

    /// Curly chili in Aceh, with one entry per calendar day.
    fn clean_prices(prices: &[Option<f64>]) -> Vec<Day> {
        let reports = reports(key("cabai_merah_keriting", "aceh"), prices);
        let mut cleaned = clean(&reports, &default_config());
        assert_eq!(cleaned.len(), 1);
        cleaned.remove(0).days
    }

    fn reports(key: SeriesKey, prices: &[Option<f64>]) -> Vec<Report> {
        start()
            .iter_days()
            .zip(prices)
            .filter_map(|(date, price)| price.map(|price| Report { key, date, price }))
            .collect()
    }

    /// Enough history around 10,000 for the next price to be judged.
    fn history() -> Vec<Option<f64>> {
        (0..15)
            .map(|day| Some(10_000.0 + 50.0 * f64::from(day % 3)))
            .collect()
    }

    /// The day after [`history`], when it has the given price.
    fn judge(price: f64) -> Day {
        let mut prices = history();
        prices.push(Some(price));
        clean_prices(&prices)[15]
    }

    #[test]
    fn threefold_spike_is_kept() {
        let day = judge(30_000.0);
        assert_eq!(day.status, Status::Observed);
        assert_eq!(day.price_clean, Some(30_000.0));
    }

    #[test]
    fn fivefold_typo_is_an_outlier() {
        let day = judge(50_000.0);
        assert_eq!(day.status, Status::Outlier);
        assert_eq!(day.price, Some(50_000.0), "the published price is kept");
        // The day before; 14 % 3 = 2.
        assert_eq!(day.price_clean, Some(10_100.0));
    }

    #[test]
    fn fifth_of_the_price_is_an_outlier() {
        assert_eq!(judge(2_000.0).status, Status::Outlier);
    }

    #[test]
    fn outliers_do_not_become_the_new_normal() {
        let mut prices = history();
        prices.extend([Some(100_000.0); 10]);
        prices.push(Some(10_000.0));
        let days = clean_prices(&prices);
        assert!(days[15..25].iter().all(|d| d.status == Status::Outlier));
        assert_eq!(days[25].status, Status::Observed);
    }

    #[test]
    fn prices_without_enough_history_are_not_judged() {
        let mut prices = history();
        prices.truncate(14);
        prices.push(Some(100_000.0));
        assert_eq!(clean_prices(&prices)[14].status, Status::Observed);
    }

    #[test]
    fn gap_of_14_days_is_filled_and_15_is_not() {
        let mut prices = vec![Some(10_000.0)];
        prices.extend([None; 20]);
        prices.push(Some(12_000.0));
        let days = clean_prices(&prices);

        assert_eq!(days.len(), 22, "every calendar day");
        assert!(days[1..21].iter().all(|d| d.status == Status::Missing));
        assert!(days[1..=14].iter().all(|d| d.price_clean == Some(10_000.0)));
        assert!(days[15..21].iter().all(|d| d.price_clean.is_none()));
        assert_eq!(days[21].price_clean, Some(12_000.0));
    }

    /// Two days of every item in each province; `true` provinces repeat their prices.
    fn two_days(provinces: &[(&str, bool)], items: usize) -> Vec<Report> {
        let mut all = Vec::new();
        for item in CommodityId::items().take(items) {
            for &(province, repeats) in provinces {
                let second = if repeats { 10_000.0 } else { 10_050.0 };
                let prices = [Some(10_000.0), Some(second)];
                all.extend(reports(key(item.as_str(), province), &prices));
            }
        }
        all.sort_by_key(|r| (r.key, r.date));
        all
    }

    /// Provinces whose second day is labelled as carried forward.
    fn carried_provinces(reports: &[Report], config: &Config) -> Vec<&'static str> {
        clean(reports, config)
            .iter()
            .filter(|s| s.days[1].status == Status::CarriedForward)
            .map(|s| s.key.province.as_str())
            .collect()
    }

    #[test]
    fn repeating_provinces_are_carried_forward_when_half_of_them_repeat() {
        let mut config = default_config();
        config.data.commodities = vec!["beras_kualitas_medium_i".parse().unwrap()];

        let half = [
            ("aceh", true),
            ("bali", true),
            ("riau", false),
            ("jambi", false),
        ];
        let reports = two_days(&half, 10);
        assert_eq!(carried_provinces(&reports, &config), ["aceh", "bali"]);

        let fewer = [("aceh", true), ("bali", false), ("riau", false)];
        let reports = two_days(&fewer, 10);
        assert!(carried_provinces(&reports, &config).is_empty());
    }

    #[test]
    fn provinces_with_few_items_are_not_judged() {
        let mut config = default_config();
        config.data.commodities = vec!["beras_kualitas_medium_i".parse().unwrap()];
        let reports = two_days(&[("aceh", true), ("bali", true)], 9);
        assert!(carried_provinces(&reports, &config).is_empty());
    }

    #[test]
    fn only_configured_commodities_are_returned() {
        let mut config = default_config();
        config.data.commodities = vec!["beras_kualitas_medium_i".parse().unwrap()];
        let cleaned = clean(&two_days(&[("aceh", false)], 21), &config);
        let commodities: Vec<_> = cleaned.iter().map(|s| s.key.commodity).collect();
        assert_eq!(commodities, config.data.commodities);
    }

    #[test]
    fn median_of_odd_and_even_windows() {
        assert_eq!(median(vec![3.0, 1.0, 2.0]), 2.0);
        assert_eq!(median(vec![4.0, 1.0, 3.0, 2.0]), 2.5);
    }

    const DAYS: usize = 40;

    /// Two items in three provinces. Few distinct prices, so that repeated days, gaps and
    /// outliers are all common.
    fn any_reports() -> impl Strategy<Value = Vec<Report>> {
        let price = prop_oneof![
            4 => Just(Some(100.0)),
            2 => Just(Some(150.0)),
            1 => Just(Some(900.0)),
            3 => Just(None),
        ];
        let series = prop::collection::vec(price, DAYS);
        prop::collection::vec(series, 6).prop_map(|all_prices| {
            let keys = ["cabai_merah_keriting", "beras_kualitas_medium_i"]
                .into_iter()
                .flat_map(|item| ["aceh", "bali", "riau"].map(|province| key(item, province)));
            let mut all: Vec<_> = keys
                .zip(&all_prices)
                .flat_map(|(key, prices)| reports(key, prices))
                .collect();
            all.sort_by_key(|r| (r.key, r.date));
            all
        })
    }

    proptest! {
        /// Cleaning only what was known at a cutoff gives the same rows as cleaning
        /// everything and cutting afterwards, so no label or fill uses the future.
        #[test]
        fn cleaning_is_causal(all in any_reports(), cutoff in 0..DAYS) {
            let mut config = default_config();
            config.holiday.min_items = 2;
            config.outlier.window = 3;
            config.data.max_ffill_days = 3;

            let cutoff = start() + chrono::Days::new(cutoff as u64);
            let known: Vec<_> = all.iter().copied().filter(|r| r.date <= cutoff).collect();

            let with_future = clean(&all, &config);
            for series in clean(&known, &config) {
                let same = with_future.iter().find(|s| s.key == series.key).unwrap();
                prop_assert_eq!(&series.days[..], &same.days[..series.days.len()]);
            }
        }
    }
}
