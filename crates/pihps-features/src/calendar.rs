//! Features of the target date. They may look ahead of the origin, because the calendar is
//! known in advance.

use std::collections::BTreeSet;
use std::f64::consts::TAU;

use chrono::{Datelike, Days, NaiveDate};
use pihps_core::calendar::{idul_adha_offset, idul_fitri_offset, is_ramadan, is_year_end};
use pihps_core::{CoreError, Horizon};
use polars::prelude::{Column, DataFrame, NamedFrom, Series};

use crate::FeatureError;

pub(crate) const NAMES: [&str; 6] = [
    "month_sin",
    "month_cos",
    "days_to_idul_fitri",
    "days_to_idul_adha",
    "is_ramadan",
    "is_year_end",
];

/// One row per distinct origin date in `prices`: `date`, `target_date` and the features.
pub(crate) fn features(prices: &DataFrame, horizon: Horizon) -> Result<DataFrame, FeatureError> {
    let origins: BTreeSet<NaiveDate> = prices
        .column("date")?
        .date()?
        .as_date_iter()
        .flatten()
        .collect();
    let origins: Vec<NaiveDate> = origins.into_iter().collect();
    let target_dates: Vec<NaiveDate> = origins
        .iter()
        .map(|origin| *origin + Days::new(horizon.days().into()))
        .collect();
    let rows = target_dates
        .iter()
        .map(|date| describe(*date))
        .collect::<Result<Vec<_>, _>>()?;

    let mut columns = vec![
        Column::from(Series::new("date".into(), &origins)),
        Column::from(Series::new("target_date".into(), &target_dates)),
    ];
    for (i, name) in NAMES.into_iter().enumerate() {
        let values: Vec<f64> = rows.iter().map(|row| row[i]).collect();
        columns.push(Column::from(Series::new(name.into(), values)));
    }
    Ok(DataFrame::new(origins.len(), columns)?)
}

/// The features of one date, in the order of [`NAMES`].
fn describe(date: NaiveDate) -> Result<[f64; NAMES.len()], CoreError> {
    // On a circle, December and January are neighbours.
    let month_angle = TAU * f64::from(date.month()) / 12.0;
    Ok([
        month_angle.sin(),
        month_angle.cos(),
        idul_fitri_offset(date)?.into(),
        idul_adha_offset(date)?.into(),
        is_ramadan(date)?.into(),
        is_year_end(date).into(),
    ])
}

#[cfg(test)]
mod tests {
    use crate::test_table::{CHILI, assert_close, date, series, table, value};
    use crate::{FeatureError, build_features};
    use pihps_core::{CoreError, Horizon};
    use polars::prelude::DataFrame;

    /// Features of a single origin day.
    fn origin(day: &str, horizon: u16) -> Result<DataFrame, FeatureError> {
        let horizon = Horizon::try_from(horizon).unwrap();
        build_features(&table(&series(CHILI, "aceh", day, [1000.0])), horizon)
    }

    #[test]
    fn calendar_features_describe_the_target_date() {
        // Idul Fitri 2023 was on 22 April, Idul Adha on 29 June.
        let a_week_before = origin("2023-04-15", 7).unwrap();
        assert_eq!(value(&a_week_before, "days_to_idul_fitri", 0), Some(0.0));
        assert_eq!(value(&a_week_before, "is_ramadan", 0), Some(0.0));
        let target_date = a_week_before.column("target_date").unwrap().date().unwrap();
        assert_eq!(
            target_date.as_date_iter().next().unwrap(),
            Some(date("2023-04-22"))
        );

        let next_day = origin("2023-04-15", 1).unwrap();
        assert_eq!(value(&next_day, "days_to_idul_fitri", 0), Some(6.0));
        assert_eq!(value(&next_day, "is_ramadan", 0), Some(1.0));

        let june = origin("2023-06-14", 14).unwrap();
        assert_eq!(value(&june, "days_to_idul_adha", 0), Some(1.0));
    }

    #[test]
    fn year_end_starts_on_15_december() {
        for (day, expected) in [("2022-12-13", 0.0), ("2022-12-14", 1.0)] {
            let frame = origin(day, 1).unwrap();
            assert_eq!(value(&frame, "is_year_end", 0), Some(expected), "{day}");
        }
    }

    #[test]
    fn month_is_a_point_on_a_circle() {
        let march = origin("2023-02-28", 1).unwrap();
        assert_close(value(&march, "month_sin", 0), 1.0, 1e-12);
        assert_close(value(&march, "month_cos", 0), 0.0, 1e-12);
        let december = origin("2022-12-01", 1).unwrap();
        assert_close(value(&december, "month_sin", 0), 0.0, 1e-12);
        assert_close(value(&december, "month_cos", 0), 1.0, 1e-12);
    }

    #[test]
    fn date_outside_the_calendar_is_an_error() {
        let error = origin("2027-12-31", 1).unwrap_err();
        assert!(
            matches!(error, FeatureError::Core(CoreError::OutsideCalendar(d))
                if d == date("2028-01-01")),
            "{error}"
        );
    }
}
