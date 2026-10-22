//! Reading aloud and dictation on a page: the 🔊 and 🎤 buttons in its top bar, and a bar
//! at the bottom of the window while a page is read (pause, skip, stop) or while you speak
//! (how loud, how long, stop).

use std::time::Duration;

use egui::{Align2, Color32, CornerRadius, Frame, Margin, RichText, Sense, Stroke, Ui, vec2};
use egui_material_icons::icons::*;
use note_core::api::Id;

use crate::app::State;
use crate::theme::{bold, font};
use crate::ui::widgets::icon_button;
use crate::voice::{self, Server, SYSTEM_VOICE};

/// The two buttons, for the page `id` (in a right-to-left top bar: the microphone first).
pub fn top_buttons(ui: &mut Ui, st: &mut State, id: Id, editable: bool) {
    let p = st.palette;
    let dictating = st.voice.dictation.as_ref().is_some_and(|d| d.page == id);
    if editable {
        if dictating {
            let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
            ui.painter().rect_filled(rect, CornerRadius::same(6), p.danger.gamma_multiply(0.15));
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, ICON_MIC.codepoint, egui::FontId::new(19.0, ICON_MIC.font_family()), p.danger);
            if resp.on_hover_text("Stop and type what you said").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                voice::stop_dictation(st);
            }
        } else if icon_button(ui, ICON_MIC, "Dictate: speak, and it's typed where the cursor is", &p).clicked() {
            voice::start_dictation(st);
        }
    }
    if st.voice.is_reading(id) {
        if icon_button(ui, ICON_STOP_CIRCLE, "Stop reading", &p).clicked() {
            st.voice.stop_reading();
        }
    } else if icon_button(ui, ICON_VOLUME_UP, "Read aloud (from the cursor, or the top)", &p).clicked() {
        voice::read_page(st);
    }
}

/// The voice reading, in words.
fn voice_name(st: &State, id: &str) -> String {
    if id == SYSTEM_VOICE {
        return "this computer's voice".into();
    }
    st.voice.voices.iter().find(|v| v.id == id).map_or_else(|| id.to_owned(), |v| v.label.clone())
}

/// The bar while reading or dictating, floating over the bottom of the window.
pub fn bar(ui: &mut Ui, st: &mut State) {
    let reading = st.voice.reading.is_some();
    let dictating = st.voice.dictation.is_some();
    if !reading && !dictating {
        return;
    }
    let p = st.palette;
    let card = if p.dark { p.sidebar } else { Color32::WHITE };
    egui::Area::new(egui::Id::new("voice-bar")).anchor(Align2::CENTER_BOTTOM, vec2(0.0, -24.0)).order(egui::Order::Foreground).show(ui.ctx(), |ui| {
        Frame::new()
            .fill(card)
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(Margin::symmetric(14, 8))
            .shadow(egui::Shadow { offset: [0, 4], blur: 18, spread: 0, color: Color32::from_black_alpha(if p.dark { 120 } else { 40 }) })
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if dictating {
                        dictation_bar(ui, st);
                    } else {
                        reading_bar(ui, st);
                    }
                });
            });
    });
}

fn reading_bar(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    let Some(r) = &st.voice.reading else { return };
    let (at, total, paused) = (r.at, r.items.len(), r.paused);
    let voice = st.prefs.voice.voice.clone();
    let using = voice_name(st, &voice);
    let starting = voice != SYSTEM_VOICE && matches!(st.voice.server.state, Server::Starting(_));
    ui.label(RichText::new(ICON_GRAPHIC_EQ.codepoint).size(18.0).color(p.accent));
    if icon_button(ui, ICON_SKIP_PREVIOUS, "Previous sentence", &p).clicked() {
        st.voice.skip(false);
    }
    let (glyph, tip) = if paused { (ICON_PLAY_ARROW, "Go on") } else { (ICON_PAUSE, "Pause") };
    if icon_button(ui, glyph, tip, &p).clicked() {
        st.voice.toggle_pause();
    }
    if icon_button(ui, ICON_SKIP_NEXT, "Next sentence", &p).clicked() {
        st.voice.skip(true);
    }
    if icon_button(ui, ICON_STOP, "Stop", &p).clicked() {
        st.voice.stop_reading();
    }
    ui.add_space(4.0);
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.label(RichText::new(format!("Reading {} of {}", (at + 1).min(total), total)).font(bold(12.5)));
        let line = if st.voice.waiting() {
            format!("{using}: preparing the voice…")
        } else if starting { format!("{using} (its voice is starting; this computer's voice until then)") } else { format!("{using} · {:.2}×", st.prefs.voice.speed).replace(".00×", "×") };
        ui.label(RichText::new(line).font(font(11.5)).color(p.muted));
    });
}

fn dictation_bar(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    let Some(d) = &st.voice.dictation else { return };
    if d.transcribing {
        ui.spinner();
        ui.label(RichText::new("Writing what you said…").font(font(13.0)));
        return;
    }
    let secs = d.started.elapsed().as_secs();
    let level = d.level();
    // A pulsing dot, and how loud it is.
    let pulse = (d.started.elapsed().as_secs_f32() * 3.0).sin() * 0.5 + 0.5;
    let (dot, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
    ui.painter().circle_filled(dot.center(), 5.0, p.danger.gamma_multiply(0.55 + 0.45 * pulse));
    ui.label(RichText::new(format!("Listening… {}:{:02}", secs / 60, secs % 60)).font(bold(13.0)));
    let (meter, _) = ui.allocate_exact_size(vec2(90.0, 6.0), Sense::hover());
    ui.painter().rect_filled(meter, CornerRadius::same(3), p.code_bg);
    ui.painter().rect_filled(egui::Rect::from_min_size(meter.min, vec2(meter.width() * level, meter.height())), CornerRadius::same(3), p.accent);
    let server = match &st.voice.server.state {
        Server::Up => None,
        Server::Starting(_) => Some("speech recognition is starting"),
        _ => Some("speech recognition isn't running"),
    };
    if let Some(note) = server {
        ui.label(RichText::new(note).font(font(11.5)).color(p.muted));
    }
    if ui.button(RichText::new("Done").font(font(13.0))).clicked() {
        voice::stop_dictation(st);
    }
    ui.ctx().request_repaint_after(Duration::from_millis(50));
}
