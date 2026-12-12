//! The committed fixtures as a processed price table.

use std::path::{Path, PathBuf};

use pihps_core::Config;
use pihps_ingest::clean::clean;
use pihps_ingest::parse::read_snapshot;
use pihps_ingest::table::to_frame;
use polars::prelude::DataFrame;

pub fn default_config() -> Config {
    Config::from_toml_str(include_str!("../../../../configs/default.toml")).unwrap()
}

pub fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

pub fn fixture_prices() -> DataFrame {
    let mut config = default_config();
    // The fixtures only hold 4 of the 21 items.
    config.holiday.min_items = 4;
    let reports = read_snapshot(&fixture_dir().join("raw")).unwrap();
    to_frame(&clean(&reports, &config)).unwrap()
}
