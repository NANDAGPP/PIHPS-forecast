//! Clean daily prices from a seeded statistical model.
//!
//! With `t` = days since the start date:
//!
//! ```text
//! log p[t]    = ln(base · multiplier) + trend · t/365.25 + A · sin(2π · day_of_year/365.25 + phase)
//!             + lebaran_bump + national[t] + local[t]
//! national[t] = 0.95 · national[t−1] + N(0, 0.8σ) + jump,  jump ~ N(0, 3σ) on 1 day in 200
//! local[t]    = 0.95 · local[t−1]    + N(0, 0.6σ)
//! price       = p rounded to 50 IDR
//! ```
//!
//! `national` is shared by every province, so provinces move together as they do in
//! reality.

use std::f64::consts::TAU;

use chrono::{Datelike, NaiveDate};
use rand::{RngExt, SeedableRng};
use rand_chacha::ChaCha8Rng;
use rand_distr::{Distribution, StandardNormal};

use crate::calendar::islamic_calendar;
use crate::{CommodityId, CoreError, ProvinceId, SeriesKey};

const DAYS_PER_YEAR: f64 = 365.25;
const PRICE_STEP_IDR: f64 = 50.0;

/// Daily persistence of shocks: half of a shock is gone after about 13.5 days.
const SHOCK_PERSISTENCE: f64 = 0.95;
const NATIONAL_SHARE: f64 = 0.8;
const LOCAL_SHARE: f64 = 0.6;
const JUMP_PROBABILITY: f64 = 1.0 / 200.0;
const JUMP_SCALE: f64 = 3.0;
/// Keeps local random streams apart from the national ones, which start at the seed.
const LOCAL_SEED_OFFSET: u64 = 1000;

const LEBARAN_PEAK_DAYS_BEFORE: i64 = 3;
const LEBARAN_WIDTH_DAYS: f64 = 7.0;

/// What to generate.
#[derive(Debug, Clone)]
pub struct SyntheticSpec {
    pub start: NaiveDate,
    pub end: NaiveDate,
    /// Provinces with a price-level multiplier (remote provinces are pricier).
    pub provinces: Vec<(ProvinceId, f64)>,
    /// Must be among [`supported_items`].
    pub items: Vec<CommodityId>,
    pub seed: u64,
}

/// One price per calendar day, without gaps or errors.
#[derive(Debug, Clone, PartialEq)]
pub struct DailySeries {
    pub key: SeriesKey,
    pub prices: Vec<(NaiveDate, f64)>,
}

impl DailySeries {
    pub fn price_on(&self, date: NaiveDate) -> Option<f64> {
        let index = self.prices.binary_search_by_key(&date, |p| p.0).ok()?;
        Some(self.prices[index].1)
    }
}

/// How strongly a commodity's price moves.
struct Dynamics {
    sigma: f64,
    seasonal_amplitude: f64,
    lebaran_amplitude: f64,
    trend_per_year: f64,
}

const STABLE: Dynamics = Dynamics {
    sigma: 0.004,
    seasonal_amplitude: 0.02,
    lebaran_amplitude: 0.02,
    trend_per_year: 0.03,
};

const VOLATILE: Dynamics = Dynamics {
    sigma: 0.03,
    seasonal_amplitude: 0.15,
    lebaran_amplitude: 0.12,
    trend_per_year: 0.0,
};

struct ItemProfile {
    id: &'static str,
    base_price: f64,
    seasonal_phase: f64,
    dynamics: Dynamics,
}

const fn profile(
    id: &'static str,
    base_price: f64,
    seasonal_phase: f64,
    dynamics: Dynamics,
) -> ItemProfile {
    ItemProfile {
        id,
        base_price,
        seasonal_phase,
        dynamics,
    }
}

/// Base prices are the PIHPS values of 3 December 2026.
#[rustfmt::skip] // one item per line reads as a table
static ITEM_PROFILES: [ItemProfile; 12] = [
    profile("beras_kualitas_bawah_i",          15_000.0, 0.0, STABLE),
    profile("beras_kualitas_bawah_ii",         14_850.0, 0.0, STABLE),
    profile("beras_kualitas_medium_i",         16_750.0, 0.0, STABLE),
    profile("beras_kualitas_medium_ii",        16_550.0, 0.0, STABLE),
    profile("beras_kualitas_super_i",          18_100.0, 0.0, STABLE),
    profile("beras_kualitas_super_ii",         17_550.0, 0.0, STABLE),
    profile("bawang_merah_ukuran_sedang",      39_100.0, 1.0, VOLATILE),
    profile("cabai_merah_besar",               63_200.0, 2.0, VOLATILE),
    profile("cabai_merah_keriting",            79_200.0, 2.0, VOLATILE),
    profile("minyak_goreng_curah",             20_250.0, 0.5, STABLE),
    profile("minyak_goreng_kemasan_bermerk_1", 24_400.0, 0.5, STABLE),
    profile("minyak_goreng_kemasan_bermerk_2", 23_700.0, 0.5, STABLE),
];

/// The items the model has parameters for.
pub fn supported_items() -> Result<Vec<CommodityId>, CoreError> {
    ITEM_PROFILES.iter().map(|p| p.id.parse()).collect()
}

impl ItemProfile {
    fn of(item: CommodityId) -> Result<&'static Self, CoreError> {
        ITEM_PROFILES
            .iter()
            .find(|p| p.id == item.as_str())
            .ok_or_else(|| CoreError::Synthetic(format!("no price model for {item}")))
    }

    /// The predictable part of the log price: level, trend, season and Lebaran.
    fn expected_log_price(&self, multiplier: f64, day: usize, date: NaiveDate) -> f64 {
        let d = &self.dynamics;
        let year_angle = TAU * f64::from(date.ordinal()) / DAYS_PER_YEAR;
        (self.base_price * multiplier).ln()
            + d.trend_per_year * day as f64 / DAYS_PER_YEAR
            + d.seasonal_amplitude * (year_angle + self.seasonal_phase).sin()
            + lebaran_bump(date, d.lebaran_amplitude)
    }
}

/// Generates one series per province and item, all items of the first province first.
pub fn generate_daily(spec: &SyntheticSpec) -> Result<Vec<DailySeries>, CoreError> {
    let dates: Vec<NaiveDate> = days(spec.start, spec.end).collect();
    let items = spec
        .items
        .iter()
        .zip(spec.seed..)
        .map(|(&item, seed)| {
            let profile = ItemProfile::of(item)?;
            let sigma = profile.dynamics.sigma;
            let jump_sigma = Some(JUMP_SCALE * sigma);
            let national = shock_path(seed, dates.len(), NATIONAL_SHARE * sigma, jump_sigma);
            Ok((item, profile, national))
        })
        .collect::<Result<Vec<_>, CoreError>>()?;

    let series = spec
        .provinces
        .iter()
        .flat_map(|province| items.iter().map(move |item| (province, item)))
        .zip(spec.seed + LOCAL_SEED_OFFSET..)
        .map(
            |((&(province, multiplier), (item, profile, national)), seed)| {
                let local_sigma = LOCAL_SHARE * profile.dynamics.sigma;
                let local = shock_path(seed, dates.len(), local_sigma, None);
                let prices = dates
                    .iter()
                    .enumerate()
                    .map(|(day, &date)| {
                        let log_price = profile.expected_log_price(multiplier, day, date)
                            + national[day]
                            + local[day];
                        (date, round_to_price_step(log_price.exp()))
                    })
                    .collect();
                DailySeries {
                    key: SeriesKey {
                        commodity: *item,
                        province,
                    },
                    prices,
                }
            },
        )
        .collect();
    Ok(series)
}

pub(super) fn days(start: NaiveDate, end: NaiveDate) -> impl Iterator<Item = NaiveDate> {
    start.iter_days().take_while(move |d| *d <= end)
}

pub(super) fn round_to_price_step(price: f64) -> f64 {
    (price / PRICE_STEP_IDR).round() * PRICE_STEP_IDR
}

/// Demand bump around Idul Fitri, peaking a few days before it.
fn lebaran_bump(date: NaiveDate, amplitude: f64) -> f64 {
    islamic_calendar()
        .iter()
        .map(|y| (date - y.idul_fitri).num_days() + LEBARAN_PEAK_DAYS_BEFORE)
        .min_by_key(|days_from_peak| days_from_peak.abs())
        .map_or(0.0, |days_from_peak| {
            let z = days_from_peak as f64 / LEBARAN_WIDTH_DAYS;
            amplitude * (-0.5 * z * z).exp()
        })
}

/// A mean-reverting random walk, with rare jumps if `jump_sigma` is given.
fn shock_path(seed: u64, len: usize, daily_sigma: f64, jump_sigma: Option<f64>) -> Vec<f64> {
    let mut rng = ChaCha8Rng::seed_from_u64(seed);
    let mut level = 0.0;
    (0..len)
        .map(|_| {
            level = SHOCK_PERSISTENCE * level + daily_sigma * standard_normal(&mut rng);
            if let Some(jump_sigma) = jump_sigma
                && rng.random_bool(JUMP_PROBABILITY)
            {
                level += jump_sigma * standard_normal(&mut rng);
            }
            level
        })
        .collect()
}

fn standard_normal(rng: &mut ChaCha8Rng) -> f64 {
    StandardNormal.sample(rng)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthetic::fixtures::fixture_spec;
    use chrono::Days;

    fn fixture_series() -> Vec<DailySeries> {
        generate_daily(&fixture_spec().unwrap()).unwrap()
    }

    fn find<'a>(all: &'a [DailySeries], province: &str, item: &str) -> &'a DailySeries {
        all.iter()
            .find(|s| s.key.province.as_str() == province && s.key.commodity.as_str() == item)
            .unwrap()
    }

    fn mean(values: &[f64]) -> f64 {
        values.iter().sum::<f64>() / values.len() as f64
    }

    fn mean_price(series: &DailySeries) -> f64 {
        mean(&series.prices.iter().map(|p| p.1).collect::<Vec<_>>())
    }

    fn daily_volatility(series: &DailySeries) -> f64 {
        let returns: Vec<f64> = series
            .prices
            .windows(2)
            .map(|w| (w[1].1 / w[0].1).ln())
            .collect();
        let centre = mean(&returns);
        mean(
            &returns
                .iter()
                .map(|r| (r - centre).powi(2))
                .collect::<Vec<_>>(),
        )
        .sqrt()
    }

    #[test]
    fn same_seed_same_prices_other_seed_other_prices() {
        let spec = fixture_spec().unwrap();
        let reseeded = SyntheticSpec {
            seed: spec.seed + 1,
            ..spec.clone()
        };
        assert_eq!(generate_daily(&spec).unwrap(), fixture_series());
        assert_ne!(generate_daily(&reseeded).unwrap(), fixture_series());
    }

    #[test]
    fn covers_every_province_item_and_calendar_day() {
        let all = fixture_series();
        assert_eq!(all.len(), 3 * 12);
        assert_eq!(all[0].key.province.as_str(), "dki_jakarta");
        assert_eq!(all[0].key.commodity.as_str(), "beras_kualitas_bawah_i");

        let spec = fixture_spec().unwrap();
        let calendar: Vec<_> = days(spec.start, spec.end).collect();
        assert_eq!(calendar.len(), 3 * 365);
        for series in &all {
            assert!(
                series
                    .prices
                    .iter()
                    .map(|p| p.0)
                    .eq(calendar.iter().copied())
            );
        }
    }

    #[test]
    fn prices_are_positive_multiples_of_50() {
        for series in fixture_series() {
            for (date, price) in series.prices {
                assert!(
                    price > 0.0 && price % 50.0 == 0.0,
                    "{:?} {date}",
                    series.key
                );
            }
        }
    }

    #[test]
    fn province_multiplier_shows_in_price_levels() {
        let all = fixture_series();
        for item in supported_items().unwrap() {
            let ratio = mean_price(find(&all, "papua", item.as_str()))
                / mean_price(find(&all, "jawa_barat", item.as_str()));
            assert!((1.15..=1.35).contains(&ratio), "{item}: {ratio}");
        }
    }

    #[test]
    fn chili_is_more_volatile_than_rice() {
        let all = fixture_series();
        let chili = daily_volatility(find(&all, "jawa_barat", "cabai_merah_keriting"));
        let rice = daily_volatility(find(&all, "jawa_barat", "beras_kualitas_medium_i"));
        assert!(chili > 3.0 * rice, "chili {chili}, rice {rice}");
    }

    #[test]
    fn lebaran_bump_peaks_three_days_before_idul_fitri() {
        let idul_fitri: NaiveDate = "2022-05-02".parse().unwrap();
        let peak = lebaran_bump(idul_fitri - Days::new(3), 0.12);
        assert!((peak - 0.12).abs() < 1e-12);
        assert!(lebaran_bump(idul_fitri, 0.12) < peak);
        assert!(lebaran_bump(idul_fitri - Days::new(40), 0.12) < 1e-4);
        assert!(lebaran_bump(idul_fitri + Days::new(30), 0.12) < 1e-4);
    }

    #[test]
    fn price_on_finds_days_inside_the_range_only() {
        let series = &fixture_series()[0];
        let (date, price) = series.prices[100];
        assert_eq!(series.price_on(date), Some(price));
        assert_eq!(series.price_on("2020-12-31".parse().unwrap()), None);
    }

    #[test]
    fn item_without_a_model_is_an_error() {
        let mut spec = fixture_spec().unwrap();
        spec.items.push("gula_pasir_lokal".parse().unwrap());
        assert!(matches!(
            generate_daily(&spec),
            Err(CoreError::Synthetic(m)) if m.contains("gula_pasir_lokal")
        ));
    }
}
