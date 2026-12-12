//! Integration tests, as one program so that they share helpers and link polars once.

// Clippy's `allow-unwrap-in-tests` does not reach helper functions of integration tests.
#![allow(clippy::unwrap_used)]

mod common;
mod fixtures;
mod leakage;
mod snapshot;
