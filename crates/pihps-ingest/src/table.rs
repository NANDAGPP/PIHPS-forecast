//! The processed table: one row per series and calendar day, stored as parquet.

use std::io;
use std::path::Path;

use pihps_core::files::replace_atomically;
use polars::prelude::{Column, DataFrame, NamedFrom, ParquetWriter, Series};

use crate::IngestError;
use crate::clean::{CleanSeries, Day};

/// The columns are documented in `docs/design.md` §6.
pub fn to_frame(series: &[CleanSeries]) -> Result<DataFrame, IngestError> {
    let rows: Vec<(&CleanSeries, &Day)> = series
        .iter()
        .flat_map(|s| s.days.iter().map(move |day| (s, day)))
        .collect();
    let text = |name: &str, value: fn(&CleanSeries, &Day) -> &'static str| {
        let values: Vec<&str> = rows.iter().map(|(s, day)| value(s, day)).collect();
        Column::from(Series::new(name.into(), values))
    };
    let number = |name: &str, value: fn(&Day) -> Option<f64>| {
        let values: Vec<Option<f64>> = rows.iter().map(|(_, day)| value(day)).collect();
        Column::from(Series::new(name.into(), values))
    };
    let dates: Vec<_> = rows.iter().map(|(_, day)| day.date).collect();

    let columns = vec![
        Column::from(Series::new("date".into(), dates)),
        text("commodity", |s, _| s.key.commodity.as_str()),
        text("province", |s, _| s.key.province.as_str()),
        number("price", |day| day.price),
        number("price_clean", |day| day.price_clean),
        text("status", |_, day| day.status.as_str()),
    ];
    Ok(DataFrame::new(rows.len(), columns)?)
}

/// Writes `frame` to `path`, creating its folder if needed.
pub fn write_parquet(frame: &mut DataFrame, path: &Path) -> Result<(), IngestError> {
    replace_atomically(path, |file| {
        ParquetWriter::new(file)
            .finish(frame)
            .map(|_bytes| ())
            .map_err(io::Error::other)
    })
    .map_err(|source| IngestError::Write {
        path: path.to_owned(),
        source,
    })
}
