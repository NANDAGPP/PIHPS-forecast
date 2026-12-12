//! Deterministic synthetic PIHPS-like prices for tests (feature `testutil`).
//!
//! The generator gives every crate realistic data without the real downloads:
//! seasonality, a Lebaran demand bump, persistent shocks shared across provinces, and
//! volatile (chili, shallot) versus stable (rice, cooking oil) commodities. The same spec
//! always yields the same prices, so tests are reproducible on every machine.
//!
//! Model, with `t` = days since `start`:
//!
//! ```text
//! log p[t] = ln(base * multiplier) + trend * t / 365.25
//!          + A * sin(2π * day_of_year / 365.25 + phase)
//!          + lebaran_bump(date, L) + national_x[t] + local_x[t]
//! national_x[t] = 0.95 national_x[t-1] + 0.8σ ε + J   (J ~ N(0, 3σ) with prob 1/200; shared by provinces)
//! local_x[t]    = 0.95 local_x[t-1]    + 0.6σ ε
//! price         = round(p / 50) * 50
//! ```

pub mod fixtures;
pub mod raw;
pub mod xlsx;

use std::f64::consts::TAU;

use chrono::{Datelike, NaiveDate};
use rand::{RngExt, SeedableRng};
use rand_chacha::ChaCha8Rng;
use rand_distr::{Distribution, StandardNormal};

use crate::calendar::islamic_calendar;
use crate::{CommodityId, CoreError, ProvinceId, SeriesKey};

/// What to generate.
#[derive(Debug, Clone)]
pub struct SyntheticSpec {
    pub start: NaiveDate,
    pub end: NaiveDate,
    /// Provinces with a price-level multiplier (e.g. remote provinces are pricier).
    pub provinces: Vec<(ProvinceId, f64)>,
    /// PIHPS item-level commodities; each needs parameters in [`item_params`].
    pub items: Vec<CommodityId>,
    pub seed: u64,
}

/// Clean daily prices for one series, one entry per calendar day.
#[derive(Debug, Clone, PartialEq)]
pub struct DailySeries {
    pub key: SeriesKey,
    pub prices: Vec<(NaiveDate, f64)>,
}

/// Seed shared by the committed fixtures.
pub const FIXTURE_SEED: u64 = 20_261_211;

/// Persistence of the AR(1) shock processes (half-life ≈ 13.5 days).
const AR_COEF: f64 = 0.95;
const JUMP_PROBABILITY: f64 = 1.0 / 200.0;
/// The Lebaran bump peaks this many days before Idul Fitri...
const LEBARAN_PEAK_DAYS_BEFORE: i64 = 3;
/// ...and has this standard deviation in days.
const LEBARAN_WIDTH_DAYS: f64 = 7.0;

#[derive(Debug, Clone, Copy)]
enum Class {
    Stable,
    Volatile,
}

struct ClassParams {
    sigma: f64,
    seasonal_amplitude: f64,
    lebaran_amplitude: f64,
    trend_per_year: f64,
}

impl Class {
    fn params(self) -> ClassParams {
        match self {
            Class::Stable => ClassParams {
                sigma: 0.004,
                seasonal_amplitude: 0.02,
                lebaran_amplitude: 0.02,
                trend_per_year: 0.03,
            },
            Class::Volatile => ClassParams {
                sigma: 0.03,
                seasonal_amplitude: 0.15,
                lebaran_amplitude: 0.12,
                trend_per_year: 0.0,
            },
        }
    }
}

/// Base price (IDR), volatility class and seasonal phase for each supported item.
/// Base prices are the PIHPS national values of 3 Dec 2026.
fn item_params(item: CommodityId) -> Option<(f64, Class, f64)> {
    let phase = |group: &str| match group {
        "beras" => Some(0.0),
        "bawang_merah" => Some(1.0),
        "cabai_merah" => Some(2.0),
        "minyak_goreng" => Some(0.5),
        _ => None,
    };
    let (base, class) = match item.as_str() {
        "beras_kualitas_bawah_i" => (15_000.0, Class::Stable),
        "beras_kualitas_bawah_ii" => (14_850.0, Class::Stable),
        "beras_kualitas_medium_i" => (16_750.0, Class::Stable),
        "beras_kualitas_medium_ii" => (16_550.0, Class::Stable),
        "beras_kualitas_super_i" => (18_100.0, Class::Stable),
        "beras_kualitas_super_ii" => (17_550.0, Class::Stable),
        "bawang_merah_ukuran_sedang" => (39_100.0, Class::Volatile),
        "cabai_merah_besar" => (63_200.0, Class::Volatile),
        "cabai_merah_keriting" => (79_200.0, Class::Volatile),
        "minyak_goreng_curah" => (20_250.0, Class::Stable),
        "minyak_goreng_kemasan_bermerk_1" => (24_400.0, Class::Stable),
        "minyak_goreng_kemasan_bermerk_2" => (23_700.0, Class::Stable),
        _ => return None,
    };
    Some((base, class, phase(item.info().group_id)?))
}

impl SyntheticSpec {
    /// The spec behind `tests/fixtures`: three contrasting provinces, 2021–2023, the
    /// twelve items of the four commodity groups the project focuses on.
    pub fn fixture() -> Self {
        let date = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).unwrap_or(NaiveDate::MIN);
        let province = |s: &str| s.parse::<ProvinceId>();
        let items = [
            "beras_kualitas_bawah_i",
            "beras_kualitas_bawah_ii",
            "beras_kualitas_medium_i",
            "beras_kualitas_medium_ii",
            "beras_kualitas_super_i",
            "beras_kualitas_super_ii",
            "bawang_merah_ukuran_sedang",
            "cabai_merah_besar",
            "cabai_merah_keriting",
            "minyak_goreng_curah",
            "minyak_goreng_kemasan_bermerk_1",
            "minyak_goreng_kemasan_bermerk_2",
        ];
        SyntheticSpec {
            start: date(2021, 1, 1),
            end: date(2023, 12, 31),
            provinces: [("dki_jakarta", 1.05), ("jawa_barat", 1.00), ("papua", 1.25)]
                .into_iter()
                .filter_map(|(p, m)| province(p).ok().map(|p| (p, m)))
                .collect(),
            items: items.into_iter().filter_map(|s| s.parse().ok()).collect(),
            seed: FIXTURE_SEED,
        }
    }
}

/// Gaussian demand bump centred a few days before the nearest Idul Fitri.
pub fn lebaran_bump(date: NaiveDate, amplitude: f64) -> f64 {
    let nearest_peak_distance = islamic_calendar()
        .iter()
        .map(|y| (date - y.idul_fitri).num_days() + LEBARAN_PEAK_DAYS_BEFORE)
        .min_by_key(|u| u.abs());
    match nearest_peak_distance {
        Some(u) => {
            let u = u as f64;
            amplitude * (-(u * u) / (2.0 * LEBARAN_WIDTH_DAYS * LEBARAN_WIDTH_DAYS)).exp()
        }
        None => 0.0,
    }
}

/// An AR(1) path of length `n`, optionally with rare jumps.
fn ar1_path(seed: u64, n: usize, step_sigma: f64, jump_sigma: Option<f64>) -> Vec<f64> {
    let mut rng = ChaCha8Rng::seed_from_u64(seed);
    let mut x = 0.0;
    let mut path = Vec::with_capacity(n);
    for _ in 0..n {
        let eps: f64 = StandardNormal.sample(&mut rng);
        x = AR_COEF * x + step_sigma * eps;
        if let Some(jump_sigma) = jump_sigma
            && rng.random::<f64>() < JUMP_PROBABILITY
        {
            let jump: f64 = StandardNormal.sample(&mut rng);
            x += jump_sigma * jump;
        }
        path.push(x);
    }
    path
}

/// Generates clean daily prices, ordered province-major then item-minor.
pub fn generate_daily(spec: &SyntheticSpec) -> Result<Vec<DailySeries>, CoreError> {
    let params = spec
        .items
        .iter()
        .map(|&item| {
            item_params(item).ok_or_else(|| {
                CoreError::InvalidConfig(format!("no synthetic parameters for {item}"))
            })
        })
        .collect::<Result<Vec<_>, _>>()?;

    let dates: Vec<NaiveDate> = spec
        .start
        .iter_days()
        .take_while(|d| *d <= spec.end)
        .collect();
    let n = dates.len();

    // One national shock path per item, shared by every province.
    let national: Vec<Vec<f64>> = params
        .iter()
        .enumerate()
        .map(|(i, (_, class, _))| {
            let sigma = class.params().sigma;
            ar1_path(spec.seed + i as u64, n, 0.8 * sigma, Some(3.0 * sigma))
        })
        .collect();

    let mut out = Vec::with_capacity(spec.provinces.len() * spec.items.len());
    for (p, &(province, multiplier)) in spec.provinces.iter().enumerate() {
        for (i, (&item, &(base, class, phase))) in spec.items.iter().zip(&params).enumerate() {
            let c = class.params();
            let series_index = (p * spec.items.len() + i) as u64;
            let local = ar1_path(spec.seed + 1000 + series_index, n, 0.6 * c.sigma, None);
            let level = (base * multiplier).ln();

            let prices = dates
                .iter()
                .enumerate()
                .map(|(t, &date)| {
                    let log_p = level
                        + c.trend_per_year * t as f64 / 365.25
                        + c.seasonal_amplitude
                            * (TAU * f64::from(date.ordinal()) / 365.25 + phase).sin()
                        + lebaran_bump(date, c.lebaran_amplitude)
                        + national[i][t]
                        + local[t];
                    let price = ((log_p.exp() / 50.0).round() * 50.0).max(50.0);
                    (date, price)
                })
                .collect();

            out.push(DailySeries {
                key: SeriesKey {
                    commodity: item,
                    province,
                },
                prices,
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CoreError;
    use chrono::Days;

    fn series<'a>(all: &'a [DailySeries], province: &str, item: &str) -> &'a DailySeries {
        all.iter()
            .find(|s| s.key.province.as_str() == province && s.key.commodity.as_str() == item)
            .unwrap()
    }

    fn mean(xs: impl Iterator<Item = f64>) -> f64 {
        let v: Vec<f64> = xs.collect();
        v.iter().sum::<f64>() / v.len() as f64
    }

    fn log_return_std(s: &DailySeries) -> f64 {
        let r: Vec<f64> = s
            .prices
            .windows(2)
            .map(|w| (w[1].1 / w[0].1).ln())
            .collect();
        let m = r.iter().sum::<f64>() / r.len() as f64;
        (r.iter().map(|x| (x - m).powi(2)).sum::<f64>() / r.len() as f64).sqrt()
    }

    #[test]
    fn generation_is_deterministic() {
        let s = SyntheticSpec::fixture();
        assert_eq!(generate_daily(&s).unwrap(), generate_daily(&s).unwrap());
    }

    #[test]
    fn fixture_shape() {
        let all = generate_daily(&SyntheticSpec::fixture()).unwrap();
        assert_eq!(all.len(), 36);
        assert_eq!(all[0].key.province.as_str(), "dki_jakarta");
        assert_eq!(all[0].key.commodity.as_str(), "beras_kualitas_bawah_i");
        assert!(all.iter().all(|s| {
            s.prices.len() == 1095
                && s.prices[0].0 == NaiveDate::from_ymd_opt(2021, 1, 1).unwrap()
                && s.prices
                    .windows(2)
                    .all(|w| w[1].0 == w[0].0.succ_opt().unwrap())
        }));
    }

    #[test]
    fn prices_are_positive_multiples_of_50() {
        let all = generate_daily(&SyntheticSpec::fixture()).unwrap();
        for s in &all {
            for (date, p) in &s.prices {
                assert!(*p > 0.0 && p % 50.0 == 0.0, "{:?} {date} {p}", s.key);
            }
        }
    }

    #[test]
    fn papua_is_pricier_than_jawa_barat() {
        let all = generate_daily(&SyntheticSpec::fixture()).unwrap();
        for item in &SyntheticSpec::fixture().items {
            let papua = mean(
                series(&all, "papua", item.as_str())
                    .prices
                    .iter()
                    .map(|p| p.1),
            );
            let jabar = mean(
                series(&all, "jawa_barat", item.as_str())
                    .prices
                    .iter()
                    .map(|p| p.1),
            );
            let ratio = papua / jabar;
            assert!((1.15..=1.35).contains(&ratio), "{item}: {ratio}");
        }
    }

    #[test]
    fn cabai_is_more_volatile_than_beras() {
        let all = generate_daily(&SyntheticSpec::fixture()).unwrap();
        let cabai = log_return_std(series(&all, "jawa_barat", "cabai_merah_keriting"));
        let beras = log_return_std(series(&all, "jawa_barat", "beras_kualitas_medium_i"));
        assert!(cabai > 3.0 * beras, "cabai {cabai} vs beras {beras}");
    }

    #[test]
    fn lebaran_bump_shape() {
        let fitri = NaiveDate::from_ymd_opt(2022, 5, 2).unwrap();
        assert!((lebaran_bump(fitri - Days::new(3), 0.12) - 0.12).abs() < 1e-12);
        assert!(lebaran_bump(fitri - Days::new(40), 0.12) < 0.12e-3);
        assert!(lebaran_bump(fitri + Days::new(30), 0.12) < 0.12e-3);
    }

    #[test]
    fn unknown_item_is_error() {
        let mut spec = SyntheticSpec::fixture();
        spec.items.push("gula_pasir_lokal".parse().unwrap());
        assert!(matches!(
            generate_daily(&spec),
            Err(CoreError::InvalidConfig(m)) if m.contains("gula_pasir_lokal")
        ));
    }
}
