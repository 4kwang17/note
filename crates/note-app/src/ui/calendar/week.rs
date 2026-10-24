//! The week grid: a head per day, a row of all-day bars, and a 24-hour grid where timed
//! events sit by their hours, side by side when they overlap. It opens at 08:00 (or the
//! week's earliest start) and marks the current time on today.

use chrono::{Local, NaiveDate, NaiveTime, TimeDelta, Utc};
use egui::{Align2, CornerRadius, Id as EguiId, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};
use egui_material_icons::icons::*;
use note_core::api::CalendarEvent;
use note_core::calendar as cal;

use super::paint::{
    ChipLook, chip_response, chip_time, day_label, markers_text, note_dot, one_line, paint_chip, paint_day_number, paint_icon, paint_markers, paint_page_icon, paint_week_bars, selection_ring, wrapped,
};
use super::{Action, LINE, Model, Out, layout};
use crate::theme::{bold, font};

/// The day heads' height, the hour labels' width, and an hour's height.
const HEAD: f32 = 50.0;
const GUTTER: f32 = 56.0;
const HOUR: f32 = 48.0;
/// All-day lines shown before "+N more".
const ALL_DAY_LINES: usize = 3;
const RADIUS: u8 = 8;

pub(super) fn show(ui: &mut Ui, m: &Model, out: &mut Out) {
    let p = &m.p;
    let days = cal::week_days(m.anchor);
    let monday = days[0];
    let rect = ui.available_rect_before_wrap();
    let col_w = ((rect.width() - GUTTER) / 7.0).max(24.0);
    let x = |c: usize| (rect.left() + GUTTER + c as f32 * col_w, rect.left() + GUTTER + (c + 1) as f32 * col_w);

    let bars = layout::week_bars(&m.events, monday, &Local, [false; 7], |e| e.all_day);
    let used = bars.iter().map(|b| b.slot + 1).max().unwrap_or(0);
    let lines = if used > ALL_DAY_LINES { ALL_DAY_LINES + 1 } else { used.max(1) };
    let limits = layout::day_limits(&bars, lines, ALL_DAY_LINES, [false; 7]);
    let all_day_top = rect.top() + HEAD;
    let body_top = all_day_top + lines as f32 * LINE + 8.0;

    for (c, day) in days.iter().enumerate() {
        let (left, right) = x(c);
        let column = Rect::from_x_y_ranges(left..=right, rect.y_range());
        let top = Rect::from_x_y_ranges(left..=right, rect.top()..=body_top);
        head(ui, m, column, top, c == 6, *day, out);
        out.days.push((column.intersect(ui.clip_rect()), *day));
    }
    let stroke = Stroke::new(1.0, p.border);
    let painter = ui.painter();
    for c in 0..7 {
        painter.vline(painter.round_to_pixel_center(x(c).0), rect.top()..=body_top, stroke);
    }
    painter.hline(rect.x_range(), painter.round_to_pixel_center(body_top), stroke);
    painter.text(pos2(rect.left() + GUTTER - 8.0, all_day_top + 4.0 + LINE / 2.0 - 1.0), Align2::RIGHT_CENTER, "all-day", font(11.0), p.muted);
    paint_week_bars(ui, m, &days, &bars, &limits, x, all_day_top + 4.0, EguiId::unique("cal-week-bar"), out);

    // The hours scroll; they open at the week's first hour, 08:00 at the latest.
    let first_hour = days
        .iter()
        .flat_map(|&d| m.events.iter().filter(move |e| chip_time(e, d).is_some()).filter_map(move |e| cal::timed_slot(e, d, &Local)))
        .map(|(top, _)| (top / 60.0).floor() as u32)
        .min()
        .map_or(8, |h| h.min(8));
    let mut area = ScrollArea::vertical().id_salt(("cal-week", monday)).auto_shrink([false, false]);
    if m.week_scroll != Some((monday, first_hour)) {
        area = area.vertical_scroll_offset((first_hour as f32 * HOUR - 8.0).max(0.0));
        out.week_scroll = Some((monday, first_hour));
    }
    let body = Rect::from_min_max(pos2(rect.left(), body_top + 1.0), pos2(rect.right(), rect.bottom() - 1.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(body));
    area.show(&mut child, |ui| time_grid(ui, m, &days, col_w, out));
    ui.painter().rect_stroke(rect, CornerRadius::same(RADIUS), stroke, StrokeKind::Inside);
}

/// A day's head and all-day cell: weekday, number (today on a red disc), your
/// daily-note dot and workout tick, the markers; click to select, double-click for a new
/// event.
fn head(ui: &Ui, m: &Model, column: Rect, top: Rect, last: bool, day: NaiveDate, out: &mut Out) {
    let p = &m.p;
    let radius = CornerRadius { ne: if last { RADIUS } else { 0 }, ..CornerRadius::ZERO };
    let resp = ui.interact(top, EguiId::unique(("cal-week-day", day)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, day_label(day)));
    if m.highlights.contains_key(&day) {
        ui.painter().rect_filled(top, radius, p.workout);
    }
    if m.drop_hover(ui, column) {
        ui.painter().rect_filled(top, radius, p.block_selection);
    } else if resp.hovered() {
        ui.painter().rect_filled(top, radius, p.hover);
    }
    let today = day == m.today;
    let x = top.left() + 9.0;
    let name_y = top.top() + 15.0;
    let name = ui.painter().text(pos2(x, name_y), Align2::LEFT_CENTER, day.format("%a").to_string(), font(11.5), if today { p.danger } else { p.muted });
    let number = paint_day_number(ui, &day.format("%-d").to_string(), pos2(x - 5.0, top.top() + 35.0), Align2::LEFT_CENTER, today, p.text, p, 15.0);
    let mut after = number.right();
    if m.note_days.contains(&day) {
        after = note_dot(ui, pos2(number.right() + 5.0, number.center().y), EguiId::unique(("cal-week-note", day)), p).right();
    }
    if let Some(label) = m.highlights.get(&day) {
        let tick = Rect::from_center_size(pos2(after + 9.0, number.center().y), vec2(16.0, 16.0));
        paint_icon(ui, ICON_CHECK, tick.center(), 15.0, p.workout_chip);
        ui.interact(tick, EguiId::unique(("cal-week-workout", day)), Sense::hover()).on_hover_text(format!("Your workout: {label}"));
    }
    if let Some(counts) = m.markers.get(&day) {
        let right = top.right() - 7.0;
        let left = paint_markers(ui, counts, right, name_y, name.right() + 6.0, p);
        if left < right {
            let area = Rect::from_min_max(pos2(left, name_y - 8.0), pos2(right, name_y + 8.0));
            ui.interact(area, EguiId::unique(("cal-week-markers", day)), Sense::hover()).on_hover_text(markers_text(counts));
        }
    }
    if m.selected == Some(day) {
        ui.painter().rect_stroke(top.shrink(1.0), radius, selection_ring(p), StrokeKind::Inside);
    }
    if resp.clicked() {
        out.act(Action::Select(day));
    }
    if resp.double_clicked() && m.editable {
        out.act(Action::NewEvent(day, None));
    }
}

/// The 24 hours: lines and labels, a column per day with its timed events, and the
/// current time on today.
fn time_grid(ui: &mut Ui, m: &Model, days: &[NaiveDate], col_w: f32, out: &mut Out) {
    let p = &m.p;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0 * HOUR), Sense::hover());
    let x0 = rect.left() + GUTTER;
    let col = |c: usize| Rect::from_min_size(pos2(x0 + c as f32 * col_w, rect.top()), vec2(col_w, rect.height()));
    for (c, day) in days.iter().enumerate() {
        let column = col(c);
        let resp = ui.interact(column, EguiId::unique(("cal-week-col", *day)), Sense::click());
        if m.drop_hover(ui, column) {
            ui.painter().rect_filled(column, 0.0, p.block_selection);
        }
        if resp.clicked() {
            out.act(Action::Select(*day));
        }
        if resp.double_clicked()
            && m.editable
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let half_hours = ((pos.y - rect.top()) / (HOUR / 2.0)).floor().clamp(0.0, 47.0) as u32;
            out.act(Action::NewEvent(*day, NaiveTime::from_hms_opt(half_hours / 2, half_hours % 2 * 30, 0)));
        }
    }
    let now = days.iter().position(|d| *d == m.today).map(|c| {
        let start = cal::local_midnight(m.today, &Local);
        let end = cal::local_midnight(m.today + TimeDelta::days(1), &Local);
        let part = (Utc::now() - start).num_seconds() as f32 / (end - start).num_seconds().max(1) as f32;
        (c, rect.top() + part.clamp(0.0, 1.0) * 24.0 * HOUR)
    });
    let stroke = Stroke::new(1.0, p.border);
    let painter = ui.painter();
    for h in 1..24 {
        let y = painter.round_to_pixel_center(rect.top() + h as f32 * HOUR);
        painter.hline((x0 - 6.0)..=rect.right(), y, stroke);
        if now.is_none_or(|(_, now_y)| (now_y - y).abs() > 11.0) {
            painter.text(pos2(x0 - 10.0, y), Align2::RIGHT_CENTER, layout::hour_label(h), font(11.0), p.muted);
        }
    }
    for c in 0..7 {
        painter.vline(painter.round_to_pixel_center(x0 + c as f32 * col_w), rect.y_range(), stroke);
    }
    for (c, day) in days.iter().enumerate() {
        blocks(ui, m, *day, col(c), out);
    }
    if let Some((c, y)) = now {
        let column = col(c);
        ui.painter().hline(column.x_range(), y, Stroke::new(2.0, p.danger));
        ui.painter().circle_filled(pos2(column.left(), y), 4.5, p.danger);
        let label = layout::short_time(Local::now().time());
        ui.painter().text(pos2(x0 - 8.0, y), Align2::RIGHT_CENTER, label, bold(10.5), p.danger);
    }
}

/// A day's timed events as blocks by their hours, overlapping ones side by side.
fn blocks(ui: &Ui, m: &Model, day: NaiveDate, column: Rect, out: &mut Out) {
    let p = &m.p;
    let timed: Vec<(&CalendarEvent, (f32, f32))> = m.events.iter().filter_map(|e| cal::timed_slot(e, day, &Local).map(|slot| (e, slot))).collect();
    let slots: Vec<(f32, f32)> = timed.iter().map(|(_, slot)| *slot).collect();
    for ((e, (top, height)), (lane, lanes)) in timed.iter().zip(cal::layout_lanes(&slots)) {
        // A strip on the right stays free for clicking the day.
        let lane_w = (column.width() - 9.0) / lanes.max(1) as f32;
        let x = column.left() + 2.0 + lane as f32 * lane_w;
        let y = column.top() + top / 60.0 * HOUR + 1.0;
        let rect = Rect::from_min_size(pos2(x, y), vec2(lane_w - 2.0, (height / 60.0 * HOUR - 2.0).max(16.0)));
        let id = EguiId::unique(("cal-block", e.id, day));
        let resp = chip_response(ui, m, rect, id, e, |_| day, out);
        paint_chip(ui, rect, e, p, ChipLook { starts: true, ends: true, hovered: resp.hovered() && m.drag.is_none(), lifted: m.dragging(e) });
        block_text(ui, m, rect, e, id, out);
    }
}

/// A block's title, time and linked page, as much as its height allows.
fn block_text(ui: &Ui, m: &Model, rect: Rect, e: &CalendarEvent, id: EguiId, out: &mut Out) {
    let p = &m.p;
    let fade = if m.dragging(e) { 0.4 } else { 1.0 };
    let text = p.event_colors(e.color).2.gamma_multiply(fade);
    let muted = p.muted.gamma_multiply(fade);
    let x = rect.left() + 7.0;
    let w = rect.right() - 4.0 - x;
    let time = block_time(e, rect.width());
    if rect.height() < 32.0 {
        let g = one_line(ui, &[(e.title.as_str(), bold(11.5), text), (time.as_str(), font(11.0), muted)], w);
        ui.painter().galley(pos2(x, rect.top() + (rect.height().min(22.0) - g.size().y) / 2.0), g, text);
        return;
    }
    let rows = (((rect.height() - 20.0) / 15.0).floor() as usize).clamp(1, 3);
    let title = wrapped(ui, &e.title, bold(12.0), text, w, rows);
    let mut y = rect.top() + 4.0;
    let title_h = title.size().y;
    ui.painter().galley(pos2(x, y), title, text);
    y += title_h + 1.0;
    if y + 14.0 <= rect.bottom() {
        let g = one_line(ui, &[(time.as_str(), font(11.0), muted)], w);
        ui.painter().galley(pos2(x, y), g, muted);
        y += 15.0;
    }
    if let Some(page) = m.page(e)
        && y + 16.0 <= rect.bottom() - 2.0
    {
        let line = Rect::from_min_size(pos2(x - 2.0, y), vec2(w + 2.0, 16.0));
        let resp = ui.interact(line, id.with("page"), if page.known { Sense::click() } else { Sense::hover() });
        let color = if resp.hovered() && page.known { p.text } else { muted };
        paint_page_icon(ui, page, pos2(x + 5.0, line.center().y), 12.0, color, p);
        let g = one_line(ui, &[(page.title.as_str(), font(11.5), color)], w - 14.0);
        ui.painter().galley(pos2(x + 13.0, line.center().y - g.size().y / 2.0), g, color);
        let tip = if page.known { format!("Open {}", page.label()) } else { "A page you can't open".to_owned() };
        if resp.on_hover_text(tip).clicked() && page.known {
            out.act(Action::OpenPage(page.id));
        }
    }
}

/// "9:30am – 10:30am", or just the start in a narrow block.
fn block_time(e: &CalendarEvent, width: f32) -> String {
    let (Some(start), Some(end)) = (e.starts_at, e.ends_at) else { return String::new() };
    let clock = |t| layout::short_time(cal::to_local(t, &Local).time());
    if width < 110.0 { clock(start) } else { format!("{} – {}", clock(start), clock(end)) }
}
