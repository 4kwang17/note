//! The day panel: the selected day's daily note, its events and its health entries.

use chrono::{Local, NaiveDate};
use egui::{Align, Align2, CornerRadius, Layout, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use egui_material_icons::MaterialIcon;
use egui_material_icons::icons::*;
use note_core::api::{CalendarEvent, HealthKind};
use note_core::calendar as cal;

use super::paint::{ChipLook, kind_look, one_line, paint_chip, paint_icon, paint_page_icon, when, wrapped};
use super::{Action, DayEntry, Model, Out};
use crate::theme::{Palette, bold, font};
use crate::ui::widgets;

pub(super) fn show(ui: &mut Ui, m: &Model, day: NaiveDate, out: &mut Out) {
    let p = &m.p;
    ui.spacing_mut().item_spacing.y = 6.0;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let weekday = day.format("%A").to_string();
            let line = if day == m.today { format!("{weekday} · Today") } else { weekday };
            ui.label(egui::RichText::new(line).font(font(12.5)).color(if day == m.today { p.danger } else { p.muted }));
            ui.label(egui::RichText::new(day.format("%B %-d, %Y").to_string()).font(bold(19.0)).color(p.text));
        });
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            if widgets::icon_button(ui, ICON_CLOSE, "Close  Esc", p).clicked() {
                out.act(Action::ClosePanel);
            }
        });
    });
    ui.add_space(10.0);

    let has_note = m.note_days.contains(&day);
    if has_note || m.editable {
        let (icon, text) = if has_note { (ICON_DESCRIPTION, "Open daily note") } else { (ICON_NOTE_ADD, "Create daily note") };
        if wide_button(ui, icon, text, p).clicked() {
            out.act(Action::DailyNote(day));
        }
        ui.add_space(14.0);
    }

    if section(ui, "Events", m.editable.then_some("Event"), p).is_some_and(|r| r.clicked()) {
        out.act(Action::NewEvent(day, None));
    }
    let events = cal::events_on_day(&m.events, day, &Local);
    if events.is_empty() {
        ui.label(egui::RichText::new("No events").font(font(13.0)).color(p.faint));
    }
    for e in events {
        event_card(ui, m, e, out);
    }
    ui.add_space(14.0);

    section(ui, "Health", None, p);
    if m.editable {
        // Quick log buttons for this day.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (kind, label) in [(HealthKind::Sleep, "Sleep"), (HealthKind::Meal, "Meal"), (HealthKind::Workout, "Workout")] {
                let (icon, color) = kind_look(kind, None, p);
                let mut text = egui::text::LayoutJob::default();
                text.append(icon.codepoint, 0.0, egui::TextFormat { font_id: egui::FontId::new(14.0, icon.font_family()), color, valign: Align::Center, ..Default::default() });
                text.append(&format!("  {label}"), 0.0, egui::TextFormat { font_id: font(12.5), color: p.text, valign: Align::Center, ..Default::default() });
                let button = egui::Button::new(text).corner_radius(CornerRadius::same(6)).stroke(Stroke::new(1.0, p.border)).fill(p.bg);
                if ui.add(button).on_hover_text(format!("Log {} on this day", label.to_lowercase())).clicked() {
                    out.act(Action::LogHealth(kind, day));
                }
            }
        });
        ui.add_space(4.0);
    }
    if m.day_health.is_empty() {
        ui.label(egui::RichText::new("Nothing logged").font(font(13.0)).color(p.faint));
    }
    for entry in &m.day_health {
        let editable = entry.mine && m.editable;
        if health_row(ui, entry, editable, p).clicked() {
            out.act(if editable { Action::EditHealth(entry.id) } else { Action::OpenHealth });
        }
    }
    ui.add_space(16.0);
}

/// A section title, with a small "+ label" button on the right when `add` is given.
fn section(ui: &mut Ui, title: &str, add: Option<&str>, p: &Palette) -> Option<Response> {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
    ui.painter().text(pos2(rect.left(), rect.center().y), Align2::LEFT_CENTER, title, bold(13.0), p.text);
    let label = add?;
    let g = ui.painter().layout_no_wrap(label.to_owned(), font(12.5), p.muted);
    let button = Rect::from_min_max(pos2(rect.right() - g.size().x - 30.0, rect.top()), rect.max);
    let resp = ui.interact(button, ui.id().with(("cal-section-add", title)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("+ {label}")));
    let color = if resp.hovered() { p.text } else { p.muted };
    if resp.hovered() {
        ui.painter().rect_filled(button, CornerRadius::same(5), p.hover);
    }
    paint_icon(ui, ICON_ADD, pos2(button.left() + 12.0, button.center().y), 16.0, color);
    ui.painter().galley(pos2(button.left() + 22.0, button.center().y - g.size().y / 2.0), g, color);
    Some(resp.on_hover_text(format!("New {}", label.to_lowercase())))
}

/// A full-width button with a thin border and an icon.
fn wide_button(ui: &mut Ui, icon: MaterialIcon, text: &str, p: &Palette) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, text));
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), p.hover);
    }
    ui.painter().rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0, p.border), StrokeKind::Inside);
    paint_icon(ui, icon, pos2(rect.left() + 18.0, rect.center().y), 17.0, p.muted);
    ui.painter().text(pos2(rect.left() + 34.0, rect.center().y), Align2::LEFT_CENTER, text, font(13.5), p.text);
    resp
}

/// An event: its title, when, and its linked page (which opens on click).
fn event_card(ui: &mut Ui, m: &Model, e: &CalendarEvent, out: &mut Out) {
    let p = &m.p;
    let w = ui.available_width();
    let page = m.page(e);
    let title = wrapped(ui, &e.title, font(14.0), p.event_colors(e.color).2, w - 22.0, 3);
    let time = one_line(ui, &[(when(e).as_str(), font(12.0), p.muted)], w - 22.0);
    let h = 8.0 + title.size().y + 2.0 + time.size().y + if page.is_some() { 24.0 } else { 0.0 } + 8.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &e.title));
    paint_chip(ui, rect, e, p, ChipLook { starts: true, ends: true, hovered: resp.hovered(), lifted: false });
    let x = rect.left() + 13.0;
    let mut y = rect.top() + 8.0;
    let title_h = title.size().y;
    ui.painter().galley(pos2(x, y), title, p.text);
    y += title_h + 2.0;
    let time_h = time.size().y;
    ui.painter().galley(pos2(x, y), time, p.muted);
    y += time_h;
    if let Some(page) = page {
        let g = one_line(ui, &[(page.title.as_str(), font(12.5), p.text)], w - 44.0);
        let line = Rect::from_min_size(pos2(x - 4.0, y + 4.0), vec2(g.size().x + 26.0, 20.0));
        let link = ui.interact(line, ui.id().with(("cal-panel-page", e.id)), if page.known { Sense::click() } else { Sense::hover() });
        let color = if !page.known {
            p.muted
        } else if link.hovered() {
            p.text
        } else {
            p.link
        };
        if link.hovered() && page.known {
            ui.painter().rect_filled(line, CornerRadius::same(4), p.hover);
        }
        paint_page_icon(ui, page, pos2(line.left() + 10.0, line.center().y), 14.0, color, p);
        ui.painter().galley_with_override_text_color(pos2(line.left() + 20.0, line.center().y - g.size().y / 2.0), g, color);
        let tip = if page.known { "Open the page" } else { "A page you can't open" };
        if link.on_hover_text(tip).clicked() && page.known {
            out.act(Action::OpenPage(page.id));
        }
    }
    if resp.on_hover_text("Open the event").clicked() {
        out.act(Action::OpenEvent(e.id));
    }
    ui.add_space(2.0);
}

/// A health entry: its kind, summary, who logged it and their note. Opens your own entry
/// to change it, anyone else's in Health.
fn health_row(ui: &mut Ui, entry: &DayEntry, editable: bool, p: &Palette) -> Response {
    let w = ui.available_width();
    let summary = wrapped(ui, &entry.summary, font(13.5), p.text, w - 44.0, 3);
    let meta = if entry.note.trim().is_empty() { entry.author.clone() } else { format!("{} — {}", entry.author, entry.note.trim()) };
    let meta = wrapped(ui, &meta, font(12.0), p.muted, w - 44.0, 2);
    let h = 7.0 + summary.size().y + 2.0 + meta.size().y + 7.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &entry.summary));
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), p.hover);
    }
    paint_icon(ui, entry.icon, pos2(rect.left() + 16.0, rect.top() + 7.0 + 9.0), 17.0, entry.color);
    let x = rect.left() + 34.0;
    let summary_h = summary.size().y;
    ui.painter().galley(pos2(x, rect.top() + 7.0), summary, p.text);
    ui.painter().galley(pos2(x, rect.top() + 9.0 + summary_h), meta, p.muted);
    resp.on_hover_text(if editable { "Edit" } else { "Open in Health" })
}
