//! Theme, style, accent colour and text size, kept on this computer.

use egui::{Align2, Color32, FontId, RichText, Sense, Stroke, Ui, vec2};
use egui_material_icons::icons::*;

use super::parts;
use crate::app::State;
use crate::theme::{Accent, Palette, Style, ThemePref, font};
use crate::ui::widgets;

const ZOOM_MIN: f32 = 0.8;
const ZOOM_MAX: f32 = 1.5;

/// The zoom a 10 % step up or down from `zoom`, within 80–150 %.
pub fn step_zoom(zoom: f32, up: bool) -> f32 {
    let tenths = (zoom * 10.0).round() + if up { 1.0 } else { -1.0 };
    (tenths / 10.0).clamp(ZOOM_MIN, ZOOM_MAX)
}

pub fn show(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    parts::title(ui, &p, "Appearance", "How Notes looks on this computer.");

    let mut theme = None;
    parts::row(ui, &p, "Theme", "Follow your computer, or always use light, dark or paper: soft grey and ink, like an e-ink reader.", |ui| {
        let options = [(ThemePref::System, ICON_MONITOR, "System"), (ThemePref::Light, ICON_LIGHT_MODE, "Light"), (ThemePref::Dark, ICON_DARK_MODE, "Dark"), (ThemePref::Paper, ICON_AUTO_STORIES, "Paper")];
        theme = parts::segmented(ui, &p, st.prefs.theme, &options);
    });
    if let Some(t) = theme {
        st.prefs.theme = t;
        st.apply_theme();
        st.prefs.save();
    }

    let mut style = None;
    parts::row(ui, &p, "Style", "Mute, Notes' own look, or Sharp, the study site's: its font, neutral greys and rounder corners.", |ui| {
        let options = [(Style::Notes, ICON_EDIT_NOTE, Style::Notes.label()), (Style::Study, ICON_SCHOOL, Style::Study.label())];
        style = parts::segmented(ui, &p, st.prefs.style, &options);
    });
    if let Some(s) = style {
        st.prefs.style = s;
        // The study site's accent, unless one was picked.
        if s == Style::Study && st.prefs.accent == Accent::Neutral {
            st.prefs.accent = Accent::Indigo;
        }
        st.apply_theme();
        st.prefs.save();
    }

    let mut accent = None;
    parts::row(ui, &p, "Accent colour", "For buttons, switches and other highlights.", |ui| accent = swatches(ui, &p, st.prefs.accent));
    if let Some(a) = accent {
        st.prefs.accent = a;
        st.apply_theme();
        st.prefs.save();
    }

    let mut zoom = None;
    parts::row(ui, &p, "Text size", "Makes everything larger or smaller. \u{2318}+ and \u{2318}\u{2212} work anywhere.", |ui| {
        zoom = stepper(ui, &p, st.prefs.zoom)
    });
    if let Some(z) = zoom {
        st.prefs.zoom = z;
        st.prefs.save();
        ui.ctx().set_zoom_factor(z);
    }
}

/// A round swatch per accent colour; returns the one clicked.
fn swatches(ui: &mut Ui, p: &Palette, current: Accent) -> Option<Accent> {
    ui.spacing_mut().item_spacing.x = 4.0;
    let mut picked = None;
    for accent in Accent::ALL {
        let (rect, resp) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::click());
        let color = accent.color(p.dark);
        let selected = accent == current;
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, accent.label()));
        if selected {
            ui.painter().circle_stroke(rect.center(), 13.5, Stroke::new(2.0, color));
        } else if resp.hovered() {
            ui.painter().circle_stroke(rect.center(), 13.5, Stroke::new(2.0, p.border));
        }
        ui.painter().circle_filled(rect.center(), 10.0, color);
        if selected {
            let check = if color.intensity() > 0.6 { Color32::BLACK } else { Color32::WHITE };
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, ICON_CHECK.codepoint, FontId::new(14.0, ICON_CHECK.font_family()), check);
        }
        if resp.on_hover_text(accent.label()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !selected {
            picked = Some(accent);
        }
    }
    picked
}

/// − 100 % + (and "Reset" when not at 100 %); returns the new zoom.
fn stepper(ui: &mut Ui, p: &Palette, zoom: f32) -> Option<f32> {
    ui.spacing_mut().item_spacing.x = 2.0;
    let mut out = None;
    if zoom > ZOOM_MIN + 0.001 {
        if widgets::icon_button(ui, ICON_REMOVE, "Smaller", p).clicked() {
            out = Some(step_zoom(zoom, false));
        }
    } else {
        widgets::icon_disabled(ui, ICON_REMOVE, p);
    }
    let (rect, _) = ui.allocate_exact_size(vec2(50.0, 28.0), Sense::hover());
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, format!("{:.0}%", zoom * 100.0), font(14.0), p.text);
    if zoom < ZOOM_MAX - 0.001 {
        if widgets::icon_button(ui, ICON_ADD, "Larger", p).clicked() {
            out = Some(step_zoom(zoom, true));
        }
    } else {
        widgets::icon_disabled(ui, ICON_ADD, p);
    }
    if (zoom - 1.0).abs() > 0.001 {
        ui.add_space(8.0);
        if ui.link(RichText::new("Reset").font(font(13.0)).color(p.muted)).clicked() {
            out = Some(1.0);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::step_zoom;

    #[test]
    fn zoom_steps_by_tenths_within_range() {
        assert_eq!(step_zoom(1.0, true), 1.1);
        assert_eq!(step_zoom(1.0, false), 0.9);
        assert_eq!(step_zoom(0.8, false), 0.8);
        assert_eq!(step_zoom(1.5, true), 1.5);
        assert_eq!(step_zoom(2.0, false), 1.5, "a zoom set by shortcut comes back into range");
        assert_eq!(step_zoom(1.04, true), 1.1);
    }
}
