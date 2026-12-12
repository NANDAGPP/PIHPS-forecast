# PIHPS Forecast

Forecasting daily Indonesian food prices per province, 1 to 28 days ahead, in Rust.

Chili, shallot, rice and cooking oil prices in Indonesia jump around Lebaran, with the harvest and after policy changes. Bank Indonesia publishes them daily through [PIHPS](https://www.bi.go.id/hargapangan). This project turns that data into forecasts, with one priority above all others: the evaluation has to be honest.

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

What this shows:

- **Chili and shallot can be forecast, a week or more ahead.** The gain is modest but holds over six years of forecasts. For chili it is largest around Lebaran.
- **Rice and cooking oil cannot, at least not with past prices.** One day ahead, about nine out of ten of these prices equal the last one. The honest answer there is the naive forecast, and that is what the service returns.
- **A 52-week seasonal pattern is far worse than naive everywhere.**

One caveat: shrinking forecasts towards naive (see below) was added after a first look at a backtest over the same years, so these numbers are probably slightly optimistic.

## What makes the data hard

- **Holidays look like data.** Since 2023 PIHPS repeats the previous price on holidays instead of leaving a gap. Scoring a model on those days would reward it for predicting nothing. The pipeline finds 43,764 such prices and labels them.
- **Typos sit next to real spikes.** A three-fold jump can be a real chili spike, so only prices more than four times away from the recent median are labelled as typos: 5 out of 1.56 million. The published value is always kept.
- **Public copies are not always raw.** One Kaggle version of this dataset has interpolated prices. This project uses raw responses and documents how they were checked.

Details: [docs/data.md](docs/data.md).

## No leakage, tested

A feature for day *t* may only use prices up to day *t*. A property-based test enforces this: it randomly rewrites everything after a cutoff date and requires every feature before it to stay bit-for-bit identical. Deliberately planted leaks make it fail and name the feature.

## How the evaluation stays honest

- **Walk forward.** Models are trained on the past, forecast the next 91 days, and are then trained again, 24 times.
- **Purged.** A forecast made 28 days ahead may only be learned from once its outcome is known, not when it was made.
- **Shrunk towards naive.** A learned forecast is scaled by a factor between 0 and 1, chosen on the last 182 days *before* each cutoff. Where a model has nothing to add, the factor is 0.
- **Holidays do not count.** Repeated prices are left out of the score. The report also shows the results with them.
- **Significance.** Improvements are tested with Diebold-Mariano, allowing for overlapping forecasts and for provinces that move together.
- **Measured uncertainty.** Prediction intervals come from past out-of-sample errors, and their coverage is reported.

## Structure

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

| Crate | What it does |
|---|---|
| [`pihps-core`](crates/pihps-core) | Commodities, provinces, the Islamic calendar, configuration, synthetic test data |
| [`pihps-ingest`](crates/pihps-ingest) | Raw JSON to labelled daily series in parquet |
| [`pihps-features`](crates/pihps-features) | 53 features and the targets for each horizon |
| [`pihps-models`](crates/pihps-models) | Naive, seasonal naive, ridge and gradient boosting |
| [`pihps-eval`](crates/pihps-eval) | Walk-forward backtest, metrics, significance, prediction intervals |
| [`pihps-api`](crates/pihps-api) | HTTP service |
| [`pihps-cli`](crates/pihps-cli) | The `pihps` command that runs it all |

The design, including what was rejected and why, is in [docs/design.md](docs/design.md).

## Run it

You need [rustup](https://rustup.rs), which installs the pinned Rust version by itself. The first build takes several minutes.

```sh
cargo test --workspace --all-features    # synthetic data only, no download

scripts/fetch_data.sh                    # about 9 MB from GitHub
cargo build --release
target/release/pihps ingest
target/release/pihps backtest            # about 5 minutes on 10 cores
target/release/pihps report --readme README.md
target/release/pihps train
target/release/pihps serve
```

Then ask for a forecast:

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

`/metadata` lists what can be asked for, `/health` reports the state of the service.

With Docker, after the steps above up to `train`: `docker compose up`.

## Next

Drift detection with automatic retraining, and data that could explain sudden moves, such as weather and fuel prices.

## Data and credit

All prices belong to Bank Indonesia. This project is not affiliated with it and does not redistribute the data. The code is under the [MIT licence](LICENSE).
