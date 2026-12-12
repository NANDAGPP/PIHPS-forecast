//! Injects realistic data faults into a report table and records every one, so ingest
//! tests can check that each was caught.

use std::ops::{Range, RangeInclusive};

use chrono::NaiveDate;
use rand::{RngExt, SeedableRng};
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};

use super::reports::ReportTable;
use crate::{CommodityId, CoreError, ProvinceId, SeriesKey};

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
    /// The previous price, repeated on a holiday.
    CarriedForward,
}

/// One corrupted price. Sorts by province, commodity, then date.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct InjectedFault {
    pub province: ProvinceId,
    pub commodity: CommodityId,
    pub date: NaiveDate,
    pub kind: FaultKind,
}

/// Which faults to inject, and when.
#[derive(Debug, Clone)]
pub struct FaultPlan {
    /// Faults are only placed on dates in this period.
    pub period: RangeInclusive<NaiveDate>,
    pub missing_prices: usize,
    pub typos: usize,
    /// A series, and for how many consecutive weekdays it goes missing.
    pub long_gap: Option<(SeriesKey, usize)>,
}

/// Corrupts prices of `table` as planned and returns the faults, sorted. Separate faults
/// of one series are never on adjacent weekdays.
pub fn inject_faults(
    table: &mut ReportTable,
    plan: &FaultPlan,
    seed: u64,
) -> Result<Vec<InjectedFault>, CoreError> {
    let mut injector = Injector::new(table, &plan.period, seed)?;
    if let Some((series, days)) = plan.long_gap {
        injector.add_long_gap(series, days)?;
    }
    injector.scatter(FaultKind::Missing, plan.missing_prices, |_| None)?;
    injector.scatter(FaultKind::TypoTimes10, plan.typos, |price| {
        Some(price * 10.0)
    })?;

    let mut faults = injector.faults;
    faults.sort();
    Ok(faults)
}

#[derive(Clone, Copy)]
struct Cell {
    row: usize,
    column: usize,
}

struct Injector<'a> {
    table: &'a mut ReportTable,
    /// Columns that may receive a fault.
    columns: Range<usize>,
    rng: ChaCha8Rng,
    occupied: Vec<Cell>,
    faults: Vec<InjectedFault>,
}

impl<'a> Injector<'a> {
    fn new(
        table: &'a mut ReportTable,
        period: &RangeInclusive<NaiveDate>,
        seed: u64,
    ) -> Result<Self, CoreError> {
        let columns = table.columns(period);
        if columns.is_empty() || table.rows.is_empty() {
            return Err(CoreError::Synthetic(format!(
                "no reports between {} and {}",
                period.start(),
                period.end()
            )));
        }
        Ok(Self {
            table,
            columns,
            rng: ChaCha8Rng::seed_from_u64(seed),
            occupied: Vec::new(),
            faults: Vec::new(),
        })
    }

    fn add_long_gap(&mut self, series: SeriesKey, days: usize) -> Result<(), CoreError> {
        let row = self
            .table
            .rows
            .iter()
            .position(|row| row.key == series)
            .ok_or_else(|| CoreError::Synthetic(format!("{series:?} is not in the table")))?;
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
            self.corrupt(Cell { row, column }, FaultKind::LongGap, |_| None);
        }
        Ok(())
    }

    fn scatter(
        &mut self,
        kind: FaultKind,
        count: usize,
        change: fn(f64) -> Option<f64>,
    ) -> Result<(), CoreError> {
        for _ in 0..count {
            let cell = self.pick_isolated_cell()?;
            self.corrupt(cell, kind, change);
        }
        Ok(())
    }

    /// A random cell with no fault on the same or an adjacent day of its row.
    fn pick_isolated_cell(&mut self) -> Result<Cell, CoreError> {
        for _ in 0..MAX_PLACEMENT_ATTEMPTS {
            let cell = Cell {
                row: self.rng.random_range(0..self.table.rows.len()),
                column: self.rng.random_range(self.columns.clone()),
            };
            let isolated = self
                .occupied
                .iter()
                .all(|other| other.row != cell.row || other.column.abs_diff(cell.column) > 1);
            if isolated {
                return Ok(cell);
            }
        }
        Err(CoreError::Synthetic(
            "too many faults for the size of the table".to_owned(),
        ))
    }

    fn corrupt(&mut self, cell: Cell, kind: FaultKind, change: fn(f64) -> Option<f64>) {
        let date = self.table.dates[cell.column];
        let row = &mut self.table.rows[cell.row];
        let price = &mut row.prices[cell.column];
        *price = price.and_then(change);
        self.faults.push(InjectedFault {
            province: row.key.province,
            commodity: row.key.commodity,
            date,
            kind,
        });
        self.occupied.push(cell);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthetic::fixtures::fixture_spec;
    use crate::synthetic::prices::generate_daily;

    fn clean_table() -> ReportTable {
        let spec = fixture_spec().unwrap();
        ReportTable::from_daily(&generate_daily(&spec).unwrap())
    }

    fn series(commodity: &str) -> SeriesKey {
        SeriesKey {
            commodity: commodity.parse().unwrap(),
            province: "jawa_barat".parse().unwrap(),
        }
    }

    fn plan() -> FaultPlan {
        FaultPlan {
            period: "2022-06-01".parse().unwrap()..="2023-02-28".parse().unwrap(),
            missing_prices: 15,
            typos: 9,
            long_gap: Some((series("cabai_merah_keriting"), 12)),
        }
    }

    fn column(table: &ReportTable, fault: &InjectedFault) -> usize {
        table.dates.binary_search(&fault.date).unwrap()
    }

    #[test]
    fn injects_the_planned_number_of_each_kind_within_the_period() {
        let faults = inject_faults(&mut clean_table(), &plan(), 7).unwrap();
        let count = |kind| faults.iter().filter(|f| f.kind == kind).count();
        assert_eq!(count(FaultKind::Missing), 15);
        assert_eq!(count(FaultKind::TypoTimes10), 9);
        assert_eq!(count(FaultKind::LongGap), 12);
        assert!(faults.is_sorted());
        assert!(faults.iter().all(|f| plan().period.contains(&f.date)));
    }

    #[test]
    fn reported_faults_are_exactly_the_changed_prices() {
        let clean = clean_table();
        let mut expected = clean.clone();
        let mut corrupted = clean.clone();
        for fault in inject_faults(&mut corrupted, &plan(), 7).unwrap() {
            let column = column(&clean, &fault);
            let row = expected
                .rows
                .iter_mut()
                .find(|r| (r.key.province, r.key.commodity) == (fault.province, fault.commodity))
                .unwrap();
            row.prices[column] = match fault.kind {
                FaultKind::TypoTimes10 => row.prices[column].map(|p| p * 10.0),
                _ => None,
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
                .filter(|f| (f.province, f.commodity) == (fault.province, fault.commodity))
                .filter(|f| column(&table, f).abs_diff(column(&table, fault)) <= 1);
            assert_eq!(neighbours.count(), 1, "only itself: {fault:?}");
        }
    }

    #[test]
    fn impossible_plans_are_errors() {
        let gap = |commodity, days| FaultPlan {
            long_gap: Some((series(commodity), days)),
            ..plan()
        };
        let too_dense = FaultPlan {
            missing_prices: 1_000_000,
            ..plan()
        };
        let outside_the_table = FaultPlan {
            period: "1999-01-01".parse().unwrap()..="1999-12-31".parse().unwrap(),
            ..plan()
        };
        for plan in [
            gap("gula_pasir_lokal", 12),
            gap("cabai_merah_keriting", 100_000),
            too_dense,
            outside_the_table,
        ] {
            let result = inject_faults(&mut clean_table(), &plan, 1);
            assert!(matches!(result, Err(CoreError::Synthetic(_))), "{plan:?}");
        }
    }
}
