//! The committed fixture set under `tests/fixtures/`.
//!
//! Each province has two files whose dates overlap in December 2022, as happens when
//! someone downloads PIHPS in chunks, so ingest can be tested on deduplication.
//! `manifest.json` lists every injected fault.

use std::fs;
use std::path::Path;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use super::faults::{FaultPlan, InjectedFault, inject_faults};
use super::layout::{RawRegionTable, render_region, reporting_days};
use super::prices::{SyntheticSpec, generate_daily, supported_items};
use super::xlsx::write_region_xlsx;
use crate::{CoreError, ProvinceId};

const SEED: u64 = 20_261_211;
const MANIFEST_FILE: &str = "manifest.json";

const START: NaiveDate = ymd(2021, 1, 1);
const END: NaiveDate = ymd(2023, 12, 31);
/// The date range of each province's files.
const FILE_PERIODS: [(NaiveDate, NaiveDate); 2] =
    [(START, ymd(2022, 12, 31)), (ymd(2022, 12, 1), END)];

/// Evaluated at compile time, so an invalid date does not build.
const fn ymd(year: i32, month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, day).expect("valid date")
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    seed: u64,
    faults: Vec<InjectedFault>,
}

/// Three provinces at contrasting price levels, 2021 to 2023.
pub fn fixture_spec() -> Result<SyntheticSpec, CoreError> {
    Ok(SyntheticSpec {
        start: START,
        end: END,
        provinces: vec![
            ("dki_jakarta".parse()?, 1.05),
            ("jawa_barat".parse()?, 1.00),
            ("papua".parse()?, 1.25),
        ],
        items: supported_items()?,
        seed: SEED,
    })
}

/// Every province gets a few missing prices and typos; Jawa Barat also loses one item for
/// longer than ingest may fill.
fn fault_plan(province: ProvinceId) -> Result<FaultPlan, CoreError> {
    let long_gap = match province.as_str() {
        "jawa_barat" => Some(("cabai_merah_keriting".parse()?, 12)),
        _ => None,
    };
    Ok(FaultPlan {
        missing_cells: 5,
        typos: 3,
        long_gap,
    })
}

/// One faulty table per province, and all faults in manifest order.
fn fixture_tables() -> Result<(Vec<RawRegionTable>, Vec<InjectedFault>), CoreError> {
    let spec = fixture_spec()?;
    let series = generate_daily(&spec)?;
    let dates = reporting_days(spec.start, spec.end);

    let mut tables = Vec::new();
    let mut faults = Vec::new();
    for (&(province, _), seed) in spec.provinces.iter().zip(spec.seed..) {
        let mut table = render_region(&series, province, &dates)?;
        faults.extend(inject_faults(&mut table, &fault_plan(province)?, seed)?);
        tables.push(table);
    }
    faults.sort();
    Ok((tables, faults))
}

/// Writes `raw/<province>/<from>_<to>.xlsx` and `manifest.json` under `dir`, and returns
/// the injected faults.
pub fn write_fixtures(dir: &Path) -> Result<Vec<InjectedFault>, CoreError> {
    let (tables, faults) = fixture_tables()?;
    for table in &tables {
        let province_dir = dir.join("raw").join(table.province.as_str());
        fs::create_dir_all(&province_dir)?;
        for (from, to) in FILE_PERIODS {
            let path = province_dir.join(format!("{from}_{to}.xlsx"));
            write_region_xlsx(&table.between(from, to), &path)?;
        }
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
    use calamine::{Reader, open_workbook_auto};

    /// Reads with a different library than the one that wrote, so a writer bug shows.
    fn read_grid(path: &Path) -> Vec<Vec<String>> {
        let mut workbook = open_workbook_auto(path)
            .unwrap_or_else(|e| panic!("cannot open {}: {e}; {REGENERATE}", path.display()));
        let sheet = workbook.worksheet_range("Sheet").unwrap();
        sheet
            .rows()
            .map(|row| row.iter().map(ToString::to_string).collect())
            .collect()
    }

    const REGENERATE: &str = "if the generator changed, run \
        `cargo run -p pihps-core --example gen_fixtures --features testutil`";

    fn assert_matches_generator(dir: &Path) {
        let (tables, faults) = fixture_tables().unwrap();
        for table in tables {
            for (from, to) in FILE_PERIODS {
                let path = dir.join(format!("raw/{}/{from}_{to}.xlsx", table.province));
                let same = read_grid(&path) == table.between(from, to).to_grid();
                assert!(same, "{} is stale; {REGENERATE}", path.display());
            }
        }
        let same = read_fixture_manifest(dir).unwrap() == faults;
        assert!(same, "{MANIFEST_FILE} is stale; {REGENERATE}");
    }

    #[test]
    fn written_fixtures_read_back_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let faults = write_fixtures(dir.path()).unwrap();
        assert_eq!(faults.len(), 3 * (5 + 3) + 12);
        assert_matches_generator(dir.path());
    }

    #[test]
    fn committed_fixtures_match_generator() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
        assert_matches_generator(&root);
    }

    #[test]
    fn files_overlap_in_december_2022() {
        let (tables, _) = fixture_tables().unwrap();
        let [first, second] = FILE_PERIODS.map(|(from, to)| tables[0].between(from, to).dates);
        let shared: Vec<_> = first.iter().filter(|d| second.contains(d)).collect();
        assert_eq!(shared.len(), 22, "weekdays in December 2022");
        // 1 January 2021 is a holiday and the 2nd and 3rd are a weekend.
        assert_eq!(first[0], ymd(2021, 1, 4));
    }
}
