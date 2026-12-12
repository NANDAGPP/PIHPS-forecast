//! Checks the processed table before anything is computed from it.

use std::collections::HashMap;

use pihps_core::ProvinceId;
use polars::prelude::{DataFrame, PolarsError};

use crate::FeatureError;

/// Every column must exist with the right type, provinces must be in the catalog, and the
/// rows of each series must be consecutive days.
pub(crate) fn check(prices: &DataFrame) -> Result<(), FeatureError> {
    prices.column("price")?.f64()?;
    prices.column("price_clean")?.f64()?;
    prices.column("status")?.str()?;

    let commodities = prices.column("commodity")?.str()?;
    let provinces = prices.column("province")?.str()?;
    let dates = prices.column("date")?.date()?;

    let mut last_dates = HashMap::new();
    let rows = commodities
        .iter()
        .zip(provinces.iter())
        .zip(dates.as_date_iter());
    for ((commodity, province), date) in rows {
        let (Some(commodity), Some(province), Some(date)) = (commodity, province, date) else {
            return Err(
                PolarsError::ComputeError("null commodity, province or date".into()).into(),
            );
        };
        match last_dates.insert((commodity, province), date) {
            // Otherwise the row would get no province feature at all.
            None => {
                province.parse::<ProvinceId>()?;
            }
            Some(previous) if previous.succ_opt() == Some(date) => {}
            Some(_) => {
                return Err(FeatureError::NotConsecutive {
                    series: format!("{commodity} in {province}"),
                    date,
                });
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::test_table::{CHILI, RICE, Row, date, series, table};
    use crate::{FeatureError, build_features};
    use pihps_core::Horizon;

    fn build(rows: &[Row]) -> Result<polars::prelude::DataFrame, FeatureError> {
        build_features(&table(rows), Horizon::all()[0])
    }

    #[test]
    fn days_must_be_consecutive() {
        // Index 4 is 5 January.
        let good = series(CHILI, "aceh", "2022-01-01", [1000.0; 10]);
        assert!(build(&good).is_ok());

        let mut missing_day = good.clone();
        missing_day.remove(4);
        let mut repeated_day = good.clone();
        repeated_day.insert(4, good[4].clone());
        let mut swapped_days = good.clone();
        swapped_days.swap(4, 5);

        for (rows, offender) in [
            (missing_day, "2022-01-06"),
            (repeated_day, "2022-01-05"),
            (swapped_days, "2022-01-06"),
        ] {
            let error = build(&rows).unwrap_err();
            assert!(
                matches!(&error, FeatureError::NotConsecutive { series, date: d }
                    if series == "cabai_merah_keriting in aceh" && *d == date(offender)),
                "{error}"
            );
        }
    }

    #[test]
    fn a_series_that_resumes_later_must_continue_where_it_stopped() {
        let first = series(CHILI, "aceh", "2022-01-01", [1000.0; 3]);
        let other = series(RICE, "aceh", "2022-01-01", [1000.0; 3]);
        let repeated = [first.clone(), other, first].concat();
        assert!(matches!(
            build(&repeated),
            Err(FeatureError::NotConsecutive { .. })
        ));
    }

    #[test]
    fn unknown_province_is_an_error() {
        let rows = series(CHILI, "atlantis", "2022-01-01", [1000.0; 3]);
        let error = build(&rows).unwrap_err();
        assert!(error.to_string().contains("atlantis"), "{error}");
    }

    #[test]
    fn wrong_columns_are_errors() {
        let good = table(&series(CHILI, "aceh", "2022-01-01", [1000.0; 3]));
        let horizon = Horizon::all()[0];
        for column in [
            "date",
            "commodity",
            "province",
            "price",
            "price_clean",
            "status",
        ] {
            let without = good.drop(column).unwrap();
            assert!(build_features(&without, horizon).is_err(), "{column}");
        }
        let text_price = good
            .clone()
            .with_column(polars::prelude::Column::new(
                "price".into(),
                ["1", "2", "3"],
            ))
            .unwrap()
            .clone();
        assert!(build_features(&text_price, horizon).is_err());
    }
}
