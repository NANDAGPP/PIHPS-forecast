//! Islamic calendar events that move food prices: Ramadan, Idul Fitri (Lebaran) and Idul Adha.
//!
//! Dates follow the Indonesian government (Kementerian Agama), which can differ by a day
//! from other organisations. The table lives in `data/islamic_dates.csv` and is compiled
//! into the binary with `include_str!`, so there is no file to ship or lose at runtime.

use std::sync::LazyLock;

use chrono::{Datelike, NaiveDate};

use crate::CoreError;

/// Whether a row's dates are final.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateStatus {
    /// Set by Kementerian Agama after the sidang isbat.
    Decided,
    /// Taken from the SKB 3 Menteri holiday schedule; may still move by a day.
    Planned,
}

/// The three events of one Gregorian year.
#[derive(Debug, Clone)]
pub struct IslamicYear {
    pub year: i32,
    pub ramadan_start: NaiveDate,
    pub idul_fitri: NaiveDate,
    pub idul_adha: NaiveDate,
    pub status: DateStatus,
}

/// How far ahead of an event the offset features look.
const MAX_DAYS_BEFORE: i64 = 60;
/// How long after an event the offset features keep counting.
const MAX_DAYS_AFTER: i64 = 30;

static TABLE: LazyLock<Vec<IslamicYear>> =
    LazyLock::new(|| parse_table(include_str!("../data/islamic_dates.csv")));

/// Parses the embedded table. It is fixed at compile time, so a malformed table is a bug
/// that must fail loudly on first use (and in the tests below), not an input error.
fn parse_table(text: &str) -> Vec<IslamicYear> {
    let date = |s: &str| -> NaiveDate {
        s.parse()
            .unwrap_or_else(|e| panic!("bad date {s:?} in islamic_dates.csv: {e}"))
    };
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#') && !line.starts_with("year,"))
        .map(|line| {
            let f: Vec<&str> = line.split(',').map(str::trim).collect();
            assert_eq!(
                f.len(),
                5,
                "expected 5 fields in islamic_dates.csv: {line:?}"
            );
            IslamicYear {
                year: f[0]
                    .parse()
                    .unwrap_or_else(|e| panic!("bad year in islamic_dates.csv {line:?}: {e}")),
                ramadan_start: date(f[1]),
                idul_fitri: date(f[2]),
                idul_adha: date(f[3]),
                status: match f[4] {
                    "decided" => DateStatus::Decided,
                    "planned" => DateStatus::Planned,
                    other => panic!("bad status {other:?} in islamic_dates.csv"),
                },
            }
        })
        .collect()
}

/// All rows, ordered by year.
pub fn islamic_calendar() -> &'static [IslamicYear] {
    &TABLE
}

/// Dates are answerable only inside the years the table covers.
fn check_in_table(date: NaiveDate) -> Result<(), CoreError> {
    let (first, last) = match (TABLE.first(), TABLE.last()) {
        (Some(first), Some(last)) => (first.year, last.year),
        _ => return Err(CoreError::OutsideCalendar(date)),
    };
    if (first..=last).contains(&date.year()) {
        Ok(())
    } else {
        Err(CoreError::OutsideCalendar(date))
    }
}

/// True from 1 Ramadan up to (not including) Idul Fitri.
pub fn is_ramadan(date: NaiveDate) -> Result<bool, CoreError> {
    check_in_table(date)?;
    Ok(TABLE
        .iter()
        .any(|y| y.ramadan_start <= date && date < y.idul_fitri))
}

/// Signed distance to Idul Fitri, clipped: `0..=60` counts down to the next one,
/// `-30..=-1` counts the days since the last one, and `60` means "far from both".
pub fn idul_fitri_offset(date: NaiveDate) -> Result<i32, CoreError> {
    event_offset(date, |y| y.idul_fitri)
}

/// Same rule as [`idul_fitri_offset`], for Idul Adha.
pub fn idul_adha_offset(date: NaiveDate) -> Result<i32, CoreError> {
    event_offset(date, |y| y.idul_adha)
}

fn event_offset(date: NaiveDate, event: fn(&IslamicYear) -> NaiveDate) -> Result<i32, CoreError> {
    check_in_table(date)?;
    let next = TABLE.iter().map(event).find(|e| *e >= date);
    let prev = TABLE.iter().rev().map(event).find(|e| *e <= date);

    if let Some(next) = next {
        let days = (next - date).num_days();
        if days <= MAX_DAYS_BEFORE {
            return Ok(days as i32);
        }
    }
    if let Some(prev) = prev {
        let days = (date - prev).num_days();
        if days <= MAX_DAYS_AFTER {
            return Ok(-(days as i32));
        }
    }
    // "Far from both" is only true if we know both neighbours; otherwise the answer
    // depends on an event the table does not have.
    if next.is_some() && prev.is_some() {
        Ok(MAX_DAYS_BEFORE as i32)
    } else {
        Err(CoreError::OutsideCalendar(date))
    }
}

/// 15 December to 5 January: Christmas and New Year demand.
pub fn is_year_end(date: NaiveDate) -> bool {
    (date.month() == 12 && date.day() >= 15) || (date.month() == 1 && date.day() <= 5)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CoreError;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    #[test]
    fn table_is_contiguous_and_ordered() {
        let table = islamic_calendar();
        let years: Vec<i32> = table.iter().map(|y| y.year).collect();
        assert_eq!(years, (2016..=2027).collect::<Vec<_>>());
        for y in table {
            assert!(y.ramadan_start < y.idul_fitri, "{}", y.year);
            assert!(y.idul_fitri < y.idul_adha, "{}", y.year);
        }
        assert_eq!(table.last().unwrap().status, DateStatus::Planned);
        assert_eq!(table[10].status, DateStatus::Decided);
    }

    #[test]
    fn known_government_dates() {
        let y26 = islamic_calendar().iter().find(|y| y.year == 2026).unwrap();
        assert_eq!(
            (y26.ramadan_start, y26.idul_fitri, y26.idul_adha),
            (d("2026-02-19"), d("2026-03-21"), d("2026-05-27"))
        );
        let y23 = islamic_calendar().iter().find(|y| y.year == 2023).unwrap();
        assert_eq!(y23.idul_fitri, d("2023-04-22"));
    }

    #[test]
    fn is_ramadan_boundaries() {
        assert!(!is_ramadan(d("2026-02-18")).unwrap());
        assert!(is_ramadan(d("2026-02-19")).unwrap());
        assert!(is_ramadan(d("2026-03-20")).unwrap());
        assert!(!is_ramadan(d("2026-03-21")).unwrap());
    }

    #[test]
    fn idul_fitri_offset_rules() {
        for (date, want) in [
            ("2026-03-21", 0),
            ("2026-03-01", 20),
            ("2026-01-20", 60),
            ("2026-01-19", 60),
            ("2026-03-22", -1),
            ("2026-04-20", -30),
            ("2026-04-21", 60),
        ] {
            assert_eq!(idul_fitri_offset(d(date)).unwrap(), want, "{date}");
        }
    }

    #[test]
    fn idul_adha_offset_rules() {
        assert_eq!(idul_adha_offset(d("2026-05-20")).unwrap(), 7);
        assert_eq!(idul_adha_offset(d("2026-06-26")).unwrap(), -30);
    }

    #[test]
    fn outside_table_is_error() {
        assert!(matches!(
            idul_fitri_offset(d("2015-06-01")),
            Err(CoreError::OutsideCalendar(_))
        ));
        assert!(matches!(
            idul_fitri_offset(d("2027-12-31")),
            Err(CoreError::OutsideCalendar(_))
        ));
        assert!(matches!(
            is_ramadan(d("2028-01-01")),
            Err(CoreError::OutsideCalendar(_))
        ));
    }

    #[test]
    fn year_end_window() {
        assert!(!is_year_end(d("2025-12-14")) && is_year_end(d("2025-12-15")));
        assert!(is_year_end(d("2026-01-05")) && !is_year_end(d("2026-01-06")));
    }
}
