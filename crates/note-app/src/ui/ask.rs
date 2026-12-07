//! Ask AI: a panel beside the page for questions about it, answered by Claude or Gemini.
//! An answer goes into the page with one click.

use egui::{Align, CornerRadius, Frame, Id as EguiId, Key, Layout, Margin, Modifiers, RichText, ScrollArea, TextEdit, Ui, vec2};
use egui_material_icons::icons::*;
use note_core::doc::parse;

use crate::ai::{self, Tier, Turn};
use crate::app::{Route, State};
use crate::editor::Cmd;
use crate::theme::{bold, font};
use crate::ui::widgets::icon_button;

#[derive(Default)]
pub struct AskPanel {
    pub open: bool,
    pub input: String,
    pub chat: Vec<Exchange>,
    /// The request under way; answers to an earlier one (before "New chat") are dropped.
    waiting: Option<u64>,
    requests: u64,
    focus: bool,
    /// The block the caret was last in: answers go in after it.
    last_block: Option<(note_core::api::Id, String)>,
}

/// A question and its answer.
pub struct Exchange {
    pub question: String,
    /// `None` while waiting.
    pub answer: Option<Result<String, String>>,
    pub model: String,
}

const EXAMPLES: [&str; 3] = ["Summarise this page", "What's missing or unclear here?", "Make a study plan from this page"];

pub fn toggle(st: &mut State) {
    let panel = &mut st.ui.ask;
    panel.open = !panel.open;
    panel.focus = panel.open;
}

/// Opens the panel with `text` quoted, to ask about it.
pub fn ask_about(st: &mut State, text: &str) {
    let quoted: Vec<String> = text.lines().map(|l| format!("> {l}")).collect();
    let panel = &mut st.ui.ask;
    panel.open = true;
    panel.input = format!("{}\n\n", quoted.join("\n"));
    panel.focus = true;
}

/// Sends the question typed, with the open page and the chat so far.
pub fn send(st: &mut State) {
    let question = st.ui.ask.input.trim().to_owned();
    if question.is_empty() || st.ui.ask.waiting.is_some() {
        return;
    }
    let (title, page) = match (&st.route, st.editor.as_ref()) {
        (Route::Page(id), Some(ed)) if ed.page_id == *id && ed.synced => (st.page_title(*id), ed.markdown()),
        _ => (String::new(), String::new()),
    };
    let mut turns = Vec::new();
    for e in &st.ui.ask.chat {
        if let Some(Ok(answer)) = &e.answer {
            turns.push(Turn::user(&e.question));
            turns.push(Turn::assistant(answer));
        }
    }
    turns.push(Turn::user(&question));
    let model = st.prefs.ai.model(Tier::Main);
    let panel = &mut st.ui.ask;
    panel.input.clear();
    panel.chat.push(Exchange { question, answer: None, model });
    panel.requests += 1;
    let request = panel.requests;
    panel.waiting = Some(request);
    let index = panel.chat.len() - 1;
    let req = ai::Request { effort: "medium", cache: true, ..st.prefs.ai.request(Tier::Main, ai::ask_system(&title, &page), turns, 16_000) };
    st.ai_request(req, move |st, res| {
        let panel = &mut st.ui.ask;
        if panel.waiting != Some(request) {
            return;
        }
        panel.waiting = None;
        if let Some(e) = panel.chat.get_mut(index) {
            e.answer = Some(res.map(|r| r.text.trim().to_owned()));
        }
    });
}

/// Puts an answer into the open page, after the block the caret was last in (or at the end).
fn insert(st: &mut State, text: &str) {
    let last = st.ui.ask.last_block.clone();
    let Some(ed) = st.editor.as_mut() else { return };
    if !ed.can_edit() {
        st.error("You can't edit this page.");
        return;
    }
    let blocks = parse::markdown_to_blocks(text);
    let after = last.filter(|(page, block)| *page == ed.page_id && ed.row(block).is_some()).map(|(_, b)| b).or_else(|| ed.rows.last().map(|r| r.block.id.clone()));
    ed.cmds.push(Cmd::InsertAfter { after, blocks, focus: false });
    st.toast("Added to the page");
}

/// The panel, on the right of a page (call before the page itself).
pub fn show(ui: &mut Ui, st: &mut State) {
    if let Some(ed) = st.editor.as_ref()
        && let Some((target, _, _)) = &ed.caret
    {
        st.ui.ask.last_block = Some((ed.page_id, target.block.clone()));
    }
    if !st.ui.ask.open || !matches!(st.route, Route::Page(_)) {
        return;
    }
    let p = st.palette;
    egui::Panel::right("ask-ai")
        .resizable(true)
        .default_size(360.0)
        .min_size(280.0)
        .max_size(640.0)
        .frame(Frame::new().fill(p.sidebar).inner_margin(Margin::symmetric(12, 10)))
        .show(ui, |ui| body(ui, st));
}

fn body(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    ui.horizontal(|ui| {
        ui.label(RichText::new(ICON_AUTO_AWESOME.codepoint).size(18.0).color(p.link));
        ui.label(RichText::new("Ask AI").font(bold(15.0)).color(p.text));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icon_button(ui, ICON_CLOSE, "Close  ⌘J", &p).clicked() {
                st.ui.ask.open = false;
            }
            if icon_button(ui, ICON_EDIT_SQUARE, "New chat", &p).clicked() {
                st.ui.ask.chat.clear();
                st.ui.ask.waiting = None;
                st.ui.ask.focus = true;
            }
        });
    });
    let provider = st.prefs.ai.provider;
    let month = st.prefs.ai.month_total(&ai::this_month());
    let meter = ui
        .add(egui::Label::new(RichText::new(format!("{} · {}\nThis month: {}", provider.label(), st.prefs.ai.model(Tier::Main), ai::usage_line(&month))).font(font(12.0)).color(p.muted)).sense(egui::Sense::click()))
        .on_hover_text("Usage and settings");
    if meter.clicked() {
        open_settings(st);
    }
    ui.add_space(6.0);

    if !st.ai_ready() {
        ui.add_space(20.0);
        ui.label(RichText::new(format!("Add {} to a .env file to ask {}.", provider.key_var(), provider.label())).color(p.text));
        ui.add_space(4.0);
        ui.label(RichText::new(format!("Notes reads it from {} or the folder it runs from; the key stays on this computer.", crate::prefs::home().join(".env").display())).font(font(12.5)).color(p.muted));
        ui.add_space(10.0);
        if ui.button("AI settings").clicked() {
            open_settings(st);
        }
        return;
    }

    // The chat, above the question box.
    let input_h = 118.0;
    let chat_h = (ui.available_height() - input_h).max(80.0);
    let mut use_answer: Option<(bool, String)> = None;
    let mut retry = false;
    ScrollArea::vertical().id_salt("ask-chat").max_height(chat_h).auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if st.ui.ask.chat.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new("Ask about the open page, for example:").color(p.muted));
            ui.add_space(4.0);
            for example in EXAMPLES {
                if ui.add(egui::Button::new(RichText::new(example).color(p.text)).frame_when_inactive(false)).clicked() {
                    st.ui.ask.input = example.to_owned();
                    st.ui.ask.focus = true;
                }
            }
        }
        let last = st.ui.ask.chat.len().saturating_sub(1);
        for (k, e) in st.ui.ask.chat.iter().enumerate() {
            ui.add_space(6.0);
            Frame::new().fill(p.hover).corner_radius(CornerRadius::same(8)).inner_margin(Margin::symmetric(10, 7)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(egui::Label::new(RichText::new(&e.question).color(p.text)).wrap());
            });
            ui.add_space(4.0);
            match &e.answer {
                None => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new("Thinking…").color(p.muted));
                    });
                }
                Some(Err(message)) => {
                    ui.add(egui::Label::new(RichText::new(message).color(p.danger)).wrap());
                    if k == last && ui.button("Try again").clicked() {
                        retry = true;
                    }
                }
                Some(Ok(answer)) => {
                    ui.add(egui::Label::new(RichText::new(answer).color(p.text)).wrap().selectable(true));
                    ui.horizontal(|ui| {
                        if ui.small_button(format!("{}  Add to page", ICON_ADD.codepoint)).on_hover_text("After the block you were in").clicked() {
                            use_answer = Some((true, answer.clone()));
                        }
                        if ui.small_button(format!("{}  Copy", ICON_CONTENT_COPY.codepoint)).clicked() {
                            use_answer = Some((false, answer.clone()));
                        }
                    });
                }
            }
        }
    });
    match use_answer {
        Some((true, text)) => insert(st, &text),
        Some((false, text)) => {
            ui.ctx().copy_text(text);
            st.toast("Copied");
        }
        None => {}
    }
    if retry && let Some(e) = st.ui.ask.chat.pop() {
        st.ui.ask.input = e.question;
        send(st);
    }

    // The question box: Enter sends, ⇧Enter starts a new line.
    ui.add_space(6.0);
    let input_id = EguiId::unique("ask-input");
    let enter = ui.memory(|m| m.has_focus(input_id)) && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
    let waiting = st.ui.ask.waiting.is_some();
    let resp = ui.add(TextEdit::multiline(&mut st.ui.ask.input).id(input_id).hint_text("Ask about this page…").desired_rows(3).desired_width(f32::INFINITY));
    if std::mem::take(&mut st.ui.ask.focus) {
        resp.request_focus();
    }
    ui.add_space(4.0);
    let can_send = !waiting && !st.ui.ask.input.trim().is_empty();
    let clicked = ui
        .with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_enabled(can_send, egui::Button::new(RichText::new(format!("Send  {}", ICON_ARROW_UPWARD.codepoint))).min_size(vec2(0.0, 26.0))).clicked()
        })
        .inner;
    if (enter || clicked) && can_send {
        send(st);
    }
}

fn open_settings(st: &mut State) {
    st.ui.settings.section = crate::ui::settings::Section::Ai;
    st.navigate(Route::Settings);
}
