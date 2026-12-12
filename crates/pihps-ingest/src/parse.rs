//! Reads the raw snapshot: one gzipped JSON file per item and month.
//!
//! Anything unexpected is an error that names the file. The snapshot is pinned, so a
//! surprise means it was changed or damaged, and guessing would corrupt the data silently.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use flate2::read::GzDecoder;
use pihps_core::{CommodityId, ProvinceId, SeriesKey};
use serde::Deserialize;
use serde::de::IgnoredAny;

use crate::IngestError;

const TRADITIONAL_MARKET: u32 = 1;
const FILE_SUFFIX: &str = ".json.gz";
const NO_REPORT: &str = "-";
/// Rows that are not provinces: the national average, and a test entry that PIHPS
/// published by mistake in December 2021.
const SKIPPED_REGIONS: [&str; 2] = ["Semua Provinsi", "Dum"];

/// One published price.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Report {
    pub key: SeriesKey,
    pub date: NaiveDate,
    /// IDR per unit.
    pub price: f64,
}

#[derive(Deserialize)]
struct RawFile {
    meta: RawMeta,
    data: Vec<RawRegion>,
}

#[derive(Deserialize)]
struct RawMeta {
    price_type_id: u32,
    commodity_id: String,
}

#[derive(Deserialize)]
struct RawRegion {
    name: String,
    // Named only to keep them out of `prices`.
    #[serde(rename = "no")]
    _number: IgnoredAny,
    #[serde(rename = "level")]
    _level: IgnoredAny,
    /// Price text by date text, e.g. `"09/05/2022": "45,000"`.
    #[serde(flatten)]
    prices: BTreeMap<String, String>,
}

/// Reads every `<dir>/<item>/<month>.json.gz`, sorted by series, then date.
pub fn read_snapshot(dir: &Path) -> Result<Vec<Report>, IngestError> {
    let mut reports = Vec::new();
    for path in raw_files(dir)? {
        reports.extend(read_file(&path)?);
    }
    if reports.is_empty() {
        return Err(IngestError::NoData(dir.to_owned()));
    }
    reports.sort_by_key(|r| (r.key, r.date));
    // Files may overlap, as long as they agree: identical reports collapse into one.
    reports.dedup();
    reject_conflicts(&reports)?;
    Ok(reports)
}

/// Every raw file, in a stable order so that errors are reproducible.
fn raw_files(dir: &Path) -> Result<Vec<PathBuf>, IngestError> {
    let mut files = Vec::new();
    for folder in sorted_entries(dir)? {
        if folder.is_dir() {
            files.extend(sorted_entries(&folder)?);
        }
    }
    files.retain(|path| path.to_string_lossy().ends_with(FILE_SUFFIX));
    Ok(files)
}

fn sorted_entries(dir: &Path) -> Result<Vec<PathBuf>, IngestError> {
    let entries = fs::read_dir(dir).and_then(|entries| {
        entries
            .map(|entry| Ok(entry?.path()))
            .collect::<io::Result<Vec<_>>>()
    });
    let mut paths = entries.map_err(|source| IngestError::Read {
        path: dir.to_owned(),
        source,
    })?;
    paths.sort();
    Ok(paths)
}

fn read_file(path: &Path) -> Result<Vec<Report>, IngestError> {
    let text = read_gzip(path).map_err(|source| IngestError::Read {
        path: path.to_owned(),
        source,
    })?;
    let file: RawFile = serde_json::from_str(&text).map_err(|source| IngestError::Json {
        path: path.to_owned(),
        source,
    })?;

    if file.meta.price_type_id != TRADITIONAL_MARKET {
        return Err(IngestError::WrongMarket {
            path: path.to_owned(),
            price_type_id: file.meta.price_type_id,
        });
    }
    let code = file.meta.commodity_id;
    let Ok(commodity) = CommodityId::from_pihps_code(&code) else {
        return Err(IngestError::UnknownItem {
            path: path.to_owned(),
            code,
        });
    };

    let mut reports = Vec::new();
    for region in &file.data {
        if !SKIPPED_REGIONS.contains(&region.name.as_str()) {
            reports.extend(read_region(path, commodity, region)?);
        }
    }
    Ok(reports)
}

fn read_gzip(path: &Path) -> io::Result<String> {
    let mut text = String::new();
    GzDecoder::new(File::open(path)?).read_to_string(&mut text)?;
    Ok(text)
}

fn read_region(
    path: &Path,
    commodity: CommodityId,
    region: &RawRegion,
) -> Result<Vec<Report>, IngestError> {
    let province: ProvinceId = region
        .name
        .parse()
        .map_err(|_| IngestError::UnknownRegion {
            path: path.to_owned(),
            name: region.name.clone(),
        })?;
    let key = SeriesKey {
        commodity,
        province,
    };

    let mut reports = Vec::new();
    for (date_text, price_text) in &region.prices {
        let date =
            NaiveDate::parse_from_str(date_text, "%d/%m/%Y").map_err(|_| IngestError::BadDate {
                path: path.to_owned(),
                region: region.name.clone(),
                text: date_text.clone(),
            })?;
        if price_text == NO_REPORT {
            continue;
        }
        let price = parse_price(price_text).ok_or_else(|| IngestError::BadPrice {
            path: path.to_owned(),
            region: region.name.clone(),
            date,
            text: price_text.clone(),
        })?;
        reports.push(Report { key, date, price });
    }
    Ok(reports)
}

/// `16,550` → `16550.0`. Only a positive whole number with commas in the right places
/// counts, so a change of number format upstream cannot turn 35.5 into 355.
fn parse_price(text: &str) -> Option<f64> {
    let mut groups = text.split(',');
    let leading = groups.next()?;
    let well_formed = (1..=3).contains(&leading.len())
        && groups.all(|group| group.len() == 3)
        && text.bytes().all(|b| b.is_ascii_digit() || b == b',');
    if !well_formed {
        return None;
    }
    let price: u32 = text.replace(',', "").parse().ok()?;
    (price > 0).then(|| f64::from(price))
}

/// `reports` must be sorted and free of exact duplicates.
fn reject_conflicts(reports: &[Report]) -> Result<(), IngestError> {
    let conflict = reports
        .windows(2)
        .find(|pair| (pair[0].key, pair[0].date) == (pair[1].key, pair[1].date));
    match conflict {
        Some(pair) => Err(IngestError::Conflict {
            key: pair[0].key,
            date: pair[0].date,
        }),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    use flate2::Compression;
    use flate2::write::GzEncoder;
    use pihps_core::synthetic::fixtures::fixture_reports;
    use pihps_core::synthetic::layout::{RawMonth, RawRegion};
    use serde_json::{Value, json};
    use tempfile::TempDir;

    fn date(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    /// Curly chili in May 2022, with one price per region on 9 May.
    fn month(regions: &[(&str, f64)]) -> RawMonth {
        let region = |&(name, price): &(&str, f64)| {
            RawRegion::province(name, vec![(date("2022-05-09"), Some(price))])
        };
        RawMonth {
            commodity: "cabai_merah_keriting".parse().unwrap(),
            year: 2022,
            month: 5,
            regions: regions.iter().map(region).collect(),
        }
    }

    fn write_json(path: &Path, json: &Value) {
        let mut encoder = GzEncoder::new(File::create(path).unwrap(), Compression::fast());
        encoder.write_all(json.to_string().as_bytes()).unwrap();
        encoder.finish().unwrap();
    }

    /// The error after changing one value in an otherwise valid file.
    fn error_after_setting(pointer: &str, value: Value) -> IngestError {
        let dir = TempDir::new().unwrap();
        let month = month(&[("Aceh", 35_150.0)]);
        let path = month.write(dir.path()).unwrap();
        let mut json = month.to_json();
        *json.pointer_mut(pointer).unwrap() = value;
        write_json(&path, &json);

        let error = read_snapshot(dir.path()).unwrap_err();
        assert!(error.to_string().contains("2022-05.json.gz"), "{error}");
        error
    }

    #[test]
    fn reads_every_fixture_price() {
        let (table, _) = fixture_reports().unwrap();
        let mut expected = Vec::new();
        for row in &table.rows {
            for (&date, price) in table.dates.iter().zip(&row.prices) {
                expected.extend(price.map(|price| Report {
                    key: row.key,
                    date,
                    price,
                }));
            }
        }
        expected.sort_by_key(|r| (r.key, r.date));

        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/raw");
        let reports = read_snapshot(&fixtures).unwrap();
        assert_eq!(reports.len(), expected.len());
        assert!(reports == expected);
    }

    #[test]
    fn skips_national_average_and_test_province() {
        let dir = TempDir::new().unwrap();
        let month = month(&[("Semua Provinsi", 1.0), ("Aceh", 35_150.0), ("Dum", 2.0)]);
        month.write(dir.path()).unwrap();

        let reports = read_snapshot(dir.path()).unwrap();
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].key.commodity, month.commodity);
        assert_eq!(reports[0].key.province.as_str(), "aceh");
        assert_eq!(reports[0].date, date("2022-05-09"));
        assert_eq!(reports[0].price, 35_150.0);
    }

    #[test]
    fn unknown_region_is_an_error() {
        let error = error_after_setting("/data/0/name", json!("Nanggroe Aceh"));
        assert!(
            matches!(&error, IngestError::UnknownRegion { name, .. } if name == "Nanggroe Aceh")
        );
    }

    #[test]
    fn unknown_item_is_an_error() {
        let error = error_after_setting("/meta/commodity_id", json!("com_99"));
        assert!(matches!(&error, IngestError::UnknownItem { code, .. } if code == "com_99"));
    }

    #[test]
    fn wrong_market_is_rejected() {
        let error = error_after_setting("/meta/price_type_id", json!(2));
        assert!(matches!(
            error,
            IngestError::WrongMarket {
                price_type_id: 2,
                ..
            }
        ));
    }

    #[test]
    fn unexpected_column_is_an_error() {
        let error = error_after_setting(
            "/data/0",
            json!({"no": "I", "name": "Aceh", "level": 1, "2022-05-09": "35,150"}),
        );
        assert!(matches!(&error, IngestError::BadDate { text, .. } if text == "2022-05-09"));
    }

    #[test]
    fn price_that_is_not_a_positive_amount_is_rejected() {
        for text in ["0", "-500", "35.5", "", "n/a", "nan", "3,5150", ",500"] {
            let error = error_after_setting("/data/0/09~105~12022", json!(text));
            assert!(
                matches!(&error, IngestError::BadPrice { text: t, .. } if t == text),
                "{text:?}: {error}"
            );
        }
    }

    #[test]
    fn corrupt_file_is_named() {
        let dir = TempDir::new().unwrap();
        let path = month(&[("Aceh", 35_150.0)]).write(dir.path()).unwrap();
        let intact = fs::read(&path).unwrap();
        for content in [&intact[..intact.len() / 2], b"<html>Not found</html>"] {
            fs::write(&path, content).unwrap();
            let error = read_snapshot(dir.path()).unwrap_err();
            assert!(matches!(error, IngestError::Read { .. }), "{error}");
            assert!(error.to_string().contains("2022-05.json.gz"), "{error}");
        }

        write_json(&path, &json!({"message": "Not found"}));
        let error = read_snapshot(dir.path()).unwrap_err();
        assert!(matches!(error, IngestError::Json { .. }), "{error}");
        assert!(error.to_string().contains("2022-05.json.gz"), "{error}");
    }

    #[test]
    fn empty_or_missing_folder_is_an_error() {
        let dir = TempDir::new().unwrap();
        assert!(matches!(
            read_snapshot(dir.path()),
            Err(IngestError::NoData(path)) if path == dir.path()
        ));
        assert!(matches!(
            read_snapshot(&dir.path().join("missing")),
            Err(IngestError::Read { .. })
        ));
    }

    #[test]
    fn same_price_twice_is_fine_but_conflict_is_an_error() {
        let dir = TempDir::new().unwrap();
        let path = month(&[("Aceh", 35_150.0)]).write(dir.path()).unwrap();
        let copy = path.with_file_name("2022-05 copy.json.gz");
        fs::copy(&path, &copy).unwrap();
        assert_eq!(read_snapshot(dir.path()).unwrap().len(), 1);

        write_json(&copy, &month(&[("Aceh", 40_000.0)]).to_json());
        let error = read_snapshot(dir.path()).unwrap_err();
        assert!(
            matches!(error, IngestError::Conflict { date: d, .. } if d == date("2022-05-09")),
            "{error}"
        );
    }
}
