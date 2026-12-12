//! Reports in the layout of the raw PIHPS snapshot.
//!
//! One JSON file per item and month. Each row is a region, with one text cell per weekday:
//! `"09/05/2022": "45,000"`, or `"-"` when there was no report.

use std::fs::{self, File};
use std::ops::Range;
use std::path::{Path, PathBuf};

use chrono::{Datelike, NaiveDate};
use flate2::Compression;
use flate2::write::GzEncoder;
use serde_json::{Map, Value, json};

use super::prices::round_to_price_step;
use super::reports::{ReportRow, ReportTable};
use super::ymd;
use crate::{CommodityId, CoreError};

const TRADITIONAL_MARKET: u32 = 1;
const NO_REPORT: &str = "-";

const NATIONAL_AVERAGE: &str = "Semua Provinsi";
const NATIONAL_LEVEL: u8 = 0;
const PROVINCE_LEVEL: u8 = 1;

/// The content of one raw file.
#[derive(Debug, Clone, PartialEq)]
pub struct RawMonth {
    pub commodity: CommodityId,
    pub year: i32,
    pub month: u32,
    pub regions: Vec<RawRegion>,
}

/// One row: the national average or a province.
#[derive(Debug, Clone, PartialEq)]
pub struct RawRegion {
    pub name: String,
    /// 0 for the national average, 1 for a province.
    pub level: u8,
    pub prices: Vec<(NaiveDate, Option<f64>)>,
}

impl RawRegion {
    pub fn province(name: &str, prices: Vec<(NaiveDate, Option<f64>)>) -> Self {
        Self {
            name: name.to_owned(),
            level: PROVINCE_LEVEL,
            prices,
        }
    }

    fn to_json(&self, number: usize) -> Value {
        let mut row = Map::new();
        row.insert("no".to_owned(), roman_numeral(number).into());
        row.insert("name".to_owned(), self.name.clone().into());
        row.insert("level".to_owned(), self.level.into());
        for (date, price) in &self.prices {
            let text = price.map_or_else(|| NO_REPORT.to_owned(), format_idr);
            row.insert(date.format("%d/%m/%Y").to_string(), text.into());
        }
        row.into()
    }
}

impl RawMonth {
    pub fn to_json(&self) -> Value {
        let first_day = ymd(self.year, self.month, 1);
        let last_day = ymd(self.year, self.month, first_day.num_days_in_month().into());
        let rows = self.regions.iter().zip(1..);
        json!({
            "meta": {
                "price_type_id": TRADITIONAL_MARKET,
                "commodity_id": self.commodity.pihps_code(),
                "start_date": first_day,
                "end_date": last_day,
            },
            "data": rows.map(|(region, number)| region.to_json(number)).collect::<Vec<_>>(),
        })
    }

    /// Writes `<raw_dir>/<item code>/<YYYY-MM>.json.gz` and returns its path.
    pub fn write(&self, raw_dir: &Path) -> Result<PathBuf, CoreError> {
        let code = self.commodity.pihps_code().ok_or_else(|| {
            CoreError::Synthetic(format!("{} is a group and has no file", self.commodity))
        })?;
        let folder = raw_dir.join(code);
        fs::create_dir_all(&folder)?;
        let path = folder.join(format!("{}-{:02}.json.gz", self.year, self.month));

        // The encoder leaves the timestamp at zero, so the same content gives the same bytes.
        let mut encoder = GzEncoder::new(File::create(&path)?, Compression::best());
        serde_json::to_writer(&mut encoder, &self.to_json())?;
        encoder.finish()?;
        Ok(path)
    }
}

/// Splits a table into raw files: one per item and month, items in PIHPS order.
pub fn render_months(table: &ReportTable) -> Vec<RawMonth> {
    let months = month_columns(&table.dates);
    let mut files = Vec::new();
    for item in CommodityId::items() {
        let rows = table.rows.iter().filter(|row| row.key.commodity == item);
        let rows: Vec<_> = rows.collect();
        if !rows.is_empty() {
            let columns = months.iter().cloned();
            files.extend(columns.map(|c| render_month(item, &table.dates, &rows, c)));
        }
    }
    files
}

/// The range of columns each month covers.
fn month_columns(dates: &[NaiveDate]) -> Vec<Range<usize>> {
    let mut start = 0;
    dates
        .chunk_by(|a, b| (a.year(), a.month()) == (b.year(), b.month()))
        .map(|month| {
            let columns = start..start + month.len();
            start = columns.end;
            columns
        })
        .collect()
}

/// `rows` are the provinces reporting `item`; `columns` is never empty.
fn render_month(
    item: CommodityId,
    dates: &[NaiveDate],
    rows: &[&ReportRow],
    columns: Range<usize>,
) -> RawMonth {
    let first_day = dates[columns.start];
    let national = RawRegion {
        name: NATIONAL_AVERAGE.to_owned(),
        level: NATIONAL_LEVEL,
        prices: columns
            .clone()
            .map(|column| (dates[column], average(rows, column)))
            .collect(),
    };
    let provinces = rows.iter().map(|row| {
        let prices = columns.clone().map(|c| (dates[c], row.prices[c]));
        RawRegion::province(row.key.province.name(), prices.collect())
    });
    RawMonth {
        commodity: item,
        year: first_day.year(),
        month: first_day.month(),
        regions: std::iter::once(national).chain(provinces).collect(),
    }
}

/// The mean of the provinces that reported, if any did.
fn average(rows: &[&ReportRow], column: usize) -> Option<f64> {
    let reported: Vec<f64> = rows.iter().filter_map(|row| row.prices[column]).collect();
    let mean = reported.iter().sum::<f64>() / reported.len() as f64;
    (!reported.is_empty()).then(|| round_to_price_step(mean))
}

/// `16550.0` → `16,550`
fn format_idr(price: f64) -> String {
    let digits = format!("{price:.0}");
    let mut text = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// PIHPS numbers its rows in Roman numerals; there are never more than 39.
fn roman_numeral(number: usize) -> String {
    const ONES: [&str; 10] = ["", "I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX"];
    "X".repeat(number / 10) + ONES[number % 10]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SeriesKey;

    fn date(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    /// Excerpt of a real response (curly chili, May 2022), without the two keys that record
    /// when and from where it was downloaded.
    const REAL_EXCERPT: &str = r#"{
        "meta": {
            "price_type_id": 1,
            "commodity_id": "com_14",
            "start_date": "2022-05-01",
            "end_date": "2022-05-31"
        },
        "data": [
            {
                "no": "I", "name": "Semua Provinsi", "level": 0,
                "06/05/2022": "83,150", "09/05/2022": "45,000"
            },
            {
                "no": "II", "name": "Aceh", "level": 1,
                "06/05/2022": "-", "09/05/2022": "35,150"
            }
        ]
    }"#;

    #[test]
    fn json_matches_the_pihps_structure() {
        let region = |name: &str, level, prices: [Option<f64>; 2]| RawRegion {
            name: name.to_owned(),
            level,
            prices: [date("2022-05-06"), date("2022-05-09")]
                .into_iter()
                .zip(prices)
                .collect(),
        };
        let month = RawMonth {
            commodity: "cabai_merah_keriting".parse().unwrap(),
            year: 2022,
            month: 5,
            regions: vec![
                region("Semua Provinsi", 0, [Some(83_150.0), Some(45_000.0)]),
                region("Aceh", 1, [None, Some(35_150.0)]),
            ],
        };
        let excerpt: Value = serde_json::from_str(REAL_EXCERPT).unwrap();
        // As text, so the order of the keys is compared too.
        assert_eq!(month.to_json().to_string(), excerpt.to_string());
    }

    #[test]
    fn prices_have_thousands_separators() {
        for (price, text) in [
            (950.0, "950"),
            (16_550.0, "16,550"),
            (149_950.0, "149,950"),
            (1_500_000.0, "1,500,000"),
        ] {
            assert_eq!(format_idr(price), text);
        }
    }

    #[test]
    fn row_numbers_are_roman() {
        for (number, text) in [(1, "I"), (4, "IV"), (9, "IX"), (14, "XIV"), (36, "XXXVI")] {
            assert_eq!(roman_numeral(number), text);
        }
    }

    #[test]
    fn one_file_per_item_and_month_with_a_national_average() {
        let key = |commodity: &str, province: &str| SeriesKey {
            commodity: commodity.parse().unwrap(),
            province: province.parse().unwrap(),
        };
        let table = ReportTable {
            dates: vec![date("2022-01-31"), date("2022-02-01"), date("2022-02-02")],
            rows: vec![
                ReportRow {
                    key: key("cabai_merah_keriting", "aceh"),
                    prices: vec![Some(100.0), Some(300.0), None],
                },
                ReportRow {
                    key: key("beras_kualitas_medium_i", "aceh"),
                    prices: vec![None, None, Some(50.0)],
                },
                ReportRow {
                    key: key("cabai_merah_keriting", "bali"),
                    prices: vec![Some(250.0), None, None],
                },
            ],
        };
        let months = render_months(&table);
        let labels: Vec<_> = months
            .iter()
            .map(|m| (m.commodity.as_str(), m.year, m.month))
            .collect();
        assert_eq!(
            labels,
            [
                ("beras_kualitas_medium_i", 2022, 1),
                ("beras_kualitas_medium_i", 2022, 2),
                ("cabai_merah_keriting", 2022, 1),
                ("cabai_merah_keriting", 2022, 2),
            ]
        );

        let january = &months[2].regions;
        let names: Vec<_> = january.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["Semua Provinsi", "Aceh", "Bali"]);
        // (100 + 250) / 2, rounded to the PIHPS step of 50.
        assert_eq!(january[0].prices, [(date("2022-01-31"), Some(200.0))]);
        let february = &months[3].regions;
        assert_eq!(
            february[0].prices,
            [
                (date("2022-02-01"), Some(300.0)),
                (date("2022-02-02"), None)
            ]
        );
    }
}
