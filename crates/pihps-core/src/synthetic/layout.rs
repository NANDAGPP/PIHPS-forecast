//! Prices in the layout of a PIHPS "Tabel Harga Berdasarkan Daerah" download.
//!
//! Confirmed against a real file: one row per commodity group (Roman numeral) followed by
//! its items (`1`, `2`, ...), one column per reporting day, and prices as text with
//! thousands separators (`16,550`).

use chrono::{Datelike, NaiveDate, Weekday};

use super::prices::{DailySeries, days, round_to_price_step};
use super::ymd;
use crate::{CommodityId, CoreError, Level, ProvinceId, SeriesKey};

const HEADER: [&str; 2] = ["No", "Komoditas (Rp)"];

/// One region's table as a PIHPS download contains it.
#[derive(Debug, Clone, PartialEq)]
pub struct RawRegionTable {
    pub province: ProvinceId,
    pub dates: Vec<NaiveDate>,
    pub rows: Vec<RawRow>,
}

/// One commodity, with a text cell per date.
#[derive(Debug, Clone, PartialEq)]
pub struct RawRow {
    pub number: String,
    pub name: String,
    pub cells: Vec<String>,
}

impl RawRegionTable {
    /// The table as spreadsheet cells, header row first.
    pub fn to_grid(&self) -> Vec<Vec<String>> {
        let mut header = HEADER.map(str::to_owned).to_vec();
        header.extend(self.dates.iter().copied().map(format_pihps_date));

        let mut grid = vec![header];
        grid.extend(self.rows.iter().map(|row| {
            let mut line = vec![row.number.clone(), row.name.clone()];
            line.extend_from_slice(&row.cells);
            line
        }));
        grid
    }

    /// Only the columns dated `from..=to`, like a download of a shorter period.
    pub fn between(&self, from: NaiveDate, to: NaiveDate) -> Self {
        // Dates are sorted, so the period is one contiguous range of columns.
        let columns =
            self.dates.partition_point(|d| *d < from)..self.dates.partition_point(|d| *d <= to);
        Self {
            province: self.province,
            dates: self.dates[columns.clone()].to_vec(),
            rows: self
                .rows
                .iter()
                .map(|row| RawRow {
                    cells: row.cells[columns.clone()].to_vec(),
                    ..row.clone()
                })
                .collect(),
        }
    }
}

/// Lays out one province's series. A group's price is the mean of its items.
pub fn render_region(
    series: &[DailySeries],
    province: ProvinceId,
    dates: &[NaiveDate],
) -> Result<RawRegionTable, CoreError> {
    let mut rows = Vec::new();
    for group in CommodityId::all().filter(|c| c.info().level == Level::Group) {
        let items = CommodityId::all()
            .filter(|c| c.info().level == Level::Item && c.info().group_id == group.as_str())
            .filter_map(|commodity| {
                let key = SeriesKey {
                    commodity,
                    province,
                };
                series.iter().find(|s| s.key == key)
            })
            .map(|s| Ok((s.key.commodity, prices_on(s, dates)?)))
            .collect::<Result<Vec<_>, CoreError>>()?;
        if items.is_empty() {
            continue;
        }

        let group_prices: Vec<f64> = (0..dates.len())
            .map(|day| {
                let total: f64 = items.iter().map(|(_, prices)| prices[day]).sum();
                round_to_price_step(total / items.len() as f64)
            })
            .collect();
        rows.push(price_row(group, &group_prices));
        rows.extend(items.iter().map(|(item, prices)| price_row(*item, prices)));
    }

    if rows.is_empty() {
        return Err(CoreError::Synthetic(format!("no series for {province}")));
    }
    Ok(RawRegionTable {
        province,
        dates: dates.to_vec(),
        rows,
    })
}

fn prices_on(series: &DailySeries, dates: &[NaiveDate]) -> Result<Vec<f64>, CoreError> {
    dates
        .iter()
        .map(|&date| {
            series.price_on(date).ok_or_else(|| {
                CoreError::Synthetic(format!("no {} price on {date}", series.key.commodity))
            })
        })
        .collect()
}

fn price_row(commodity: CommodityId, prices: &[f64]) -> RawRow {
    RawRow {
        number: commodity.info().number.to_owned(),
        name: printed_name(commodity),
        cells: prices.iter().copied().map(format_idr).collect(),
    }
}

/// PIHPS prints this one name with a trailing space; ingest has to cope with it.
fn printed_name(commodity: CommodityId) -> String {
    let name = commodity.info().pihps_name;
    match commodity.as_str() {
        "cabai_merah_keriting" => format!("{name} "),
        _ => name.to_owned(),
    }
}

/// Weekdays off around Idul Fitri in the fixture years: the holiday itself plus *cuti
/// bersama*, per the final SKB 3 Menteri of each year.
const LEBARAN_CLOSURES: [(NaiveDate, NaiveDate); 3] = [
    (ymd(2021, 5, 12), ymd(2021, 5, 14)),
    (ymd(2022, 4, 29), ymd(2022, 5, 6)),
    (ymd(2023, 4, 19), ymd(2023, 4, 25)),
];

/// The days PIHPS publishes prices, for dates in 2021 to 2023.
///
/// Real downloads skip more single holidays; the Lebaran closure is the one that matters,
/// because it is the longest gap that has to be bridged.
pub fn reporting_days(start: NaiveDate, end: NaiveDate) -> Vec<NaiveDate> {
    days(start, end)
        .filter(|&d| !is_weekend(d) && !is_fixed_holiday(d) && !is_lebaran_closure(d))
        .collect()
}

fn is_weekend(date: NaiveDate) -> bool {
    matches!(date.weekday(), Weekday::Sat | Weekday::Sun)
}

/// New Year, Independence Day and Christmas.
fn is_fixed_holiday(date: NaiveDate) -> bool {
    matches!((date.month(), date.day()), (1, 1) | (8, 17) | (12, 25))
}

fn is_lebaran_closure(date: NaiveDate) -> bool {
    LEBARAN_CLOSURES
        .iter()
        .any(|(first, last)| (*first..=*last).contains(&date))
}

/// `16550.0` → `16,550`
pub fn format_idr(price: f64) -> String {
    group_thousands(&format!("{price:.0}"))
}

pub(super) fn group_thousands(digits: &str) -> String {
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// `2026-12-03` → `03/ 12/ 2026`; the spaces are in the original.
pub fn format_pihps_date(date: NaiveDate) -> String {
    date.format("%d/ %m/ %Y").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthetic::fixtures::fixture_spec;
    use crate::synthetic::prices::generate_daily;

    fn date(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn jawa_barat() -> (Vec<DailySeries>, RawRegionTable) {
        let spec = fixture_spec().unwrap();
        let series = generate_daily(&spec).unwrap();
        let dates = reporting_days(spec.start, spec.end);
        let table = render_region(&series, "jawa_barat".parse().unwrap(), &dates).unwrap();
        (series, table)
    }

    #[test]
    fn idr_has_thousands_separators() {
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
    fn dates_match_the_pihps_header() {
        assert_eq!(format_pihps_date(date("2026-12-03")), "03/ 12/ 2026");
    }

    #[test]
    fn reporting_days_skip_weekends_and_holidays() {
        let days = reporting_days(date("2022-01-01"), date("2022-12-31"));
        for (absent, why) in [
            ("2022-12-03", "Saturday"),
            ("2022-12-04", "Sunday"),
            ("2022-08-17", "Independence Day"),
            ("2022-04-29", "first day of the Lebaran closure"),
            ("2022-05-06", "last day of the Lebaran closure"),
        ] {
            assert!(!days.contains(&date(absent)), "{absent} is {why}");
        }
        assert!(days.contains(&date("2022-04-28")) && days.contains(&date("2022-05-09")));
    }

    #[test]
    fn rows_follow_the_pihps_order_and_names() {
        let (_, table) = jawa_barat();
        let labels: Vec<_> = table
            .rows
            .iter()
            .map(|r| (r.number.as_str(), r.name.as_str()))
            .collect();
        assert_eq!(labels.len(), 4 + 12, "groups + items");
        assert_eq!(labels[0], ("I", "Beras"));
        assert_eq!(labels[1], ("1", "Beras Kualitas Bawah I"));
        assert!(
            labels.contains(&("2", "Cabai Merah Keriting ")),
            "trailing space"
        );
        assert!(
            table
                .rows
                .iter()
                .all(|r| r.cells.len() == table.dates.len())
        );
    }

    #[test]
    fn group_price_is_the_rounded_mean_of_its_items() {
        let (series, table) = jawa_barat();
        let price = |item: &str| {
            series
                .iter()
                .find(|s| s.key.province == table.province && s.key.commodity.as_str() == item)
                .and_then(|s| s.price_on(table.dates[0]))
                .unwrap()
        };
        let mean = (price("cabai_merah_besar") + price("cabai_merah_keriting")) / 2.0;
        let group = table.rows.iter().find(|r| r.name == "Cabai Merah").unwrap();
        assert_eq!(group.cells[0], format_idr((mean / 50.0).round() * 50.0));
    }

    #[test]
    fn between_keeps_both_end_dates() {
        let (_, table) = jawa_barat();
        let (from, to) = (table.dates[3], table.dates[6]);
        let part = table.between(from, to);
        assert_eq!(part.dates, table.dates[3..=6]);
        assert_eq!(part.rows[1].cells, table.rows[1].cells[3..=6]);
        assert_eq!(part.rows[1].name, table.rows[1].name);
    }

    #[test]
    fn missing_province_or_date_is_an_error() {
        let (series, table) = jawa_barat();
        let bali = "bali".parse().unwrap();
        assert!(render_region(&series, bali, &table.dates).is_err());
        assert!(render_region(&series, table.province, &[date("1999-01-01")]).is_err());
    }
}
