//! Lines over time: the charts of the views, and the small ones of the tiles.

use eframe::egui::{self, Color32, PointerButton, Sense, Stroke, Ui, Vec2};
use egui_plot::{Corner, Legend, Line, LineStyle, Plot, PlotPoints};

use super::fmt::{clock, quiet};

/// How a line is drawn, beside its colour: there are more lines than colours.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dash {
    #[default]
    Solid,
    Dashed,
    Dotted,
}

pub struct Series {
    pub name: String,
    pub color: Color32,
    pub dash: Dash,
    /// Milliseconds since the epoch, and the value then.
    pub points: Vec<[f64; 2]>,
}

#[derive(Clone, Copy)]
pub struct Chart {
    pub tall: bool,
    pub legend: bool,
    /// The top of the scale, if it must be the same as in another chart.
    pub max: Option<f64>,
}

impl Default for Chart {
    fn default() -> Self {
        Chart {
            tall: false,
            legend: true,
            max: None,
        }
    }
}

/// A chart of `series` over time; `format` writes the values.
pub fn line_chart(
    ui: &mut Ui,
    id: &str,
    series: &[Series],
    format: fn(f64) -> String,
    chart: Chart,
) {
    if series.iter().all(|s| s.points.is_empty()) {
        ui.label(quiet("No data yet."));
        return;
    }
    let height = if chart.tall { 260.0 } else { 180.0 };
    let mut plot = Plot::new(("chart", id))
        .height(height)
        .allow_scroll(false)
        .allow_zoom(false)
        .allow_drag(false)
        .allow_boxed_zoom(true)
        .boxed_zoom_pointer_button(PointerButton::Primary)
        .allow_double_click_reset(true)
        .include_y(0.0)
        .x_axis_formatter(|mark, _| clock((mark.value * 1000.0) as i64))
        .y_axis_formatter(move |mark, _| format(mark.value))
        .label_formatter(move |position| {
            let (name, point) = match position {
                egui_plot::HoverPosition::NearDataPoint {
                    plot_name,
                    position,
                    ..
                } => (plot_name.to_string(), position),
                egui_plot::HoverPosition::Elsewhere { position } => (String::new(), position),
            };
            let at = clock((point.x * 1000.0) as i64);
            let value = format(point.y);
            Some(if name.is_empty() {
                at
            } else {
                format!("{name}\n{value} at {at}")
            })
        });
    if let Some(max) = chart.max {
        plot = plot.include_y(max);
    }
    if chart.legend {
        plot = plot.legend(Legend::default().position(Corner::LeftTop));
    }
    plot.show(ui, |plot| {
        for s in series {
            let points: PlotPoints = s.points.iter().map(|[ms, v]| [ms / 1000.0, *v]).collect();
            let style = match s.dash {
                Dash::Solid => LineStyle::Solid,
                Dash::Dashed => LineStyle::dashed_dense(),
                Dash::Dotted => LineStyle::dotted_dense(),
            };
            plot.line(
                Line::new(s.name.clone(), points)
                    .color(s.color)
                    .style(style)
                    .width(2.0),
            );
        }
    });
    ui.label(quiet("Drag to zoom, double-click to reset"));
}

/// A small line of `points`, (time, value), without axes.
pub fn sparkline(ui: &mut Ui, points: &[(i64, f64)], color: Color32) {
    let (response, painter) = ui.allocate_painter(Vec2::new(110.0, 28.0), Sense::hover());
    let rect = response.rect;
    if points.len() < 2 {
        return;
    }
    let (first, last) = (points[0].0 as f64, points[points.len() - 1].0 as f64);
    let top = points.iter().map(|p| p.1).fold(0.0, f64::max).max(1.0);
    let wide = (last - first).max(1.0);
    let line: Vec<egui::Pos2> = points
        .iter()
        .map(|(ms, value)| {
            let x = rect.left() + ((*ms as f64 - first) / wide) as f32 * rect.width();
            let y = rect.bottom() - (value / top) as f32 * (rect.height() - 2.0) - 1.0;
            egui::pos2(x, y)
        })
        .collect();
    painter.add(egui::Shape::line(line, Stroke::new(1.5, color)));
}
