//! Checks the real snapshot, which is not in the repository:
//!
//! `scripts/fetch_data.sh && cargo test -p pihps-ingest --release -- --ignored`

// Clippy's `allow-unwrap-in-tests` does not reach helper functions of integration tests.
#![allow(clippy::unwrap_used)]

use std::path::Path;

use chrono::NaiveDate;
use pihps_core::{CommodityId, Config, SeriesKey};
use pihps_ingest::Summary;
use pihps_ingest::clean::{CleanSeries, Day, Status, clean};
use pihps_ingest::parse::read_snapshot;

/// Every item, not just the modelled ones.
fn cleaned_snapshot() -> Vec<CleanSeries> {
    let default = include_str!("../../../configs/default.toml");
    let mut config = Config::from_toml_str(default).unwrap();
    config.data.commodities = CommodityId::items().collect();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let reports = read_snapshot(&root.join(&config.data.raw_dir)).unwrap();
    clean(&reports, &config)
}

fn day(all: &[CleanSeries], commodity: &str, province: &str, date: &str) -> Day {
    let key = SeriesKey {
        commodity: commodity.parse().unwrap(),
        province: province.parse().unwrap(),
    };
    let date: NaiveDate = date.parse().unwrap();
    let series = all.iter().find(|s| s.key == key).unwrap();
    *series.days.iter().find(|d| d.date == date).unwrap()
}

#[test]
#[ignore = "needs the real snapshot"]
fn snapshot_matches_what_is_known_about_it() {
    let all = cleaned_snapshot();

    let summary = Summary::of(&all).unwrap();
    assert_eq!(summary.series, 703);
    assert_eq!(summary.first, "2018-01-01".parse().unwrap());
    assert_eq!(summary.last, "2026-12-11".parse().unwrap());
    assert_eq!(summary.outliers, 5);
    assert_eq!(summary.carried_forward, 43_764);
    assert_eq!(summary.missing, 713_645);
    let prices = summary.observed + summary.carried_forward + summary.outliers;
    assert_eq!(prices, 1_559_545, "no price is lost");

    let garlic = "bawang_putih_ukuran_sedang";
    let typo = day(&all, garlic, "papua_barat", "2020-06-26");
    assert_eq!(
        (typo.price, typo.status),
        (Some(235_000.0), Status::Outlier)
    );

    let spike = day(&all, "cabai_rawit_hijau", "sumatera_utara", "2025-12-01");
    assert_eq!(spike.price, Some(100_750.0));
    assert_eq!(spike.status, Status::Observed);

    let chili = |date| day(&all, "cabai_merah_keriting", "jawa_barat", date).status;
    assert_eq!(chili("2022-05-04"), Status::Missing);
    assert_eq!(chili("2025-04-03"), Status::CarriedForward);
}
