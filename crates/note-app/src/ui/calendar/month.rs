//! The month grid: six weeks from Monday. Each day shows its number (today on a red
//! disc), a dot for your daily note, the members' health markers, your workout, and its
//! events as chips; multi-day events run across the days as bars.

use chrono::{Datelike, Local, NaiveDate};
use egui::{Align2, Color32, CornerRadius, Id as EguiId, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use egui_material_icons::icons::ICON_CHECK;
use note_core::calendar as cal;

use super::paint::{day_label, markers_text, note_dot, one_line, paint_day_number, paint_icon, paint_markers, paint_week_bars, selection_ring};
use super::{Action, CHIP, LINE, Model, Out, layout};
use crate::theme::{bold, font};

const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
/// The weekday names above the grid.
const NAMES: f32 = 26.0;
/// The line with a day's number, above its chips.
const HEAD: f32 = 28.0;
const MIN_ROW: f32 = 96.0;
const RADIUS: u8 = 8;

pub(super) fn show(ui: &mut Ui, m: &Model, out: &mut Out) {
    let days = cal::month_grid(m.anchor);
    let row_h = ((ui.available_height() - NAMES) / 6.0).floor().max(MIN_ROW);
    ScrollArea::vertical().id_salt("cal-month").auto_shrink([false, false]).show(ui, |ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), NAMES + row_h * 6.0), Sense::hover());
        let col_w = rect.width() / 7.0;
        for (c, name) in WEEKDAYS.iter().enumerate() {
            ui.painter().text(pos2(rect.left() + c as f32 * col_w + 8.0, rect.top() + NAMES / 2.0), Align2::LEFT_CENTER, *name, font(12.0), m.p.muted);
        }
        let grid = Rect::from_min_max(pos2(rect.left(), rect.top() + NAMES), rect.max);
        let cell = |k: usize| Rect::from_min_size(pos2(grid.left() + (k % 7) as f32 * col_w, grid.top() + (k / 7) as f32 * row_h), vec2(col_w, row_h));
        for (k, day) in days.iter().enumerate() {
            background(ui, m, cell(k), *day, k, out);
        }
        lines(ui, m, grid, col_w, row_h);
        for (w, week) in days.chunks(7).enumerate() {
            let row = Rect::from_min_size(pos2(grid.left(), grid.top() + w as f32 * row_h), vec2(grid.width(), row_h));
            week_row(ui, m, week, w, row, col_w, out);
        }
    });
}

/// A day's fill (other months dimmed, your workout days green, a drop target tinted) and
/// its click: select, or double-click for a new event.
fn background(ui: &Ui, m: &Model, rect: Rect, day: NaiveDate, k: usize, out: &mut Out) {
    let p = &m.p;
    let radius = corners(k);
    let resp = ui.interact(rect, EguiId::unique(("cal-day", day)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, day_label(day)));
    if m.highlights.contains_key(&day) {
        ui.painter().rect_filled(rect, radius, p.workout);
    } else if day.month() != m.anchor.month() {
        ui.painter().rect_filled(rect, radius, p.sidebar);
    }
    if m.drop_hover(ui, rect) {
        ui.painter().rect_filled(rect, radius, p.block_selection);
        ui.painter().rect_stroke(rect.shrink(1.0), radius, selection_ring(p), StrokeKind::Inside);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, radius, p.hover);
    }
    if resp.clicked() {
        out.act(Action::Select(day));
    }
    if resp.double_clicked() && m.editable {
        out.act(Action::NewEvent(day, None));
    }
    out.days.push((rect.intersect(ui.clip_rect()), day));
}

/// The rounding of the grid's corner cells (`k` counts days from the top left).
fn corners(k: usize) -> CornerRadius {
    let (r, c) = (k / 7, k % 7);
    let corner = |on: bool| if on { RADIUS } else { 0 };
    CornerRadius { nw: corner(r == 0 && c == 0), ne: corner(r == 0 && c == 6), sw: corner(r == 5 && c == 0), se: corner(r == 5 && c == 6) }
}

fn lines(ui: &Ui, m: &Model, grid: Rect, col_w: f32, row_h: f32) {
    let stroke = Stroke::new(1.0, m.p.border);
    let painter = ui.painter();
    for c in 1..7 {
        painter.vline(painter.round_to_pixel_center(grid.left() + c as f32 * col_w), grid.y_range(), stroke);
    }
    for r in 1..6 {
        painter.hline(grid.x_range(), painter.round_to_pixel_center(grid.top() + r as f32 * row_h), stroke);
    }
    painter.rect_stroke(grid, CornerRadius::same(RADIUS), stroke, StrokeKind::Inside);
}

/// One week: each day's head line, your workout on the first line of its day, then the
/// events as bars around it.
fn week_row(ui: &Ui, m: &Model, week: &[NaiveDate], w: usize, row: Rect, col_w: f32, out: &mut Out) {
    let top = row.top() + HEAD;
    let fit = ((row.bottom() - 4.0 - top) / LINE).floor().max(0.0) as usize;
    let workouts: [bool; 7] = std::array::from_fn(|c| m.highlights.contains_key(&week[c]));
    let bars = layout::week_bars(&m.events, week[0], &Local, workouts, |_| true);
    let limits = layout::day_limits(&bars, fit, 3, workouts);
    let x = |c: usize| (row.left() + c as f32 * col_w, row.left() + (c + 1) as f32 * col_w);
    for (c, day) in week.iter().enumerate() {
        let (left, right) = x(c);
        head(ui, m, Rect::from_x_y_ranges(left..=right, row.y_range()), *day);
        if let Some(label) = m.highlights.get(day)
            && fit > 0
        {
            workout_chip(ui, m, Rect::from_min_size(pos2(left + 3.0, top), vec2(col_w - 6.0, CHIP)), label, *day);
        }
    }
    paint_week_bars(ui, m, week, &bars, &limits, x, top, EguiId::unique(("cal-bar", w)), out);
    if let Some(c) = week.iter().position(|d| Some(*d) == m.selected) {
        let (left, right) = x(c);
        let cell = Rect::from_x_y_ranges(left..=right, row.y_range());
        ui.painter().rect_stroke(cell.shrink(1.0), corners(w * 7 + c), selection_ring(&m.p), StrokeKind::Inside);
    }
}

/// The day's number (with the month on the 1st), your daily-note dot and the markers.
fn head(ui: &Ui, m: &Model, cell: Rect, day: NaiveDate) {
    let p = &m.p;
    let text = if day.day() == 1 { day.format("%b %-d").to_string() } else { day.day().to_string() };
    let color = if day.month() == m.anchor.month() { p.text } else { p.faint };
    let y = cell.top() + HEAD / 2.0 + 1.0;
    let number = paint_day_number(ui, &text, pos2(cell.left() + 5.0, y), Align2::LEFT_CENTER, day == m.today, color, p, 12.5);
    let mut used = number.right();
    if m.note_days.contains(&day) {
        used = note_dot(ui, pos2(number.right() + 5.0, y), EguiId::unique(("cal-note", day)), p).right();
    }
    if let Some(counts) = m.markers.get(&day) {
        let right = cell.right() - 7.0;
        let left = paint_markers(ui, counts, right, y, used + 4.0, p);
        if left < right {
            let area = Rect::from_min_max(pos2(left, y - 8.0), pos2(right, y + 8.0));
            ui.interact(area, EguiId::unique(("cal-markers", day)), Sense::hover()).on_hover_text(markers_text(counts));
        }
    }
}

/// "✓ Walk 7 km" on a day with your workout.
fn workout_chip(ui: &Ui, m: &Model, rect: Rect, label: &str, day: NaiveDate) {
    ui.painter().rect_filled(rect, CornerRadius::same(4), m.p.workout_chip);
    paint_icon(ui, ICON_CHECK, pos2(rect.left() + 10.0, rect.center().y), 13.0, Color32::WHITE);
    let g = one_line(ui, &[(label, bold(11.5), Color32::WHITE)], rect.width() - 24.0);
    ui.painter().galley(pos2(rect.left() + 19.0, rect.center().y - g.size().y / 2.0), g, Color32::WHITE);
    ui.interact(rect, EguiId::unique(("cal-workout", day)), Sense::hover()).on_hover_text(format!("Your workout: {label}"));
}
