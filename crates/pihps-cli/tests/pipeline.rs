//! Runs the real command on the committed fixtures, from raw files to a trained model.

// Clippy's `allow-unwrap-in-tests` does not reach helper functions of integration tests.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

/// The default settings with every path inside `dir`, scaled down to the 18 months of
/// history that the fixtures have.
fn write_config(dir: &Path) {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/raw");
    let in_dir = |name: &str| dir.join(name).display().to_string();
    let mut config = include_str!("../../../configs/default.toml").to_owned();
    for (from, to) in [
        ("data/raw/pihps", fixtures.display().to_string()),
        ("data/processed/prices.parquet", in_dir("prices.parquet")),
        ("reports/latest", in_dir("reports")),
        ("artifacts/models.json", in_dir("models.json")),
        (
            "predictions_dir = \"predictions\"",
            format!("predictions_dir = \"{}\"", in_dir("predictions")),
        ),
        ("min_items = 10", "min_items = 4".to_owned()),
        (
            "initial_train_days = 730",
            "initial_train_days = 60".to_owned(),
        ),
        ("refit_every_days = 91", "refit_every_days = 30".to_owned()),
        ("calibration_days = 365", "calibration_days = 30".to_owned()),
        ("shrinkage_days = 182", "shrinkage_days = 20".to_owned()),
        ("trees = 300", "trees = 5".to_owned()),
    ] {
        assert!(config.contains(from), "{from}");
        config = config.replace(from, &to);
    }
    fs::write(dir.join("config.toml"), config).unwrap();
}

fn pihps(dir: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pihps"))
        .args(arguments)
        .arg("--config")
        .arg(dir.join("config.toml"))
        .current_dir(dir)
        .output()
        .unwrap()
}

fn run(dir: &Path, arguments: &[&str]) {
    let output = pihps(dir, arguments);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{arguments:?}: {errors}");
}

#[test]
fn raw_files_become_a_report_and_trained_models() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    write_config(dir);

    let too_early = pihps(dir, &["backtest"]);
    assert!(!too_early.status.success());
    let hint = String::from_utf8_lossy(&too_early.stderr);
    assert!(hint.contains("run `pihps ingest` first"), "{hint}");

    run(dir, &["ingest"]);
    run(dir, &["backtest"]);
    let metrics = fs::read(dir.join("reports/metrics.json")).unwrap();
    run(dir, &["backtest"]);
    assert!(
        fs::read(dir.join("reports/metrics.json")).unwrap() == metrics,
        "the same data gives the same results"
    );

    let readme = dir.join("README.md");
    let markers = "<!-- results:start -->\n<!-- results:end -->\n";
    fs::write(&readme, format!("# Title\n{markers}")).unwrap();
    run(dir, &["report", "--readme", "README.md"]);
    let readme = fs::read_to_string(readme).unwrap();
    assert!(readme.starts_with("# Title\n") && readme.contains("| Shallot | 28 |"));

    run(dir, &["train"]);
    assert!(dir.join("models.json").exists());

    run(dir, &["export", "site"]);
    let index = fs::read_to_string(dir.join("site/data/index.json")).unwrap();
    assert!(index.contains("\"naive_mae\""), "{index}");
    assert!(dir.join("site/index.html").exists());

    // The fixtures end in 2023, so nothing can be predicted before it happens.
    let too_late = pihps(dir, &["predict"]);
    let reason = String::from_utf8_lossy(&too_late.stderr);
    assert!(reason.contains("every target date has passed"), "{reason}");
    assert!(!dir.join("predictions").exists());
    run(dir, &["score"]);
}
