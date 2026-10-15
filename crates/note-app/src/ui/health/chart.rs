//! A small daily bar chart painted directly: a light grid with value ticks, one bar per
//! day, the day and value on hover, and days without entries as faint stubs.

use chrono::NaiveDate;
use egui::{Align2, CornerRadius, Frame, Margin, Order, Rect, Sense, Shape, Stroke, Ui, WidgetInfo, WidgetType, pos2, vec2};

use crate::theme::{Palette, bold, font};

/// Room under the plot for the day labels.
const DAY_LABELS: f32 = 20.0;

/// What a chart shows and how its numbers read.
pub struct Chart<'a> {
    pub title: &'a str,
    /// One value per day, oldest first; `None` when nothing was logged.
    pub days: &'a [(NaiveDate, Option<f64>)],
    /// A value as the hover label and the average show it ("7h 30m", "1,850 kcal").
    pub value: fn(f64) -> String,
    /// A tick on the value axis ("8h", "2,000").
    pub tick: fn(f64) -> String,
    pub today: NaiveDate,
}

impl Chart<'_> {
    fn average(&self) -> Option<f64> {
        let logged: Vec<f64> = self.days.iter().filter_map(|(_, v)| *v).collect();
        (!logged.is_empty()).then(|| logged.iter().sum::<f64>() / logged.len() as f64)
    }
}

/// Cards narrower than this put the average under the title (all cards of a row alike, so
/// their plots line up).
const ONE_LINE_HEADER: f32 = 250.0;

/// The chart in a bordered card: title and average on top, the plot `plot_height` tall.
pub fn show(ui: &mut Ui, chart: &Chart<'_>, plot_height: f32, p: &Palette) {
    Frame::new().stroke(Stroke::new(1.0, p.border)).corner_radius(CornerRadius::same(10)).inner_margin(Margin { left: 14, right: 14, top: 12, bottom: 8 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        header(ui, chart, p);
        ui.add_space(8.0);
        plot(ui, chart, plot_height, p);
    });
}

fn header(ui: &mut Ui, chart: &Chart<'_>, p: &Palette) {
    let width = ui.available_width();
    let avg = chart.average().map_or_else(String::new, |a| format!("avg {}", (chart.value)(a)));
    let avg = ui.painter().layout_no_wrap(avg, font(12.0), p.muted);
    let one_line = width >= ONE_LINE_HEADER;
    let title_room = if one_line { width - avg.size().x - 12.0 } else { width };
    let title = super::elided(ui, chart.title.to_owned(), bold(13.5), p.text, title_room);
    let height = if one_line { title.size().y } else { title.size().y + avg.size().y + 2.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let avg_pos = if one_line { pos2(rect.right() - avg.size().x, rect.top() + (title.size().y - avg.size().y) / 2.0) } else { pos2(rect.left(), rect.top() + title.size().y + 2.0) };
    ui.painter().galley(rect.min, title, p.text);
    ui.painter().galley(avg_pos, avg, p.muted);
}

/// A step of 1, 2 or 5 × 10ⁿ that splits `0..max` into at most four parts, and how many parts.
fn ticks(max: f64) -> (f64, usize) {
    if max <= 0.0 || !max.is_finite() {
        return (1.0, 1);
    }
    let raw = max / 4.0;
    let magnitude = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0].iter().map(|m| m * magnitude).find(|s| *s >= raw).unwrap_or(10.0 * magnitude);
    (step, (max / step).ceil().max(1.0) as usize)
}

/// Which days get a label under the plot: every day for a week, else every 7th day back
/// from the last (every 14th when that's too tight).
fn labelled(index: usize, len: usize, slot: f32) -> bool {
    if len <= 7 {
        return true;
    }
    let every = if slot * 7.0 >= 44.0 { 7 } else { 14 };
    (len - 1 - index).is_multiple_of(every)
}

fn day_label(day: NaiveDate, len: usize) -> String {
    if len <= 7 { day.format("%a").to_string() } else { day.format("%b %-d").to_string() }
}

fn plot(ui: &mut Ui, chart: &Chart<'_>, height: f32, p: &Palette) {
    let days = chart.days;
    if days.is_empty() {
        return;
    }
    let n = days.len();
    let max = days.iter().filter_map(|(_, v)| *v).fold(0.0, f64::max);
    let (step, parts) = ticks(max);
    let top = step * parts as f64;
    let tick_font = font(10.5);
    let gutter = (0..=parts).map(|i| ui.painter().layout_no_wrap((chart.tick)(step * i as f64), tick_font.clone(), p.muted).size().x).fold(0.0, f32::max) + 8.0;

    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height + DAY_LABELS), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, chart.title));
    let area = Rect::from_min_max(pos2(rect.left() + gutter, rect.top() + 4.0), pos2(rect.right(), rect.bottom() - DAY_LABELS));
    let painter = ui.painter();
    let y_of = |v: f64| area.bottom() - (v / top) as f32 * area.height();

    // Grid and value ticks.
    for i in 0..=parts {
        let v = step * i as f64;
        let y = y_of(v);
        let stroke = Stroke::new(1.0, if i == 0 { p.border } else { p.border.gamma_multiply(0.6) });
        painter.hline(area.x_range(), y, stroke);
        if max > 0.0 {
            painter.text(pos2(area.left() - 8.0, y), Align2::RIGHT_CENTER, (chart.tick)(v), tick_font.clone(), p.muted);
        }
    }

    let slot = area.width() / n as f32;
    let bar_w = (slot * 0.6).clamp(2.0, 34.0);
    let hovered = resp.hover_pos().filter(|pos| area.x_range().contains(pos.x)).map(|pos| (((pos.x - area.left()) / slot) as usize).min(n - 1));
    let radius = (bar_w / 2.0).min(4.0) as u8;
    let mut hovered_top = area.bottom();
    for (i, (day, value)) in days.iter().enumerate() {
        let cx = area.left() + slot * (i as f32 + 0.5);
        if hovered == Some(i) {
            painter.rect_filled(Rect::from_center_size(pos2(cx, area.center().y), vec2(slot.min(bar_w + 14.0), area.height() + 6.0)), CornerRadius::same(4), p.hover);
        }
        match value {
            Some(v) => {
                let h = (area.bottom() - y_of(*v)).max(2.0);
                let bar = Rect::from_min_max(pos2(cx - bar_w / 2.0, area.bottom() - h), pos2(cx + bar_w / 2.0, area.bottom()));
                let color = if hovered == Some(i) { p.accent } else { p.accent.gamma_multiply(0.6) };
                painter.rect_filled(bar, CornerRadius { nw: radius, ne: radius, sw: 0, se: 0 }, color);
                if hovered == Some(i) {
                    hovered_top = bar.top();
                }
            }
            None => {
                let stub = Rect::from_min_max(pos2(cx - bar_w / 2.0, area.bottom() - 3.0), pos2(cx + bar_w / 2.0, area.bottom()));
                painter.rect_filled(stub, CornerRadius::same(1), p.faint.gamma_multiply(0.35));
                if hovered == Some(i) {
                    hovered_top = stub.top();
                }
            }
        }
        if labelled(i, n, slot) {
            let today = *day == chart.today;
            let label_font = if today { bold(10.5) } else { tick_font.clone() };
            painter.text(pos2(cx, area.bottom() + 5.0), Align2::CENTER_TOP, day_label(*day, n), label_font, if today { p.text } else { p.muted });
        }
    }

    // The average, as a dashed line over the bars.
    if let Some(avg) = chart.average().filter(|a| *a > 0.0) {
        let y = y_of(avg);
        painter.extend(Shape::dashed_line(&[pos2(area.left(), y), pos2(area.right(), y)], Stroke::new(1.0, p.muted.gamma_multiply(0.7)), 4.0, 3.0));
    }

    if days.iter().all(|(_, v)| v.is_none()) {
        painter.text(area.center(), Align2::CENTER_CENTER, "Nothing logged yet", font(12.5), p.faint);
    }

    // The hovered day, in a small inverted label above its bar.
    if let Some(i) = hovered {
        let (day, value) = days[i];
        let text = format!("{} · {}", day.format("%a, %b %-d"), value.map_or_else(|| "Nothing logged".to_owned(), chart.value));
        let tip = ui.ctx().layer_painter(egui::LayerId::new(Order::Tooltip, ui.id().with("chart-tip")));
        let galley = tip.layout_no_wrap(text, font(12.0), p.bg);
        let size = galley.size() + vec2(16.0, 8.0);
        let cx = area.left() + slot * (i as f32 + 0.5);
        let x = (cx - size.x / 2.0).clamp(rect.left() - 8.0, (rect.right() + 8.0 - size.x).max(rect.left() - 8.0));
        let y = (hovered_top - 8.0 - size.y).max(rect.top() - size.y - 6.0);
        let pill = Rect::from_min_size(pos2(x, y), size);
        tip.rect_filled(pill, CornerRadius::same(6), p.text);
        tip.galley(pill.min + vec2(8.0, 4.0), galley, p.bg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_are_round_steps() {
        assert_eq!(ticks(7.5), (2.0, 4));
        assert_eq!(ticks(9.25), (5.0, 2));
        assert_eq!(ticks(2300.0), (1000.0, 3));
        assert_eq!(ticks(45.0), (20.0, 3));
        assert_eq!(ticks(0.0), (1.0, 1));
    }

    #[test]
    fn long_ranges_label_every_week_back_from_today() {
        let shown: Vec<usize> = (0..30).filter(|i| labelled(*i, 30, 8.0)).collect();
        assert_eq!(shown, [1, 8, 15, 22, 29]);
        assert!((0..7).all(|i| labelled(i, 7, 8.0)));
    }
}
