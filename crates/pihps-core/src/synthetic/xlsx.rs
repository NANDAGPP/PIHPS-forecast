//! Writes a [`RawRegionTable`] as an XLSX file shaped like a PIHPS download.

use std::path::Path;

use rust_xlsxwriter::{DocProperties, ExcelDateTime, Workbook};

use super::layout::RawRegionTable;
use crate::CoreError;

/// One sheet named `Sheet` with a frozen header; every cell is text, as PIHPS writes it.
pub fn write_region_xlsx(table: &RawRegionTable, path: &Path) -> Result<(), CoreError> {
    let mut workbook = Workbook::new();
    // A fixed creation time makes regenerated files byte-identical, so git sees no churn.
    let created = ExcelDateTime::from_ymd(2026, 12, 11)?;
    workbook.set_properties(&DocProperties::new().set_creation_datetime(&created));

    let sheet = workbook.add_worksheet();
    sheet.set_name("Sheet")?;
    for (row, cells) in (0..).zip(table.to_grid()) {
        for (column, cell) in (0..).zip(cells) {
            sheet.write_string(row, column, cell)?;
        }
    }
    sheet.set_freeze_panes(1, 0)?;
    workbook.save(path)?;
    Ok(())
}
