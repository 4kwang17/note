//! Building blocks of the settings sections: titles, setting rows, a segmented control, a
//! switch, buttons, text fields and profile pictures.

use std::sync::Arc;

use egui::load::TexturePoll;
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Frame, Galley, Layout, Margin, Painter, Rect, Response, RichText, Sense, Stroke, StrokeKind, TextFormat, Ui,
    UiBuilder, Vec2, WidgetText, pos2, vec2,
};
use egui_material_icons::MaterialIcon;
use note_core::api::User;

use crate::app::State;
use crate::net::ApiErr;
use crate::theme::{Palette, bold, font};
use crate::ui::images::{ImageCache, ImageState};
use crate::ui::widgets;

/// Narrowest description beside a control; narrower, and the control goes underneath.
const MIN_TEXT: f32 = 220.0;
const ROW_H: f32 = 36.0;
const GAP: f32 = 24.0;

/// The section's title and what it's for.
pub fn title(ui: &mut Ui, p: &Palette, title: &str, about: &str) {
    ui.label(RichText::new(title).font(bold(24.0)).color(p.text));
    ui.add_space(2.0);
    ui.label(RichText::new(about).font(font(13.5)).color(p.muted));
    ui.add_space(10.0);
}

/// A heading over a hairline, starting a group of settings.
pub fn group(ui: &mut Ui, p: &Palette, heading: &str) {
    ui.add_space(22.0);
    ui.label(RichText::new(heading).font(bold(15.0)).color(p.text));
    hairline(ui, p);
    ui.add_space(6.0);
}

pub fn hairline(ui: &mut Ui, p: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, p.border));
}

/// Muted help text under a control.
pub fn hint(ui: &mut Ui, p: &Palette, text: impl Into<String>) {
    ui.label(RichText::new(text).font(font(12.5)).color(p.muted));
}

/// A message about what went wrong, in red.
pub fn error_line(ui: &mut Ui, p: &Palette, error: Option<&str>) {
    if let Some(e) = error {
        ui.label(RichText::new(e).font(font(13.0)).color(p.danger));
    }
}

/// Wrapped text `width` wide; parts without their own font and colour get `font` and `color`.
fn galley(ui: &Ui, text: WidgetText, width: f32, font: FontId, color: Color32) -> Arc<Galley> {
    let mut style = (**ui.style()).clone();
    style.visuals.override_text_color = Some(color);
    text.into_galley_impl(ui.ctx(), &style, TextWrapping::wrap_at_width(width), font.into(), ui.text_valign())
}

/// Text cut to one line `width` wide, ending in "…" when it doesn't fit.
pub fn one_line(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(text.to_owned(), TextFormat::simple(font, color));
    job.wrap = TextWrapping::truncate_at_width(width.max(1.0));
    ui.painter().layout_job(job)
}

/// A setting: its name and what it does on the left, `control` on the right — or under them
/// when the column is narrow. The control's width is measured, so it can be anything.
pub fn row(ui: &mut Ui, p: &Palette, name: &str, about: impl Into<WidgetText>, control: impl FnOnce(&mut Ui)) {
    let id = ui.id().with(("setting-row", name));
    let control_w: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(0.0);
    let width = ui.available_width();
    let about = about.into();
    let text_w = width - control_w - if control_w > 0.0 { GAP } else { 0.0 };
    let name_text = WidgetText::from(name);
    let measured = if text_w < MIN_TEXT {
        let name_g = galley(ui, name_text, width, font(14.0), p.text);
        let (r, _) = ui.allocate_exact_size(name_g.size(), Sense::hover());
        ui.painter().galley(r.min, name_g, p.text);
        if !about.is_empty() {
            let g = galley(ui, about, width, font(12.5), p.muted);
            let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
            ui.painter().galley(r.min, g, p.muted);
        }
        ui.add_space(2.0);
        ui.horizontal(|ui| control(ui)).response.rect.width()
    } else {
        let name_g = galley(ui, name_text, text_w, font(14.0), p.text);
        let about_g = (!about.is_empty()).then(|| galley(ui, about, text_w, font(12.5), p.muted));
        let name_h = name_g.size().y;
        let text_h = name_h + about_g.as_ref().map_or(0.0, |g| 2.0 + g.size().y);
        let (rect, _) = ui.allocate_exact_size(vec2(width, text_h.max(ROW_H)), Sense::hover());
        let top = rect.center().y - text_h / 2.0;
        ui.painter().galley(pos2(rect.left(), top), name_g, p.text);
        if let Some(g) = about_g {
            ui.painter().galley(pos2(rect.left(), top + name_h + 2.0), g, p.muted);
        }
        let slot = Rect::from_min_max(pos2(rect.right() - control_w, rect.top()), rect.max);
        let mut c = ui.new_child(UiBuilder::new().max_rect(slot).layout(Layout::left_to_right(Align::Center)));
        control(&mut c);
        c.min_rect().width()
    };
    if (measured - control_w).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(id, measured));
        ui.ctx().request_discard("a settings control changed width");
    }
    ui.add_space(8.0);
}

/// Options side by side in a rounded track; returns the one clicked, if it isn't `current`.
pub fn segmented<T: Copy + PartialEq>(ui: &mut Ui, p: &Palette, current: T, options: &[(T, MaterialIcon, &str)]) -> Option<T> {
    let pad = 3.0;
    let labels: Vec<Arc<Galley>> =
        options.iter().map(|(_, _, label)| ui.painter().layout_no_wrap((*label).to_owned(), font(13.0), Color32::PLACEHOLDER)).collect();
    let widths: Vec<f32> = labels.iter().map(|g| g.size().x + 16.0 + 5.0 + 24.0).collect();
    let (rect, _) = ui.allocate_exact_size(vec2(widths.iter().sum::<f32>() + 2.0 * pad, 32.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(8), p.code_bg);
    let mut x = rect.left() + pad;
    let mut picked = None;
    for (((value, icon, label), g), w) in options.iter().zip(labels).zip(widths) {
        let cell = Rect::from_min_size(pos2(x, rect.top() + pad), vec2(w, rect.height() - 2.0 * pad));
        x += w;
        let resp = ui.interact(cell, ui.id().with(("segment", *label)), Sense::click());
        let selected = *value == current;
        resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, *label));
        if selected {
            let fill = if p.dark { p.selected } else { p.bg };
            ui.painter().rect(cell, CornerRadius::same(6), fill, Stroke::new(1.0, p.border), StrokeKind::Inside);
        }
        let color = if selected || resp.hovered() { p.text } else { p.muted };
        let left = cell.center().x - (16.0 + 5.0 + g.size().x) / 2.0;
        ui.painter().text(pos2(left + 8.0, cell.center().y), Align2::CENTER_CENTER, icon.codepoint, FontId::new(16.0, icon.font_family()), color);
        ui.painter().galley(pos2(left + 21.0, cell.center().y - g.size().y / 2.0), g, color);
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !selected {
            picked = Some(*value);
        }
    }
    picked
}

/// An on/off switch.
pub fn switch(ui: &mut Ui, p: &Palette, on: &mut bool) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(34.0, 20.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let value = *on;
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, value, ""));
    let t = ui.ctx().animate_bool_with_time(resp.id, value, 0.12);
    let off = if p.dark { p.faint } else { p.faint.gamma_multiply(0.55) };
    ui.painter().rect_filled(rect, CornerRadius::same(10), off.lerp_to_gamma(p.accent, t));
    let knob = if value && p.accent.intensity() > 0.6 { p.bg } else { Color32::WHITE };
    let x = egui::lerp(rect.left() + 10.0..=rect.right() - 10.0, t);
    ui.painter().circle_filled(pos2(x, rect.center().y), 7.5, knob);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A button in the accent colour, for the main action of a form.
pub fn primary(ui: &mut Ui, p: &Palette, text: &str, enabled: bool) -> Response {
    let fg = if p.accent.intensity() > 0.6 { Color32::BLACK } else { Color32::WHITE };
    let fill = if enabled { p.accent } else { p.faint };
    ui.add_enabled(enabled, egui::Button::new(RichText::new(text).color(fg)).fill(fill).min_size(vec2(0.0, 30.0)))
}

/// A plain button as tall as the text fields.
pub fn button(ui: &mut Ui, text: impl Into<WidgetText>, enabled: bool) -> Response {
    ui.add_enabled(enabled, egui::Button::new(text).min_size(vec2(0.0, 30.0)))
}

/// A plain button on a grey card, where the usual grey fill wouldn't show.
pub fn card_button(ui: &mut Ui, p: &Palette, text: impl Into<WidgetText>) -> Response {
    ui.add(egui::Button::new(text).fill(p.bg).stroke(Stroke::new(1.0, p.border)).min_size(vec2(0.0, 30.0)))
}

/// A red-outlined button for actions that delete something or take access away.
pub fn danger(ui: &mut Ui, p: &Palette, text: &str, enabled: bool) -> Response {
    let button = egui::Button::new(RichText::new(text).color(p.danger))
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::new(1.0, p.danger.gamma_multiply(0.55)))
        .min_size(vec2(0.0, 30.0));
    ui.add_enabled(enabled, button)
}

/// A one-line text field with a hairline border.
pub fn field(ui: &mut Ui, p: &Palette, text: &mut String, hint: &str, width: f32, password: bool) -> Response {
    ui.scope(|ui| {
        let v = ui.visuals_mut();
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border);
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.faint);
        ui.add(
            egui::TextEdit::singleline(text)
                .hint_text(RichText::new(hint).color(p.faint))
                .desired_width(width)
                .margin(Margin::symmetric(8, 6))
                .password(password),
        )
    })
    .inner
}

/// A label for the field under it.
pub fn field_label(ui: &mut Ui, p: &Palette, text: &str) {
    ui.label(RichText::new(text).font(font(12.5)).color(p.muted));
}

/// A bordered list; rows go inside and are split by [`hairline`]s.
pub fn list(p: &Palette) -> Frame {
    Frame::new().stroke(Stroke::new(1.0, p.border)).corner_radius(CornerRadius::same(8)).inner_margin(Margin::symmetric(0, 2))
}

/// A small rounded label (e.g. "You", a role) with its left edge at `left`; returns its rect.
pub fn pill(painter: &Painter, p: &Palette, left: egui::Pos2, text: &str) -> Rect {
    let g = painter.layout_no_wrap(text.to_owned(), font(11.5), p.muted);
    let rect = Rect::from_min_size(pos2(left.x, left.y - 9.0), vec2(g.size().x + 12.0, 18.0));
    painter.rect_filled(rect, CornerRadius::same(9), p.code_bg);
    painter.galley(rect.center() - g.size() / 2.0, g, p.muted);
    rect
}

/// Someone's profile picture, cropped to a circle; their initial on `color` while there's none.
pub fn picture(ui: &mut Ui, images: &mut ImageCache, user: &User, color: egui::Color32, size: f32) -> Response {
    if let Some(asset) = user.avatar
        && let ImageState::Ready(bytes) = images.get(&asset.to_string())
    {
        let image = egui::Image::from_bytes(format!("bytes://asset/{asset}"), bytes);
        if let Ok(TexturePoll::Ready { texture }) = image.load_for_size(ui.ctx(), Vec2::splat(size)) {
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
            egui::Image::from_texture(texture).uv(cover_uv(texture.size)).corner_radius(size / 2.0).paint_at(ui, rect);
            return resp;
        }
    }
    widgets::avatar(ui, user.display_name(), color, size)
}

/// The middle square of an image `size` big, in texture coordinates.
pub fn cover_uv(size: Vec2) -> Rect {
    let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    if size.x <= 0.0 || size.y <= 0.0 {
        return full;
    }
    if size.x > size.y {
        let w = size.y / size.x;
        Rect::from_min_max(pos2((1.0 - w) / 2.0, 0.0), pos2((1.0 + w) / 2.0, 1.0))
    } else {
        let h = size.x / size.y;
        Rect::from_min_max(pos2(0.0, (1.0 - h) / 2.0), pos2(1.0, (1.0 + h) / 2.0))
    }
}

/// Downloads the pictures asked for while drawing.
pub fn fetch_images(st: &mut State) {
    for asset in st.ui.images.take_wanted() {
        let api = st.net.api.clone();
        let path = format!("/api/assets/{asset}");
        st.net.spawn(async move { api.download(&path).await }, move |st, res| match res {
            Ok((bytes, _)) => st.ui.images.set(&asset, ImageState::Ready(Arc::from(bytes))),
            Err(_) => st.ui.images.set(&asset, ImageState::Failed),
        });
    }
}

/// The message to show beside a form for a failed request; `None` when the session ended
/// (which signs out instead).
pub fn form_error(st: &mut State, e: ApiErr) -> Option<String> {
    if e.status == 401 {
        st.fail(e);
        None
    } else {
        Some(e.message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_crops_the_middle_square() {
        assert_eq!(cover_uv(vec2(200.0, 100.0)), Rect::from_min_max(pos2(0.25, 0.0), pos2(0.75, 1.0)));
        assert_eq!(cover_uv(vec2(100.0, 400.0)), Rect::from_min_max(pos2(0.0, 0.375), pos2(1.0, 0.625)));
        assert_eq!(cover_uv(vec2(64.0, 64.0)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
        assert_eq!(cover_uv(Vec2::ZERO), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
    }
}
