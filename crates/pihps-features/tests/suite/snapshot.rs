//! Checks the features of the real snapshot, which is not in the repository:
//!
//! `scripts/fetch_data.sh && cargo test -p pihps-features --release -- --ignored`

use std::path::Path;

use crate::common::default_config;
use pihps_core::Horizon;
use pihps_features::{build_features, complete_rows};
use pihps_ingest::clean::clean;
use pihps_ingest::parse::read_snapshot;
use pihps_ingest::table::to_frame;

/// Two prototypes, in Python and in plain polars, counted the same rows.
#[test]
#[ignore = "needs the real snapshot"]
fn usable_rows_match_the_prototypes() {
    let config = default_config();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let reports = read_snapshot(&root.join(&config.data.raw_dir)).unwrap();
    let prices = to_frame(&clean(&reports, &config)).unwrap();

    for (horizon, expected) in Horizon::all()
        .into_iter()
        .zip([264_308, 263_760, 263_080, 261_717])
    {
        let features = build_features(&prices, horizon).unwrap();
        assert_eq!(features.height(), 444_112);
        let complete = complete_rows(&features).unwrap();
        let targets = complete.column("target").unwrap();
        let with_target = complete.height() - targets.null_count();
        assert_eq!(with_target, expected, "h = {horizon}");
    }
}
