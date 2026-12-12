//! Renders synthetic prices in the PIHPS "Tabel Harga Berdasarkan Daerah" layout and
//! injects realistic data faults, recording each one so ingest tests can check that it
//! was caught.
//!
//! Layout (confirmed from a real download): one row per commodity group (Roman numeral)
//! followed by its items (`1`, `2`, ...); one column per reporting day; prices as text
//! with thousands separators (`16,550`); `-` for a missing price.

use std::collections::HashMap;

use chrono::{Datelike, NaiveDate, Weekday};
use rand::{RngExt, SeedableRng};
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};

use crate::calendar::islamic_calendar;
use crate::catalog::COMMODITIES;
use crate::synthetic::DailySeries;
use crate::{CommodityId, CoreError, Level, ProvinceId};

/// Faults never land this close to either end, so rolling windows around them are full.
const EDGE_MARGIN: usize = 15;
/// PIHPS prints these names with a trailing space; the fixture copies the quirk.
const TRAILING_SPACE_ITEMS: [&str; 1] = ["cabai_merah_keriting"];
/// Guard against a fault plan that cannot fit in the table.
const MAX_PLACEMENT_ATTEMPTS: usize = 10_000;

/// One row of the table: `No`, `Komoditas (Rp)`, then one text cell per date.
#[derive(Debug, Clone, PartialEq)]
pub struct RawRow {
    pub number: String,
    pub name: String,
    pub cells: Vec<String>,
}

/// One region's table, as a PIHPS download would contain it.
#[derive(Debug, Clone, PartialEq)]
pub struct RawRegionTable {
    pub province: ProvinceId,
    pub dates: Vec<NaiveDate>,
    pub rows: Vec<RawRow>,
}

impl RawRegionTable {
    /// The table as spreadsheet cells, header row first.
    pub fn to_grid(&self) -> Vec<Vec<String>> {
        let header = ["No".to_owned(), "Komoditas (Rp)".to_owned()]
            .into_iter()
            .chain(self.dates.iter().map(|d| format_pihps_date(*d)));
        std::iter::once(header.collect())
            .chain(self.rows.iter().map(|row| {
                [row.number.clone(), row.name.clone()]
                    .into_iter()
                    .chain(row.cells.iter().cloned())
                    .collect()
            }))
            .collect()
    }

    /// The columns dated `from..=to`, like a download over a shorter date range.
    pub fn between(&self, from: NaiveDate, to: NaiveDate) -> RawRegionTable {
        let keep: Vec<usize> = (0..self.dates.len())
            .filter(|&i| (from..=to).contains(&self.dates[i]))
            .collect();
        RawRegionTable {
            province: self.province,
            dates: keep.iter().map(|&i| self.dates[i]).collect(),
            rows: self
                .rows
                .iter()
                .map(|row| RawRow {
                    number: row.number.clone(),
                    name: row.name.clone(),
                    cells: keep.iter().map(|&i| row.cells[i].clone()).collect(),
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaultKind {
    /// A single `-` cell.
    Missing,
    /// The price with an extra zero, the classic data-entry typo.
    TypoTimes10,
    /// One cell of a run of consecutive `-` cells.
    LongGap,
}

/// Where a fault was injected. Sorting orders by province, commodity, then date.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct InjectedFault {
    pub province: ProvinceId,
    pub commodity: CommodityId,
    pub date: NaiveDate,
    pub kind: FaultKind,
}

/// How many faults to inject into one region's item rows.
#[derive(Debug, Clone)]
pub struct FaultPlan {
    pub missing_cells: usize,
    pub typos: usize,
    /// An item and the number of consecutive reporting days it goes missing.
    pub long_gap: Option<(CommodityId, usize)>,
}

impl FaultPlan {
    pub fn none() -> Self {
        FaultPlan {
            missing_cells: 0,
            typos: 0,
            long_gap: None,
        }
    }

    fn is_empty(&self) -> bool {
        self.missing_cells == 0 && self.typos == 0 && self.long_gap.is_none()
    }
}

/// Days PIHPS reports: Monday to Friday, except 1 Jan, 17 Aug, 25 Dec and the Lebaran
/// break (Idul Fitri −1 to +2). Real downloads skip more holidays; this is enough to
/// exercise the gap handling.
pub fn reporting_days(start: NaiveDate, end: NaiveDate) -> Vec<NaiveDate> {
    start
        .iter_days()
        .take_while(|d| *d <= end)
        .filter(|d| is_reporting_day(*d))
        .collect()
}

fn is_reporting_day(date: NaiveDate) -> bool {
    let weekend = matches!(date.weekday(), Weekday::Sat | Weekday::Sun);
    let fixed_holiday = matches!((date.month(), date.day()), (1, 1) | (8, 17) | (12, 25));
    let lebaran_break = islamic_calendar()
        .iter()
        .any(|y| (-1..=2).contains(&(date - y.idul_fitri).num_days()));
    !(weekend || fixed_holiday || lebaran_break)
}

/// `16550.0` → `"16,550"`: rounded to whole rupiah, comma thousands separators.
pub fn format_idr(price: f64) -> String {
    let rupiah = price.round() as i64;
    let digits = rupiah.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    if rupiah < 0 {
        out.push('-');
    }
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// PIHPS header dates: `DD/ MM/ YYYY`, with a space after each slash.
pub fn format_pihps_date(date: NaiveDate) -> String {
    format!("{:02}/ {:02}/ {}", date.day(), date.month(), date.year())
}

fn round_to_50(price: f64) -> f64 {
    (price / 50.0).round() * 50.0
}

/// An item row of the table with its clean prices, kept for fault injection.
struct ItemRow {
    row: usize,
    commodity: CommodityId,
    prices: Vec<f64>,
}

/// Renders one province's series on the given reporting days and injects `plan`'s faults.
/// Group rows are the mean of their items' clean prices, rounded to 50, and never get
/// faults. Faults are returned sorted.
pub fn render_region(
    series: &[DailySeries],
    province: ProvinceId,
    dates: &[NaiveDate],
    plan: &FaultPlan,
    seed: u64,
) -> Result<(RawRegionTable, Vec<InjectedFault>), CoreError> {
    let lookup: HashMap<CommodityId, HashMap<NaiveDate, f64>> = series
        .iter()
        .filter(|s| s.key.province == province)
        .map(|s| (s.key.commodity, s.prices.iter().copied().collect()))
        .collect();
    if lookup.is_empty() {
        return Err(CoreError::InvalidConfig(format!(
            "no synthetic series for province {province}"
        )));
    }

    let mut rows = Vec::new();
    let mut items = Vec::new();
    for group in COMMODITIES.iter().filter(|c| c.level == Level::Group) {
        let mut members = Vec::new();
        for info in COMMODITIES
            .iter()
            .filter(|c| c.level == Level::Item && c.group_id == group.id)
        {
            let commodity: CommodityId = info.id.parse()?;
            if let Some(by_date) = lookup.get(&commodity) {
                let prices = dates
                    .iter()
                    .map(|d| {
                        by_date.get(d).copied().ok_or_else(|| {
                            CoreError::InvalidConfig(format!("no price for {commodity} on {d}"))
                        })
                    })
                    .collect::<Result<Vec<f64>, _>>()?;
                members.push((commodity, prices));
            }
        }
        if members.is_empty() {
            continue;
        }

        let group_cells = (0..dates.len())
            .map(|j| {
                let mean = members.iter().map(|(_, p)| p[j]).sum::<f64>() / members.len() as f64;
                format_idr(round_to_50(mean))
            })
            .collect();
        rows.push(RawRow {
            number: group.number.to_owned(),
            name: group.pihps_name.to_owned(),
            cells: group_cells,
        });

        for (commodity, prices) in members {
            let info = commodity.info();
            let name = if TRAILING_SPACE_ITEMS.contains(&info.id) {
                format!("{} ", info.pihps_name)
            } else {
                info.pihps_name.to_owned()
            };
            items.push(ItemRow {
                row: rows.len(),
                commodity,
                prices: prices.clone(),
            });
            rows.push(RawRow {
                number: info.number.to_owned(),
                name,
                cells: prices.iter().map(|&p| format_idr(p)).collect(),
            });
        }
    }

    let faults = inject_faults(&mut rows, &items, province, dates, plan, seed)?;
    Ok((
        RawRegionTable {
            province,
            dates: dates.to_vec(),
            rows,
        },
        faults,
    ))
}

fn inject_faults(
    rows: &mut [RawRow],
    items: &[ItemRow],
    province: ProvinceId,
    dates: &[NaiveDate],
    plan: &FaultPlan,
    seed: u64,
) -> Result<Vec<InjectedFault>, CoreError> {
    if plan.is_empty() {
        return Ok(Vec::new());
    }
    let invalid = |msg: String| CoreError::InvalidConfig(msg);
    if items.is_empty() || dates.len() <= 2 * EDGE_MARGIN {
        return Err(invalid(format!(
            "need item rows and more than {} dates to place faults",
            2 * EDGE_MARGIN
        )));
    }
    let (lo, hi) = (EDGE_MARGIN, dates.len() - EDGE_MARGIN);
    let mut rng = ChaCha8Rng::seed_from_u64(seed);
    let mut taken: Vec<(usize, usize)> = Vec::new();
    let mut faults = Vec::new();
    let fault = |k: usize, col: usize, kind| InjectedFault {
        province,
        commodity: items[k].commodity,
        date: dates[col],
        kind,
    };

    if let Some((commodity, len)) = plan.long_gap {
        let k = items
            .iter()
            .position(|it| it.commodity == commodity)
            .ok_or_else(|| invalid(format!("long-gap item {commodity} is not in the table")))?;
        if len == 0 || lo + len > hi {
            return Err(invalid(format!("long gap of {len} days does not fit")));
        }
        let start = rng.random_range(lo..=hi - len);
        let gap = start..start + len;
        rows[items[k].row].cells[gap.clone()].fill("-".to_owned());
        for col in gap {
            taken.push((k, col));
            faults.push(fault(k, col, FaultKind::LongGap));
        }
    }

    for (kind, count) in [
        (FaultKind::Missing, plan.missing_cells),
        (FaultKind::TypoTimes10, plan.typos),
    ] {
        let mut placed = 0;
        let mut attempts = 0;
        while placed < count {
            attempts += 1;
            if attempts > MAX_PLACEMENT_ATTEMPTS {
                return Err(invalid("could not place all faults".to_owned()));
            }
            let k = rng.random_range(0..items.len());
            let col = rng.random_range(lo..hi);
            // No two faults of one item on the same or adjacent reporting days.
            if taken
                .iter()
                .any(|&(k2, c2)| k2 == k && c2.abs_diff(col) <= 1)
            {
                continue;
            }
            rows[items[k].row].cells[col] = if kind == FaultKind::TypoTimes10 {
                format_idr(10.0 * items[k].prices[col])
            } else {
                "-".to_owned()
            };
            taken.push((k, col));
            faults.push(fault(k, col, kind));
            placed += 1;
        }
    }

    faults.sort();
    Ok(faults)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthetic::{SyntheticSpec, generate_daily};
    use crate::{CoreError, Level};
    use std::collections::HashSet;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn round50(x: f64) -> f64 {
        (x / 50.0).round() * 50.0
    }

    fn parse_idr(s: &str) -> f64 {
        s.replace(',', "").parse().unwrap()
    }

    fn jabar() -> (Vec<DailySeries>, ProvinceId, Vec<NaiveDate>) {
        let spec = SyntheticSpec::fixture();
        let series = generate_daily(&spec).unwrap();
        (
            series,
            "jawa_barat".parse().unwrap(),
            reporting_days(spec.start, spec.end),
        )
    }

    fn fixture_plan() -> FaultPlan {
        FaultPlan {
            missing_cells: 5,
            typos: 3,
            long_gap: Some(("cabai_merah_keriting".parse().unwrap(), 12)),
        }
    }

    #[test]
    fn format_idr_examples() {
        assert_eq!(format_idr(16550.0), "16,550");
        assert_eq!(format_idr(149950.0), "149,950");
        assert_eq!(format_idr(950.0), "950");
        assert_eq!(format_idr(1_500_000.0), "1,500,000");
    }

    #[test]
    fn format_pihps_date_example() {
        assert_eq!(format_pihps_date(d("2026-12-03")), "03/ 12/ 2026");
    }

    #[test]
    fn reporting_days_skip_weekends_and_holidays() {
        let days = reporting_days(d("2026-03-01"), d("2026-12-31"));
        for absent in [
            "2026-12-05",
            "2026-12-06",
            "2026-12-25",
            "2026-03-20",
            "2026-03-23",
            "2026-08-17",
        ] {
            assert!(!days.contains(&d(absent)), "{absent}");
        }
        assert!(days.contains(&d("2026-12-03")));
        assert!(days.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn render_region_layout() {
        let (series, province, dates) = jabar();
        let (table, faults) =
            render_region(&series, province, &dates, &FaultPlan::none(), 1).unwrap();
        assert!(faults.is_empty());
        assert_eq!(table.province, province);
        assert_eq!(table.dates, dates);
        assert_eq!(table.rows.len(), 16, "4 groups + 12 items");
        assert!(table.rows.iter().all(|r| r.cells.len() == dates.len()));

        let head = |i: usize| (table.rows[i].number.as_str(), table.rows[i].name.as_str());
        assert_eq!(head(0), ("I", "Beras"));
        assert_eq!(head(1), ("1", "Beras Kualitas Bawah I"));
        assert!(table.rows.iter().any(|r| r.name == "Cabai Merah Keriting "));

        let price = |item: &str, date: NaiveDate| {
            series
                .iter()
                .find(|s| s.key.province == province && s.key.commodity.as_str() == item)
                .unwrap()
                .prices
                .iter()
                .find(|p| p.0 == date)
                .unwrap()
                .1
        };
        let first = dates[0];
        let group = table.rows.iter().find(|r| r.number == "VII").unwrap();
        assert_eq!(group.name, "Cabai Merah");
        let expected = round50(
            (price("cabai_merah_besar", first) + price("cabai_merah_keriting", first)) / 2.0,
        );
        assert_eq!(group.cells[0], format_idr(expected));
    }

    #[test]
    fn faults_match_manifest() {
        let (series, province, dates) = jabar();
        let (table, faults) = render_region(&series, province, &dates, &fixture_plan(), 7).unwrap();
        let (clean, _) = render_region(&series, province, &dates, &FaultPlan::none(), 7).unwrap();

        let count = |k: FaultKind| faults.iter().filter(|f| f.kind == k).count();
        assert_eq!(
            (
                count(FaultKind::Missing),
                count(FaultKind::TypoTimes10),
                count(FaultKind::LongGap)
            ),
            (5, 3, 12)
        );

        let col_of = |date: NaiveDate| dates.iter().position(|x| *x == date).unwrap();
        let row_of = |f: &InjectedFault| {
            table
                .rows
                .iter()
                .position(|r| {
                    r.name.trim() == f.commodity.info().pihps_name
                        && r.number == f.commodity.info().number
                })
                .unwrap()
        };

        let mut faulty = HashSet::new();
        for f in &faults {
            assert_eq!(f.province, province);
            assert_eq!(
                f.commodity.info().level,
                Level::Item,
                "faults hit items only"
            );
            let (row, col) = (row_of(f), col_of(f.date));
            assert!(
                (15..dates.len() - 15).contains(&col),
                "too close to edge: {f:?}"
            );
            let cell = &table.rows[row].cells[col];
            match f.kind {
                FaultKind::Missing | FaultKind::LongGap => assert_eq!(cell, "-"),
                FaultKind::TypoTimes10 => assert_eq!(
                    parse_idr(cell),
                    10.0 * parse_idr(&clean.rows[row].cells[col])
                ),
            }
            faulty.insert((row, col));
        }

        for (r, row) in table.rows.iter().enumerate() {
            for (c, cell) in row.cells.iter().enumerate() {
                if !faulty.contains(&(r, c)) {
                    assert_eq!(cell, &clean.rows[r].cells[c], "row {r} col {c} changed");
                }
            }
        }

        let gap: Vec<usize> = faults
            .iter()
            .filter(|f| f.kind == FaultKind::LongGap)
            .map(|f| col_of(f.date))
            .collect();
        assert!(
            gap.windows(2).all(|w| w[1] == w[0] + 1),
            "gap must be consecutive"
        );

        for f in faults.iter().filter(|f| f.kind != FaultKind::LongGap) {
            for g in faults
                .iter()
                .filter(|g| *g != f && g.commodity == f.commodity)
            {
                assert!(
                    col_of(f.date).abs_diff(col_of(g.date)) > 1,
                    "adjacent faults: {f:?} and {g:?}"
                );
            }
        }

        let mut sorted = faults.clone();
        sorted.sort();
        assert_eq!(faults, sorted, "faults are returned sorted");
    }

    #[test]
    fn long_gap_item_must_exist() {
        let (series, province, dates) = jabar();
        let plan = FaultPlan {
            missing_cells: 0,
            typos: 0,
            long_gap: Some(("gula_pasir_lokal".parse().unwrap(), 12)),
        };
        assert!(matches!(
            render_region(&series, province, &dates, &plan, 1),
            Err(CoreError::InvalidConfig(m)) if m.contains("gula_pasir_lokal")
        ));
    }
}
