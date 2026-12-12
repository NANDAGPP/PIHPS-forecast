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

- A reproducible pipeline: raw XLSX → tidy clean data → features → models → walk-forward evaluation → artifacts → API.
- Every number reported in the README comes from a generated report. Each model appears next to the naive and seasonal-naive baselines, per horizon.
- Prediction intervals whose coverage is measured.
- Drift detection, plus a `retrain` command that can be scheduled and that only promotes a new model if it is not worse.
- All tests run on small synthetic fixtures, with no real data, network or MLflow. CI runs fmt, clippy and tests.

**Non-goals**

- Scraping PIHPS. Data is downloaded by hand into `data/raw/`.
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
- Input is XLSX downloaded manually from PIHPS ("Tabel Harga"). The layout was confirmed from a sample on 2026-12-11 (see §6). Region and market type are not written in the file, so they come from where the file is stored.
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
    RAW["data/raw/*.csv<br/>(manual PIHPS download)"] --> ING["pihps-ingest<br/>parse, reshape, gap fill, outlier flags"]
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
| `pihps-ingest` | Raw XLSX → tidy parquet | core, calamine, polars |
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
| `date` | Date | calendar day |
| `commodity` | str | snake_case id, e.g. `cabai_merah_keriting`; each PIHPS sub-item is its own commodity |
| `province` | str | snake_case id |
| `price` | f64, nullable | IDR/kg as reported |
| `price_clean` | f64, nullable | after gap fill and outlier repair |
| `is_observed` | bool | false for forward-filled days |
| `is_outlier` | bool | flagged by the outlier rule |
| `is_holiday` | bool | a weekday with no column in any raw file for that province: a non-reporting day (national holiday or *cuti bersama*) |

**Raw format** (confirmed from a "Tabel Harga Berdasarkan Daerah" sample, 2026-12-11):

- XLSX with a single sheet. It is read directly with the `calamine` crate (pure Rust), because polars' Rust API cannot read Excel. There is no manual CSV conversion step.
- Row 1: `No`, `Komoditas (Rp)`, then one column per date, written `DD/ MM/ YYYY` (with spaces, e.g. `03/ 12/ 2026`).
- Data rows come in two kinds:
  - group rows, numbered with Roman numerals (`I` Beras, `II` Daging Ayam, … `X` Gula Pasir), whose price is the average of their sub-items;
  - sub-item rows, numbered with Arabic numerals (e.g. `2` Cabai Merah Keriting).
- The sample has 10 groups and 21 sub-items.
- Prices are stored as text with thousands separators (`16,550`). Some names carry trailing spaces (`"Cabai Merah Keriting "`).
- Only working days appear as columns: weekends and holidays are missing entirely, not left blank.
- **The region is not in the file.** It is taken from the folder: `data/raw/<province_id>/*.xlsx`. One folder holds one region, at one market type.

Steps:

1. **Parse.** The raw parser sits behind a `RawFormat` enum, so the rest of the pipeline does not care about the download layout:
   - `ByRegion` is the layout above.
   - A by-commodity layout (provinces as rows) is added only if it is used.

   The parser handles thousands separators, trims names, and treats `-` and empty cells as missing. Indonesian province and commodity names are mapped to ids through tables in `pihps-core`. An unknown name is an error that lists every unknown name: fail loudly rather than drop data silently. Each row is stored with `level` = `group` or `item`. The config chooses which level is modelled; the default is `group`, because it is what the news reports and it means fewer, smoother series.
2. **Reshape and deduplicate.** Convert to long format. If the same key appears twice, keep the value from the file that sorts last and log a warning.
3. **Fill the calendar.** Reindex each series to every calendar day. Gaps are mostly structural (weekends, national holidays). Forward-fill up to `max_ffill_days` (default 14, because the Lebaran closure alone can leave about 11 days without a price; filled days are still never scored). Longer gaps stay null and split the series into segments. No training row or evaluation origin may span a null.
4. **Flag outliers.** Apply a Hampel filter on log price (rolling median ± k·MAD, window 15, k = 5) **and** a reversion check. A point is an outlier only if it departs from both neighbours and the next observation returns near the median. This catches typos such as an extra zero while keeping genuine spikes that persist. The repaired value is the rolling median; the raw value stays in `price`.
5. **Flag non-reporting days.** A weekday with no column in any raw file for that province is a holiday or *cuti bersama*, so it gets `is_holiday`. Holidays come from the data itself rather than from a hand-written list of every national holiday, so a single mistyped date cannot corrupt them. The hand-curated table in `pihps-core` holds only the dates used as features: 1 Ramadan, Idul Fitri and Idul Adha, 2016–2027, as decided by Kementerian Agama (the 2027 dates are the SKB 3 Menteri schedule, marked `planned`).

**Evaluation never scores a forecast against a filled or repaired value.** A target counts only if `is_observed && !is_outlier`.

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
| Seasonal-naive inputs | `log p[t+h−s·⌈h/s⌉] − log p[t]`, s ∈ {7, 364}, read by the seasonal-naive baseline |
| Calendar (of the target date) | month sin/cos, days to next Idul Fitri (clipped −30..60), `is_ramadan`, days to Idul Adha (clipped), `is_year_end` (15 Dec–5 Jan) |
| Province | one-hot |

Targets: `y_h = log p[t+h] − log p[t]` for h ∈ {1, 7, 14, 28}. The target is null unless the value at `t + h` is observed and not an outlier.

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
| `SeasonalNaive(s)` | reads the matching seasonal-naive feature column; s ∈ {7, 364} |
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

  It also injects structural gaps (weekends, holidays) and typo outliers (×10). Small raw XLSX files in the PIHPS layout is generated from it and checked into `tests/fixtures/` (< 1 MB) for the ingest tests, together with a manifest of every injected fault. `pihps gen-fixtures` regenerates them.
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
│   ├── raw/                 # manual PIHPS downloads (git-ignored)
│   └── processed/           # tidy parquet (git-ignored)
├── tests/fixtures/          # synthetic data, committed
├── artifacts/               # trained models + registry.json (git-ignored)
├── runs/                    # JSON experiment tracking (git-ignored)
├── reports/                 # generated evaluation reports (latest committed)
├── docs/design.md           # this document
├── Dockerfile
├── docker-compose.yml
├── .github/workflows/ci.yml
└── README.md
```

## 17. Build order

Each step ends with passing tests, a clean clippy run, and a review before the next step starts.

0. Install Rust (rustup), `git init`, workspace skeleton, `rust-toolchain.toml`, CI workflow, lints.
1. `pihps-core`, the synthetic generator and the fixtures.
2. `pihps-ingest`. A real PIHPS sample file is needed first to lock the raw parser.
3. `pihps-features`, including the leakage test.
4. `pihps-models`. This step starts with a speed check of smartcore's `XGRegressor` on fixture-sized data; forust-ml is the fallback.
5. `pihps-eval`: walk-forward, metrics, DM test, conformal intervals, PSI and the report.
6. `pihps-tracking`.
7. `pihps-cli`.
8. `pihps-api`.
9. Docker, compose, and the README with real results.

## 18. Open items and risks

- **Raw layout:** confirmed (§6). The synthetic fixture is written as XLSX in the same layout.
- **Scope of the download** (provinces, market type, date range) is the user's choice. The first sample covers only 7 working days, and the walk-forward protocol needs at least ~3 years (730 days of training plus test blocks). Recommendation: traditional markets only (`SeriesKey` = commodity × province), from 2018 to today. That way the backtest covers several Lebaran cycles, COVID, and the 2022 cooking-oil crisis, which is a good case study for the README's limitations section.
  - Downloading one region at a time multiplies quickly: 38 provinces × several date chunks.
  - If the site offers a by-commodity table with provinces as rows, one file per commodity is far cheaper.
  - If not, 6–8 contrasting provinces are enough for the pooled model.
- **Compute budget.** GBM refits every 28 days across all commodities may be slow with a from-scratch XGBoost implementation. If the step-4 benchmark shows this, `refit_every_days` goes up to 91 for GBM, and the README says so.
- **smartcore `XGRegressor` is new.** The fallback is forust-ml behind the same `Forecaster` trait.
- **polars Rust API changes between releases.** The version is pinned. The first build takes several minutes.
- **The Islamic calendar table covers 2016–2027** and must be extended every year. Calendar functions return an error, never a silent default, when a date needs an event outside the table.
- **Province list changes** (the new Papua provinces of 2022): the mapping table handles names. Series with short history are excluded by a minimum-history rule (`min_history_days`, default 365).

## 19. Left to the builder

- Exact hyperparameter defaults beyond those listed.
- Model file format (bincode vs JSON).
- MLflow metric key naming.
- Crate versions.
- Log format.
