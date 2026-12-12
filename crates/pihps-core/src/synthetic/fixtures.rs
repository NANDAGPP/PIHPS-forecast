//! The committed fixture set under `tests/fixtures/`.
//!
//! Twelve provinces and four items from January 2022 to June 2023, so that one Lebaran falls
//! before and one after PIHPS changed how it shows holidays. `manifest.json` lists every
//! fault that ingest has to detect.

use std::fs;
use std::ops::RangeInclusive;
use std::path::Path;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use super::faults::{FaultKind, FaultPlan, InjectedFault, inject_faults};
use super::layout::{RawMonth, RawRegion, render_months};
use super::prices::{SyntheticSpec, generate_daily, supported_items};
use super::reports::ReportTable;
use super::ymd;
use crate::{CoreError, ProvinceId, SeriesKey};

const SEED: u64 = 20_261_211;
const RAW_DIR: &str = "raw";
const MANIFEST_FILE: &str = "manifest.json";

const START: NaiveDate = ymd(2022, 1, 1);
const END: NaiveDate = ymd(2023, 6, 30);

/// Price level of each province, for the first twelve of the catalog.
const PRICE_LEVELS: [f64; 12] = [
    1.25, 0.95, 1.05, 1.10, 1.00, 1.00, 1.05, 0.95, 1.20, 1.15, 1.05, 1.00,
];

/// Weekdays off around Idul Fitri, including *cuti bersama*, per the joint ministerial
/// decree (SKB 3 Menteri) of each year.
const LEBARAN_2022: RangeInclusive<NaiveDate> = ymd(2022, 4, 29)..=ymd(2022, 5, 6);
const LEBARAN_2023: RangeInclusive<NaiveDate> = ymd(2023, 4, 19)..=ymd(2023, 4, 25);
/// How many provinces repeat their prices during Lebaran 2023; the others keep reporting.
const REPEATING_PROVINCES: usize = 10;

/// A day on which one province reports no change at all, although it is not a holiday.
const QUIET_DAY: RangeInclusive<NaiveDate> = ymd(2023, 3, 15)..=ymd(2023, 3, 15);
const QUIET_PROVINCE: &str = "lampung";

/// Random faults stay clear of the holidays and the quiet day, so each test sees one effect.
const FAULT_PERIOD: RangeInclusive<NaiveDate> = ymd(2022, 6, 1)..=ymd(2023, 2, 28);

/// The month in which the real data contains a row for a test province.
const TEST_PROVINCE_MONTH: (i32, u32) = (2022, 12);
const TEST_PROVINCE: &str = "Dum";
const TEST_PROVINCE_PRICE: f64 = 10_000.0;

#[derive(Serialize, Deserialize)]
struct Manifest {
    seed: u64,
    faults: Vec<InjectedFault>,
}

/// The first twelve provinces of the catalog, at contrasting price levels.
pub fn fixture_spec() -> Result<SyntheticSpec, CoreError> {
    Ok(SyntheticSpec {
        start: START,
        end: END,
        provinces: ProvinceId::all().zip(PRICE_LEVELS).collect(),
        items: supported_items()?,
        seed: SEED,
    })
}

/// A few missing prices and typos, and one gap longer than ingest may fill.
fn fault_plan() -> Result<FaultPlan, CoreError> {
    let long_gap_series = SeriesKey {
        commodity: "cabai_merah_keriting".parse()?,
        province: "jawa_barat".parse()?,
    };
    Ok(FaultPlan {
        period: FAULT_PERIOD,
        missing_prices: 15,
        typos: 9,
        long_gap: Some((long_gap_series, 12)),
    })
}

/// What the fixture provinces report, and every fault in it, in manifest order.
pub fn fixture_reports() -> Result<(ReportTable, Vec<InjectedFault>), CoreError> {
    let mut table = ReportTable::from_daily(&generate_daily(&fixture_spec()?)?);
    table.close_markets(LEBARAN_2022);
    table.repeat_prices(QUIET_PROVINCE.parse()?, QUIET_DAY);

    let mut faults = inject_faults(&mut table, &fault_plan()?, SEED)?;
    for province in ProvinceId::all().take(REPEATING_PROVINCES) {
        table.repeat_prices(province, LEBARAN_2023);
        faults.extend(carried_forward(&table, province, LEBARAN_2023));
    }
    faults.sort();
    Ok((table, faults))
}

/// One fault per price that `province` repeated in `period`.
fn carried_forward(
    table: &ReportTable,
    province: ProvinceId,
    period: RangeInclusive<NaiveDate>,
) -> impl Iterator<Item = InjectedFault> {
    let dates = &table.dates[table.columns(&period)];
    table
        .rows
        .iter()
        .filter(move |row| row.key.province == province)
        .flat_map(move |row| {
            dates.iter().map(move |&date| InjectedFault {
                province,
                commodity: row.key.commodity,
                date,
                kind: FaultKind::CarriedForward,
            })
        })
}

/// The raw files of the fixture set.
fn fixture_months(table: &ReportTable) -> Vec<RawMonth> {
    let mut months = render_months(table);
    for month in &mut months {
        if (month.year, month.month) == TEST_PROVINCE_MONTH {
            let prices = month.regions[0].prices.iter();
            let prices = prices.map(|(date, _)| (*date, Some(TEST_PROVINCE_PRICE)));
            let test_province = RawRegion::province(TEST_PROVINCE, prices.collect());
            month.regions.push(test_province);
        }
    }
    months
}

/// Writes `raw/<item code>/<YYYY-MM>.json.gz` and `manifest.json` under `dir`, and returns
/// the injected faults.
pub fn write_fixtures(dir: &Path) -> Result<Vec<InjectedFault>, CoreError> {
    let (table, faults) = fixture_reports()?;
    for month in fixture_months(&table) {
        month.write(&dir.join(RAW_DIR))?;
    }
    let manifest = Manifest { seed: SEED, faults };
    let json = serde_json::to_string_pretty(&manifest)? + "\n";
    fs::write(dir.join(MANIFEST_FILE), json)?;
    Ok(manifest.faults)
}

/// Reads the faults recorded in `dir/manifest.json`.
pub fn read_fixture_manifest(dir: &Path) -> Result<Vec<InjectedFault>, CoreError> {
    let json = fs::read_to_string(dir.join(MANIFEST_FILE))?;
    let manifest: Manifest = serde_json::from_str(&json)?;
    Ok(manifest.faults)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;
    use crate::synthetic::reports::ReportRow;
    use flate2::read::GzDecoder;
    use serde_json::Value;
    use std::fs::File;

    const REGENERATE: &str = "if the generator changed, delete tests/fixtures/raw and run \
        `cargo run -p pihps-core --example gen_fixtures --features testutil`";

    fn read_json(path: &Path) -> Value {
        let file = File::open(path)
            .unwrap_or_else(|e| panic!("cannot open {}: {e}; {REGENERATE}", path.display()));
        serde_json::from_reader(GzDecoder::new(file)).unwrap()
    }

    /// Counts recursively, so a fixture left over from an old layout is noticed.
    fn file_count(dir: &Path) -> usize {
        let entries = fs::read_dir(dir)
            .unwrap_or_else(|e| panic!("cannot list {}: {e}; {REGENERATE}", dir.display()));
        entries
            .map(|entry| entry.unwrap().path())
            .map(|path| if path.is_dir() { file_count(&path) } else { 1 })
            .sum()
    }

    /// Compares content, not compressed bytes: those depend on the zlib backend, which
    /// another crate in the workspace may change.
    fn assert_matches_generator(dir: &Path) {
        let (table, faults) = fixture_reports().unwrap();
        let months = fixture_months(&table);
        assert_eq!(file_count(&dir.join(RAW_DIR)), months.len());
        for month in months {
            let code = month.commodity.pihps_code().unwrap();
            let path = dir.join(format!(
                "raw/{code}/{}-{:02}.json.gz",
                month.year, month.month
            ));
            let same = read_json(&path) == month.to_json();
            assert!(same, "{} is stale; {REGENERATE}", path.display());
        }
        let manifest = read_fixture_manifest(dir)
            .unwrap_or_else(|e| panic!("cannot read {MANIFEST_FILE}: {e}; {REGENERATE}"));
        assert!(manifest == faults, "{MANIFEST_FILE} is stale; {REGENERATE}");
    }

    #[test]
    fn written_fixtures_read_back_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let faults = write_fixtures(dir.path()).unwrap();
        // Random faults, then 5 weekdays of Lebaran 2023 for 10 provinces and 4 items.
        assert_eq!(faults.len(), 15 + 9 + 12 + 5 * 10 * 4);
        assert_matches_generator(dir.path());
    }

    #[test]
    fn committed_fixtures_match_generator() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
        assert_matches_generator(&root);
    }

    /// Prices of a row in a period, preceded by the last weekday before it.
    fn prices_around(
        table: &ReportTable,
        row: &ReportRow,
        period: RangeInclusive<NaiveDate>,
    ) -> Vec<Option<f64>> {
        let columns = table.columns(&period);
        row.prices[columns.start - 1..columns.end].to_vec()
    }

    fn repeats(prices: &[Option<f64>]) -> bool {
        prices[0].is_some() && prices.windows(2).all(|w| w[0] == w[1])
    }

    #[test]
    fn holiday_before_2023_is_missing_and_after_is_repeated() {
        let (table, _) = fixture_reports().unwrap();
        let repeating: Vec<_> = ProvinceId::all().take(10).collect();
        for row in &table.rows {
            let lebaran_2022 = prices_around(&table, row, LEBARAN_2022);
            assert_eq!(lebaran_2022.len(), 1 + 6);
            assert!(lebaran_2022[0].is_some(), "{:?}", row.key);
            assert!(
                lebaran_2022[1..].iter().all(Option::is_none),
                "{:?}",
                row.key
            );

            let lebaran_2023 = prices_around(&table, row, LEBARAN_2023);
            assert_eq!(lebaran_2023.len(), 1 + 5);
            assert!(lebaran_2023.iter().all(Option::is_some), "{:?}", row.key);
            if repeating.contains(&row.key.province) {
                assert!(repeats(&lebaran_2023), "{:?}", row.key);
            }
        }
    }

    #[test]
    fn quiet_day_affects_one_province_and_is_not_a_fault() {
        let (table, faults) = fixture_reports().unwrap();
        let mut quiet: Vec<_> = ProvinceId::all().take(12).collect();
        quiet.retain(|&province| {
            let mut rows = table.rows.iter().filter(|r| r.key.province == province);
            rows.all(|row| repeats(&prices_around(&table, row, QUIET_DAY)))
        });
        assert_eq!(quiet, [QUIET_PROVINCE.parse().unwrap()]);
        assert!(faults.iter().all(|f| !QUIET_DAY.contains(&f.date)));
    }

    #[test]
    fn test_province_appears_in_december_2022_only() {
        let (table, _) = fixture_reports().unwrap();
        for month in fixture_months(&table) {
            let present = month.regions.iter().any(|r| r.name == "Dum");
            assert_eq!(present, (month.year, month.month) == (2022, 12));
            assert_eq!(month.regions[0].name, "Semua Provinsi");
        }
    }

    #[test]
    fn default_fill_limit_bridges_lebaran_but_not_the_long_gap() {
        let config = include_str!("../../../../configs/default.toml");
        let limit = i64::from(Config::from_toml_str(config).unwrap().data.max_ffill_days);

        let (table, faults) = fixture_reports().unwrap();
        let lebaran = table.columns(&LEBARAN_2022);
        let before = table.dates[lebaran.start - 1];
        let closed_days = (table.dates[lebaran.end] - before).num_days() - 1;
        assert_eq!(closed_days, 10);
        assert!(closed_days <= limit);

        let gap: Vec<_> = faults
            .iter()
            .filter(|f| f.kind == FaultKind::LongGap)
            .collect();
        let gap_days = (gap[gap.len() - 1].date - gap[0].date).num_days() + 1;
        assert!(gap_days > limit, "{gap_days} days");
    }
}
