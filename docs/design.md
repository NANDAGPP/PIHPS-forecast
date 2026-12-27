# PIHPS Forecast: Design

## 1. Problem and intent

Prices of Indonesian staple foods (rice, chili, shallot, cooking oil) move sharply around Ramadan and Lebaran, with harvest cycles, and after policy shocks. Bank Indonesia publishes daily prices per commodity and province through PIHPS. This project forecasts those prices 1, 7, 14 and 28 days ahead, attaches prediction intervals, and serves the forecasts over HTTP.

The aim is a forecasting system whose numbers can be trusted, which means:

- a pipeline that cannot leak future data,
- an evaluation protocol that would survive review,
- every model compared honestly against naive baselines,
- production plumbing (one command line, an HTTP service, containers, CI), all written in Rust.

## 2. Goals, non-goals, anti-goals

**Goals**

- A reproducible pipeline: raw PIHPS JSON → tidy clean data → features → models → walk-forward evaluation → artifacts → API.
- Every number reported in the README comes from a generated report. Each model appears next to the naive and seasonal-naive baselines, per horizon.
- Prediction intervals whose coverage is measured.
- All tests run on small synthetic fixtures, with no real data or network. CI runs fmt, clippy and tests.

**Non-goals**

- Scraping PIHPS. `data/raw/` is filled from a published snapshot.
- Drift detection, automatic retraining and an experiment tracker; see §11.
- Deep learning, exogenous data (weather, fuel price, exchange rate), real-time ingestion.
- Authentication, multi-tenancy, horizontal scaling of the API.
- An interactive frontend beyond one demo page (§12).

**Anti-goals.** Any of these would make the project a failure even if it runs:

- A reported number computed with a random split, with leaked future data, or on hand-picked folds.
- A claim that a model beats the baseline without a per-horizon comparison and a significance test.
- Real price spikes removed as "outliers". They are what we are trying to forecast.
- Code that only runs on the author's machine.

## 3. Constraints

- Rust stable in a cargo workspace, with polars for data, smartcore and forust-ml for models, and axum for the API.
- Input is a public snapshot of PIHPS responses, pinned to one commit and described in `docs/data.md`. This project never requests data from the PIHPS site itself.
- Runs on a laptop. A full backtest of one commodity across all provinces should take minutes, not hours.
- Tests must not need network access or real data.

## 4. Approaches considered

### 4.1 Modelling granularity

| Option | Trade-off |
|---|---|
| One model per series (commodity × province × horizon) | Simplest to explain, but means thousands of tiny models, and GBM overfits short series. |
| **One model per commodity × horizon, pooled across provinces** (chosen) | Scale-free targets and features make provinces comparable. Each model gets ~30× more training rows. Top M5 competition solutions used the same pattern. |
| One model for all commodities | The most data, but it mixes volatile chili with flat rice and is harder to diagnose. |

The target is `y_h = log p[t+h] − log p[t]`. A prediction of 0 *is* the naive forecast, so the model only learns how far the price will move away from today's.

### 4.2 Multi-horizon strategy

- Recursive (one 1-step model fed its own outputs): errors compound up to h = 28.
- **Direct, one model per horizon (chosen):** each horizon is optimised for itself. Four models per commodity are cheap to train.

### 4.3 ML library

| Library | Verdict |
|---|---|
| linfa | Mature linear models, but no gradient boosting. |
| **smartcore** (chosen for ridge) | Linear models with serde support. Its `XGRegressor` sorts every feature at every split: an estimated 20 s for 300 trees on 42,000 rows, extrapolated from 10 trees. |
| **forust-ml** (chosen for GBM) | A dedicated pure-Rust GBM that splits on histograms: about 0.5 s for the same job, 30 to 40 times faster. |
| LightGBM / XGBoost via FFI | The best GBMs, but they need a C++ toolchain in Docker and CI. Rejected. |

### 4.4 Prediction intervals

- Quantile loss: neither smartcore nor forust-ml offers it.
- **Conformal intervals from walk-forward residuals (chosen):** for each commodity × horizon, take empirical quantiles of out-of-sample residuals in log space. The intervals are asymmetric, because spikes go up more than down. The method works for any model, baselines included, and coverage is measured on later folds than the ones used for calibration.

### 4.5 Keeping results

| Option | Trade-off |
|---|---|
| MLflow | Good UI and widely known, but an extra service for a project with one experiment. |
| **JSON in the repository** (chosen) | `reports/latest/metrics.json` is the single source of every published number, and git shows how it changed. |

## 5. Architecture

```mermaid
flowchart LR
    RAW["data/raw/pihps/*.json.gz<br/>(pinned public snapshot)"] --> ING["pihps-ingest<br/>parse, reshape, gap fill, outlier flags"]
    ING --> TIDY[("data/processed/prices.parquet")]
    TIDY --> FEAT["pihps-features<br/>lags, rolling stats, calendar, targets"]
    FEAT --> EVAL["pihps-eval<br/>walk-forward, metrics, DM test,<br/>conformal intervals"]
    MOD["pihps-models<br/>naive, seasonal naive, ridge, GBM"] --> EVAL
    EVAL --> REP["reports/<br/>metrics.json + report.md"]
    EVAL --> ART[("artifacts/models.json")]
    ART --> API["pihps-api (axum)<br/>/forecast /health /metadata"]
    TIDY --> API
    FEAT -. "same feature code" .-> API
    CLI["pihps-cli<br/>ingest, backtest,<br/>report, train, serve"] -. runs .-> ING
    CLI -. runs .-> EVAL
```

### 5.1 Crates

| Crate | Responsibility | Depends on |
|---|---|---|
| `pihps-core` | Domain types (`Commodity`, `Province`, `SeriesKey`, `Horizon`), TOML config, name-mapping tables, the Islamic calendar table (Ramadan, Idul Fitri, Idul Adha; embedded CSV), and the synthetic series generator (behind a `testutil` feature) | chrono, serde |
| `pihps-ingest` | Raw PIHPS JSON → tidy parquet | core, flate2, serde_json, polars |
| `pihps-features` | Feature and target construction | core, polars |
| `pihps-models` | Baselines, ridge, GBM, shrinkage towards naive, saved models | core, smartcore, forust-ml |
| `pihps-eval` | Walk-forward splitter, metrics, Diebold–Mariano test, conformal intervals, training of the serving models | core, features, models, statrs |
| `pihps-api` | axum HTTP service | core, features, models, axum, tokio |
| `pihps-cli` | `pihps` binary that runs everything, and the report | all of the above, clap |

`pihps-core` holds the shared types, so the other crates don't depend on each other sideways. It is not named `core` because that is the name of Rust's built-in library.

Error handling follows the common Rust split. Library crates use `thiserror`: typed error enums that callers can match on. Binaries use `anyhow`: errors with context, printed to the user.

## 6. Data pipeline (`pihps-ingest`)

Canonical tidy schema (`data/processed/prices.parquet`):

| Column | Type | Notes |
|---|---|---|
| `date` | Date | every calendar day |
| `commodity` | str | item id, e.g. `cabai_merah_keriting` |
| `province` | str | snake_case id |
| `price` | f64, nullable | IDR per unit, exactly as PIHPS published it |
| `price_clean` | f64, nullable | after outlier removal and gap fill |
| `status` | str | `observed`, `carried_forward`, `outlier` or `missing` |

**Raw format.** One gzipped JSON file per item and month: `data/raw/pihps/com_<1..21>/<YYYY-MM>.json.gz`.

- `meta` holds the market type (`1` = traditional), the item code and the period.
- `data` has one row per region: `name`, `level` (0 = national average, 1 = province), and one key per weekday, such as `"09/05/2022": "40,750"`. `"-"` means no report.
- Item codes follow the order of the PIHPS table, so `com_14` is Cabai Merah Keriting.
- Only items are published this way. PIHPS's group rows (e.g. *Cabai Merah*) are **not** the plain mean of their items, so they cannot be rebuilt, and this project models items.

**What the data looks like** (measured on the snapshot, 2018-01-01 to 2026-12-11; details in `docs/data.md`):

| Finding | Consequence |
|---|---|
| 1.56 million province prices; 703 of 714 possible series exist, 9 have stopped | A series needs 365 days of history before it yields a training row (§7) |
| Lebaran 2022: 10 days without reports in almost every province | `max_ffill_days = 14` |
| Since 2023, PIHPS repeats the last price on holidays instead of reporting none. On 3 April 2025, 31 of 34 provinces had every item unchanged | A repeated price is not an observation; it must not be scored |
| A trailing Hampel filter (k = 5) flags 20% of all prices | Rejected |
| Prices more than 4× away from the trailing median: 5, all typos. At 3×: 12, including a real chili spike | The outlier rule is a ratio of 4 |
| Six rows for a test province named `Dum` in December 2021 | Skipped by name; any other unknown name is an error |

Steps:

1. **Parse.** Regions and item codes map to ids through `pihps-core`. The national row and `Dum` are skipped. An unknown name, a wrong market type or an unreadable price is an error that names the file: fail loudly rather than drop data silently. The same key twice with different prices is also an error.
2. **Flag carried-forward prices.** A province is *frozen* on a day when every item it reports (at least 10) equals its previous report. If at least half of the reporting provinces are frozen on the same day, that day is a holiday on which PIHPS repeated old prices, and the frozen provinces' prices become `carried_forward`. An isolated frozen province is left alone, because a quiet market is possible. Removing those days would unfairly penalise the naive forecast.
3. **Flag outliers.** A price more than `outlier.max_ratio` (default 4) times above or below the median of the previous `outlier.window` (default 15) observed prices becomes `outlier`. The rule only looks backwards, so the same decision can be made on the day itself and nothing leaks into the features. Typos smaller than 4× stay in the data; that is the price of never deleting a real spike.
4. **Fill the calendar.** Reindex each series to every calendar day from its first to its last report. Days that are not `observed` take the last observed price for at most `max_ffill_days` days. Longer gaps stay null, and no training row or evaluation origin may use a null.

**Evaluation only scores `observed` prices.** The report also shows the main result with carried-forward days included, so a reader can see how much that choice matters.

## 7. Features (`pihps-features`)

Rule: a feature at origin `t` uses only data dated ≤ `t`. The one exception is calendar features of the target date `t + h`, which are known in advance.

Features are built with polars lazy expressions, grouped by series. Everything is scale-free (log differences), so provinces with different price levels can share one model.

| Group | Features |
|---|---|
| Returns | `log p[t] − log p[t−k]`, k ∈ {1, 7, 14, 28, 91} |
| Level vs moving average | `log p[t] − log mean(p[t−w+1..=t])`, w ∈ {7, 28, 91} |
| Volatility | std of daily log returns over 7 and 28 days |
| Cross-province | `log p[t] − log median over provinces of p[t]`, same commodity |
| Year-ago | `log p[t] − log p[t−364]` (aligned on weekday) |
| Seasonal-naive input | `log p[t+h−364] − log p[t]`, read by the seasonal-naive baseline. There is no 7-day version: at h = 7, 14 and 28 it would read `p[t]`, which is the naive forecast. |
| Calendar (of the target date) | month sin/cos, days to next Idul Fitri (clipped −30..60), `is_ramadan`, days to Idul Adha (clipped), `is_year_end` (15 Dec–5 Jan) |
| Province | one-hot over the 34 provinces of the catalog |

Origins are calendar days, and `p[t]` is `price_clean`. A window must be complete: a feature that needs a missing price is null, and rows with null features are dropped rather than imputed. This costs 0.03% of the rows that have enough history.

Targets: `y_h = log p[t+h] − log p[t]` for h ∈ {1, 7, 14, 28}. `target` is null unless the price at `t + h` is `observed`. A second column, `target_incl_carried`, also accepts `carried_forward` prices; it is only used to report how much leaving those days out matters.

**Leakage test.** This is the project's signature test. For random origins `t` in a synthetic series, perturb every value after `t` and assert that the feature row at `t` does not change. It is written with `proptest` and runs in CI.

**Training/serving parity.** The API calls the same `build_features` function on the processed table, so no separate serving code path can drift away from training.

## 8. Models (`pihps-models`)

```rust
impl ModelKind {
    pub fn fit(self, features: &FeatureMatrix, target: &[f64], config: &ModelsConfig)
        -> Result<Model, ModelError>;
}
impl Model {
    /// Predictions are log changes: ln(p[t+h] / p[t]).
    pub fn predict(&self, features: &FeatureMatrix) -> Result<Vec<f64>, ModelError>;
}
```

`Model` only exists after fitting, so there is no "not fitted yet" state to handle. An enum was chosen over a trait because the set of models is fixed and a fitted model must be saved and loaded.

| Model | Definition |
|---|---|
| `Naive` | ŷ = 0, i.e. the forecast is today's price |
| `SeasonalNaive` | reads the `seasonal_naive_364` feature: the price 52 weeks before the target date |
| `Ridge` | features standardised with mean and std of the training rows only; alpha fixed in config |
| `Gbm` | forust-ml gradient boosting, starting from 0 (naive); depth 4, learning rate 0.05, 300 trees, fixed in config and never tuned on test folds |

**Shrinkage towards naive.** Many prices do not move for days. Both learned models minimise squared error, so they still predict a small change every day, which costs more absolute error than it gains. An exploratory backtest showed ridge and GBM 24 to 86% worse than naive on rice and cooking oil. Each learned forecast is therefore multiplied by a factor λ ∈ {0, 0.1, …, 1}:

1. Fit on targets known `shrinkage_days` (182) before the cutoff.
2. Pick the λ with the smallest MAE on the origins since then whose outcome is known at the cutoff.
3. Fit again on everything known at the cutoff, and use that λ.

λ = 0 is naive, so a model is only trusted where it has recently earned it. No test data is involved. The idea itself, however, came from looking at the whole period, which the README discloses.

**Saved models.** `artifacts/models.json` holds one model per commodity and horizon, with its feature names, λ, training cutoff, interval offsets and the SHA-256 of the data. It is one file, replaced atomically, so the models of two runs can never mix. A model whose feature names differ from those of the running code is refused at startup.

## 9. Evaluation (`pihps-eval`)

**Walk-forward protocol** (expanding window):

- The first cutoff comes after `initial_train_days` (default 730).
- Models are refit every `refit_every_days` (default 91, which keeps a full backtest at about five minutes). The model fitted at cutoff `c` forecasts from every origin `t` in `(c, c + 91]`.
- **Purge:** for horizon `h`, a training row with origin `t` is used only if `t + h ≤ c`, meaning its target was already known at the cutoff. Without this rule, the last `h` days of training data would peek into the test period.
- An origin is scored only if its target is observed and not repaired.

**Metrics.** All metrics are computed on the price scale, with `p̂ = p[t]·exp(ŷ)`. They are reported per commodity × horizon and macro-averaged over provinces:

- MAE (IDR), MAPE (%), sMAPE (%, defined as `200·|y−ŷ| / (|y|+|ŷ|)`).
- **Skill vs naive:** `1 − MAE_model / MAE_naive`. A positive value means the model beats naive.
- **Diebold–Mariano test** of each model against naive. The loss is absolute error, averaged across provinces per origin date. The variance uses HAC with h − 1 lags, plus the Harvey–Leybourne–Newbold small-sample correction. The p-value is reported.
- **Intervals** at 80% and 95%: empirical coverage and Winkler interval score.
- **Regime breakdown:** Ramadan/Lebaran window vs the rest of the year, showing where models win and where they fail.

**Conformal intervals.** The calibration residuals are the out-of-sample residuals (log space) from the 365 days of origins before each evaluation block. The interval is `ŷ + [q(α/2), q(1−α/2)]`. Coverage is always measured on blocks after the calibration data, so the reported coverage is honest. The first year after the first cutoff is not scored, because its calibration history is too short.

**Report.** `pihps backtest` writes `reports/latest/metrics.json`, and from it `report.md` and a chart. A model is highlighted only if it beats naive with a DM p-value below 0.05; the p-values are not corrected for the number of comparisons. `pihps report --readme README.md` rewrites the block between `<!-- results:start -->` and `<!-- results:end -->` in the README. No number in that block is typed by hand.

## 10. Training the serving models

`pihps train` takes, for each commodity and horizon, the model with the smallest MAE in the last backtest, and fits it on all data with the same code as the backtest. Where nothing beat naive, naive is served. It refuses to run if the backtest used other data.

### Prediction log

A backtest can be improved with hindsight; a forecast written down in advance cannot. `pihps predict` therefore writes `predictions/<last_price_date>.json` with the UTC day it ran. Three rules keep the log honest:

- A forecast is only logged if its target date is after that day.
- An existing file is never changed, so forecasts cannot be replaced once the price is known.
- The naive forecast of the comparison is the last price stored with the forecast, not a price read later, which PIHPS may have revised.

The errors are not stored. They are computed from the log and the processed prices whenever they are shown.

## 11. Later work

- **Drift detection**: PSI per feature, and interval coverage and error on the newest outcomes.
- **Retraining** that replaces a served model only if the new one is not worse on recent data.
- **Explanatory data**: weather, fuel prices, harvest calendars.

## 12. API (`pihps-api`)

`GET /forecast?commodity=cabai_merah_keriting&province=jawa_barat&horizon=7`

```json
{
  "commodity": "cabai_merah_keriting",
  "province": "jawa_barat",
  "origin_date": "2026-12-10",
  "last_price": 52500.0,
  "horizon_days": 7,
  "target_date": "2026-12-17",
  "forecast": 54100.0,
  "intervals": [
    { "level": 0.8,  "lower": 49800.0, "upper": 59300.0 },
    { "level": 0.95, "lower": 46900.0, "upper": 63800.0 }
  ],
  "model": { "name": "gbm", "shrinkage_factor": 0.3, "trained_until": "2026-12-10" },
  "data_staleness_days": 1
}
```

(The numbers in this example are illustrative.)

- `horizon` must be 1, 7, 14 or 28; otherwise the API returns 400 with the allowed list.
- An unknown commodity or province returns 404.
- A commodity or horizon without a trained model returns 404.
- A series whose newest price is more than `max_ffill_days` older than the newest of all returns 422 with an explanation.
- Every error is JSON: `{"error": "..."}`.
- `GET /health` returns the status, the number of forecasts and the last price date.
- `GET /metadata` returns the available commodities, provinces and horizons.
- `GET /` returns the demo page, and `GET /data/...` the files it loads. All of them are made at startup by `Site::build`. `pihps export` writes the same files to a folder, so the page works without the service. A server-rendered page was rejected: it would need a host that runs all day for content that changes at most once a day.
- All forecasts (one per series and horizon) are computed at startup and looked up per request. Prices only change when new data is ingested, and then the service is restarted.
- Logging uses `tracing`, one line per request. The service finishes open requests on SIGTERM.
- Tests run in-process with `tower::ServiceExt::oneshot`. One of them checks that the served number equals what the evaluation code predicts for the same origin.

## 13. CLI (`pihps-cli`)

```
pihps ingest                        raw snapshot to processed prices
pihps backtest                      evaluate every model, write reports/latest
pihps report [--readme README.md]   write the report again from metrics.json
pihps train                         fit the best models on all data
pihps predict                       add forecasts from the newest prices to the log
pihps score                         compare logged forecasts with later prices
pihps export <dir>                  write the demo page and its data to a folder
pihps serve  [--address <ip:port>]  answer requests over HTTP, show the demo page
```

Every command takes `--config`, by default `configs/default.toml`, which holds all settings: commodities, horizons, walk-forward parameters, model hyperparameters and interval levels.

## 14. Testing strategy

- **Unit tests** in every crate.
- **Synthetic fixtures.** A deterministic generator (seeded ChaCha RNG) in `pihps-core`, behind the `testutil` feature, builds log price from:
  - trend,
  - yearly seasonality,
  - a Lebaran bump,
  - AR(1) noise,
  - rare persistent shocks.

  It also injects structural gaps (weekends, holidays) and typo outliers (×10). Small raw files in the PIHPS JSON layout are generated from it and checked into `tests/fixtures/` (< 1 MB) for the ingest tests, together with a manifest of every injected fault. The example `gen_fixtures` regenerates them.
- **Property tests** (`proptest`): cleaning never uses later reports; features never use later prices.
- **Training leakage.** Rewriting every outcome after a cutoff must not change any model fitted at that cutoff.
- **Statistics.** Metrics, the Diebold–Mariano test and the Winkler score are compared with calculations by hand. On simulated forecasts without a real difference, the test must raise about 5% false alarms.
- **Learnability check.** On synthetic data with a known Lebaran effect, ridge must beat naive at h = 28. This proves the pipeline can learn real signal. The seed is fixed, so the test is deterministic.
- **End to end.** The compiled command runs on the fixtures from raw files to trained models, and two backtests of the same data must give identical results.
- **HTTP tests** with axum and `oneshot`, without opening a port.
- **Real data.** Tests marked `#[ignore]` check the counts in `docs/data.md`; they run by hand because the data is not in the repository.
- **CI** (GitHub Actions):
  - `cargo fmt --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test --workspace`
  - build caching with `Swatinem/rust-cache`.

## 15. Packaging

- **Dockerfile:** a multi-stage build. Cache mounts keep compiled dependencies between builds. The runtime image is `debian:bookworm-slim`, runs as a non-root user, and contains only the `pihps` binary and the configuration.
- **docker-compose.yml** defines two services:
  - `api`: mounts `./artifacts`, `./data/processed`, `./reports` and `./predictions` read-only and listens on port 8080.
  - `pihps`: under the `jobs` profile, for `ingest`, `backtest`, `report`, `train`, `predict` and `score`.
- **GitHub Actions:** `ci.yml` (fmt, clippy, test), plus a Docker build on `main` (build only, no push). `pages.yml` trains the models from the pinned snapshot and publishes the demo page; it is started by hand.

## 16. Repository layout

```
pihps-forecast/
├── Cargo.toml               # workspace members, shared dependency versions, lints
├── rust-toolchain.toml      # pins the Rust version so CI and laptop match
├── configs/default.toml
├── crates/
│   ├── pihps-core/          # + data/islamic_dates.csv (embedded with include_str!)
│   ├── pihps-ingest/
│   ├── pihps-features/
│   ├── pihps-models/
│   ├── pihps-eval/
│   ├── pihps-api/
│   └── pihps-cli/
├── data/
│   ├── raw/                 # pinned PIHPS snapshot (git-ignored)
│   └── processed/           # tidy parquet (git-ignored)
├── tests/fixtures/          # synthetic data, committed
├── artifacts/               # trained models (git-ignored)
├── reports/                 # generated evaluation report, committed
├── docs/                    # design.md (this document), data.md
├── scripts/fetch_data.sh    # downloads the pinned snapshot
├── Dockerfile
├── docker-compose.yml
├── .github/workflows/ci.yml
└── README.md
```

## 17. Risks and limitations

- **Data source.** The snapshot repository has no licence file, so its data is never committed here; `scripts/fetch_data.sh` downloads the pinned commit. The prices are Bank Indonesia's and are credited as such.
- **Scope:** traditional markets, 21 items, 34 provinces, from 2018. This covers nine Lebaran cycles, COVID and the 2022 cooking-oil crisis.
- **PIHPS reports 34 provinces, not 38.** Prices for the four provinces split from Papua in 2022 are not published separately, so the catalog leaves them out. If they ever appear, ingest stops with an unknown-region error.
- **Carried-forward days are inferred**, not labelled by PIHPS. The rule in §6 is conservative, and its effect on the results is reported.
- **polars Rust API changes between releases.** The version is pinned. The first build takes several minutes.
- **The Islamic calendar table covers 2016–2027** and must be extended every year. Calendar functions return an error, never a silent default, when a date needs an event outside the table.
- **Naive will be hard to beat one day ahead.** At h = 1, 91% of rice, 88% of cooking oil, 42% of shallot and 24% of chili prices equal the last one. Models have the best chance on chili and shallot, and from h = 7 on. Every horizon is reported either way.
- A series yields training rows only after 365 days of history, because of the 364-day lag (§7).
