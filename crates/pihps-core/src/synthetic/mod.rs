//! Synthetic PIHPS data for tests (feature `testutil`), so no crate needs real downloads.
//!
//! The stages mirror how real data comes about, and each is its own module:
//!
//! 1. [`prices`]: clean daily prices from a seeded statistical model
//! 2. [`reports`]: what provinces report on weekdays and holidays
//! 3. [`faults`]: realistic data faults, each one recorded
//! 4. [`layout`]: the reports as raw PIHPS files
//! 5. [`fixtures`]: the committed set under `tests/fixtures/`
//!
//! Every stage is deterministic: the same seed gives the same output.

pub mod faults;
pub mod fixtures;
pub mod layout;
pub mod prices;
pub mod reports;

/// A date literal. In a `const` it is checked at compile time, so an invalid date does not
/// build.
const fn ymd(year: i32, month: u32, day: u32) -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(year, month, day).expect("valid date")
}
