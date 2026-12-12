//! The results as Markdown tables.

use std::fmt::Write;
use std::path::Path;

use pihps_eval::Evaluation;
use pihps_eval::evaluation::ModelEvaluation;

use super::{Report, english_name, is_significant_win, percent_change};

const CHART_TEXT: &str = "Error reduction of ridge and gradient boosting relative to naive, \
    by commodity and horizon";

/// The results section of the README.
pub fn summary(report: &Report, reports_dir: &Path, chart: &str, details: &str) -> String {
    let dir = reports_dir.display();
    let mut text = format!("![{CHART_TEXT}]({dir}/{chart})\n\n");
    text += "Mean absolute error relative to the naive forecast \"the price stays the same\"; \
        positive is better. **Bold** marks improvements that are statistically significant \
        (Diebold-Mariano test, p < 0.05).\n\n";
    text += "| Commodity | Days ahead | Naive error (IDR) | Seasonal naive | Ridge | Gradient boosting |\n";
    text += "|---|---:|---:|---:|---:|---:|\n";
    for evaluation in &report.evaluations {
        let [naive, others @ ..] = &evaluation.models[..] else {
            continue;
        };
        let skills: Vec<String> = others.iter().map(skill_cell).collect();
        row(
            &mut text,
            &[
                english_name(evaluation.commodity).to_owned(),
                evaluation.horizon.days().to_string(),
                thousands(naive.errors.mae),
                skills.join(" | "),
            ],
        );
    }
    let _ = write!(
        text,
        "\n{}\n\n{}\n\nAll metrics, including Lebaran against the rest of the year: \
         [{details}]({dir}/{details}).",
        scope(report),
        coverage_sentence(report),
    );
    text
}

/// Every metric of every model.
pub fn full_report(report: &Report, chart: &str) -> String {
    let mut text = format!(
        "# Backtest report\n\n{}\n\n![{CHART_TEXT}]({chart})\n",
        scope(report)
    );
    text += "\n- **Skill**: reduction of the mean absolute error relative to naive. Bold means \
        significantly better than naive.\n\
        - **p**: two-sided Diebold-Mariano p-value against naive, not corrected for the number \
        of comparisons.\n\
        - **With holidays**: skill when the prices that PIHPS repeats on holidays also count.\n\
        - **Lebaran**: target dates in Ramadan or the two weeks after Idul Fitri.\n\
        - **Trust**: mean factor by which forecasts were shrunk towards naive; 0 is naive.\n\
        - **Coverage**: share of outcomes inside the prediction interval.\n";
    for series in report
        .evaluations
        .chunk_by(|a, b| a.commodity == b.commodity)
    {
        let commodity = series[0].commodity;
        let _ = write!(text, "\n## {}\n\n`{commodity}`\n", english_name(commodity));
        for evaluation in series {
            let _ = write!(
                text,
                "\n### {} ahead\n\n{} forecasts\n\n",
                days(evaluation.horizon.days()),
                thousands(evaluation.forecasts as f64)
            );
            text += &metrics_table(evaluation);
        }
    }
    let _ = write!(text, "\nData: SHA-256 `{}`\n", report.data_sha256);
    text
}

fn metrics_table(evaluation: &Evaluation) -> String {
    let levels: Vec<f64> = evaluation
        .models
        .first()
        .map(|model| model.intervals.iter().map(|i| i.level).collect())
        .unwrap_or_default();
    let mut header: Vec<String> = [
        "Model",
        "MAE (IDR)",
        "MAPE",
        "sMAPE",
        "Skill",
        "p",
        "With holidays",
        "Lebaran",
        "Rest of year",
        "Trust",
    ]
    .map(str::to_owned)
    .to_vec();
    header.extend(levels.iter().map(|l| format!("Coverage {:.0}%", 100.0 * l)));
    header.extend(levels.iter().map(|l| format!("Winkler {:.0}%", 100.0 * l)));

    let mut text = String::new();
    row(&mut text, &header);
    text += &("|---".to_owned() + &"|---:".repeat(header.len() - 1) + "|\n");
    for model in &evaluation.models {
        let skill = |skill: Option<f64>| skill.map_or_else(|| "n/a".to_owned(), percent_change);
        let mut cells = vec![
            model.model.to_string(),
            thousands(model.errors.mae),
            format!("{:.2}%", model.errors.mape),
            format!("{:.2}%", model.errors.smape),
            skill_cell(model),
            model.p_value.map_or_else(|| "n/a".to_owned(), p_value),
            skill(model.skill_incl_carried),
            skill(model.skill_lebaran),
            skill(model.skill_rest_of_year),
            format!("{:.2}", model.mean_factor),
        ];
        let intervals = &model.intervals;
        cells.extend(
            intervals
                .iter()
                .map(|i| format!("{:.1}%", 100.0 * i.coverage)),
        );
        cells.extend(intervals.iter().map(|i| thousands(i.winkler)));
        row(&mut text, &cells);
    }
    text
}

fn row(text: &mut String, cells: &[String]) {
    let _ = writeln!(text, "| {} |", cells.join(" | "));
}

fn skill_cell(model: &ModelEvaluation) -> String {
    let skill = model.skill.map_or_else(|| "n/a".to_owned(), percent_change);
    if is_significant_win(model) {
        format!("**{skill}**")
    } else {
        skill
    }
}

fn p_value(p: f64) -> String {
    if p < 0.001 {
        "<0.001".to_owned()
    } else {
        format!("{p:.3}")
    }
}

/// What the numbers cover.
fn scope(report: &Report) -> String {
    let evaluations = &report.evaluations;
    let first = evaluations.iter().map(|e| e.first_origin).min();
    let last = evaluations.iter().map(|e| e.last_origin).max();
    let count: usize = evaluations.iter().map(|e| e.forecasts).sum();
    let (Some(first), Some(last)) = (first, last) else {
        return "No forecasts were evaluated.".to_owned();
    };
    format!(
        "{} forecasts made from {first} to {last}, up to 34 provinces. Models are fitted again \
         every {}, and only ever learn from prices published before the forecast.",
        thousands(count as f64),
        days(
            report
                .protocol
                .refit_every_days
                .try_into()
                .unwrap_or(u16::MAX)
        ),
    )
}

/// How the intervals of the learned models held up.
fn coverage_sentence(report: &Report) -> String {
    let sentences: Vec<String> = report
        .protocol
        .interval_levels
        .iter()
        .filter_map(|level| {
            let coverages: Vec<f64> = report
                .evaluations
                .iter()
                .flat_map(|e| &e.models)
                .filter(|m| m.model.is_learned())
                .flat_map(|m| &m.intervals)
                .filter(|i| i.level == *level)
                .map(|i| 100.0 * i.coverage)
                .collect();
            let lowest = coverages.iter().copied().reduce(f64::min)?;
            let highest = coverages.iter().copied().reduce(f64::max)?;
            Some(format!(
                "The {:.0}% prediction intervals contained {lowest:.0}% to {highest:.0}% of the \
                 actual prices, depending on commodity, horizon and model.",
                100.0 * level
            ))
        })
        .collect();
    sentences.join(" ")
}

fn days(count: u16) -> String {
    let unit = if count == 1 { "day" } else { "days" };
    format!("{count} {unit}")
}

/// `49361.4` → `49,361`
fn thousands(value: f64) -> String {
    let digits = format!("{value:.0}");
    let mut text = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::super::tests::example;
    use super::*;

    #[test]
    fn readme_highlights_only_significant_wins() {
        let text = summary(&example(), Path::new("reports/latest"), "c.svg", "r.md");
        let expected = [
            "| Curly red chili | 1 | 5,000 | -250.0% | +0.0% | +5.3% |",
            "| Curly red chili | 7 | 5,000 | -250.0% | **+6.2%** | +5.3% |",
        ];
        for row in expected {
            assert!(text.contains(row), "{row}\n{text}");
        }
        assert!(text.contains("](reports/latest/c.svg)"));
        assert!(text.contains("98,722 forecasts made from 2021-01-01 to 2026-12-04"));
        assert!(text.contains("80% prediction intervals contained 78% to 78%"));
    }

    #[test]
    fn report_lists_every_metric() {
        let text = full_report(&example(), "c.svg");
        let row = "| ridge | 4,690 | 10.00% | 9.50% | **+6.2%** | 0.003 | +3.1% | -1.0% | n/a \
            | 0.60 | 78.4% | 21,000 |";
        assert!(text.contains(row), "{text}");
        assert!(text.contains("### 1 day ahead") && text.contains("### 7 days ahead"));
    }
}
