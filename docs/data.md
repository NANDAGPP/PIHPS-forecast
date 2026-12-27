# Data

## Source

Daily food prices from [PIHPS Nasional](https://www.bi.go.id/hargapangan), published by Bank Indonesia. All price data belongs to Bank Indonesia; this project is not affiliated with it.

This project does not query the PIHPS site. It uses the raw responses stored in a public repository:

| | |
|---|---|
| Repository | [BiooDev-bot/DetektifPangan](https://github.com/BiooDev-bot/DetektifPangan), folder `data/raw/pihps/pt1` |
| Commit | `77efc2010613f97159418d7f2f1998c59097ded1` |
| Contents | 21 items × 108 months = 2,268 files, 2018-01-01 to 2026-12-11, traditional markets |
| Licence | None stated. The data is therefore not redistributed here. |

`scripts/fetch_data.sh` downloads exactly this commit into `data/raw/pihps` and verifies a SHA-256 over all files.

## How the snapshot was checked

| Compared with | Result |
|---|---|
| An Excel file downloaded by hand from the PIHPS site (national average, 3–11 December 2026) | All 147 prices identical |
| [Sidqixx/harga-pangan-forecast](https://github.com/Sidqixx/harga-pangan-forecast), collected independently from PIHPS | 686,605 of 686,635 shared prices identical |
| PIHPS's rounding | Every price is a multiple of 50 IDR, so none is interpolated |

The hand-made download covers the national average only, so the province prices are confirmed by the second repository rather than by the official site.

## Sources considered and rejected

- **[Indonesia PIHPS Food Commodity Prices](https://www.kaggle.com/datasets/muhyusuf1112/indonesia-commodity-price-based-piphs-source) (Kaggle).** Gaps were filled before publication, without saying how. During the Lebaran closure of 2022 more than 90% of its prices are interpolated values such as `44963.10124566654`. Scoring a model on them would mean scoring it on invented prices.
- **[pohonmaple/pihps-harga-pangan-harian](https://huggingface.co/datasets/pohonmaple/pihps-harga-pangan-harian) (Hugging Face).** Covers four days.

## Daily updates

Checked on 25 December 2026:

| Question | Finding |
|---|---|
| Is the source still updated? | Yes. The snapshot repository collects PIHPS on weekdays; its newest commit is from 24 December 2026. |
| May the data be collected automatically? | Not confirmed. That repository states no licence. No terms of use for PIHPS data were found, and `bi.go.id/hargapangan` has no `robots.txt`. The absence of a prohibition is not permission. |

There is therefore no scheduled workflow. With permission from Bank Indonesia, or a source with a clear licence, a daily run needs three steps: download, `pihps ingest`, `pihps predict`. The download also needs its own checks, because the checksum in `scripts/fetch_data.sh` only fits the pinned commit.

## Known problems in PIHPS itself

1. **Prices are repeated on holidays.** Until 2022 a holiday has no price. Since 2023 most provinces show the previous price again: on 81 dates from 2023 to 2026, at least 20 of 34 provinces had every item unchanged. These look like reports but are not. See `docs/design.md` §6 for how they are detected.
2. **Typos.** For example garlic in Papua Barat at 235,000 on 26 June 2020, against a usual 47,000.
3. **Series that stop.** Nine series ended before November 2026; four of them are large red chili.
4. **34 provinces, not 38.** The provinces created from Papua in 2022 are not reported separately, so the catalog leaves them out.

## What ingest makes of it

Labels for all 21 items, one per series and calendar day between the first and last report. `cargo test -p pihps-ingest --release -- --ignored` checks these numbers against the snapshot.

| Status | Days | Meaning |
|---|---|---|
| `observed` | 1,515,776 | A genuine report |
| `carried_forward` | 43,764 | A holiday on which PIHPS repeated the previous price |
| `outlier` | 5 | A typo, more than 4× away from the recent median |
| `missing` | 713,645 | No price published, weekends included |
