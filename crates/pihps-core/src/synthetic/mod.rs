//! Synthetic PIHPS data for tests (feature `testutil`), so no crate needs real downloads.
//!
//! The stages mirror how real data comes about, and each is its own module:
//!
//! 1. [`prices`]: clean daily prices from a seeded statistical model
//! 2. [`layout`]: those prices as PIHPS prints them
//! 3. [`faults`]: realistic data-entry faults, each one recorded
//! 4. [`xlsx`]: the table as an Excel download
//! 5. [`fixtures`]: the committed set under `tests/fixtures/`
//!
//! Every stage is deterministic: the same seed gives the same output.

pub mod faults;
pub mod fixtures;
pub mod layout;
pub mod prices;
pub mod xlsx;
