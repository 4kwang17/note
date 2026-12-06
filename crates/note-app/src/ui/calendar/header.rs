//! The calendar's top bar: the month title, your workout badge, Today and ‹ ›, the Month /
//! Week switch and New event. Shortens itself to fit narrow windows.

use chrono::{Datelike, NaiveDate};
use egui::text::LayoutJob;
use egui::{Align, Align2, CornerRadius, Id as EguiId, Layout, Rect, Response, Sense, Stroke, StrokeKind, TextFormat, Ui, pos2, vec2};
use egui_material_icons::icons::*;
use note_core::api::EventColor;
use note_core::calendar::CalendarView;
use note_core::health;

use super::paint::{on_accent, paint_icon};
use super::{Action, Out, default_day, layout, right_edge};
use crate::app::State;
use crate::theme::{Palette, bold, font};
use crate::ui::widgets;

pub(super) fn show(ui: &mut Ui, st: &mut State, today: NaiveDate, view: CalendarView, anchor: NaiveDate, out: &mut Out) {
    let p = st.palette;
    let c = &st.ui.calendar;
    let editable = st.can_edit_workspace();
    let streak = health::workout_streak(&c.workout_days, today);
    let month_count = health::workout_days_in_month(&c.workout_days, anchor.year(), anchor.month());
    let loading = !c.loaded;
    let new_day = default_day(c.selected, today, view, anchor);
    let panel = c.selected.is_some();
    widgets::top_bar(ui, st, |bar, _| {
        let narrow = bar.available_width() < 600.0;
        let tiny = bar.available_width() < 420.0;
        let (months, year) = layout::title_parts(view, anchor, narrow);
        // Half a screen leaves no room for the year beside the buttons.
        let year = if bar.available_width() < 300.0 { String::new() } else { year };
        let mut job = LayoutJob::default();
        job.append(&months, 0.0, TextFormat::simple(bold(19.0), p.text));
        if !year.is_empty() {
            job.append(&year, 7.0, TextFormat::simple(font(19.0), p.muted));
        }
        bar.add_space(4.0);
        bar.add(egui::Label::new(job).selectable(false).wrap_mode(egui::TextWrapMode::Extend));
        if loading {
            bar.add_space(8.0);
            bar.add(egui::Spinner::new().size(14.0).color(p.faint));
        }
        // The bar keeps 10 points from the window's edges (`widgets::top_bar`); New event lines
        // up with the grid, or the day panel, below.
        let edge = right_edge(bar.max_rect().width() + 20.0, panel) - 10.0;
        bar.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(edge.max(0.0));
            ui.spacing_mut().item_spacing.x = 6.0;
            if editable && new_event_button(ui, &p, narrow).clicked() {
                out.act(Action::NewEvent(new_day, None));
            }
            if let Some(v) = view_toggle(ui, &p, view, tiny) {
                out.act(Action::SetView(v));
            }
            ui.add_space(4.0);
            let unit = if view == CalendarView::Month { "month" } else { "week" };
            ui.spacing_mut().item_spacing.x = 0.0;
            if widgets::icon_button(ui, ICON_CHEVRON_RIGHT, &format!("Next {unit}  →"), &p).clicked() {
                out.act(Action::Step(1));
            }
            if widgets::icon_button(ui, ICON_CHEVRON_LEFT, &format!("Previous {unit}  ←"), &p).clicked() {
                out.act(Action::Step(-1));
            }
            ui.spacing_mut().item_spacing.x = 6.0;
            let today_button = if tiny { widgets::icon_button(ui, ICON_TODAY, "Today  T", &p) } else { outline_button(ui, "Today", &p).on_hover_text("Go to today  T") };
            if today_button.clicked() {
                out.act(Action::Today);
            }
            ui.add_space(6.0);
            workout_badge(ui, &p, streak, month_count);
        });
    });
}

/// "🔥 3-day streak · 5 workouts this month", shortened to fit; nothing without either.
fn workout_badge(ui: &mut Ui, p: &Palette, streak: u32, month: usize) {
    if streak == 0 && month == 0 {
        return;
    }
    let workouts = format!("{month} {} this month", if month == 1 { "workout" } else { "workouts" });
    let full = if streak > 0 { format!("{streak}-day streak · {workouts}") } else { workouts };
    let shorter = if streak > 0 { format!("{streak}-day streak") } else { format!("{month} this month") };
    let shortest = if streak > 0 { streak.to_string() } else { month.to_string() };
    let (icon, icon_color) = if streak > 0 { (ICON_LOCAL_FIRE_DEPARTMENT, p.event_colors(EventColor::Orange).1) } else { (ICON_FITNESS_CENTER, p.workout_chip) };
    let room = ui.available_width() - 12.0;
    for text in [full.clone(), shorter, shortest] {
        let g = ui.painter().layout_no_wrap(text, font(12.5), p.text);
        let w = g.size().x + 40.0;
        if w > room {
            continue;
        }
        let (rect, resp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
        ui.painter().rect_filled(rect, CornerRadius::same(13), p.workout);
        paint_icon(ui, icon, pos2(rect.left() + 17.0, rect.center().y), 16.0, icon_color);
        ui.painter().galley(pos2(rect.left() + 28.0, rect.center().y - g.size().y / 2.0), g, p.text);
        resp.on_hover_text(full);
        return;
    }
}

/// The Month / Week switch (icons only when `compact`).
fn view_toggle(ui: &mut Ui, p: &Palette, view: CalendarView, compact: bool) -> Option<CalendarView> {
    let options = [(CalendarView::Month, "Month", "M", ICON_CALENDAR_VIEW_MONTH), (CalendarView::Week, "Week", "W", ICON_CALENDAR_VIEW_WEEK)];
    let seg = if compact { 30.0 } else { 58.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(seg * 2.0 + 4.0, 28.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(7), p.hover);
    let mut picked = None;
    for (k, (v, label, key, icon)) in options.into_iter().enumerate() {
        let r = Rect::from_min_size(pos2(rect.left() + 2.0 + k as f32 * seg, rect.top() + 2.0), vec2(seg, 24.0));
        let resp = ui.interact(r, EguiId::unique(("cal-view", k)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, v == view, label));
        let on = v == view;
        if on {
            ui.painter().rect_filled(r, CornerRadius::same(5), if p.dark { p.selected } else { p.bg });
            ui.painter().rect_stroke(r, CornerRadius::same(5), Stroke::new(1.0, p.border), StrokeKind::Inside);
        }
        let color = if on || resp.hovered() { p.text } else { p.muted };
        if compact {
            paint_icon(ui, icon, r.center(), 17.0, color);
        } else {
            ui.painter().text(r.center(), Align2::CENTER_CENTER, label, if on { bold(13.0) } else { font(13.0) }, color);
        }
        if resp.on_hover_text(format!("{label} view  {key}")).clicked() && !on {
            picked = Some(v);
        }
    }
    picked
}

/// A button with a thin border.
fn outline_button(ui: &mut Ui, text: &str, p: &Palette) -> Response {
    let g = ui.painter().layout_no_wrap(text.to_owned(), font(13.0), p.text);
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 22.0, 28.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), p.hover);
    }
    ui.painter().rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0, p.border), StrokeKind::Inside);
    ui.painter().galley(rect.center() - g.size() / 2.0, g, p.text);
    resp
}

/// The accent "New event" button (just ＋ when space is short).
fn new_event_button(ui: &mut Ui, p: &Palette, compact: bool) -> Response {
    let fg = on_accent(p);
    let g = ui.painter().layout_no_wrap("New event".to_owned(), font(13.0), fg);
    let w = if compact { 28.0 } else { g.size().x + 40.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 28.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "New event"));
    let fill = if resp.hovered() { p.accent.gamma_multiply(0.86) } else { p.accent };
    ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
    if compact {
        paint_icon(ui, ICON_ADD, rect.center(), 18.0, fg);
    } else {
        paint_icon(ui, ICON_ADD, pos2(rect.left() + 17.0, rect.center().y), 17.0, fg);
        ui.painter().galley(pos2(rect.left() + 28.0, rect.center().y - g.size().y / 2.0), g, fg);
    }
    resp.on_hover_text("New event")
}
