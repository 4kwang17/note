//! Painting shared by the grids and the panel: event chips and bars (with their clicks and
//! drags), day numbers, markers, page icons and short labels.

use std::sync::Arc;

use chrono::{DateTime, Local, NaiveDate, Utc};
use egui::text::{LayoutJob, TextWrapping};
use egui::{Align2, Color32, CornerRadius, FontId, Galley, Id as EguiId, Pos2, Rect, Response, Sense, Ui, pos2, vec2};
use egui_material_icons::MaterialIcon;
use egui_material_icons::icons::*;
use note_core::api::{CalendarEvent, HealthKind};
use note_core::calendar as cal;
use note_core::health::DayCounts;

use super::{Action, CHIP, Drag, LINE, Model, Out, PageRef, layout};
use crate::theme::{Palette, bold, font};

/// How an event chip looks.
#[derive(Clone, Copy, Default)]
pub(super) struct ChipLook {
    /// The event starts (ends) inside this chip: a rounded end, and the coloured bar on
    /// the left at its start.
    pub starts: bool,
    pub ends: bool,
    pub hovered: bool,
    /// The chip is being dragged away (it stays faintly in place).
    pub lifted: bool,
}

/// Paints an event chip's fill and its coloured bar (the text is the caller's).
pub(super) fn paint_chip(ui: &Ui, rect: Rect, e: &CalendarEvent, p: &Palette, look: ChipLook) {
    let (fill, bar, _) = p.event_colors(e.color);
    let round = |on: bool| if on { 4 } else { 0 };
    let radius = CornerRadius { nw: round(look.starts), sw: round(look.starts), ne: round(look.ends), se: round(look.ends) };
    let fade = if look.lifted { 0.35 } else { 1.0 };
    ui.painter().rect_filled(rect, radius, fill.gamma_multiply(fade));
    if look.hovered {
        ui.painter().rect_filled(rect, radius, p.hover);
    }
    if look.starts {
        let strip = Rect::from_min_size(rect.min, vec2(3.0, rect.height()));
        ui.painter().rect_filled(strip, CornerRadius { nw: 4, sw: 4, ne: 0, se: 0 }, bar.gamma_multiply(fade));
    }
}

/// One line of text in parts (font and colour each), cut with "…" at `max_width`.
pub(super) fn one_line(ui: &Ui, parts: &[(&str, FontId, Color32)], max_width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::default();
    for (k, (text, font_id, color)) in parts.iter().enumerate() {
        job.append(text, if k == 0 { 0.0 } else { 5.0 }, egui::TextFormat::simple(font_id.clone(), *color));
    }
    job.wrap = TextWrapping::truncate_at_width(max_width.max(1.0));
    ui.painter().layout_job(job)
}

/// Text wrapped at `max_width`, at most `rows` lines.
pub(super) fn wrapped(ui: &Ui, text: &str, font_id: FontId, color: Color32, max_width: f32, rows: usize) -> Arc<Galley> {
    let mut job = LayoutJob::simple(text.to_owned(), font_id, color, max_width.max(1.0));
    job.wrap.max_rows = rows;
    ui.painter().layout_job(job)
}

pub(super) fn paint_icon(ui: &Ui, icon: MaterialIcon, center: Pos2, size: f32, color: Color32) {
    ui.painter().text(center, Align2::CENTER_CENTER, icon.codepoint, FontId::new(size, icon.font_family()), color);
}

/// A linked page's icon: its emoji or symbol, a page glyph without one, a lock when you
/// can't see the page.
pub(super) fn paint_page_icon(ui: &Ui, page: &PageRef, center: Pos2, size: f32, color: Color32, p: &Palette) {
    if !page.known {
        return paint_icon(ui, ICON_LOCK, center, size, color);
    }
    match page.icon.as_deref() {
        Some(icon) if icon.starts_with("ms:") => {
            let glyph = crate::ui::icons::symbol(&icon[3..]).unwrap_or(ICON_DESCRIPTION.codepoint);
            ui.painter().text(center, Align2::CENTER_CENTER, glyph, FontId::new(size, ICON_DESCRIPTION.font_family()), color);
        }
        Some(emoji) if !emoji.is_empty() => {
            ui.painter().text(center, Align2::CENTER_CENTER, emoji, font(size - 2.0), p.text);
        }
        _ => paint_icon(ui, ICON_DESCRIPTION, center, size, color),
    }
}

/// Text colour on an accent fill.
pub(super) fn on_accent(p: &Palette) -> Color32 {
    if p.accent.intensity() > 0.6 { Color32::BLACK } else { Color32::WHITE }
}

/// The ring around the selected day.
pub(super) fn selection_ring(p: &Palette) -> egui::Stroke {
    egui::Stroke::new(1.5, p.selection.gamma_multiply(3.0))
}

/// The icon and colour of a health entry kind, as Health shows them.
pub(super) fn kind_look(kind: HealthKind, activity: Option<&str>, p: &Palette) -> (MaterialIcon, Color32) {
    match kind {
        HealthKind::Sleep => (ICON_BEDTIME, p.text_color("purple")),
        HealthKind::Meal => (ICON_RESTAURANT, p.text_color("orange")),
        HealthKind::Workout if activity.is_some_and(note_core::health::is_run) => (ICON_DIRECTIONS_RUN, p.workout_chip),
        HealthKind::Workout => (ICON_FITNESS_CENTER, p.workout_chip),
    }
}

/// "2 sleeps · 1 meal": the hover text of a day's health markers.
pub(super) fn markers_text(c: &DayCounts) -> String {
    let part = |n: usize, one: &str, many: &str| (n > 0).then(|| format!("{n} {}", if n == 1 { one } else { many }));
    [part(c.sleep, "sleep", "sleeps"), part(c.meal, "meal", "meals"), part(c.workout, "workout", "workouts")].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// A day's health markers (moon, plate, dumbbell, with counts above one), right-aligned at
/// `right` and kept right of `min_x`: counts go first, then markers, when space is short.
/// Returns their left edge.
pub(super) fn paint_markers(ui: &Ui, c: &DayCounts, right: f32, y: f32, min_x: f32, p: &Palette) -> f32 {
    let marks: Vec<(usize, HealthKind)> = [(c.workout, HealthKind::Workout), (c.meal, HealthKind::Meal), (c.sleep, HealthKind::Sleep)].into_iter().filter(|(n, _)| *n > 0).collect();
    let count = |n: usize| (n > 1).then(|| ui.painter().layout_no_wrap(n.to_string(), font(10.5), p.muted));
    let with_counts: f32 = marks.iter().map(|(n, _)| 16.0 + count(*n).map_or(0.0, |g| g.size().x + 1.0)).sum();
    let counts = right - with_counts >= min_x;
    let mut x = right;
    for (n, kind) in marks {
        let label = if counts { count(n) } else { None };
        let w = 14.0 + label.as_ref().map_or(0.0, |g| g.size().x + 1.0);
        if x - w < min_x {
            break;
        }
        if let Some(g) = label {
            x -= g.size().x;
            ui.painter().galley(pos2(x, y - g.size().y / 2.0), g, p.muted);
            x -= 1.0;
        }
        let (icon, _) = kind_look(kind, None, p);
        paint_icon(ui, icon, pos2(x - 6.5, y), 13.0, p.muted);
        x -= if counts { 16.0 } else { 14.0 };
    }
    x + 2.0
}

/// What a chip's tooltip says: title, time and linked page.
fn event_tooltip(e: &CalendarEvent, page: Option<&PageRef>) -> String {
    let mut lines = vec![e.title.clone(), when(e)];
    if let Some(page) = page {
        lines.push(if page.known { format!("Page: {}", page.label()) } else { page.title.clone() });
    }
    lines.join("\n")
}

/// When an event happens, in your time: "All day", "Oct 12 – Oct 14",
/// "9:30 AM – 10:00 AM" or "Oct 13, 10:00 PM – Oct 14, 2:00 AM".
pub(super) fn when(e: &CalendarEvent) -> String {
    if e.all_day {
        return match (e.start_date, e.end_date) {
            (Some(start), Some(end)) if start != end => format!("{} – {}", start.format("%b %-d"), end.format("%b %-d")),
            _ => "All day".into(),
        };
    }
    let (first, last) = cal::event_day_range(e, &Local);
    match (e.starts_at, e.ends_at) {
        (Some(start), Some(end)) if first != last => {
            let at = |t: DateTime<Utc>| cal::to_local(t, &Local).format("%b %-d, %-I:%M %p").to_string();
            format!("{} – {}", at(start), at(end))
        }
        _ => cal::time_label(e, &Local),
    }
}

/// The start time on a chip ("9:30am"), for timed events starting that day.
pub(super) fn chip_time(e: &CalendarEvent, day: NaiveDate) -> Option<String> {
    let start = cal::to_local(e.starts_at?, &Local);
    (!e.all_day && start.date() == day).then(|| layout::short_time(start.time()))
}

/// "Wednesday, October 14, 2026": how a day is named for screen readers and tests.
pub(super) fn day_label(day: NaiveDate) -> String {
    day.format("%A, %B %-d, %Y").to_string()
}

/// Paints a day's number placed by `align` at `pos`, on a red disc when it's today (a pill
/// for "Oct 1"); returns the space it took.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_day_number(ui: &Ui, text: &str, pos: Pos2, align: Align2, today: bool, color: Color32, p: &Palette, size: f32) -> Rect {
    let g = ui.painter().layout_no_wrap(text.to_owned(), if today { bold(size) } else { font(size) }, if today { Color32::WHITE } else { color });
    let h = size + 9.0;
    let disc = align.anchor_size(pos, vec2((g.size().x + 10.0).max(h), h));
    if today {
        ui.painter().rect_filled(disc, CornerRadius::same((h / 2.0) as u8), p.danger);
    }
    ui.painter().galley(disc.center() - g.size() / 2.0, g, color);
    disc
}

/// The small dot of a day with your daily note, with its tooltip.
pub(super) fn note_dot(ui: &Ui, center: Pos2, id: EguiId, p: &Palette) -> Rect {
    ui.painter().circle_filled(center, 2.6, p.muted);
    let rect = Rect::from_center_size(center, vec2(10.0, 10.0));
    ui.interact(rect, id, Sense::hover()).on_hover_text("Your daily note");
    rect
}

/// Interaction for an event chip: click opens it, editors drag it. `day_at` names the day
/// under a point (where the drag picked the chip up).
pub(super) fn chip_response(ui: &Ui, m: &Model, rect: Rect, id: EguiId, e: &CalendarEvent, day_at: impl Fn(Pos2) -> NaiveDate, out: &mut Out) -> Response {
    let sense = if m.editable { Sense::click_and_drag() } else { Sense::click() };
    let resp = ui.interact(rect, id, sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &e.title));
    if resp.clicked() {
        out.act(Action::OpenEvent(e.id));
    }
    if resp.drag_started()
        && let Some(origin) = ui.input(|i| i.pointer.press_origin())
    {
        out.act(Action::Drag(Drag { event: e.id, from: day_at(origin) }));
    }
    if m.drag.is_none() {
        resp.clone().on_hover_text(event_tooltip(e, m.page(e)));
    }
    resp
}

/// A small page icon at the right end of a chip that opens the linked page; returns the
/// width it took.
fn chip_page_link(ui: &Ui, m: &Model, chip: Rect, id: EguiId, e: &CalendarEvent, out: &mut Out) -> f32 {
    let Some(page) = m.page(e) else { return 0.0 };
    if chip.width() < 64.0 {
        return 0.0;
    }
    let r = Rect::from_center_size(pos2(chip.right() - 10.0, chip.center().y), vec2(16.0, chip.height()));
    let resp = ui.interact(r, id, if page.known { Sense::click() } else { Sense::hover() });
    let color = if resp.hovered() && page.known { m.p.text } else { m.p.muted };
    paint_page_icon(ui, page, r.center(), 13.0, color, &m.p);
    let tip = if page.known { format!("Open {}", page.label()) } else { page.title.clone() };
    if resp.on_hover_text(tip).clicked() && page.known {
        out.act(Action::OpenPage(page.id));
    }
    18.0
}

/// Paints a week's bars (from [`layout::week_bars`]) over seven columns: each bar as runs
/// of the days that show its line, then each day's "+N more". `x` gives a column's left
/// and right edges; `top` is the first line's top.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_week_bars(ui: &Ui, m: &Model, week: &[NaiveDate], bars: &[layout::Bar], limits: &[(usize, usize); 7], x: impl Fn(usize) -> (f32, f32), top: f32, salt: EguiId, out: &mut Out) {
    let p = &m.p;
    let day_at = |pos: Pos2| (0..7).find(|&c| pos.x < x(c).1).map_or(week[6], |c| week[c]);
    for bar in bars {
        let e = &m.events[bar.event];
        let mut c = bar.first;
        while c <= bar.last {
            if bar.slot >= limits[c].0 {
                c += 1;
                continue;
            }
            let start = c;
            while c < bar.last && bar.slot < limits[c + 1].0 {
                c += 1;
            }
            let starts = start == bar.first && !bar.open_start;
            let ends = c == bar.last && !bar.open_end;
            let y = top + bar.slot as f32 * LINE;
            let rect = Rect::from_min_max(pos2(x(start).0 + if starts { 3.0 } else { 1.0 }, y), pos2(x(c).1 - if ends { 3.0 } else { 1.0 }, y + CHIP));
            let id = salt.with((e.id, start));
            let resp = chip_response(ui, m, rect, id, e, day_at, out);
            let lifted = m.dragging(e);
            paint_chip(ui, rect, e, p, ChipLook { starts, ends, hovered: resp.hovered() && m.drag.is_none(), lifted });
            let link = chip_page_link(ui, m, rect, id.with("page"), e, out);
            let fade = if lifted { 0.4 } else { 1.0 };
            // Narrow chips keep the title rather than the time.
            let time = if rect.width() >= 110.0 { chip_time(e, week[start]) } else { None };
            let mut parts = Vec::new();
            if let Some(t) = &time {
                parts.push((t.as_str(), font(11.0), p.muted.gamma_multiply(fade)));
            }
            parts.push((e.title.as_str(), font(12.0), p.event_colors(e.color).2.gamma_multiply(fade)));
            let text_x = rect.left() + if starts { 8.0 } else { 6.0 };
            let room = rect.right() - link - 4.0 - text_x;
            // The linked page's title follows when it fits whole.
            let page = m.page(e).filter(|pg| pg.known).map(|pg| format!("· {}", pg.title));
            let with_page = page.as_deref().map(|text| {
                let mut all = parts.clone();
                all.push((text, font(11.5), p.muted.gamma_multiply(fade)));
                one_line(ui, &all, f32::INFINITY)
            });
            let g = match with_page {
                Some(g) if g.size().x <= room => g,
                _ => one_line(ui, &parts, room),
            };
            ui.painter().galley(pos2(text_x, rect.center().y - g.size().y / 2.0), g, p.text);
            c += 1;
        }
    }
    for (c, day) in week.iter().enumerate() {
        let (limit, hidden) = limits[c];
        if hidden == 0 {
            continue;
        }
        let (left, right) = x(c);
        let y = top + limit as f32 * LINE;
        let rect = Rect::from_min_max(pos2(left + 3.0, y), pos2(right - 3.0, y + CHIP));
        let resp = ui.interact(rect, salt.with(("more", *day)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{hidden} more")));
        if resp.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(4), p.hover);
        }
        ui.painter().text(pos2(rect.left() + 6.0, rect.center().y), Align2::LEFT_CENTER, format!("+{hidden} more"), font(11.5), if resp.hovered() { p.text } else { p.muted });
        if resp.on_hover_text("Show the day").clicked() {
            out.act(Action::Select(*day));
        }
    }
}
