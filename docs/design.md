# PIHPS Forecast: Design

Status: draft, awaiting approval · 2026-12-11

## 1. Problem and intent

Prices of Indonesian staple foods (rice, chili, shallot, cooking oil) move sharply around Ramadan and Lebaran, with harvest cycles, and after policy shocks. Bank Indonesia publishes daily prices per commodity and province through PIHPS. This project forecasts those prices 1, 7, 14 and 28 days ahead, attaches prediction intervals, and serves the forecasts over HTTP.

It is a portfolio project. Hiring teams should be able to trust its ML engineering, which means:

- a pipeline that cannot leak future data,
- an evaluation protocol that would survive review,
- every model compared honestly against naive baselines,
- production plumbing (tracking, drift detection, retraining, containers, CI), all written in Rust.

## 2. Goals, non-goals, anti-goals

**Goals**

- A reproducible pipeline: raw PIHPS JSON → tidy clean data → features → models → walk-forward evaluation → artifacts → API.
- Every number reported in the README comes from a generated report. Each model appears next to the naive and seasonal-naive baselines, per horizon.
- Prediction intervals whose coverage is measured.
- Drift detection, plus a `retrain` command that can be scheduled and that only promotes a new model if it is not worse.
- All tests run on small synthetic fixtures, with no real data, network or MLflow. CI runs fmt, clippy and tests.

**Non-goals**

- Scraping PIHPS. `data/raw/` is filled from a published snapshot.
- Deep learning, exogenous data (weather, fuel price, exchange rate), real-time ingestion.
- Authentication, multi-tenancy, horizontal scaling of the API.
- A frontend.

**Anti-goals.** Any of these makes the project a failure even if it runs:

- A reported number computed with a random split, with leaked future data, or on hand-picked folds.
- A claim that a model beats the baseline without a per-horizon comparison and a significance test.
- Real price spikes removed as "outliers". They are what we are trying to forecast.
- Code that only runs on the author's machine.

## 3. Constraints

- Rust stable in a cargo workspace, with polars for data, smartcore for models and axum for the API.
- Input is a public snapshot of PIHPS responses, pinned to one commit and described in `docs/data.md`. This project never requests data from the PIHPS site itself.
- Runs on a laptop. A full backtest of one commodity across all provinces should take minutes, not hours.
- Tests must not need network access, MLflow or real data.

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
| **smartcore 0.5** (chosen) | Ridge and an XGBoost-style `XGRegressor` (squared loss) in one crate, with serde support. |
| forust-ml | A dedicated pure-Rust GBM. **Fallback** if `XGRegressor` turns out too slow or unstable (checked at the start of step 4). |
| LightGBM / XGBoost via FFI | The best GBMs, but they need a C++ toolchain in Docker and CI. Rejected. |

### 4.4 Prediction intervals

- Quantile loss: smartcore does not offer it.
- **Conformal intervals from walk-forward residuals (chosen):** for each commodity × horizon, take empirical quantiles of out-of-sample residuals in log space. The intervals are asymmetric, because spikes go up more than down. The method works for any model, baselines included, and coverage is measured on later folds than the ones used for calibration.

### 4.5 Experiment tracking

| Option | Trade-off |
|---|---|
| MLflow only | Good UI and a tool employers know, but it adds an extra service. A network failure can break a run, and tests would need a server. |
| JSON files only | Zero infrastructure and diffable in git, but no UI. |
| **Both, behind a `Tracker` trait** (chosen) | JSON is always written and is the source of truth. MLflow is optional, talked to over its REST API, and enabled in docker-compose. If MLflow is unreachable, the run continues with a warning. |

## 5. Architecture

```mermaid
flowchart LR
    RAW["data/raw/pihps/*.json.gz<br/>(pinned public snapshot)"] --> ING["pihps-ingest<br/>parse, reshape, gap fill, outlier flags"]
    ING --> TIDY[("data/processed/prices.parquet")]
    TIDY --> FEAT["pihps-features<br/>lags, rolling stats, calendar, targets"]
    FEAT --> EVAL["pihps-eval<br/>walk-forward, metrics, DM test,<br/>conformal intervals, drift (PSI)"]
    MOD["pihps-models<br/>naive, seasonal naive, ridge, GBM"] --> EVAL
    EVAL --> REP["reports/<br/>metrics.json + report.md"]
    EVAL --> ART[("artifacts/<br/>models + registry.json")]
    EVAL --> TRK["pihps-tracking<br/>JSON files + MLflow REST"]
    TRK --> MLF[("MLflow server")]
    ART --> API["pihps-api (axum)<br/>/forecast /health /metadata"]
    TIDY --> API
    FEAT -. "same feature code" .-> API
    CLI["pihps-cli<br/>ingest, backtest, train,<br/>drift, retrain, report"] -. runs .-> ING
    CLI -. runs .-> EVAL
```

### 5.1 Crates

| Crate | Responsibility | Depends on |
|---|---|---|
| `pihps-core` | Domain types (`Commodity`, `Province`, `SeriesKey`, `Horizon`), TOML config, name-mapping tables, the Islamic calendar table (Ramadan, Idul Fitri, Idul Adha; embedded CSV), and the synthetic series generator (behind a `testutil` feature) | chrono, serde |
| `pihps-ingest` | Raw PIHPS JSON → tidy parquet | core, flate2, serde_json, polars |
| `pihps-features` | Feature and target construction | core, polars |
| `pihps-models` | `Forecaster` trait, baselines, ridge, GBM, serialisation | core, smartcore |
| `pihps-eval` | Walk-forward splitter, metrics, Diebold–Mariano test, conformal intervals, PSI drift, report generation | core, features, models, statrs |
| `pihps-tracking` | `Tracker` trait, JSON and MLflow implementations | core, reqwest |
| `pihps-api` | axum HTTP server (lib + bin) | core, features, models, axum, tokio |
| `pihps-cli` | `pihps` binary that orchestrates everything | all of the above, clap |

Two crates are added beyond the six originally requested:
- `pihps-core` holds the shared types, so the other crates don't depend on each other sideways. It is not named `core` because that is the name of Rust's built-in library.
- `pihps-tracking` keeps the HTTP client out of `eval` and `api`.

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

**Training/serving parity.** The API calls the same `build_features` function on the latest data window, so no separate serving code path can drift away from training.

## 8. Models (`pihps-models`)

```rust
pub trait Forecaster {
    fn name(&self) -> &str;
    fn fit(&mut self, x: &FeatureMatrix, y: &[f64]) -> Result<(), ModelError>;
    /// Predictions are log-ratios: log(p[t+h] / p[t]).
    fn predict(&self, x: &FeatureMatrix) -> Result<Vec<f64>, ModelError>;
}
```

| Model | Definition |
|---|---|
| `Naive` | ŷ = 0, i.e. the forecast is today's price |
| `SeasonalNaive` | reads the `seasonal_naive_364` feature: the price 52 weeks before the target date |
| `Ridge` | standardised with mean and std fitted on the training fold only; alpha from a small grid, chosen on an inner validation block at the end of each training window |
| `Gbm` | smartcore `XGRegressor` with fixed, conservative hyperparameters set in config (≈ depth 4, learning rate 0.05, 300 trees, row subsampling); never tuned on test folds |

The baselines implement the same trait, so the evaluation loop treats every model identically.

Each fitted model is saved with a **manifest** containing:
- the feature column list and schema hash,
- the training cutoff,
- the SHA-256 of the input data,
- the git commit,
- the conformal residual quantiles.

The API refuses to load a model whose feature schema hash does not match the running code.

## 9. Evaluation (`pihps-eval`)

**Walk-forward protocol** (expanding window):

- The first cutoff comes after `initial_train_days` (default 730).
- Models are refit every `refit_every_days` (default 28). The model fitted at cutoff `c` forecasts from every origin `t` in `(c, c + 28]`.
- **Purge:** for horizon `h`, a training row with origin `t` is used only if `t + h ≤ c`, meaning its target was already known at the cutoff. Without this rule, the last `h` days of training data would peek into the test period.
- An origin is scored only if its target is observed and not repaired.

**Metrics.** All metrics are computed on the price scale, with `p̂ = p[t]·exp(ŷ)`. They are reported per commodity × horizon and macro-averaged over provinces:

- MAE (IDR), MAPE (%), sMAPE (%, defined as `200·|y−ŷ| / (|y|+|ŷ|)`).
- **Skill vs naive:** `1 − MAE_model / MAE_naive`. A positive value means the model beats naive.
- **Diebold–Mariano test** of each model against naive. The loss is absolute error, averaged across provinces per origin date. The variance uses HAC with h − 1 lags, plus the Harvey–Leybourne–Newbold small-sample correction. The p-value is reported.
- **Intervals** at 80% and 95%: empirical coverage and Winkler interval score.
- **Regime breakdown:** Ramadan/Lebaran window vs the rest of the year, showing where models win and where they fail.

**Conformal intervals.** The calibration residuals are the out-of-sample residuals (log space) from the 365 days of origins before each evaluation block. The interval is `ŷ + [q(α/2), q(1−α/2)]`. Coverage is always measured on blocks after the calibration data, so the reported coverage is honest.

**Report.** Output goes to `reports/<run_id>/metrics.json` and `report.md`: tables per commodity × horizon with all models side by side. A model is highlighted only if the DM p-value is below 0.05. `pihps report --readme README.md` rewrites the block between `<!-- results:start -->` and `<!-- results:end -->` in the README. No number in the README is typed by hand.

## 10. Experiment tracking (`pihps-tracking`)

```rust
pub trait Tracker {
    fn start_run(&mut self, name: &str, tags: &Tags) -> Result<RunId, TrackingError>;
    fn log_params(&mut self, params: &Params) -> Result<(), TrackingError>;
    fn log_metrics(&mut self, metrics: &[Metric]) -> Result<(), TrackingError>;
    fn log_artifact(&mut self, path: &Path) -> Result<(), TrackingError>;
    fn end_run(&mut self, status: RunStatus) -> Result<(), TrackingError>;
}
```

- `JsonFileTracker` writes `runs/<run_id>/{meta,params,metrics}.json`.
- `MlflowTracker` uses the MLflow REST API 2.0:
  - `experiments/get-by-name`, `experiments/create`
  - `runs/create`, `runs/log-batch`, `runs/update`
  - report files through the `mlflow-artifacts` proxy endpoint.
- `FanOutTracker` always writes JSON and sends to MLflow when configured. MLflow errors become warnings.

Logged params include the full config, the data SHA-256, the git commit and the feature schema hash.

Tests use temp directories for JSON and `wiremock` (a mock HTTP server) for MLflow.

## 11. Drift and retraining

`pihps drift` checks two kinds of drift:

- **Feature drift:** PSI per feature per commodity. The reference is the champion's training window; "current" is the last 28 days. Bins are the 10 reference quantiles, with ε-smoothing. A PSI above 0.1 is a warning and above 0.25 is drift; both thresholds are a common rule of thumb and are configurable.
- **Error drift:** the champion is re-scored on origins after its training cutoff whose targets are now known. It counts as drift if 80% interval coverage falls below 65%, or rolling MAE exceeds 1.5× the backtest MAE for that horizon. Both thresholds are configurable.

The command writes `reports/drift/<date>.json` and exits with a distinct non-zero code when drift is found, so cron and scripts can branch on it.

`pihps retrain [--force]`:

1. Ingest any new files in `data/raw/`.
2. Run the drift check. If there is no drift, the champion is younger than `max_model_age_days`, and `--force` is not set, exit with "nothing to do".
3. Fit a challenger. Score challenger and champion on the most recent `recent_eval_days` (default 90).
4. Promote the challenger if its MAE is not worse than the champion's by more than `tolerance`. If the registry is empty, the first trained model becomes champion. `artifacts/registry.json` is updated atomically (write a temp file, then rename).
5. Log the decision and the metrics to the tracker.

The command is idempotent: a second run right after the first does nothing. It can be scheduled from cron or with `docker compose run --rm cli retrain`. After a promotion, the API picks up the new model on restart. Hot reload is a stretch goal.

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
  "naive_forecast": 52500.0,
  "model": { "name": "gbm", "run_id": "…", "trained_until": "2026-11-30" },
  "data_staleness_days": 1
}
```

(The numbers in this example are illustrative.)

- `horizon` must be 1, 7, 14 or 28; otherwise the API returns 400 with the allowed list.
- An unknown commodity or province returns 404.
- A series with no observed price in the last `max_ffill_days` returns 422 with an explanation.
- `GET /health` returns status, the loaded model's run id and the last data date.
- `GET /metadata` returns the available commodities, provinces and horizons.
- State is loaded once at startup into an `Arc<AppState>`: the registry, the models, and the latest feature row per series.
- Logging uses `tracing` with per-request spans. The server shuts down gracefully, and configuration comes from environment variables.
- Tests run in-process with `tower::ServiceExt::oneshot` against a model trained on fixture data.

## 13. CLI (`pihps-cli`)

```
pihps ingest       --config configs/default.toml
pihps backtest     --config configs/default.toml [--commodity <id>]
pihps train        --config configs/default.toml
pihps drift        --config configs/default.toml
pihps retrain      --config configs/default.toml [--force]
pihps report       --run <run_id> [--readme README.md]
pihps gen-fixtures --out tests/fixtures
```

All settings live in `configs/default.toml`: commodities, horizons, walk-forward parameters, model hyperparameters, interval levels, drift thresholds and tracker settings.

## 14. Testing strategy

- **Unit tests** in every crate.
- **Synthetic fixtures.** A deterministic generator (seeded ChaCha RNG) in `pihps-core`, behind the `testutil` feature, builds log price from:
  - trend,
  - yearly seasonality,
  - a Lebaran bump,
  - AR(1) noise,
  - rare persistent shocks.

  It also injects structural gaps (weekends, holidays) and typo outliers (×10). Small raw files in the PIHPS JSON layout are generated from it and checked into `tests/fixtures/` (< 1 MB) for the ingest tests, together with a manifest of every injected fault. `pihps gen-fixtures` regenerates them.
- **Property tests** (`proptest`):
  - metric invariants (MAE ≥ 0, sMAPE ∈ [0, 200]),
  - leakage invariance,
  - PSI(x, x) ≈ 0.
- **Learnability check.** On synthetic data with a known Lebaran effect, ridge must beat naive at h = 28. This proves the pipeline can learn real signal. The seed is fixed, so the test is deterministic.
- **HTTP tests:** axum `oneshot`, and `wiremock` for MLflow.
- **CI** (GitHub Actions):
  - `cargo fmt --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test --workspace`
  - build caching with `Swatinem/rust-cache`.

## 15. Packaging

- **Dockerfile:** a multi-stage build with `cargo-chef`. Dependencies (polars is heavy) are compiled in a cached layer, so code changes rebuild quickly. The runtime image is `debian:bookworm-slim`, runs as a non-root user, and contains only the `pihps` and `pihps-api` binaries.
- **docker-compose.yml** defines three services:
  - `api`: mounts `./artifacts` and `./data/processed` read-only, listens on port 8080, healthcheck on `/health`.
  - `mlflow`: official `ghcr.io/mlflow/mlflow` image, SQLite backend, local artifact volume, port 5000.
  - `cli`: under the `jobs` profile, for `backtest` and `retrain`.
- **GitHub Actions:** `ci.yml` (fmt, clippy, test), plus a Docker build job on `main` (build only, no push).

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
│   ├── pihps-tracking/
│   ├── pihps-api/
│   └── pihps-cli/
├── data/
│   ├── raw/                 # pinned PIHPS snapshot (git-ignored)
│   └── processed/           # tidy parquet (git-ignored)
├── tests/fixtures/          # synthetic data, committed
├── artifacts/               # trained models + registry.json (git-ignored)
├── runs/                    # JSON experiment tracking (git-ignored)
├── reports/                 # generated evaluation reports (latest committed)
├── docs/                    # design.md (this document), data.md, plans/
├── scripts/fetch_data.sh    # downloads the pinned snapshot
├── Dockerfile
├── docker-compose.yml
├── .github/workflows/ci.yml
└── README.md
```

## 17. Build order

Each step ends with passing tests, a clean clippy run, and a review before the next step starts.

0. Install Rust (rustup), `git init`, workspace skeleton, `rust-toolchain.toml`, CI workflow, lints.
1. `pihps-core`, the synthetic generator and the fixtures.
2. `pihps-ingest`, checked against the official prices in a hand-made PIHPS download.
3. `pihps-features`, including the leakage test.
4. `pihps-models`. This step starts with a speed check of smartcore's `XGRegressor` on fixture-sized data; forust-ml is the fallback.
5. `pihps-eval`: walk-forward, metrics, DM test, conformal intervals, PSI and the report.
6. `pihps-tracking`.
7. `pihps-cli`.
8. `pihps-api`.
9. Docker, compose, and the README with real results.

## 18. Open items and risks

- **Data source.** The snapshot repository has no licence file, so its data is never committed here; `scripts/fetch_data.sh` downloads the pinned commit. The prices are Bank Indonesia's and are credited as such.
- **Scope:** traditional markets, 21 items, 34 provinces, from 2018. This covers nine Lebaran cycles, COVID and the 2022 cooking-oil crisis.
- **PIHPS reports 34 provinces, not 38.** Prices for the four provinces split from Papua in 2022 are not published separately, so the catalog leaves them out. If they ever appear, ingest stops with an unknown-region error.
- **Carried-forward days are inferred**, not labelled by PIHPS. The rule in §6 is conservative, and its effect on the results is reported.
- **Compute budget.** GBM refits every 28 days across all commodities may be slow with a from-scratch XGBoost implementation. If the step-4 benchmark shows this, `refit_every_days` goes up to 91 for GBM, and the README says so.
- **smartcore `XGRegressor` is new.** The fallback is forust-ml behind the same `Forecaster` trait.
- **polars Rust API changes between releases.** The version is pinned. The first build takes several minutes.
- **The Islamic calendar table covers 2016–2027** and must be extended every year. Calendar functions return an error, never a silent default, when a date needs an event outside the table.
- **Naive will be hard to beat one day ahead.** At h = 1, 91% of rice, 88% of cooking oil, 42% of shallot and 24% of chili prices equal the last one. Models have the best chance on chili and shallot, and from h = 7 on. Step 5 reports every horizon either way.
- A series yields training rows only after 365 days of history, because of the 364-day lag (§7).

## 19. Left to the builder

- Exact hyperparameter defaults beyond those listed.
- Model file format (bincode vs JSON).
- MLflow metric key naming.
- Crate versions.
- Log format.
