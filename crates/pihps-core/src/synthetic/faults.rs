//! Injects realistic data faults into a rendered table and records every one, so ingest
//! tests can check that each was caught.

use std::ops::Range;

use chrono::NaiveDate;
use rand::{RngExt, SeedableRng};
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};

use super::layout::{RawRegionTable, group_thousands};
use crate::{CommodityId, CoreError, Level, ProvinceId};

const MISSING_CELL: &str = "-";
/// Columns left clean at each end, so a rolling window around any fault is full.
const CLEAN_MARGIN: usize = 15;
/// Gives up on a plan too dense for the table instead of looping forever.
const MAX_PLACEMENT_ATTEMPTS: usize = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaultKind {
    /// A single missing price.
    Missing,
    /// The price with an extra zero, the classic data-entry typo.
    TypoTimes10,
    /// Part of a run of consecutive missing prices.
    LongGap,
}

/// One corrupted cell. Sorts by province, commodity, then date.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct InjectedFault {
    pub province: ProvinceId,
    pub commodity: CommodityId,
    pub date: NaiveDate,
    pub kind: FaultKind,
}

/// How many faults to inject into one table.
#[derive(Debug, Clone)]
pub struct FaultPlan {
    pub missing_cells: usize,
    pub typos: usize,
    /// An item, and for how many consecutive reporting days it goes missing.
    pub long_gap: Option<(CommodityId, usize)>,
}

/// Corrupts item cells of `table` as planned and returns the faults, sorted. Group rows
/// are never touched, and separate faults of one item are never on adjacent days.
pub fn inject_faults(
    table: &mut RawRegionTable,
    plan: &FaultPlan,
    seed: u64,
) -> Result<Vec<InjectedFault>, CoreError> {
    let mut injector = Injector::new(table, seed)?;
    if let Some((commodity, days)) = plan.long_gap {
        injector.add_long_gap(commodity, days)?;
    }
    injector.scatter(FaultKind::Missing, plan.missing_cells)?;
    injector.scatter(FaultKind::TypoTimes10, plan.typos)?;

    let mut faults = injector.faults;
    faults.sort();
    Ok(faults)
}

/// An item cell: which item, and which date column.
#[derive(Clone, Copy)]
struct Cell {
    item: usize,
    column: usize,
}

struct Injector<'a> {
    table: &'a mut RawRegionTable,
    /// Table row and commodity of each item.
    items: Vec<(usize, CommodityId)>,
    /// Columns that may receive a fault.
    columns: Range<usize>,
    rng: ChaCha8Rng,
    occupied: Vec<Cell>,
    faults: Vec<InjectedFault>,
}

impl<'a> Injector<'a> {
    fn new(table: &'a mut RawRegionTable, seed: u64) -> Result<Self, CoreError> {
        let columns = CLEAN_MARGIN..table.dates.len().saturating_sub(CLEAN_MARGIN);
        let items = item_rows(table)?;
        if columns.is_empty() || items.is_empty() {
            return Err(CoreError::Synthetic(format!(
                "faults need item rows and more than {} reporting days",
                2 * CLEAN_MARGIN
            )));
        }
        Ok(Self {
            table,
            items,
            columns,
            rng: ChaCha8Rng::seed_from_u64(seed),
            occupied: Vec::new(),
            faults: Vec::new(),
        })
    }

    fn add_long_gap(&mut self, commodity: CommodityId, days: usize) -> Result<(), CoreError> {
        let item = self
            .items
            .iter()
            .position(|(_, c)| *c == commodity)
            .ok_or_else(|| CoreError::Synthetic(format!("{commodity} is not in the table")))?;
        if days > self.columns.len() {
            return Err(CoreError::Synthetic(format!(
                "a gap of {days} days does not fit in {} columns",
                self.columns.len()
            )));
        }
        let first = self
            .rng
            .random_range(self.columns.start..=self.columns.end - days);
        for column in first..first + days {
            self.corrupt(Cell { item, column }, FaultKind::LongGap);
        }
        Ok(())
    }

    fn scatter(&mut self, kind: FaultKind, count: usize) -> Result<(), CoreError> {
        for _ in 0..count {
            let cell = self.pick_isolated_cell()?;
            self.corrupt(cell, kind);
        }
        Ok(())
    }

    /// A random cell with no fault on the same or an adjacent day of its item.
    fn pick_isolated_cell(&mut self) -> Result<Cell, CoreError> {
        for _ in 0..MAX_PLACEMENT_ATTEMPTS {
            let cell = Cell {
                item: self.rng.random_range(0..self.items.len()),
                column: self.rng.random_range(self.columns.clone()),
            };
            let isolated = self
                .occupied
                .iter()
                .all(|other| other.item != cell.item || other.column.abs_diff(cell.column) > 1);
            if isolated {
                return Ok(cell);
            }
        }
        Err(CoreError::Synthetic(
            "too many faults for the size of the table".to_owned(),
        ))
    }

    fn corrupt(&mut self, cell: Cell, kind: FaultKind) {
        let (row, commodity) = self.items[cell.item];
        let text = &mut self.table.rows[row].cells[cell.column];
        *text = match kind {
            FaultKind::Missing | FaultKind::LongGap => MISSING_CELL.to_owned(),
            FaultKind::TypoTimes10 => with_extra_zero(text),
        };
        self.occupied.push(cell);
        self.faults.push(InjectedFault {
            province: self.table.province,
            commodity,
            date: self.table.dates[cell.column],
            kind,
        });
    }
}

fn item_rows(table: &RawRegionTable) -> Result<Vec<(usize, CommodityId)>, CoreError> {
    let mut items = Vec::new();
    for (row, raw) in table.rows.iter().enumerate() {
        let commodity = CommodityId::from_pihps_name(&raw.name)?;
        if commodity.info().level == Level::Item {
            items.push((row, commodity));
        }
    }
    Ok(items)
}

/// `16,550` → `165,500`
fn with_extra_zero(price: &str) -> String {
    group_thousands(&(price.replace(',', "") + "0"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthetic::fixtures::fixture_spec;
    use crate::synthetic::layout::{render_region, reporting_days};
    use crate::synthetic::prices::generate_daily;

    fn clean_table() -> RawRegionTable {
        let spec = fixture_spec().unwrap();
        let series = generate_daily(&spec).unwrap();
        let dates = reporting_days(spec.start, spec.end);
        render_region(&series, "jawa_barat".parse().unwrap(), &dates).unwrap()
    }

    fn plan() -> FaultPlan {
        FaultPlan {
            missing_cells: 5,
            typos: 3,
            long_gap: Some(("cabai_merah_keriting".parse().unwrap(), 12)),
        }
    }

    fn column(table: &RawRegionTable, fault: &InjectedFault) -> usize {
        table.dates.binary_search(&fault.date).unwrap()
    }

    #[test]
    fn extra_zero_keeps_the_separators_right() {
        assert_eq!(with_extra_zero("16,550"), "165,500");
        assert_eq!(with_extra_zero("149,950"), "1,499,500");
    }

    #[test]
    fn injects_the_planned_number_of_each_kind() {
        let faults = inject_faults(&mut clean_table(), &plan(), 7).unwrap();
        let count = |kind| faults.iter().filter(|f| f.kind == kind).count();
        assert_eq!(count(FaultKind::Missing), 5);
        assert_eq!(count(FaultKind::TypoTimes10), 3);
        assert_eq!(count(FaultKind::LongGap), 12);
        assert!(faults.is_sorted());
    }

    #[test]
    fn reported_faults_are_exactly_the_changed_cells() {
        let clean = clean_table();
        let mut expected = clean.clone();
        let mut corrupted = clean.clone();
        for fault in inject_faults(&mut corrupted, &plan(), 7).unwrap() {
            let column = column(&clean, &fault);
            let name = fault.commodity.info().pihps_name;
            let row = expected
                .rows
                .iter_mut()
                .find(|r| r.name.trim() == name)
                .unwrap();
            let price = row.cells[column].clone();
            row.cells[column] = match fault.kind {
                FaultKind::TypoTimes10 => with_extra_zero(&price),
                FaultKind::Missing | FaultKind::LongGap => "-".to_owned(),
            };
        }
        assert!(corrupted == expected);
    }

    #[test]
    fn long_gap_is_consecutive_and_other_faults_are_isolated() {
        let mut table = clean_table();
        let faults = inject_faults(&mut table, &plan(), 7).unwrap();
        let (gap, scattered): (Vec<_>, Vec<_>) =
            faults.iter().partition(|f| f.kind == FaultKind::LongGap);

        assert!(
            gap.windows(2)
                .all(|w| column(&table, w[1]) == column(&table, w[0]) + 1)
        );
        for fault in scattered {
            let neighbours = faults
                .iter()
                .filter(|f| f.commodity == fault.commodity)
                .filter(|f| column(&table, f).abs_diff(column(&table, fault)) <= 1);
            assert_eq!(neighbours.count(), 1, "only itself: {fault:?}");
        }
    }

    #[test]
    fn both_ends_of_the_table_stay_clean() {
        let mut table = clean_table();
        let last = table.dates.len() - 1;
        for fault in inject_faults(&mut table, &plan(), 7).unwrap() {
            let column = column(&table, &fault);
            assert!((15..=last - 15).contains(&column), "{fault:?}");
        }
    }

    #[test]
    fn impossible_plans_are_errors() {
        let gap = |item: &str, days| FaultPlan {
            missing_cells: 0,
            typos: 0,
            long_gap: Some((item.parse().unwrap(), days)),
        };
        let too_dense = FaultPlan {
            missing_cells: 1_000_000,
            ..plan()
        };
        for plan in [
            gap("gula_pasir_lokal", 12),
            gap("cabai_merah_keriting", 100_000),
            too_dense,
        ] {
            let result = inject_faults(&mut clean_table(), &plan, 1);
            assert!(matches!(result, Err(CoreError::Synthetic(_))), "{plan:?}");
        }
    }
}
