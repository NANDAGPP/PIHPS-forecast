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
use super::ymd;
use crate::{CoreError, ProvinceId};

const SEED: u64 = 20_261_211;
const MANIFEST_FILE: &str = "manifest.json";

const START: NaiveDate = ymd(2021, 1, 1);
const END: NaiveDate = ymd(2023, 12, 31);
/// The date range of each province's files.
const FILE_PERIODS: [(NaiveDate, NaiveDate); 2] =
    [(START, ymd(2022, 12, 31)), (ymd(2022, 12, 1), END)];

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

/// Every province gets a few missing prices and typos; Jawa Barat also loses one
/// commodity for longer than ingest may fill.
fn fault_plan(province: ProvinceId) -> Result<FaultPlan, CoreError> {
    let long_gap = match province.as_str() {
        "jawa_barat" => Some(("cabai_merah".parse()?, 12)),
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
    use crate::synthetic::faults::FaultKind;
    use crate::{Config, Level};
    use calamine::{Data, Reader, open_workbook_auto};

    /// Reads with a different library than the one that wrote, so a writer bug shows.
    fn read_grid(path: &Path) -> Vec<Vec<String>> {
        let mut workbook = open_workbook_auto(path)
            .unwrap_or_else(|e| panic!("cannot open {}: {e}; {REGENERATE}", path.display()));
        let sheet = workbook.worksheet_range("Sheet").unwrap();
        sheet
            .rows()
            .map(|row| row.iter().map(text).collect())
            .collect()
    }

    /// PIHPS stores prices as text, so a numeric cell is a writer bug.
    fn text(cell: &Data) -> String {
        match cell {
            Data::String(text) => text.clone(),
            other => panic!("expected a text cell, got {other:?}"),
        }
    }

    const REGENERATE: &str = "if the generator changed, run \
        `cargo run -p pihps-core --example gen_fixtures --features testutil`";

    /// Counts recursively, so a fixture left over from an old layout is noticed.
    fn file_count(dir: &Path) -> usize {
        let entries = fs::read_dir(dir)
            .unwrap_or_else(|e| panic!("cannot list {}: {e}; {REGENERATE}", dir.display()));
        entries
            .map(|entry| entry.unwrap().path())
            .map(|path| if path.is_dir() { file_count(&path) } else { 1 })
            .sum()
    }

    fn assert_matches_generator(dir: &Path) {
        let (tables, faults) = fixture_tables().unwrap();
        assert_eq!(
            file_count(&dir.join("raw")),
            tables.len() * FILE_PERIODS.len()
        );
        for table in tables {
            for (from, to) in FILE_PERIODS {
                let path = dir.join(format!("raw/{}/{from}_{to}.xlsx", table.province));
                let same = read_grid(&path) == table.between(from, to).to_grid();
                assert!(same, "{} is stale; {REGENERATE}", path.display());
            }
        }
        let manifest = read_fixture_manifest(dir)
            .unwrap_or_else(|e| panic!("cannot read {MANIFEST_FILE}: {e}; {REGENERATE}"));
        let same = manifest == faults;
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
    fn default_fill_limit_bridges_lebaran_but_not_the_long_gap() {
        let config = include_str!("../../../../configs/default.toml");
        let limit = i64::from(Config::from_toml_str(config).unwrap().data.max_ffill_days);
        let longest_run = |dates: &[NaiveDate]| {
            let missing = dates.windows(2).map(|w| (w[1] - w[0]).num_days() - 1);
            missing.max().unwrap()
        };

        let (tables, faults) = fixture_tables().unwrap();
        assert_eq!(longest_run(&tables[0].dates), 10, "Lebaran 2022");
        assert!(longest_run(&tables[0].dates) <= limit);

        let gap: Vec<_> = faults
            .iter()
            .filter(|f| f.kind == FaultKind::LongGap)
            .collect();
        let gap_days = (gap[gap.len() - 1].date - gap[0].date).num_days() + 1;
        assert!(gap_days > limit, "{gap_days} days");
    }

    #[test]
    fn every_fault_kind_hits_the_default_model_level() {
        let (_, faults) = fixture_tables().unwrap();
        for kind in [
            FaultKind::Missing,
            FaultKind::TypoTimes10,
            FaultKind::LongGap,
        ] {
            let hit = faults
                .iter()
                .any(|f| f.kind == kind && f.commodity.info().level == Level::Group);
            assert!(hit, "no {kind:?} fault on a group row");
        }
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
