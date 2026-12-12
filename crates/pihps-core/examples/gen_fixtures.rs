//! Regenerates the committed synthetic fixtures.
//!
//! Run from the workspace root:
//! `cargo run -p pihps-core --example gen_fixtures --features testutil [-- <dir>]`

use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "tests/fixtures".to_owned());
    let faults = pihps_core::synthetic::fixtures::write_fixtures(Path::new(&dir))?;
    println!("wrote fixtures to {dir} ({} injected faults)", faults.len());
    Ok(())
}
