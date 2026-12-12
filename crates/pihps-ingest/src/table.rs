//! The processed table: one row per series and calendar day, stored as parquet.

use std::fs::{self, File};
use std::io;
use std::path::Path;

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

/// Fills a temporary file next to `path`, then renames it. A reader sees the old file or
/// the new one, never half of either, even if writing fails.
fn replace_atomically(
    path: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let temporary = path.with_added_extension("tmp");
    let result = File::create(&temporary)
        .and_then(|mut file| {
            write(&mut file)?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&temporary, path));
    if result.is_err() {
        // Best effort: the error that matters is the one being returned.
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn failed_write_leaves_the_old_file_intact() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prices.parquet");
        fs::write(&path, "old").unwrap();

        let result = replace_atomically(&path, |file| {
            file.write_all(b"half of the new")?;
            Err(io::Error::other("disk full"))
        });

        assert!(result.is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "old");
        let files = fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(files, 1, "the temporary file is removed");
    }

    #[test]
    fn successful_write_replaces_the_old_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prices.parquet");
        fs::write(&path, "old").unwrap();

        replace_atomically(&path, |file| file.write_all(b"new")).unwrap();

        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
