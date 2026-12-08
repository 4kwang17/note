//! Reading aloud and dictation on a page: the 🔊 and 🎤 buttons in its top bar (with ▾ beside
//! 🔊 to choose the voice and speed), and a bar at the bottom of the window while a page is
//! read (the sentence being read, how far along, pause, skip, the voice and speed, stop) or
//! while you speak (how loud, how long, stop).

use std::time::Duration;

use egui::{Align2, Color32, CornerRadius, Frame, Margin, RichText, ScrollArea, Sense, Stroke, Ui, vec2};
use egui_material_icons::icons::*;
use note_core::api::Id;

use crate::app::State;
use crate::theme::{bold, font};
use crate::ui::widgets::icon_button;
use crate::voice::{self, ACCENTS, DEFAULT_ACCENT, SPEEDS, Server, Voice, accent_name};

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
    // ▾ then 🔊 (right to left): the voice and speed to read with.
    let (rect, more) = ui.allocate_exact_size(vec2(14.0, 28.0), Sense::click());
    more.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Read aloud options"));
    if more.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(4), p.hover);
    }
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, ICON_ARROW_DROP_DOWN.codepoint, egui::FontId::new(18.0, ICON_ARROW_DROP_DOWN.font_family()), p.muted);
    let more = more.on_hover_text(format!("Voice: {} · {}", voice_name(st, &st.prefs.voice.voice), speed_text(st.prefs.voice.speed)));
    egui::Popup::menu(&more).width(250.0).show(|ui| voice_menu(ui, st, true));
    if st.voice.is_reading(id) {
        if icon_button(ui, ICON_STOP_CIRCLE, "Stop reading", &p).clicked() {
            st.voice.stop_reading();
        }
    } else if icon_button(ui, ICON_VOLUME_UP, "Read aloud (from the cursor, or the top)", &p).clicked() {
        voice::read_page(st);
    }
}

fn speed_text(speed: f32) -> String {
    format!("{speed}×")
}

/// Choosing the voice and, with `speeds`, the speed.
/// Reading on goes on in the new voice from the next sentence.
pub fn voice_menu(ui: &mut Ui, st: &mut State, speeds: bool) {
    let p = st.palette;
    let current = st.prefs.voice.voice.clone();
    let mut picked: Option<String> = None;
    ui.label(RichText::new("Voice").font(bold(12.0)).color(p.muted));
    match &st.voice.server.state {
        _ if !st.voice.voices.is_empty() => {
            ScrollArea::vertical().id_salt("voice-menu").max_height(300.0).show(ui, |ui| {
                let mut group = "";
                for v in &st.voice.voices {
                    if v.group != group {
                        group = &v.group;
                        ui.add_space(4.0);
                        ui.label(RichText::new(group).font(font(11.5)).color(p.faint));
                    }
                    if ui.selectable_label(current == v.id, &v.label).clicked() {
                        picked = Some(v.id.clone());
                    }
                }
            });
        }
        Server::Starting(_) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("The voices are starting…").font(font(12.5)).color(p.muted));
            });
        }
        _ if !voice::set_up() => {
            ui.label(RichText::new("The voices aren't set up on this computer yet.").font(font(12.0)).color(p.muted));
            if ui.button("Set up the voices…").clicked() {
                voice::open_setup(st);
                ui.close();
            }
        }
        Server::Missing(why) => {
            ui.label(RichText::new(why).font(font(12.0)).color(p.muted));
            if ui.button("Start the voices").clicked() {
                Voice::check(st, true);
            }
        }
        _ => {
            if ui.button("Show the voices").clicked() {
                Voice::check(st, true);
            }
        }
    }
    if let Some(v) = picked {
        st.prefs.voice.voice = v;
        st.prefs.save();
    }
    if speeds {
        ui.separator();
        ui.label(RichText::new("Speed").font(bold(12.0)).color(p.muted));
        speed_buttons(ui, st);
        ui.separator();
        accent_slider(ui, st, 220.0, false);
        ui.separator();
        if ui.button(format!("{}  Play a sample", ICON_VOLUME_UP.codepoint)).clicked() {
            voice::sample(st);
            ui.close();
        }
        if ui.button(format!("{}  Prepare audio", ICON_QUEUE_MUSIC.codepoint)).on_hover_text("Generate speech for the whole page now so reading can play through language changes without waiting.").clicked() {
            voice::prepare_page(st);
            ui.close();
        }
    }
}

/// The voices' accent reading English, from American to strong Japanese: a slider (kept when
/// let go: reading on fetches what's next again), its name, and a way back to the voice
/// program's own. `compact` puts it all on one line with no heading (for Settings, whose row
/// names it).
pub fn accent_slider(ui: &mut Ui, st: &mut State, width: f32, compact: bool) {
    let p = st.palette;
    let saved = st.prefs.voice.accent.clamp(0.0, 1.0);
    let mut value = st.voice.accent_drag.unwrap_or(saved);
    let mut reset = false;
    let name_and_reset = |ui: &mut Ui, value: f32, reset: &mut bool| {
        ui.label(RichText::new(accent_name(value)).font(font(12.0)).color(p.text));
        if (saved - DEFAULT_ACCENT).abs() > 0.001 {
            *reset = ui.add(egui::Button::new(RichText::new("Reset").font(font(11.5)).color(p.link)).frame(false)).on_hover_text("The voices' own accent (slight Japanese)").clicked();
        }
    };
    let slider = |ui: &mut Ui, value: &mut f32| {
        ui.spacing_mut().slider_width = width;
        ui.add(egui::Slider::new(value, 0.0..=1.0).step_by(0.05).show_value(false)).on_hover_text("How the voices sound reading English")
    };
    let resp = if compact {
        ui.horizontal(|ui| {
            let resp = slider(ui, &mut value);
            name_and_reset(ui, value, &mut reset);
            resp
        })
        .inner
    } else {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Accent").font(bold(12.0)).color(p.muted));
            name_and_reset(ui, value, &mut reset);
        });
        let resp = slider(ui, &mut value);
        // Its two ends, under it.
        let (marks, _) = ui.allocate_exact_size(vec2(width, 13.0), Sense::hover());
        ui.painter().text(marks.left_top(), Align2::LEFT_TOP, ACCENTS[0].1, egui::FontId::proportional(10.5), p.faint);
        ui.painter().text(marks.right_top(), Align2::RIGHT_TOP, ACCENTS[ACCENTS.len() - 1].1, egui::FontId::proportional(10.5), p.faint);
        resp
    };
    if reset {
        st.voice.accent_drag = None;
        st.prefs.voice.accent = DEFAULT_ACCENT;
        st.prefs.save();
    } else if resp.dragged() {
        st.voice.accent_drag = Some(value);
    } else if resp.drag_stopped() || resp.changed() {
        st.voice.accent_drag = None;
        st.prefs.voice.accent = value;
        st.prefs.save();
    }
}

/// The speeds side by side, the current one marked.
fn speed_buttons(ui: &mut Ui, st: &mut State) {
    let current = st.prefs.voice.speed;
    ui.horizontal(|ui| {
        for s in SPEEDS {
            if ui.selectable_label((s - current).abs() < 0.01, speed_text(s)).clicked() {
                st.prefs.voice.speed = s;
                st.prefs.save();
            }
        }
    });
}

/// The voice reading, in words.
fn voice_name(st: &State, id: &str) -> String {
    st.voice.voices.iter().find(|v| v.id == id).map_or_else(|| id.to_owned(), |v| v.label.clone())
}

/// The bar while reading or dictating, floating over the bottom of the main view (`main`, right of
/// the sidebar and left of Ask AI).
pub fn bar(ui: &mut Ui, st: &mut State, main: egui::Rect) {
    let reading = st.voice.reading.is_some();
    let dictating = st.voice.dictation.is_some();
    if !reading && !dictating {
        return;
    }
    let p = st.palette;
    let card = p.card;
    egui::Area::new(egui::Id::unique("voice-bar")).pivot(Align2::CENTER_BOTTOM).fixed_pos(egui::pos2(main.center().x, main.bottom() - 24.0)).order(egui::Order::Foreground).show(ui.ctx(), |ui| {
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
                    }
                    if let Some((done, total)) = st.voice.preparing() {
                        if dictating {
                            ui.separator();
                        }
                        ui.spinner();
                        ui.label(RichText::new(format!("Preparing audio · {done} of {total}")).font(font(13.0)).color(p.text));
                        if ui.button("Cancel").clicked() {
                            st.voice.stop_reading();
                        }
                    } else if !dictating {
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
    let sentence = r.items.get(at).map(|u| u.text.clone()).unwrap_or_default();
    let voice = st.prefs.voice.voice.clone();
    let using = voice_name(st, &voice);
    let waiting = st.voice.waiting();
    let starting = waiting && matches!(st.voice.server.state, Server::Starting(_));
    let progress = st.voice.grouped_progress();

    // Play or pause: a round button in the accent colour.
    let (rect, resp) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
    let fill = if resp.hovered() { p.accent.gamma_multiply(0.85) } else { p.accent };
    ui.painter().circle_filled(rect.center(), 18.0, fill);
    let fg = if p.accent.intensity() > 0.6 { Color32::BLACK } else { Color32::WHITE };
    let glyph = if paused { ICON_PLAY_ARROW } else { ICON_PAUSE };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph.codepoint, egui::FontId::new(22.0, glyph.font_family()), fg);
    if resp.on_hover_text(if paused { "Go on" } else { "Pause" }).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        st.voice.toggle_pause();
    }
    if icon_button(ui, ICON_SKIP_PREVIOUS, "Previous sentence", &p).clicked() {
        st.voice.skip(false);
    }
    if icon_button(ui, ICON_SKIP_NEXT, "Next sentence", &p).clicked() {
        st.voice.skip(true);
    }
    ui.add_space(6.0);

    // The sentence, and how far along.
    ui.vertical(|ui| {
        ui.set_width(300.0);
        ui.spacing_mut().item_spacing.y = 3.0;
        let line = if let Some((done, total)) = progress {
            format!("Preparing audio · {done} of {total}")
        } else if starting {
            format!("{using} is starting (about 45 seconds the first time)…")
        } else if waiting {
            format!("Preparing {using}…")
        } else {
            crate::editor::view::truncate(&sentence, 60)
        };
        ui.add(egui::Label::new(RichText::new(line).font(font(12.5)).color(if waiting || starting { p.muted } else { p.text })).truncate());
        let (bar, _) = ui.allocate_exact_size(vec2(300.0, 4.0), Sense::hover());
        ui.painter().rect_filled(bar, CornerRadius::same(2), p.hover);
        let share = if total == 0 { 0.0 } else { ((at + 1).min(total) as f32 / total as f32).clamp(0.0, 1.0) };
        ui.painter().rect_filled(egui::Rect::from_min_size(bar.min, vec2(bar.width() * share, bar.height())), CornerRadius::same(2), p.accent);
        ui.label(RichText::new(format!("Reading {} of {}", (at + 1).min(total), total)).font(font(11.0)).color(p.faint));
    });
    ui.add_space(6.0);

    // The voice and speed, changeable while reading.
    let chip = |ui: &mut Ui, text: String, tip: &str| {
        ui.add(egui::Button::new(RichText::new(text).font(font(12.5)).color(p.text)).fill(p.hover).corner_radius(CornerRadius::same(10)).min_size(vec2(0.0, 24.0))).on_hover_text(tip)
    };
    let voice_chip = chip(ui, format!("{}  {}", crate::editor::view::truncate(&using, 18), ICON_ARROW_DROP_DOWN.codepoint), "Change the voice");
    egui::Popup::menu(&voice_chip).width(250.0).show(|ui| voice_menu(ui, st, false));
    let speed_chip = chip(ui, speed_text(st.prefs.voice.speed), "Change the speed and accent");
    egui::Popup::menu(&speed_chip).width(240.0).show(|ui| {
        ui.label(RichText::new("Speed").font(bold(12.0)).color(p.muted));
        speed_buttons(ui, st);
        ui.separator();
        accent_slider(ui, st, 210.0, false);
    });
    if icon_button(ui, ICON_CLOSE, "Stop reading", &p).clicked() {
        st.voice.stop_reading();
    }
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
