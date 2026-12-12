//! Writes a [`RawRegionTable`] as an XLSX file shaped like a PIHPS download.

use std::path::Path;

use rust_xlsxwriter::{DocProperties, ExcelDateTime, Workbook};

use super::raw::RawRegionTable;
use crate::CoreError;

/// One sheet named `Sheet`, every cell written as text (as PIHPS does), header row frozen.
pub fn write_region_xlsx(table: &RawRegionTable, path: &Path) -> Result<(), CoreError> {
    let mut workbook = Workbook::new();
    // A fixed creation time keeps regenerated fixtures byte-identical, so git sees no churn.
    let created = ExcelDateTime::from_ymd(2026, 12, 11)?;
    workbook.set_properties(&DocProperties::new().set_creation_datetime(&created));

    let sheet = workbook.add_worksheet();
    sheet.set_name("Sheet")?;
    for (r, row) in table.to_grid().iter().enumerate() {
        let r = u32::try_from(r)
            .map_err(|_| CoreError::InvalidConfig("too many rows for XLSX".to_owned()))?;
        for (c, cell) in row.iter().enumerate() {
            let c = u16::try_from(c)
                .map_err(|_| CoreError::InvalidConfig("too many columns for XLSX".to_owned()))?;
            sheet.write_string(r, c, cell)?;
        }
    }
    sheet.set_freeze_panes(1, 0)?;
    workbook.save(path)?;
    Ok(())
}
