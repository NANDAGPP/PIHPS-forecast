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
/// The offset of a date outside both ranges.
const FAR: i32 = MAX_DAYS_BEFORE as i32;

/// An event never recurs sooner: a lunar year is 354 or 355 days, and an official date can
/// be set a day off.
const MIN_DAYS_BETWEEN_EVENTS: i64 = 353;

static TABLE: LazyLock<Vec<IslamicYear>> =
    LazyLock::new(|| parse_table(include_str!("../data/islamic_dates.csv")));

/// Parses the embedded table. It is fixed at compile time, so a malformed row is a bug
/// that must fail loudly on first use (and in the tests below), not an input error.
fn parse_table(csv: &str) -> Vec<IslamicYear> {
    csv.lines()
        .filter(|line| !line.starts_with('#'))
        .skip(1) // column names
        .map(|line| {
            parse_row(line).unwrap_or_else(|| panic!("bad row in islamic_dates.csv: {line:?}"))
        })
        .collect()
}

fn parse_row(line: &str) -> Option<IslamicYear> {
    let fields: Vec<&str> = line.split(',').collect();
    let &[year, ramadan_start, idul_fitri, idul_adha, status] = fields.as_slice() else {
        return None;
    };
    Some(IslamicYear {
        year: year.parse().ok()?,
        ramadan_start: ramadan_start.parse().ok()?,
        idul_fitri: idul_fitri.parse().ok()?,
        idul_adha: idul_adha.parse().ok()?,
        status: match status {
            "decided" => DateStatus::Decided,
            "planned" => DateStatus::Planned,
            _ => return None,
        },
    })
}

/// All rows, ordered by year.
pub fn islamic_calendar() -> &'static [IslamicYear] {
    &TABLE
}

/// Dates are answerable only inside the years the table covers.
fn check_in_table(date: NaiveDate) -> Result<(), CoreError> {
    if TABLE.iter().any(|y| y.year == date.year()) {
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
    let events = || TABLE.iter().map(event);
    let days_until_next = events().map(|e| (e - date).num_days()).find(|d| *d >= 0);
    let days_since_last = events().map(|e| (date - e).num_days()).rfind(|d| *d >= 0);

    match (days_since_last, days_until_next) {
        (_, Some(until)) if until <= MAX_DAYS_BEFORE => Ok(until as i32),
        (Some(since), _) if since <= MAX_DAYS_AFTER => Ok(-(since as i32)),
        (Some(_), Some(_)) => Ok(FAR),
        // One neighbour is not in the table. It is certainly far away while the known one
        // is recent enough; after that, "far" would be a guess.
        (Some(since), None) if since + MAX_DAYS_BEFORE < MIN_DAYS_BETWEEN_EVENTS => Ok(FAR),
        (None, Some(until)) if until + MAX_DAYS_AFTER < MIN_DAYS_BETWEEN_EVENTS => Ok(FAR),
        _ => Err(CoreError::OutsideCalendar(date)),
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
    fn offset_is_far_while_the_next_event_cannot_be_close() {
        // 2028 is not in the table, but Idul Fitri never recurs within 353 days.
        for date in ["2027-04-10", "2027-12-27"] {
            assert_eq!(idul_fitri_offset(d(date)).unwrap(), 60, "{date}");
        }
        assert!(idul_fitri_offset(d("2027-12-28")).is_err());
        // The same holds before the first event in the table.
        assert_eq!(idul_fitri_offset(d("2016-03-01")).unwrap(), 60);
        assert!(idul_adha_offset(d("2016-01-01")).is_ok());
    }

    #[test]
    fn table_dates_are_astronomically_plausible() {
        let days = |from: NaiveDate, to: NaiveDate| (to - from).num_days();
        for y in islamic_calendar() {
            assert!(
                (29..=30).contains(&days(y.ramadan_start, y.idul_fitri)),
                "{y:?}"
            );
            assert!(
                (67..=70).contains(&days(y.idul_fitri, y.idul_adha)),
                "{y:?}"
            );
        }
        for pair in islamic_calendar().windows(2) {
            let year = days(pair[0].idul_fitri, pair[1].idul_fitri);
            assert!((353..=356).contains(&year), "{:?}", pair[1]);
        }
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
