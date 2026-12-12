//! What every province reports on each weekday, including how PIHPS shows holidays.

use std::ops::{Range, RangeInclusive};

use chrono::{Datelike, NaiveDate, Weekday};

use super::prices::DailySeries;
use crate::{ProvinceId, SeriesKey};

/// One row per series, one column per weekday.
#[derive(Debug, Clone, PartialEq)]
pub struct ReportTable {
    pub dates: Vec<NaiveDate>,
    pub rows: Vec<ReportRow>,
}

/// The prices of one series; `None` on a day without a report.
#[derive(Debug, Clone, PartialEq)]
pub struct ReportRow {
    pub key: SeriesKey,
    pub prices: Vec<Option<f64>>,
}

impl ReportTable {
    /// Every weekday price of `series`, which must all cover the same dates.
    pub fn from_daily(series: &[DailySeries]) -> Self {
        let calendar = series.first().map_or(&[][..], |s| &s.prices);
        let dates: Vec<_> = calendar
            .iter()
            .map(|(date, _)| *date)
            .filter(|date| !matches!(date.weekday(), Weekday::Sat | Weekday::Sun))
            .collect();
        let rows = series
            .iter()
            .map(|s| ReportRow {
                key: s.key,
                prices: dates.iter().map(|&date| s.price_on(date)).collect(),
            })
            .collect();
        Self { dates, rows }
    }

    /// Removes every report in `period`. PIHPS showed holidays this way until 2022.
    pub fn close_markets(&mut self, period: RangeInclusive<NaiveDate>) {
        let columns = self.columns(&period);
        for row in &mut self.rows {
            row.prices[columns.clone()].fill(None);
        }
    }

    /// Replaces a province's reports in `period` with its last ones before it. PIHPS shows
    /// holidays this way since 2023.
    pub fn repeat_prices(&mut self, province: ProvinceId, period: RangeInclusive<NaiveDate>) {
        let columns = self.columns(&period);
        for row in self.rows.iter_mut().filter(|r| r.key.province == province) {
            let last_before = row.prices[..columns.start].iter().rev().find_map(|p| *p);
            row.prices[columns.clone()].fill(last_before);
        }
    }

    /// The columns dated within `period`.
    pub(super) fn columns(&self, period: &RangeInclusive<NaiveDate>) -> Range<usize> {
        let start = self.dates.partition_point(|d| d < period.start());
        let end = self.dates.partition_point(|d| d <= period.end());
        start..end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    /// Aceh and Bali from Thursday 5 to Tuesday 10 January 2023, priced 100, 200, ...
    fn table() -> ReportTable {
        let series = ["aceh", "bali"].map(|province| DailySeries {
            key: SeriesKey {
                commodity: "cabai_merah_keriting".parse().unwrap(),
                province: province.parse().unwrap(),
            },
            prices: date("2023-01-05")
                .iter_days()
                .zip([100.0, 200.0, 300.0, 400.0, 500.0, 600.0])
                .collect(),
        });
        ReportTable::from_daily(&series)
    }

    #[test]
    fn only_weekdays_are_reported() {
        let table = table();
        let expected = ["2023-01-05", "2023-01-06", "2023-01-09", "2023-01-10"].map(date);
        assert_eq!(table.dates, expected);
        assert_eq!(table.rows[0].prices, [100.0, 200.0, 500.0, 600.0].map(Some));
    }

    #[test]
    fn closed_markets_report_nothing() {
        let mut table = table();
        table.close_markets(date("2023-01-06")..=date("2023-01-09"));
        for row in table.rows {
            assert_eq!(row.prices, [Some(100.0), None, None, Some(600.0)]);
        }
    }

    #[test]
    fn repeated_prices_affect_one_province() {
        let mut table = table();
        table.repeat_prices(
            "bali".parse().unwrap(),
            date("2023-01-06")..=date("2023-01-09"),
        );
        assert_eq!(table.rows[0].prices, [100.0, 200.0, 500.0, 600.0].map(Some));
        assert_eq!(table.rows[1].prices, [100.0, 100.0, 100.0, 600.0].map(Some));
    }
}
