# PIHPS Forecast

Forecasting daily Indonesian food prices per province, 1 to 28 days ahead, in Rust.

Chili, shallot, rice and cooking oil prices in Indonesia jump around Lebaran, with the harvest and after policy changes. Bank Indonesia publishes them daily through [PIHPS](https://www.bi.go.id/hargapangan). This project turns that data into forecasts, with one priority above all others: the evaluation has to be honest.

> **Status:** the data pipeline and the features are finished. Models, walk-forward evaluation and the HTTP API are in progress, so there are no accuracy results here yet.

## What makes the data hard

- **Holidays look like data.** Since 2023 PIHPS repeats the previous price on holidays instead of leaving a gap. Scoring a model on those days would reward it for predicting nothing. The pipeline finds 43,764 such prices and labels them.
- **Typos sit next to real spikes.** A three-fold jump can be a real chili spike, so only prices more than four times away from the recent median are labelled as typos: 5 out of 1.56 million. The published value is always kept.
- **Public copies are not always raw.** One Kaggle version of this dataset has interpolated prices. This project uses raw responses and documents how they were checked.

Details: [docs/data.md](docs/data.md).

## No leakage, tested

A feature for day *t* may only use prices up to day *t*. A property-based test enforces this: it randomly rewrites everything after a cutoff date and requires every feature before it to stay bit-for-bit identical. Deliberately planted leaks make it fail and name the feature.

## Structure

| Crate | What it does |
|---|---|
| [`pihps-core`](crates/pihps-core) | Commodities, provinces, the Islamic calendar, configuration, synthetic test data |
| [`pihps-ingest`](crates/pihps-ingest) | Raw JSON to labelled daily series in parquet |
| [`pihps-features`](crates/pihps-features) | 53 features and the targets for each horizon |

The design, including what was rejected and why, is in [docs/design.md](docs/design.md).

## Try it

Rust is installed at the pinned version automatically by [rustup](https://rustup.rs).

```sh
cargo test --workspace --all-features          # synthetic data only, no download
```

To check the pipeline against the real data (about 9 MB from GitHub):

```sh
scripts/fetch_data.sh
cargo test --workspace --release -- --ignored
```

## Roadmap

- [x] Data pipeline with labelled observations
- [x] Leakage-tested features
- [ ] Naive, seasonal naive, ridge and gradient boosting models
- [ ] Walk-forward evaluation with significance tests and prediction intervals
- [ ] Command line, HTTP API and Docker image
- [ ] Drift detection and retraining

## Data and credit

All prices belong to Bank Indonesia. This project is not affiliated with it and does not redistribute the data.
