//! The skill chart of the README: one panel per commodity, as a static SVG.

use std::fmt::Write;

use pihps_eval::Evaluation;
use pihps_models::ModelKind;

use super::{english_name, is_significant_win, percent_change};

const PANEL_WIDTH: f64 = 210.0;
const PANEL_GAP: f64 = 16.0;
const PLOT_HEIGHT: f64 = 200.0;
const LEFT: f64 = 52.0;
const TOP: f64 = 92.0;
const BOTTOM: f64 = 52.0;
const RIGHT: f64 = 16.0;
const BAR_WIDTH: f64 = 16.0;
const BAR_GAP: f64 = 2.0;
const CORNER: f64 = 4.0;
/// Share of skill between two gridlines.
const GRID_STEP: f64 = 0.05;

/// Both colours stay distinguishable for colour-blind readers.
const SERIES: [(ModelKind, &str, &str); 2] = [
    (ModelKind::Ridge, "Ridge", "#257de0"),
    (ModelKind::Gbm, "Gradient boosting", "#f47230"),
];
const SURFACE: &str = "#ffffff";
const TEXT: &str = "#191919";
const MUTED: &str = "#666666";
const GRID: &str = "#e6e6e6";

/// Bars above the zero line are better than naive. Labels mark significant wins.
pub fn skill_chart(evaluations: &[Evaluation]) -> String {
    let panels: Vec<&[Evaluation]> = evaluations
        .chunk_by(|a, b| a.commodity == b.commodity)
        .collect();
    let width = LEFT + RIGHT + panels.len() as f64 * (PANEL_WIDTH + PANEL_GAP) - PANEL_GAP;
    let height = TOP + PLOT_HEIGHT + BOTTOM;
    let scale = Scale::covering(evaluations);

    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width} {height}\" \
         width=\"{width}\" height=\"{height}\" font-family=\"system-ui, sans-serif\" \
         font-size=\"12\">\n<rect width=\"100%\" height=\"100%\" fill=\"{SURFACE}\"/>\n"
    );
    text(
        &mut svg,
        (LEFT, 24.0),
        "start",
        TEXT,
        "How much better than \"the price stays the same\"?",
    );
    text(
        &mut svg,
        (LEFT, 42.0),
        "start",
        MUTED,
        "Reduction of the mean absolute error. Labels mark statistically significant improvements.",
    );
    draw_legend(&mut svg);
    draw_grid(&mut svg, &scale, width);
    for (i, panel) in panels.iter().enumerate() {
        draw_panel(
            &mut svg,
            &scale,
            LEFT + i as f64 * (PANEL_WIDTH + PANEL_GAP),
            panel,
        );
    }
    svg + "</svg>\n"
}

/// Maps skill to a vertical position.
struct Scale {
    lowest: f64,
    highest: f64,
}

impl Scale {
    /// Whole gridline steps around every bar, with zero always included.
    fn covering(evaluations: &[Evaluation]) -> Self {
        let skills = evaluations
            .iter()
            .flat_map(|e| SERIES.map(|(kind, ..)| skill(e, kind)));
        let (lowest, highest) = skills.fold((0.0_f64, 0.0_f64), |(low, high), skill| {
            (low.min(skill), high.max(skill))
        });
        Self {
            lowest: (lowest / GRID_STEP).floor() * GRID_STEP,
            // At least one step, and room for a label above the highest bar.
            highest: ((highest / GRID_STEP).floor() + 1.0) * GRID_STEP,
        }
    }

    fn y(&self, skill: f64) -> f64 {
        TOP + PLOT_HEIGHT * (self.highest - skill) / (self.highest - self.lowest)
    }

    fn gridlines(&self) -> impl Iterator<Item = f64> {
        let steps = ((self.highest - self.lowest) / GRID_STEP).round() as u32;
        (0..=steps).map(|step| self.lowest + f64::from(step) * GRID_STEP)
    }
}

fn skill(evaluation: &Evaluation, kind: ModelKind) -> f64 {
    let model = evaluation.models.iter().find(|m| m.model == kind);
    model.and_then(|m| m.skill).unwrap_or(0.0)
}

fn draw_legend(svg: &mut String) {
    let mut x = LEFT;
    for (_, name, colour) in SERIES {
        let _ = writeln!(
            svg,
            "<rect x=\"{x}\" y=\"54\" width=\"10\" height=\"10\" rx=\"2\" fill=\"{colour}\"/>"
        );
        text(svg, (x + 15.0, 63.0), "start", TEXT, name);
        x += 30.0 + 7.0 * name.len() as f64;
    }
}

fn draw_grid(svg: &mut String, scale: &Scale, width: f64) {
    for skill in scale.gridlines() {
        let y = scale.y(skill);
        let is_zero = skill.abs() < GRID_STEP / 2.0;
        let colour = if is_zero { MUTED } else { GRID };
        let _ = writeln!(
            svg,
            "<line x1=\"{LEFT}\" x2=\"{:.1}\" y1=\"{y:.1}\" y2=\"{y:.1}\" stroke=\"{colour}\"/>",
            width - RIGHT
        );
        let label = if is_zero {
            "naive".to_owned()
        } else {
            format!("{:+.0}%", 100.0 * skill)
        };
        text(svg, (LEFT - 8.0, y + 4.0), "end", MUTED, &label);
    }
}

fn draw_panel(svg: &mut String, scale: &Scale, left: f64, evaluations: &[Evaluation]) {
    let middle = left + PANEL_WIDTH / 2.0;
    let name = english_name(evaluations[0].commodity);
    text(svg, (middle, TOP - 8.0), "middle", TEXT, name);

    let slot = PANEL_WIDTH / evaluations.len() as f64;
    let axis = TOP + PLOT_HEIGHT + 18.0;
    for (i, evaluation) in evaluations.iter().enumerate() {
        let centre = left + slot * (i as f64 + 0.5);
        let bars = SERIES.len() as f64 * (BAR_WIDTH + BAR_GAP) - BAR_GAP;
        for (j, (kind, _, colour)) in SERIES.into_iter().enumerate() {
            let x = centre - bars / 2.0 + j as f64 * (BAR_WIDTH + BAR_GAP);
            draw_bar(svg, scale, x, skill(evaluation, kind), colour);
        }
        draw_label(svg, scale, centre, evaluation);
        let days = evaluation.horizon.days().to_string();
        text(svg, (centre, axis), "middle", TEXT, &days);
    }
    text(svg, (middle, axis + 18.0), "middle", MUTED, "days ahead");
}

/// The best significant win of a horizon, above its bars.
fn draw_label(svg: &mut String, scale: &Scale, centre: f64, evaluation: &Evaluation) {
    let wins = evaluation.models.iter().filter(|m| is_significant_win(m));
    let best = wins.filter_map(|m| m.skill).reduce(f64::max);
    if let Some(best) = best {
        let highest = SERIES.map(|(kind, ..)| skill(evaluation, kind));
        let top = scale.y(highest.into_iter().fold(0.0, f64::max));
        text(
            svg,
            (centre, top - 5.0),
            "middle",
            TEXT,
            &percent_change(best),
        );
    }
}

/// A bar from the zero line, rounded at its far end only.
fn draw_bar(svg: &mut String, scale: &Scale, x: f64, skill: f64, colour: &str) {
    let (zero, end) = (scale.y(0.0), scale.y(skill));
    let length = (end - zero).abs();
    if length < 0.5 {
        return;
    }
    let corner = CORNER.min(length);
    // Towards the zero line, seen from the end of the bar.
    let inward = if end < zero { corner } else { -corner };
    let right = x + BAR_WIDTH;
    let _ = writeln!(
        svg,
        "<path fill=\"{colour}\" d=\"M{x:.1} {zero:.1}V{:.1}Q{x:.1} {end:.1} {:.1} {end:.1}\
         H{:.1}Q{right:.1} {end:.1} {right:.1} {:.1}V{zero:.1}Z\"/>",
        end + inward,
        x + corner,
        right - corner,
        end + inward,
    );
}

/// `anchor` is an SVG text anchor: start, middle or end.
fn text(svg: &mut String, (x, y): (f64, f64), anchor: &str, colour: &str, content: &str) {
    let content = content.replace('&', "&amp;").replace('<', "&lt;");
    let _ = writeln!(
        svg,
        "<text x=\"{x:.1}\" y=\"{y:.1}\" text-anchor=\"{anchor}\" fill=\"{colour}\">{content}</text>"
    );
}

#[cfg(test)]
mod tests {
    use super::super::tests::example;
    use super::*;

    #[test]
    fn scale_covers_all_bars_and_zero() {
        let scale = Scale::covering(&example().evaluations);
        assert!(scale.lowest <= -0.0001 && scale.highest > 0.062);
        assert_eq!(scale.y(scale.highest), TOP);
        assert_eq!(scale.y(scale.lowest), TOP + PLOT_HEIGHT);
        assert!(scale.gridlines().any(|g| g.abs() < 1e-9));
    }

    #[test]
    fn only_significant_wins_are_labelled() {
        let svg = skill_chart(&example().evaluations);
        assert!(svg.contains(">+6.2%<"));
        assert!(!svg.contains(">+5.3%<"));
        // Ridge at one day is too small to draw; the other three bars are there.
        assert_eq!(svg.matches("<path").count(), 3);
    }
}
