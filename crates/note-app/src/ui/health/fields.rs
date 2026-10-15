//! Form pieces shared by the health dialogs and the view: bordered text fields, date and
//! time inputs, choice chips, a segmented toggle and compact buttons.

use chrono::{Datelike, Days, NaiveDate, NaiveTime};
use egui::{Align, Align2, Color32, CornerRadius, Frame, Layout, Margin, Rect, Response, RichText, Sense, Stroke, StrokeKind, TextEdit, Ui, WidgetInfo, WidgetType, pos2, vec2};
use egui_material_icons::MaterialIcon;
use egui_material_icons::icons::{ICON_CHEVRON_LEFT, ICON_CHEVRON_RIGHT, ICON_CLOSE};
use note_core::calendar::{date_key, parse_date_key};

use crate::theme::{Palette, bold, font};
use crate::ui::widgets;

/// Height of fields, chips and buttons, so rows of them line up.
pub const CONTROL_H: f32 = 30.0;

/// A Material Symbol painted centred on `center`.
pub fn paint_icon(painter: &egui::Painter, center: egui::Pos2, icon: MaterialIcon, size: f32, color: Color32) {
    painter.text(center, Align2::CENTER_CENTER, icon.codepoint, egui::FontId::new(size, icon.font_family()), color);
}

/// The small muted caption above a field.
pub fn caption(ui: &mut Ui, text: &str, p: &Palette) -> Response {
    ui.label(RichText::new(text).size(12.5).color(p.muted))
}

/// A caption and, under it, a single-line field `width` wide that the caption labels.
pub fn field(ui: &mut Ui, label: &str, text: &mut String, hint: &str, width: f32, p: &Palette) -> Response {
    let caption = caption(ui, label, p);
    text_field(ui, ui.id().with(("field", label)), text, hint, width, p).labelled_by(caption.id)
}

/// A caption and a field of several lines under it.
pub fn area(ui: &mut Ui, label: &str, text: &mut String, hint: &str, rows: usize, p: &Palette) -> Response {
    let caption = caption(ui, label, p);
    text_area(ui, ui.id().with(("field", label)), text, hint, rows, p).labelled_by(caption.id)
}

/// The frame of the health dialogs: the popup look with room to breathe.
pub fn dialog_frame(ui: &Ui) -> Frame {
    Frame::popup(ui.style()).inner_margin(Margin::same(22)).corner_radius(CornerRadius::same(12))
}

/// Makes a dialog `want` wide, or narrower to fit the window.
pub fn dialog_width(ui: &mut Ui, want: f32) {
    let room = ui.ctx().content_rect().width() - 72.0;
    ui.set_width(want.min(room).max(260.0));
}

/// A dialog's title with a close button; returns whether the button was clicked.
pub fn dialog_title(ui: &mut Ui, title: &str, p: &Palette) -> bool {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).font(bold(17.0)).color(p.text));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| widgets::icon_button(ui, ICON_CLOSE, "Close", p).clicked()).inner
    })
    .inner
}

/// A dialog's scrolling body: as tall as the window allows after `chrome` (title, footer,
/// margins), with its scroll bar beside the fields rather than over them.
pub fn dialog_body<R>(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, chrome: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let max_height = (ui.ctx().content_rect().height() - chrome).max(160.0);
    ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
    egui::ScrollArea::vertical()
        .id_salt(id)
        .max_height(max_height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// Two fields side by side, each given half the width.
pub fn pair(ui: &mut Ui, left: impl FnOnce(&mut Ui), right: impl FnOnce(&mut Ui)) {
    ui.columns(2, |cols| {
        left(&mut cols[0]);
        right(&mut cols[1]);
    });
}

/// The frame of a field: a thin border that turns into the accent ring while focused (the
/// theme's own field has no border, which vanishes on a white dialog).
fn field_frame(ui: &Ui, focused: bool, p: &Palette) -> Frame {
    let stroke = if focused { ui.visuals().selection.stroke } else { Stroke::new(1.0, p.border) };
    Frame::new().fill(ui.visuals().text_edit_bg_color()).stroke(stroke).corner_radius(CornerRadius::same(6)).inner_margin(Margin::symmetric(8, 6))
}

/// A single-line text field `width` wide (border included).
pub fn text_field(ui: &mut Ui, id: egui::Id, text: &mut String, hint: &str, width: f32, p: &Palette) -> Response {
    let focused = ui.memory(|m| m.has_focus(id));
    let edit = TextEdit::singleline(text)
        .id(id)
        .hint_text(RichText::new(hint).color(p.faint))
        .font(font(14.0))
        .desired_width(width)
        .frame(field_frame(ui, focused, p));
    ui.add(edit)
}

/// A text field over several lines (notes).
pub fn text_area(ui: &mut Ui, id: egui::Id, text: &mut String, hint: &str, rows: usize, p: &Palette) -> Response {
    let focused = ui.memory(|m| m.has_focus(id));
    let edit = TextEdit::multiline(text)
        .id(id)
        .hint_text(RichText::new(hint).color(p.faint))
        .font(font(14.0))
        .desired_rows(rows)
        .desired_width(ui.available_width())
        .frame(field_frame(ui, focused, p));
    ui.add(edit)
}

/// A value that looks like a field but can't be typed in (e.g. totals worked out from foods).
pub fn read_only(ui: &mut Ui, text: &str, width: f32, p: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, CONTROL_H), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(6), p.hover);
    ui.painter().text(pos2(rect.left() + 9.0, rect.center().y), Align2::LEFT_CENTER, text, font(14.0), p.muted);
}

/// "Today", "Yesterday", "Tomorrow" or e.g. "Mon, Oct 12" (with the year when it isn't this one).
pub fn relative_day(day: NaiveDate, today: NaiveDate) -> String {
    match (day - today).num_days() {
        0 => "Today".into(),
        -1 => "Yesterday".into(),
        1 => "Tomorrow".into(),
        _ if day.year() == today.year() => day.format("%a, %b %-d").to_string(),
        _ => day.format("%a, %b %-d, %Y").to_string(),
    }
}

/// A captioned `YYYY-MM-DD` field with ‹ › to step a day and the day it names beside it.
/// Returns the date while the text is a valid one.
pub fn date_field(ui: &mut Ui, label: &str, text: &mut String, today: NaiveDate, p: &Palette) -> Option<NaiveDate> {
    let caption = caption(ui, label, p);
    let id = ui.id().with(("field", label));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let parsed = parse_date_key(text.trim());
        if step_button(ui, ICON_CHEVRON_LEFT, "Previous day", p).clicked()
            && let Some(d) = parsed.and_then(|d| d.checked_sub_days(Days::new(1)))
        {
            *text = date_key(d);
        }
        text_field(ui, id, text, "YYYY-MM-DD", 118.0, p).labelled_by(caption.id);
        if step_button(ui, ICON_CHEVRON_RIGHT, "Next day", p).clicked()
            && let Some(d) = parsed.and_then(|d| d.checked_add_days(Days::new(1)))
        {
            *text = date_key(d);
        }
        ui.add_space(6.0);
        let hint = parse_date_key(text.trim()).map_or_else(|| "Use YYYY-MM-DD".to_owned(), |d| relative_day(d, today));
        ui.label(RichText::new(hint).size(12.5).color(p.muted));
    });
    parse_date_key(text.trim())
}

/// `H:MM` or `HH:MM` on a 24-hour clock.
pub fn parse_time(text: &str) -> Option<NaiveTime> {
    let (h, m) = text.trim().split_once(':')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(h) || h.len() > 2 || !digits(m) || m.len() != 2 {
        return None;
    }
    NaiveTime::from_hms_opt(h.parse().ok()?, m.parse().ok()?, 0)
}

/// A number as typed: `None` when empty, `Some(Err)` when it isn't one. Accepts a decimal comma.
pub fn parse_number(text: &str) -> Option<Result<f64, ()>> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    Some(t.replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite()).ok_or(()))
}

/// A number for an integer field (rounded), with the message to show when it isn't one.
pub fn parse_count(text: &str, what: &str) -> Result<Option<i64>, String> {
    match parse_number(text) {
        None => Ok(None),
        Some(Ok(v)) => Ok(Some(v.round() as i64)),
        Some(Err(())) => Err(format!("{what} must be a number")),
    }
}

/// A number without trailing zeros: 110, 12.5, 0.25.
pub fn plain_number(v: f64) -> String {
    let rounded = (v * 100.0).round() / 100.0;
    if rounded.fract() == 0.0 { format!("{}", rounded as i64) } else { format!("{rounded}") }
}

/// `1234567` → "1,234,567".
pub fn thousands(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    if n < 0 {
        out.push('-');
    }
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A small square icon button for stepping (‹ ›).
fn step_button(ui: &mut Ui, icon: MaterialIcon, tip: &str, p: &Palette) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(24.0, CONTROL_H), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, tip));
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), p.hover);
    }
    paint_icon(ui.painter(), rect.center(), icon, 18.0, if resp.hovered() { p.text } else { p.muted });
    resp.on_hover_text(tip)
}

/// A row of chips of which one (or none) is chosen; returns the index clicked.
pub fn chips(ui: &mut Ui, labels: &[&str], chosen: Option<usize>, p: &Palette) -> Option<usize> {
    let mut clicked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for (i, label) in labels.iter().enumerate() {
            if chip(ui, label, chosen == Some(i), p).clicked() {
                clicked = Some(i);
            }
        }
    });
    clicked
}

/// One rounded chip; chosen ones get an accent tint and ring.
pub fn chip(ui: &mut Ui, label: &str, chosen: bool, p: &Palette) -> Response {
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font(13.5), p.text);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 22.0, CONTROL_H - 2.0), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, chosen, label));
    let (fill, stroke) = if chosen {
        (p.accent.gamma_multiply(0.12), Stroke::new(1.0, p.accent.gamma_multiply(0.8)))
    } else if resp.hovered() {
        (p.hover, Stroke::new(1.0, p.border))
    } else {
        (Color32::TRANSPARENT, Stroke::new(1.0, p.border))
    };
    ui.painter().rect(rect, CornerRadius::same(7), fill, stroke, StrokeKind::Inside);
    ui.painter().galley(pos2(rect.center().x - galley.size().x / 2.0, rect.center().y - galley.size().y / 2.0), galley, p.text);
    resp
}

/// A 1–5 rating as stars, each named for screen readers; hovering previews a rating and
/// clicking the chosen star again clears it.
pub fn stars(ui: &mut Ui, value: &mut Option<u8>, names: &[&str; 5], p: &Palette) {
    let size = vec2(28.0, CONTROL_H);
    let (row, _) = ui.allocate_exact_size(vec2(size.x * 5.0, size.y), Sense::hover());
    let responses: Vec<Response> = (0..5u8)
        .map(|i| {
            let rect = Rect::from_min_size(pos2(row.left() + size.x * f32::from(i), row.top()), size);
            let resp = ui.interact(rect, ui.id().with(("star", i)), Sense::click());
            resp.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, *value == Some(i + 1), names[usize::from(i)]));
            resp
        })
        .collect();
    let hovered = responses.iter().position(|r| r.hovered()).map(|i| i as u8 + 1);
    for (i, resp) in (1..=5u8).zip(&responses) {
        let color = match (hovered, *value) {
            (Some(h), _) if i <= h => p.text_color("yellow").gamma_multiply(0.75),
            (None, Some(v)) if i <= v => p.text_color("yellow"),
            _ => p.faint.gamma_multiply(0.6),
        };
        ui.painter().text(resp.rect.center(), Align2::CENTER_CENTER, "★", font(22.0), color);
        if resp.clicked() {
            *value = if *value == Some(i) { None } else { Some(i) };
        }
    }
}

/// Options side by side in one pill, the chosen one raised. Returns the option clicked.
pub fn segmented<T: Copy + PartialEq>(ui: &mut Ui, value: T, options: &[(T, &str)], p: &Palette) -> Option<T> {
    let galleys: Vec<_> = options.iter().map(|(_, label)| ui.painter().layout_no_wrap((*label).to_owned(), font(13.0), p.text)).collect();
    let widths: Vec<f32> = galleys.iter().map(|g| g.size().x + 20.0).collect();
    let (outer, _) = ui.allocate_exact_size(vec2(widths.iter().sum::<f32>() + 4.0, CONTROL_H - 2.0), Sense::hover());
    ui.painter().rect_filled(outer, CornerRadius::same(7), p.hover);
    let mut x = outer.left() + 2.0;
    let mut picked = None;
    for (((option, label), galley), w) in options.iter().zip(galleys).zip(widths) {
        let rect = Rect::from_min_size(pos2(x, outer.top() + 2.0), vec2(w, outer.height() - 4.0));
        x += w;
        let resp = ui.interact(rect, ui.id().with(("segment", *label)), Sense::click());
        let chosen = *option == value;
        resp.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, chosen, *label));
        if chosen {
            ui.painter().rect(rect, CornerRadius::same(5), p.bg, Stroke::new(1.0, p.border), StrokeKind::Inside);
        }
        let color = if chosen || resp.hovered() { p.text } else { p.muted };
        ui.painter().galley_with_override_text_color(pos2(rect.center().x - galley.size().x / 2.0, rect.center().y - galley.size().y / 2.0), galley, color);
        if resp.clicked() && !chosen {
            picked = Some(*option);
        }
    }
    picked
}

/// How a [`button`] looks.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// Filled with the accent: the main action.
    Accent,
    /// Bordered and quiet.
    Outline,
    /// No border until hovered.
    Ghost,
}

/// A compact button with an optional leading icon, labelled for accessibility by its text.
pub fn button(ui: &mut Ui, icon: Option<MaterialIcon>, text: &str, look: Look, enabled: bool, p: &Palette) -> Response {
    let fg = match look {
        Look::Accent if p.accent.intensity() > 0.6 => Color32::BLACK,
        Look::Accent => Color32::WHITE,
        _ => p.text,
    };
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font(13.5), fg);
    let icon_w = if icon.is_some() { 20.0 } else { 0.0 };
    let pad = if icon.is_some() { 10.0 } else { 12.0 };
    let size = vec2(galley.size().x + icon_w + pad * 2.0, CONTROL_H);
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, text));
    let hovered = enabled && resp.hovered();
    let (fill, stroke) = match look {
        Look::Accent => (if hovered { p.accent.gamma_multiply(0.88) } else { p.accent }, Stroke::NONE),
        Look::Outline => (if hovered { p.hover } else { Color32::TRANSPARENT }, Stroke::new(1.0, p.border)),
        Look::Ghost => (if hovered { p.hover } else { Color32::TRANSPARENT }, Stroke::NONE),
    };
    let fill = if enabled { fill } else { fill.gamma_multiply(0.5) };
    let fg = if enabled { fg } else { fg.gamma_multiply(0.5) };
    ui.painter().rect(rect, CornerRadius::same(6), fill, stroke, StrokeKind::Inside);
    let mut x = rect.left() + pad;
    if let Some(icon) = icon {
        paint_icon(ui.painter(), pos2(x + 8.0, rect.center().y), icon, 17.0, if look == Look::Accent { fg } else { p.muted });
        x += icon_w;
    }
    ui.painter().galley_with_override_text_color(pos2(x, rect.center().y - galley.size().y / 2.0), galley, fg);
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_numbers() {
        assert_eq!(parse_time("7:05"), NaiveTime::from_hms_opt(7, 5, 0));
        assert_eq!(parse_time("23:30"), NaiveTime::from_hms_opt(23, 30, 0));
        assert_eq!(parse_time("24:00"), None);
        assert_eq!(parse_time("7:5"), None);
        assert_eq!(parse_time("0730"), None);
        assert_eq!(parse_number(" 12,5 "), Some(Ok(12.5)));
        assert_eq!(parse_number(""), None);
        assert_eq!(parse_number("abc"), Some(Err(())));
        assert_eq!(parse_count("449.6", "Calories"), Ok(Some(450)));
        assert_eq!(parse_count("x", "Calories"), Err("Calories must be a number".into()));
        assert_eq!(plain_number(110.0), "110");
        assert_eq!(plain_number(12.5), "12.5");
        assert_eq!(thousands(1_234_567), "1,234,567");
        assert_eq!(thousands(-950), "-950");
    }

    #[test]
    fn relative_days() {
        let today = NaiveDate::from_ymd_opt(2026, 10, 14).unwrap();
        assert_eq!(relative_day(today, today), "Today");
        assert_eq!(relative_day(NaiveDate::from_ymd_opt(2026, 10, 13).unwrap(), today), "Yesterday");
        assert_eq!(relative_day(NaiveDate::from_ymd_opt(2026, 10, 12).unwrap(), today), "Mon, Oct 12");
        assert_eq!(relative_day(NaiveDate::from_ymd_opt(2025, 12, 31).unwrap(), today), "Wed, Dec 31, 2025");
    }
}
