//! The committed fixture set under `tests/fixtures/`.
//!
//! Each province's table is split into two downloads whose date ranges overlap in
//! December 2022, as happens when someone downloads PIHPS in chunks, so ingest can be
//! tested on deduplication. `manifest.json` lists every injected fault.

use std::fs;
use std::path::Path;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use super::raw::{FaultPlan, InjectedFault, RawRegionTable, render_region, reporting_days};
use super::xlsx::write_region_xlsx;
use super::{SyntheticSpec, generate_daily};
use crate::{CoreError, ProvinceId};

/// One fixture file per province: `raw/<province>/<name>.xlsx`, dates `from..=to`.
#[derive(Debug, Clone, Copy)]
pub struct FixtureFile {
    pub name: &'static str,
    pub from: NaiveDate,
    pub to: NaiveDate,
}

const fn ymd(year: i32, month: u32, day: u32) -> NaiveDate {
    match NaiveDate::from_ymd_opt(year, month, day) {
        Some(date) => date,
        None => panic!("invalid fixture date"),
    }
}

pub const FIXTURE_FILES: [FixtureFile; 2] = [
    FixtureFile {
        name: "2021-01-01_2022-12-31",
        from: ymd(2021, 1, 1),
        to: ymd(2022, 12, 31),
    },
    FixtureFile {
        name: "2022-12-01_2023-12-31",
        from: ymd(2022, 12, 1),
        to: ymd(2023, 12, 31),
    },
];

const MANIFEST_FILE: &str = "manifest.json";

#[derive(Debug, Serialize, Deserialize)]
struct Manifest {
    seed: u64,
    faults: Vec<InjectedFault>,
}

/// Every province gets 5 missing cells and 3 ×10 typos; Jawa Barat also loses
/// Cabai Merah Keriting for 12 consecutive reporting days.
pub fn fixture_fault_plan(province: ProvinceId) -> Result<FaultPlan, CoreError> {
    let long_gap = if province.as_str() == "jawa_barat" {
        Some(("cabai_merah_keriting".parse()?, 12))
    } else {
        None
    };
    Ok(FaultPlan {
        missing_cells: 5,
        typos: 3,
        long_gap,
    })
}

/// The fixture tables (one per province, in spec order) with their faults.
pub fn fixture_tables() -> Result<Vec<(RawRegionTable, Vec<InjectedFault>)>, CoreError> {
    let spec = SyntheticSpec::fixture();
    let series = generate_daily(&spec)?;
    let dates = reporting_days(spec.start, spec.end);
    spec.provinces
        .iter()
        .enumerate()
        .map(|(i, &(province, _))| {
            render_region(
                &series,
                province,
                &dates,
                &fixture_fault_plan(province)?,
                spec.seed + i as u64,
            )
        })
        .collect()
}

/// Writes the XLSX files and `manifest.json` under `dir`; returns the sorted faults.
pub fn write_fixtures(dir: &Path) -> Result<Vec<InjectedFault>, CoreError> {
    let mut all_faults = Vec::new();
    for (table, faults) in fixture_tables()? {
        let province_dir = dir.join("raw").join(table.province.as_str());
        fs::create_dir_all(&province_dir)?;
        for file in FIXTURE_FILES {
            write_region_xlsx(
                &table.between(file.from, file.to),
                &province_dir.join(format!("{}.xlsx", file.name)),
            )?;
        }
        all_faults.extend(faults);
    }
    all_faults.sort();

    let manifest = Manifest {
        seed: SyntheticSpec::fixture().seed,
        faults: all_faults,
    };
    fs::write(
        dir.join(MANIFEST_FILE),
        serde_json::to_string_pretty(&manifest)? + "\n",
    )?;
    Ok(manifest.faults)
}

/// Reads the faults recorded in `dir/manifest.json`.
pub fn read_fixture_manifest(dir: &Path) -> Result<Vec<InjectedFault>, CoreError> {
    let manifest: Manifest = serde_json::from_str(&fs::read_to_string(dir.join(MANIFEST_FILE))?)?;
    Ok(manifest.faults)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthetic::raw::format_pihps_date;
    use calamine::{Reader, open_workbook_auto};

    fn read_grid(path: &Path) -> Vec<Vec<String>> {
        let mut workbook = open_workbook_auto(path).unwrap();
        let range = workbook.worksheet_range("Sheet").unwrap();
        range
            .rows()
            .map(|row| row.iter().map(ToString::to_string).collect())
            .collect()
    }

    #[test]
    fn xlsx_roundtrip() {
        let tables = fixture_tables().unwrap();
        let (table, _) = &tables[1];
        assert_eq!(table.province.as_str(), "jawa_barat");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("region.xlsx");
        write_region_xlsx(table, &path).unwrap();

        let grid = read_grid(&path);
        assert_eq!(grid[0][0], "No");
        assert_eq!(grid[0][1], "Komoditas (Rp)");
        assert_eq!(grid[0][2], format_pihps_date(table.dates[0]));
        assert_eq!(grid, table.to_grid());
    }

    #[test]
    fn write_fixtures_writes_overlapping_files_and_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let faults = write_fixtures(dir.path()).unwrap();
        assert_eq!(faults.len(), 3 * (5 + 3) + 12);
        assert_eq!(read_fixture_manifest(dir.path()).unwrap(), faults);

        let jabar = dir.path().join("raw/jawa_barat");
        let first = read_grid(&jabar.join("2021-01-01_2022-12-31.xlsx"));
        let second = read_grid(&jabar.join("2022-12-01_2023-12-31.xlsx"));
        let dec_2022 = format_pihps_date(NaiveDate::from_ymd_opt(2022, 12, 1).unwrap());
        assert!(first[0].contains(&dec_2022) && second[0].contains(&dec_2022));
        assert_eq!(
            first[0][2], "04/ 01/ 2021",
            "2021-01-01 is a holiday, 2-3 Jan a weekend"
        );
        assert!(second[0].last().unwrap().ends_with("/ 2023"));
    }

    #[test]
    fn committed_fixtures_match_generator() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
        let stale = "fixtures are stale: run `cargo run -p pihps-core --example gen_fixtures --features testutil`";
        let mut fresh_faults = Vec::new();
        for (table, faults) in fixture_tables().unwrap() {
            for file in FIXTURE_FILES {
                let path = dir
                    .join("raw")
                    .join(table.province.as_str())
                    .join(format!("{}.xlsx", file.name));
                assert!(path.exists(), "{stale} (missing {})", path.display());
                assert!(
                    read_grid(&path) == table.between(file.from, file.to).to_grid(),
                    "{stale} ({} differs)",
                    path.display()
                );
            }
            fresh_faults.extend(faults);
        }
        fresh_faults.sort();
        assert!(
            read_fixture_manifest(&dir).unwrap() == fresh_faults,
            "{stale} (manifest)"
        );
    }
}
