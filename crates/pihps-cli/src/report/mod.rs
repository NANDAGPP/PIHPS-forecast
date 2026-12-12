//! The results of a backtest, as data and as documents made from that data.
//!
//! `metrics.json` is the source. The Markdown report, the chart and the README section are
//! all generated from it, so no published number is ever typed by hand.

mod chart;
mod markdown;

use std::fs;
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result};
use pihps_core::CommodityId;
use pihps_core::config::EvaluationConfig;
use pihps_core::files::replace_atomically;
use pihps_eval::Evaluation;
use pihps_eval::evaluation::ModelEvaluation;
use serde::{Deserialize, Serialize};

const METRICS_FILE: &str = "metrics.json";
const REPORT_FILE: &str = "report.md";
const CHART_FILE: &str = "skill.svg";

const README_START: &str = "<!-- results:start -->";
const README_END: &str = "<!-- results:end -->";

/// Differences with a larger p-value than this are not highlighted.
const SIGNIFICANCE_LEVEL: f64 = 0.05;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// Identifies the processed data that was evaluated.
    pub data_sha256: String,
    pub protocol: EvaluationConfig,
    pub evaluations: Vec<Evaluation>,
}

impl Report {
    pub fn load(dir: &Path) -> Result<Self> {
        let path = dir.join(METRICS_FILE);
        let json = fs::read_to_string(&path)
            .with_context(|| format!("reading {}; run `pihps backtest` first", path.display()))?;
        serde_json::from_str(&json).with_context(|| format!("reading {}", path.display()))
    }

    /// Writes the data, the Markdown report and the chart.
    pub fn save(&self, dir: &Path) -> Result<()> {
        let json = serde_json::to_string_pretty(self)? + "\n";
        for (name, content) in [
            (METRICS_FILE, json),
            (REPORT_FILE, markdown::full_report(self, CHART_FILE)),
            (CHART_FILE, chart::skill_chart(&self.evaluations)),
        ] {
            write_text(&dir.join(name), &content)?;
        }
        Ok(())
    }

    /// Replaces the text between the two result markers of `readme`.
    pub fn update_readme(&self, readme: &Path, reports_dir: &Path) -> Result<()> {
        let text =
            fs::read_to_string(readme).with_context(|| format!("reading {}", readme.display()))?;
        let section = markdown::summary(self, reports_dir, CHART_FILE, REPORT_FILE);
        let updated = replace_section(&text, &section).with_context(|| {
            format!(
                "{} lacks the lines {README_START} and {README_END}",
                readme.display()
            )
        })?;
        write_text(readme, &updated)
    }
}

fn write_text(path: &Path, content: &str) -> Result<()> {
    replace_atomically(path, |file| file.write_all(content.as_bytes()))
        .with_context(|| format!("writing {}", path.display()))
}

/// `None` if a marker is missing or they are in the wrong order.
fn replace_section(text: &str, section: &str) -> Option<String> {
    let (before, rest) = text.split_once(README_START)?;
    let (_, after) = rest.split_once(README_END)?;
    Some(format!(
        "{before}{README_START}\n{section}\n{README_END}{after}"
    ))
}

/// Better than naive, and not by luck.
fn is_significant_win(model: &ModelEvaluation) -> bool {
    model.skill.is_some_and(|skill| skill > 0.0)
        && model.p_value.is_some_and(|p| p < SIGNIFICANCE_LEVEL)
}

fn english_name(commodity: CommodityId) -> &'static str {
    match commodity.as_str() {
        "beras_kualitas_medium_i" => "Rice (medium I)",
        "cabai_merah_keriting" => "Curly red chili",
        "bawang_merah_ukuran_sedang" => "Shallot",
        "minyak_goreng_kemasan_bermerk_1" => "Cooking oil (branded 1)",
        _ => commodity.info().pihps_name,
    }
}

/// `0.0534` → `+5.3%`
fn percent_change(share: f64) -> String {
    let percent = 100.0 * share;
    // Without this, a tiny loss would print as "-0.0%".
    let percent = if percent.abs() < 0.05 { 0.0 } else { percent };
    format!("{percent:+.1}%")
}

#[cfg(test)]
mod tests {
    use super::*;
    use pihps_eval::intervals::IntervalQuality;
    use pihps_eval::metrics::Errors;
    use pihps_models::ModelKind;

    /// Chili at two horizons; ridge wins significantly at the second.
    pub(super) fn example() -> Report {
        let evaluation = |horizon: u16, ridge_skill: f64, p_value: f64| {
            let model = |model, skill: f64, p_value| ModelEvaluation {
                model,
                errors: Errors {
                    mae: 5000.0 * (1.0 - skill),
                    mape: 10.0,
                    smape: 9.5,
                },
                skill: Some(skill),
                p_value: Some(p_value),
                skill_incl_carried: Some(skill / 2.0),
                skill_lebaran: Some(-0.01),
                skill_rest_of_year: None,
                mean_factor: 0.6,
                intervals: vec![IntervalQuality {
                    level: 0.8,
                    coverage: 0.784,
                    winkler: 21_000.0,
                }],
                latest_offsets: Vec::new(),
            };
            Evaluation {
                commodity: "cabai_merah_keriting".parse().unwrap(),
                horizon: horizon.try_into().unwrap(),
                forecasts: 49_361,
                first_origin: "2021-01-01".parse().unwrap(),
                last_origin: "2026-12-04".parse().unwrap(),
                models: vec![
                    model(ModelKind::Naive, 0.0, 1.0),
                    model(ModelKind::SeasonalNaive, -2.5, 0.0),
                    model(ModelKind::Ridge, ridge_skill, p_value),
                    model(ModelKind::Gbm, 0.0534, 0.2),
                ],
            }
        };
        Report {
            data_sha256: "abc".to_owned(),
            protocol: EvaluationConfig {
                initial_train_days: 730,
                refit_every_days: 91,
                calibration_days: 365,
                interval_levels: vec![0.8],
            },
            evaluations: vec![evaluation(1, -0.0001, 0.01), evaluation(7, 0.062, 0.003)],
        }
    }

    #[test]
    fn saved_report_loads_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        example().save(dir.path()).unwrap();
        assert_eq!(Report::load(dir.path()).unwrap(), example());
    }

    #[test]
    fn only_the_section_between_the_markers_is_replaced() {
        let text = format!("# Title\n{README_START}\nold\n{README_END}\nrest\n");
        let expected = format!("# Title\n{README_START}\nnew\n{README_END}\nrest\n");
        assert_eq!(replace_section(&text, "new").unwrap(), expected);
        assert_eq!(replace_section(&expected, "new").unwrap(), expected);
        assert_eq!(replace_section("no markers", "new"), None);
    }

    #[test]
    fn percentages_show_their_sign_but_no_negative_zero() {
        assert_eq!(percent_change(0.0534), "+5.3%");
        assert_eq!(percent_change(-0.1), "-10.0%");
        assert_eq!(percent_change(-0.0001), "+0.0%");
    }

    #[test]
    fn a_significant_loss_is_not_a_win() {
        let evaluations = example().evaluations;
        let ridge = |i: usize| &evaluations[i].models[2];
        assert!(!is_significant_win(ridge(0)));
        assert!(is_significant_win(ridge(1)));
        assert!(!is_significant_win(&evaluations[1].models[3]), "p = 0.2");
    }
}
