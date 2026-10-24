//! The ⌘K palette: search titles and bodies; recent pages when empty.

use std::time::{Duration, Instant};

use egui::{Align2, CornerRadius, Frame, Key, Margin, Modifiers, RichText, ScrollArea, Sense, TextEdit, Ui, pos2, vec2};
use egui_material_icons::icons::*;
use note_core::api::{Id, SearchHit};

use crate::app::State;
use crate::theme::font;

pub struct Search {
    query: String,
    sent: Option<String>,
    due: Option<Instant>,
    results: Vec<SearchHit>,
    selected: usize,
    loading: bool,
    focus: bool,
}

impl Search {
    pub fn new(_st: &State) -> Search {
        Search { query: String::new(), sent: None, due: Some(Instant::now()), results: Vec::new(), selected: 0, loading: false, focus: true }
    }
}

fn fetch(st: &mut State, q: String) {
    let Some(ws) = st.workspace else { return };
    let api = st.net.api.clone();
    let path = format!("/api/workspaces/{ws}/search?q={}", encode_query(&q));
    if let Some(s) = &mut st.ui.search {
        s.loading = true;
        s.sent = Some(q.clone());
    }
    st.net.spawn(async move { api.get::<Vec<SearchHit>>(&path).await }, move |st, res| {
        let Some(s) = &mut st.ui.search else { return };
        // Only the answer to the latest query counts.
        if s.sent.as_deref() != Some(q.as_str()) {
            return;
        }
        s.loading = false;
        match res {
            Ok(hits) => {
                s.results = hits;
                s.selected = 0;
            }
            Err(e) => st.fail(e),
        }
    });
}

/// Percent-encodes a query string value.
pub fn encode_query(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn show(ui: &mut Ui, st: &mut State) {
    let Some(s) = &mut st.ui.search else { return };
    if let Some(due) = s.due
        && Instant::now() >= due
    {
        s.due = None;
        let q = s.query.trim().to_owned();
        fetch(st, q);
    } else if s.due.is_some() {
        ui.ctx().request_repaint_after(Duration::from_millis(60));
    }
    let p = st.palette;
    let Some(s) = &mut st.ui.search else { return };
    let mut open: Option<Id> = None;
    let mut close = false;

    let screen = ui.ctx().content_rect();
    // Dim the page behind.
    egui::Area::new(egui::Id::unique("search-backdrop")).order(egui::Order::Middle).fixed_pos(screen.min).show(ui.ctx(), |ui| {
        let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
        ui.painter().rect_filled(r, 0.0, egui::Color32::from_black_alpha(if p.dark { 120 } else { 60 }));
        if resp.clicked() {
            close = true;
        }
    });
    egui::Area::new(egui::Id::unique("search")).order(egui::Order::Foreground).anchor(Align2::CENTER_TOP, vec2(0.0, screen.height() * 0.12)).show(ui.ctx(), |ui| {
        Frame::popup(ui.style()).corner_radius(CornerRadius::same(12)).inner_margin(Margin::same(0)).show(ui, |ui| {
            ui.set_width(600.0_f32.min(screen.width() - 40.0));
            // The input.
            ui.horizontal(|ui| {
                ui.add_space(14.0);
                ui.label(ICON_SEARCH.rich_text().size(20.0).color(p.muted));
                let te = ui.add(TextEdit::singleline(&mut s.query).frame(egui::Frame::NONE).hint_text("Search pages…").font(font(16.0)).desired_width(f32::INFINITY).margin(Margin::symmetric(4, 14)));
                if s.focus {
                    te.request_focus();
                    s.focus = false;
                }
                if te.changed() {
                    s.due = Some(Instant::now() + Duration::from_millis(140));
                }
            });
            ui.separator();
            let (up, down, enter, esc) = ui.input_mut(|i| {
                (
                    i.consume_key(Modifiers::NONE, Key::ArrowUp),
                    i.consume_key(Modifiers::NONE, Key::ArrowDown),
                    i.consume_key(Modifiers::NONE, Key::Enter),
                    i.consume_key(Modifiers::NONE, Key::Escape),
                )
            });
            if esc {
                close = true;
            }
            let n = s.results.len();
            if n > 0 {
                if up {
                    s.selected = (s.selected + n - 1) % n;
                }
                if down {
                    s.selected = (s.selected + 1) % n;
                }
                if enter {
                    open = Some(s.results[s.selected.min(n - 1)].id);
                }
            }
            ui.add_space(4.0);
            if s.query.trim().is_empty() {
                ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    ui.label(RichText::new("Recent pages").size(12.0).color(p.muted));
                });
            }
            // Sized from the results themselves (an auto-sized scroll area lags a frame behind).
            let rows_h: f32 = s.results.iter().map(|h| if h.snippet.is_empty() { 36.0 } else { 56.0 }).sum::<f32>() + 8.0;
            let height = if n == 0 { 60.0 } else { rows_h.min(380.0) };
            ScrollArea::vertical().max_height(height).min_scrolled_height(height).auto_shrink([false, false]).show(ui, |ui| {
                if n == 0 {
                    ui.add_space(14.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new(if s.loading { "Searching…" } else { "No results" }).color(p.muted));
                    });
                    ui.add_space(14.0);
                }
                for (k, hit) in s.results.iter().enumerate() {
                    let active = k == s.selected;
                    let h = if hit.snippet.is_empty() { 36.0 } else { 56.0 };
                    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
                    let row = rect.shrink2(vec2(6.0, 1.0));
                    if active || resp.hovered() {
                        ui.painter().rect_filled(row, CornerRadius::same(6), p.hover);
                    }
                    if resp.hovered() {
                        s.selected = k;
                    }
                    if active && (up || down) {
                        resp.scroll_to_me(None);
                    }
                    let icon = crate::editor::view::icon_text(hit.icon.as_deref(), 17.0);
                    let galley = ui.painter().layout_no_wrap(icon.text().to_owned(), egui::FontId::new(17.0, if hit.icon.as_deref().is_some_and(|i| !i.starts_with("ms:")) { egui::FontFamily::Proportional } else { ICON_DESCRIPTION.font_family() }), p.muted);
                    ui.painter().galley(pos2(row.left() + 12.0, row.top() + 9.0), galley, p.muted);
                    let title = if hit.title.is_empty() { "Untitled" } else { &hit.title };
                    ui.painter().text(pos2(row.left() + 40.0, row.top() + 18.0), Align2::LEFT_CENTER, title, font(14.5), p.text);
                    if !hit.snippet.is_empty() {
                        let mut job = egui::text::LayoutJob::default();
                        for part in &hit.snippet {
                            let fmt = egui::TextFormat {
                                font_id: font(12.5),
                                color: if part.hit { p.text } else { p.muted },
                                background: if part.hit { p.selection } else { egui::Color32::TRANSPARENT },
                                ..Default::default()
                            };
                            job.append(&part.text, 0.0, fmt);
                        }
                        job.wrap.max_width = row.width() - 52.0;
                        job.wrap.max_rows = 1;
                        let g = ui.fonts_mut(|f| f.layout_job(job));
                        ui.painter().galley(pos2(row.left() + 40.0, row.top() + 30.0), g, p.muted);
                    }
                    if resp.clicked() {
                        open = Some(hit.id);
                    }
                }
                ui.add_space(6.0);
            });
        });
    });
    if let Some(id) = open {
        st.ui.search = None;
        st.open_page(id);
    } else if close {
        st.ui.search = None;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn query_encoding() {
        assert_eq!(super::encode_query("운동 log"), "%EC%9A%B4%EB%8F%99%20log");
    }
}
