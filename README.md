# PIHPS Forecast

[![CI](https://github.com/NANDAGPP/pihps-forecast/actions/workflows/ci.yml/badge.svg)](https://github.com/NANDAGPP/pihps-forecast/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

Forecasts of daily Indonesian food prices, per province, 1 to 28 days ahead. Written in Rust, from raw data to HTTP service.

Bank Indonesia publishes daily food prices through [PIHPS](https://www.bi.go.id/hargapangan). This project cleans that data, compares two learned models with two simple baselines in a walk-forward backtest, and serves the best model for each commodity and horizon. It covers rice, curly red chili, shallot and cooking oil in 34 provinces.

**In short:** the learned models reduce the error for chili and shallot by about 5 to 6% at horizons of one and two weeks. For rice, cooking oil and every one-day forecast, they do not beat the assumption that the price stays the same.

## Results

<!-- results:start -->
![Error reduction of ridge and gradient boosting relative to naive, by commodity and horizon](reports/latest/skill.svg)

Mean absolute error relative to the naive forecast "the price stays the same"; positive is better. **Bold** marks improvements that are statistically significant (Diebold-Mariano test, p < 0.05).

| Commodity | Days ahead | Naive error (IDR) | Seasonal naive | Ridge | Gradient boosting |
|---|---:|---:|---:|---:|---:|
| Rice (medium I) | 1 | 16 | -5617.3% | +0.0% | +0.0% |
| Rice (medium I) | 7 | 47 | -1859.7% | +0.0% | +0.0% |
| Rice (medium I) | 14 | 80 | -1037.5% | +0.0% | -1.4% |
| Rice (medium I) | 28 | 142 | -547.2% | -1.1% | -7.0% |
| Curly red chili | 1 | 1,609 | -960.8% | -0.1% | -0.1% |
| Curly red chili | 7 | 4,808 | -255.1% | +1.2% | **+5.3%** |
| Curly red chili | 14 | 7,183 | -137.8% | +2.1% | **+6.0%** |
| Curly red chili | 28 | 10,006 | -71.0% | **+4.5%** | **+5.3%** |
| Shallot | 1 | 492 | -1554.1% | +0.0% | -0.1% |
| Shallot | 7 | 1,719 | -373.5% | **+5.2%** | +3.6% |
| Shallot | 14 | 2,935 | -177.8% | **+6.2%** | +3.5% |
| Shallot | 28 | 4,822 | -69.4% | +8.9% | +2.7% |
| Cooking oil (branded 1) | 1 | 46 | -5409.6% | +0.0% | +0.0% |
| Cooking oil (branded 1) | 7 | 150 | -1587.2% | +0.0% | +0.0% |
| Cooking oil (branded 1) | 14 | 262 | -869.9% | -2.7% | +0.0% |
| Cooking oil (branded 1) | 28 | 460 | -455.3% | -9.3% | -2.0% |

785,297 forecasts made from 2020-12-31 to 2026-12-10, up to 34 provinces. Models are fitted again every 91 days, and only ever learn from prices published before the forecast.

The 80% prediction intervals contained 73% to 89% of the actual prices, depending on commodity, horizon and model. The 95% prediction intervals contained 91% to 95% of the actual prices, depending on commodity, horizon and model.

All metrics, including Lebaran against the rest of the year: [report.md](reports/latest/report.md).
<!-- results:end -->

How to read this:

- **Chili and shallot:** modest gains from 7 days ahead. The best model is gradient boosting for chili and ridge regression for shallot. The largest figure, shallot at 28 days, is not statistically significant (p = 0.06).
- **Rice and cooking oil:** no gain at any horizon. These prices rarely move: about nine in ten equal the price of the day before. The service returns the naive forecast for them.
- **Seasonal naive**, the price 52 weeks earlier, is much worse than naive everywhere.

### Limitations

- **The results are probably slightly optimistic.** Shrinking forecasts towards naive (see [Evaluation](#evaluation)) was added after a first backtest over the same years. No later, untouched period has confirmed the gains.
- **The p-values are not corrected for multiple comparisons.** Of the six significant results, three remain after a Bonferroni correction for all 32 comparisons: chili at 7 and 14 days (gradient boosting) and shallot at 7 days (ridge).
- **Served models are chosen with the same backtest** that is reported here.
- **Some intervals are too narrow.** The worst case is gradient boosting on rice at 28 days, where the 80% interval covers 73%.
- **Only past prices and the calendar are used.** Weather, harvests, fuel prices and policy changes are not.
- **The data is a fixed snapshot** that ends on 11 December 2026. There is no daily update, because permission to collect the prices automatically has not been confirmed (see [docs/data.md](docs/data.md#daily-updates)). There is no drift detection or automatic retraining either.
- **No forecast has been checked against a later price yet.** The errors above come from the backtest. The first logged forecasts are for 8 January 2027.

## Data

The input is a public snapshot of raw PIHPS responses from January 2018 to December 2026, pinned to one commit and verified by checksum. Three properties shaped the cleaning:

- **Repeated prices on holidays.** Since 2023, PIHPS repeats the previous price on holidays instead of leaving a gap. Scoring those days would reward a model for predicting no change. A rule labels 43,764 such prices, and they are left out of the score.
- **Typos next to real spikes.** Chili prices can triple within weeks, so only prices more than four times above or below the recent median are treated as typos. That applies to 5 of 1.56 million prices.
- **Gaps.** Weekends and holidays have no price. The last price is carried forward for at most 14 days and never counts as an observation.

The source, the checks and the rejected alternatives are described in [docs/data.md](docs/data.md).

## Evaluation

- **Walk-forward.** Models train on the past, forecast the next 91 days, and are then fitted again.
- **Purged.** A training row is used only if its outcome was already known at the cutoff. For a 28-day forecast, that is 28 days after it was made.
- **Shrinkage.** Learned forecasts are multiplied by a factor between 0 (naive) and 1, chosen on the 182 days before each cutoff.
- **Significance.** Diebold-Mariano test on the mean error across provinces per day, with a correction for overlapping forecasts.
- **Prediction intervals.** Built from earlier out-of-sample errors. Coverage is measured on later data.
- **Leakage test.** A property-based test rewrites all prices after a random date and requires every feature up to that date to stay bit-for-bit identical.

## Architecture

```mermaid
flowchart LR
    raw[Raw PIHPS JSON] --> ingest[pihps-ingest] --> prices[(Labelled prices)]
    prices --> features[pihps-features] --> eval[pihps-eval]
    models[pihps-models] --> eval
    eval --> report[Report and README]
    eval --> artifacts[(Trained models)]
    artifacts --> api[pihps-api]
    features --> api
```

| Crate | Responsibility |
|---|---|
| [`pihps-core`](crates/pihps-core) | Commodities, provinces, Islamic calendar, configuration, synthetic test data |
| [`pihps-ingest`](crates/pihps-ingest) | Raw JSON to labelled daily series in Parquet |
| [`pihps-features`](crates/pihps-features) | 53 features and the target for each horizon |
| [`pihps-models`](crates/pihps-models) | Naive, seasonal naive, ridge regression, gradient boosting |
| [`pihps-eval`](crates/pihps-eval) | Backtest, metrics, significance test, prediction intervals |
| [`pihps-api`](crates/pihps-api) | HTTP service and demo page |
| [`pihps-cli`](crates/pihps-cli) | The `pihps` command |

Built with [Polars](https://pola.rs), [smartcore](https://github.com/smartcorelib/smartcore), [forust](https://github.com/jinlow/forust) and [axum](https://github.com/tokio-rs/axum). Design decisions and their alternatives are in [docs/design.md](docs/design.md).

## Getting started

Requires [rustup](https://rustup.rs), which installs the pinned Rust version on first use. The first build takes several minutes.

Run the tests. They use synthetic data and need no download:

```sh
cargo test --workspace --all-features
```

Reproduce the results:

```sh
scripts/fetch_data.sh                          # about 9 MB from GitHub
cargo build --release
target/release/pihps ingest                    # clean and label the prices
target/release/pihps backtest                  # about 5 minutes on 10 cores
target/release/pihps report --readme README.md # regenerate the results above
```

Train the models and start the service:

```sh
target/release/pihps train
target/release/pihps serve
```

The demo page is then at <http://localhost:8080>. Once the models are trained, `docker compose up` runs the same service in a container.

## Demo page

The page shows one commodity, province and horizon at a time: the price history, the forecast with its 80% and 95% intervals, the date of the last price, and the errors of the served model and of the naive forecast. It says so when the served forecast is the naive one.

Forecasts only change when new prices arrive, so the page needs no server. This writes it to a folder that any static host can serve:

```sh
target/release/pihps export site
```

The workflow [`pages.yml`](.github/workflows/pages.yml) does the same and publishes the result on GitHub Pages. It only runs when started by hand.

## Prediction log

```sh
target/release/pihps predict   # log forecasts from the newest prices
target/release/pihps score     # compare logged forecasts with the prices published since
```

`predict` writes one file per price date to [`predictions/`](predictions), with the day on which the forecasts were made. It skips target dates that are not in the future, and it never changes an existing file. `score` compares a forecast only if PIHPS published a genuine price on the target date, as in the backtest. The demo page shows the same comparison.

## API

| Endpoint | Returns |
|---|---|
| `GET /forecast?commodity=&province=&horizon=` | A forecast with 80% and 95% prediction intervals |
| `GET /metadata` | Available commodities, provinces and horizons |
| `GET /health` | Service status and the date of the newest price |
| `GET /` | The demo page |

```sh
curl "localhost:8080/forecast?commodity=cabai_merah_keriting&province=jawa_barat&horizon=7"
```

```json
{
  "commodity": "cabai_merah_keriting",
  "province": "jawa_barat",
  "origin_date": "2026-12-11",
  "last_price": 70950.0,
  "horizon_days": 7,
  "target_date": "2026-12-18",
  "forecast": 71809.0,
  "intervals": [
    { "level": 0.8, "lower": 62903.0, "upper": 83086.0 },
    { "level": 0.95, "lower": 56656.0, "upper": 92908.0 }
  ],
  "model": { "name": "gbm", "shrinkage_factor": 0.3, "trained_until": "2026-12-11" },
  "data_staleness_days": 1
}
```

Prices are in IDR. `shrinkage_factor` is the share of the model's predicted change that is kept. It is absent when the naive forecast is served.

## Data credit and licence

All price data belongs to Bank Indonesia. This project is not affiliated with Bank Indonesia and does not redistribute the dataset. The demo page shows the last 180 days of the four modelled commodities, and the prediction log holds the last price behind each forecast. The snapshot comes from [BiooDev-bot/DetektifPangan](https://github.com/BiooDev-bot/DetektifPangan).

The code is released under the [MIT licence](LICENSE).
