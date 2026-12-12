//! Regenerates the synthetic fixtures committed under `tests/fixtures/`:
//!
//! `cargo run -p pihps-core --example gen_fixtures --features testutil`

use std::path::Path;

use pihps_core::synthetic::fixtures::write_fixtures;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Relative to this crate, so it works from any directory.
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let faults = write_fixtures(&dir)?;
    println!("wrote {} with {} faults", dir.display(), faults.len());
    Ok(())
}
