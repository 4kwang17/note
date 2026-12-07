//! The quiz block when it isn't being edited: the question as a card, answered in place and
//! checked with the study site's grading ([`note_core::quiz`]). Answers belong to the open
//! page (they aren't saved), like toggles left open.

use std::ops::Range;

use egui::{Align, Align2, Color32, CornerRadius, Frame, Id as EguiId, Layout, Margin, Rect, RichText as Label, Sense, Stroke, Ui, vec2};
use egui_material_icons::icons::*;
use note_core::doc::{BlockType, NewBlock};
use note_core::quiz::{self, Kind, Question, Response};
use note_core::rich::{Marks, RichText};

use super::layout::{self, TextStyle};
use crate::theme::{Palette, bold, font};
use crate::ui::widgets;

/// Answers to one quiz block.
#[derive(Default)]
pub struct QuizState {
    /// The question these answers are for: a changed question starts over.
    source: String,
    /// Character ranges of the question and choices in the spoken card, in source order.
    speech_parts: Vec<Range<usize>>,
    reading: Option<Range<usize>>,
    pub(super) reading_rects: Vec<Rect>,
    /// How many times it was started over (each round shuffles anew).
    round: u64,
    chosen: Vec<usize>,
    truth: Option<bool>,
    typed: String,
    /// Choices in the order shown.
    choice_order: Vec<usize>,
    /// Steps as arranged.
    seq: Vec<usize>,
    /// Right-hand sides of pairs in the order offered.
    right_order: Vec<usize>,
    picks: Vec<Option<usize>>,
    /// Checked: whether it was right.
    result: Option<bool>,
}

impl QuizState {
    fn start(&mut self, q: &Question, id: &str, source: &str) {
        let round = if self.source == source { self.round + 1 } else { 0 };
        *self = QuizState { source: source.to_owned(), round, ..Default::default() };
        let mut rng = Rng::new(id, round);
        self.choice_order = rng.shuffled(q.choices.len());
        self.right_order = rng.shuffled(q.pairs.len());
        self.picks = vec![None; q.pairs.len()];
        // Steps never start in the right order.
        self.seq = (0..q.steps.len()).collect();
        for _ in 0..20 {
            self.seq = rng.shuffled(q.steps.len());
            if q.steps.len() < 2 || self.seq.iter().enumerate().any(|(i, v)| i != *v) {
                break;
            }
        }
    }

    fn selection(&self, part: usize) -> Option<Range<usize>> {
        let read = self.reading.as_ref()?;
        let span = self.speech_parts.get(part)?;
        let local = read.start.max(span.start).saturating_sub(span.start)..read.end.min(span.end).saturating_sub(span.start);
        (!local.is_empty()).then_some(local)
    }

    fn response(&self, q: &Question) -> Response {
        match q.kind {
            Kind::Mcq | Kind::Multi => Response::Choices(self.chosen.clone()),
            Kind::Tf => self.truth.map_or(Response::Choices(Vec::new()), Response::Truth),
            Kind::Num | Kind::Fill => Response::Text(self.typed.clone()),
            Kind::Order => Response::Order(self.seq.clone()),
            Kind::Match => Response::Match(self.picks.clone()),
        }
    }
}

/// A small deterministic shuffler: the same block shows the same order until started over.
struct Rng(u64);

impl Rng {
    fn new(id: &str, round: u64) -> Rng {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in id.bytes().chain(round.to_le_bytes()) {
            h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
        }
        Rng(h | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn shuffled(&mut self, n: usize) -> Vec<usize> {
        let mut v: Vec<usize> = (0..n).collect();
        for i in (1..n).rev() {
            let j = (self.next() % (i as u64 + 1)) as usize;
            v.swap(i, j);
        }
        v
    }
}

/// Green and red for right and wrong, as the study site's.
fn good(p: &Palette) -> Color32 {
    if p.dark { Color32::from_rgb(74, 222, 128) } else { Color32::from_rgb(22, 163, 74) }
}

fn bad(p: &Palette) -> Color32 {
    if p.dark { Color32::from_rgb(248, 113, 113) } else { Color32::from_rgb(220, 38, 38) }
}

const LETTERS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";

/// The card for a question; `number` counts quiz blocks on the page. Returns whether the
/// pencil (edit the question's text) was clicked.
#[expect(clippy::too_many_arguments, reason = "the question (id, question, source, number), its state, what's read aloud, and how it's drawn (width, editable, palette)")]
pub fn show(ui: &mut Ui, id: &str, question: &Question, source: &str, number: usize, state: &mut QuizState, reading: Option<Range<usize>>, width: f32, editable: bool, p: &Palette) -> bool {
    if state.source != source || (state.choice_order.len() != question.choices.len()) {
        state.start(question, id, source);
    }
    state.reading = reading;
    state.reading_rects.clear();
    if state.reading.is_some() && state.speech_parts.is_empty() {
        state.speech_parts = narration(question, id, source, Some(state)).1;
    }
    let mut edit = false;
    let card = p.card;
    // The block's row lays out sideways; the card goes down.
    Frame::new().fill(card).stroke(Stroke::new(1.0, p.border)).corner_radius(CornerRadius::same(12)).inner_margin(Margin::symmetric(18, 16)).show(ui, |ui| ui.vertical(|ui| {
        let inner = width - 36.0;
        ui.set_width(inner);
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.horizontal(|ui| {
            ui.label(Label::new(format!("Q{number}")).font(bold(13.0)).color(p.accent));
            ui.label(Label::new(question.kind.label()).font(font(12.5)).color(p.muted));
            if editable {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    edit = widgets::icon_button(ui, ICON_EDIT, "Edit the question", p).clicked();
                });
            }
        });
        markdown_reading(ui, &question.stem, inner, 15.5, p, state.selection(0), &mut state.reading_rects);
        ui.add_space(4.0);
        answer_ui(ui, id, question, state, inner, p);
        ui.add_space(4.0);
        match state.result {
            None => {
                let ready = quiz::answered(question, &state.response(question));
                ui.horizontal(|ui| {
                    if check_button(ui, p, ready).clicked() {
                        state.result = Some(quiz::grade(question, &state.response(question)));
                    }
                    if !ready {
                        ui.label(Label::new(if matches!(question.kind, Kind::Num | Kind::Fill) { "Type your answer" } else { "Choose your answer" }).font(font(12.5)).color(p.faint));
                    }
                });
            }
            Some(right) => feedback(ui, id, question, state, right, inner, p),
        }
    }));
    edit
}

/// The field a numeric or short answer is typed in.
pub fn answer_field(block: &str) -> EguiId {
    EguiId::unique(("quiz-answer", block))
}

/// "Check", in the accent colour.
fn check_button(ui: &mut Ui, p: &Palette, enabled: bool) -> egui::Response {
    let fg = if !enabled {
        p.muted
    } else if p.accent.intensity() > 0.6 {
        Color32::BLACK
    } else {
        Color32::WHITE
    };
    let fill = if enabled { p.accent } else { p.code_bg };
    ui.add_enabled(enabled, egui::Button::new(Label::new("Check").font(font(14.0)).color(fg)).fill(fill).min_size(vec2(84.0, 32.0)))
}

/// Right or wrong, the answer when wrong, the explanation, and "Try again".
fn feedback(ui: &mut Ui, id: &str, q: &Question, state: &mut QuizState, right: bool, width: f32, p: &Palette) {
    let color = if right { good(p) } else { bad(p) };
    let fill = p.card.lerp_to_gamma(color, if p.dark { 0.14 } else { 0.07 });
    Frame::new().fill(fill).stroke(Stroke::new(1.0, p.border.lerp_to_gamma(color, 0.35))).corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(14, 12)).show(ui, |ui| {
        ui.set_width(width - 28.0);
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.horizontal(|ui| {
            let (glyph, text) = if right { (ICON_CHECK_CIRCLE, "Correct") } else { (ICON_CANCEL, "Not quite") };
            ui.label(Label::new(glyph.codepoint).font(egui::FontId::new(18.0, glyph.font_family())).color(color));
            ui.label(Label::new(text).font(bold(14.5)).color(color));
        });
        if !right && !matches!(q.kind, Kind::Mcq | Kind::Multi | Kind::Order | Kind::Match) {
            markdown(ui, &format!("**Answer:** {}", quiz::answer_text(q)), width - 28.0, 14.5, p);
        }
        if !q.explanation.is_empty() {
            markdown(ui, &q.explanation, width - 28.0, 14.5, p);
        }
    });
    if ui.button(Label::new(format!("{}  Try again", ICON_REFRESH.codepoint)).font(font(13.5))).clicked() {
        let source = state.source.clone();
        state.start(q, id, &source);
    }
}

/// Where the answer goes, by kind; after checking, it shows what was right.
fn answer_ui(ui: &mut Ui, id: &str, q: &Question, state: &mut QuizState, width: f32, p: &Palette) {
    let done = state.result.is_some();
    match q.kind {
        Kind::Mcq | Kind::Multi => {
            let multi = q.kind == Kind::Multi;
            for (k, &c) in state.choice_order.clone().iter().enumerate() {
                let chosen = state.chosen.contains(&c);
                let mark = Mark::new(chosen, done.then_some(q.choices[c].correct));
                let selection = state.selection(c + 1);
                let letter_read = state.reading.as_ref().is_some_and(|r| {
                    let start = state.speech_parts[c + 1].start;
                    r.start < start && r.end > start.saturating_sub(3)
                });
                if option_row(ui, (id, "choice", c), LETTERS.chars().nth(k), &q.choices[c].text, mark, multi, width, p, selection, letter_read, &mut state.reading_rects) && !done {
                    if multi {
                        if chosen {
                            state.chosen.retain(|x| *x != c);
                        } else {
                            state.chosen.push(c);
                        }
                    } else {
                        state.chosen = vec![c];
                    }
                }
            }
        }
        Kind::Tf => {
            for (k, value) in [true, false].into_iter().enumerate() {
                let mark = Mark::new(state.truth == Some(value), done.then_some(q.truth == Some(value)));
                if option_row(ui, (id, "truth", k), None, if value { "True" } else { "False" }, mark, false, width, p, None, false, &mut state.reading_rects) && !done {
                    state.truth = Some(value);
                }
            }
        }
        Kind::Num | Kind::Fill => {
            ui.horizontal(|ui| {
                let field = egui::TextEdit::singleline(&mut state.typed).id(answer_field(id)).hint_text("Your answer").desired_width(240.0).margin(Margin::symmetric(10, 7));
                let resp = ui.add_enabled(!done, field);
                if let Some(n) = q.number.as_ref().filter(|n| !n.unit.is_empty()) {
                    ui.label(Label::new(&n.unit).color(p.muted));
                }
                // Enter checks.
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && quiz::answered(q, &state.response(q)) {
                    state.result = Some(quiz::grade(q, &state.response(q)));
                }
            });
        }
        Kind::Order => {
            let n = state.seq.len();
            for pos in 0..n {
                let step = state.seq[pos];
                let mark = done.then_some(step == pos);
                ui.horizontal(|ui| {
                    let row = Frame::new().stroke(Stroke::new(1.0, mark.map_or(p.border, |ok| if ok { good(p) } else { bad(p) }))).corner_radius(CornerRadius::same(8)).inner_margin(Margin::symmetric(10, 6));
                    row.show(ui, |ui| {
                        ui.set_width(width - 90.0);
                        ui.horizontal(|ui| {
                            ui.label(Label::new(format!("{}.", pos + 1)).font(bold(14.0)).color(p.muted));
                            markdown(ui, &q.steps[step], width - 130.0, 14.5, p);
                        });
                    });
                    if !done {
                        if pos > 0 && widgets::icon_button(ui, ICON_ARROW_UPWARD, "Move up", p).clicked() {
                            state.seq.swap(pos, pos - 1);
                        }
                        if pos + 1 < n && widgets::icon_button(ui, ICON_ARROW_DOWNWARD, "Move down", p).clicked() {
                            state.seq.swap(pos, pos + 1);
                        }
                    }
                });
            }
        }
        Kind::Match => {
            let half = (width - 40.0) / 2.0;
            for (l, (left, _)) in q.pairs.iter().enumerate() {
                let mark = done.then(|| state.picks[l] == Some(l));
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(vec2(half, 0.0), Layout::top_down(Align::Min), |ui| {
                        ui.set_width(half);
                        markdown(ui, left, half, 14.5, p);
                    });
                    ui.label(Label::new("→").color(p.muted));
                    let picked = state.picks[l].map(|r| plain(&q.pairs[r].1)).unwrap_or_else(|| "Choose…".into());
                    ui.add_enabled_ui(!done, |ui| {
                        egui::ComboBox::from_id_salt((id, "match", l)).selected_text(picked).width(half - 20.0).show_ui(ui, |ui| {
                            for &r in &state.right_order {
                                ui.selectable_value(&mut state.picks[l], Some(r), plain(&q.pairs[r].1));
                            }
                        });
                    });
                    if let Some(ok) = mark {
                        let glyph = if ok { ICON_CHECK } else { ICON_CLOSE };
                        ui.label(Label::new(glyph.codepoint).font(egui::FontId::new(16.0, glyph.font_family())).color(if ok { good(p) } else { bad(p) }));
                    }
                });
            }
            if done && state.result == Some(false) {
                ui.label(Label::new("Right pairs").font(bold(13.0)).color(p.muted));
                for (left, right) in &q.pairs {
                    markdown(ui, &format!("{left} → {right}"), width, 14.0, p);
                }
            }
        }
    }
}

/// A choice as a bordered row: radio or box, letter, text. `mark`, once checked: (this
/// option is right, it was chosen). Returns whether it was clicked.
/// A choice as shown: open to pick before the answer is checked, then marked.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mark {
    Open,
    Picked,
    /// Correct and picked.
    Right,
    /// Correct, not picked.
    Missed,
    /// Picked, not correct.
    Wrong,
    /// Neither picked nor correct.
    Other,
}

impl Mark {
    fn new(chosen: bool, correct: Option<bool>) -> Mark {
        match (correct, chosen) {
            (None, false) => Mark::Open,
            (None, true) => Mark::Picked,
            (Some(true), true) => Mark::Right,
            (Some(true), false) => Mark::Missed,
            (Some(false), true) => Mark::Wrong,
            (Some(false), false) => Mark::Other,
        }
    }

    fn chosen(self) -> bool {
        matches!(self, Mark::Picked | Mark::Right | Mark::Wrong)
    }
}

#[expect(clippy::too_many_arguments, reason = "a choice's look (key, letter, text, mark, kind, width, palette) and its reading aloud (selection, letter read, rects)")]
fn option_row(ui: &mut Ui, key: impl std::hash::Hash + std::fmt::Debug, letter: Option<char>, text: &str, mark: Mark, multi: bool, width: f32, p: &Palette, selection: Option<Range<usize>>, letter_read: bool, rects: &mut Vec<Rect>) -> bool {
    let chosen = mark.chosen();
    let (stroke, fill) = match mark {
        Mark::Right | Mark::Missed => (good(p), Some(good(p))),
        Mark::Wrong => (bad(p), Some(bad(p))),
        Mark::Picked => (p.accent, Some(p.accent)),
        Mark::Open | Mark::Other => (p.border, None),
    };
    let base = p.card;
    let bg = fill.map_or(base, |c| base.lerp_to_gamma(c, if p.dark { 0.16 } else { 0.07 }));
    let bg_shape = ui.painter().add(egui::Shape::Noop);
    let resp = Frame::new().inner_margin(Margin::symmetric(12, 9)).show(ui, |ui| {
        ui.set_width(width - 24.0);
        ui.horizontal_top(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(18.0, 20.0), Sense::hover());
            let c = r.center();
            let on = match mark {
                Mark::Open => p.muted,
                Mark::Picked => p.accent,
                _ => fill.unwrap_or(p.faint),
            };
            if multi {
                let b = Rect::from_center_size(c, vec2(15.0, 15.0));
                if chosen {
                    ui.painter().rect_filled(b, CornerRadius::same(4), on);
                    ui.painter().text(c, Align2::CENTER_CENTER, ICON_CHECK.codepoint, egui::FontId::new(12.0, ICON_CHECK.font_family()), Color32::WHITE);
                } else {
                    ui.painter().rect_stroke(b, CornerRadius::same(4), Stroke::new(1.4, on), egui::StrokeKind::Inside);
                }
            } else {
                ui.painter().circle_stroke(c, 7.5, Stroke::new(1.4, on));
                if chosen {
                    ui.painter().circle_filled(c, 4.0, on);
                }
            }
            if let Some(l) = letter {
                let resp = ui.label(Label::new(l.to_string()).font(bold(13.5)).color(p.muted));
                if letter_read { rects.push(resp.rect); }
            }
            markdown_reading(ui, text, width - 90.0, 15.0, p, selection, rects);
        });
    });
    let rect = resp.response.rect;
    ui.painter().set(bg_shape, egui::Shape::rect_filled(rect, CornerRadius::same(8), bg));
    ui.painter().rect_stroke(rect, CornerRadius::same(8), Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
    let click = ui.interact(rect, EguiId::unique(key), Sense::click());
    if matches!(mark, Mark::Open | Mark::Picked) {
        if click.hovered() && mark == Mark::Open {
            ui.painter().rect_filled(rect, CornerRadius::same(8), p.hover);
        }
        click.clone().on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    click.clicked()
}

/// A stretch of text as read aloud: words, an inline equation (as shown, and its LaTeX), or a
/// choice's letter, which takes the language of the words after it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Piece {
    Text(String),
    Math(String, String),
    Label(String),
}

impl Piece {
    pub(crate) fn shown(&self) -> &str {
        match self {
            Piece::Text(text) | Piece::Math(text, _) | Piece::Label(text) => text,
        }
    }
}

/// Markdown as plain text in pieces, its equations shown as Unicode.
fn plain_pieces(md: &str) -> Vec<Piece> {
    let mut out = Vec::new();
    for (k, b) in note_core::doc::parse::markdown_to_blocks(md).iter().enumerate() {
        if k > 0 {
            out.push(Piece::Text(" ".into()));
        }
        out.extend(b.text.segments().map(|s| if s.marks.math { Piece::Math(note_core::math::latex_to_unicode(s.text), s.text.to_owned()) } else { Piece::Text(s.text.to_owned()) }));
    }
    out
}

/// Markdown as plain text, for a dropdown.
fn plain(md: &str) -> String {
    plain_pieces(md).iter().map(Piece::shown).collect()
}

/// The question and labelled choices as spoken, with the displayed text's char ranges.
pub(crate) fn narration(q: &Question, id: &str, source: &str, state: Option<&QuizState>) -> (String, Vec<Range<usize>>) {
    let (pieces, parts) = narration_pieces(q, id, source, state);
    (pieces.iter().map(Piece::shown).collect(), parts)
}

/// [`narration`] in pieces, so its equations can be read in words.
pub(crate) fn narration_pieces(q: &Question, id: &str, source: &str, state: Option<&QuizState>) -> (Vec<Piece>, Vec<Range<usize>>) {
    let count = |pieces: &[Piece]| pieces.iter().map(|p| p.shown().chars().count()).sum::<usize>();
    let mut text = plain_pieces(&q.stem);
    let mut end = count(&text);
    let mut parts = vec![0..0; q.choices.len() + 1];
    parts[0] = 0..end;
    // A card below the viewport may not have been drawn yet. Its first shuffle is deterministic.
    let first;
    let order = if let Some(state) = state.filter(|s| s.source == source) { &state.choice_order } else {
        first = Rng::new(id, 0).shuffled(q.choices.len());
        &first
    };
    for (k, &c) in order.iter().enumerate() {
        let choice = plain_pieces(&q.choices[c].text);
        let start = end + 4; // newline, letter, colon, space
        end = start + count(&choice);
        parts[c + 1] = start..end;
        text.push(Piece::Text("\n".into()));
        text.push(Piece::Label(format!("{}: ", LETTERS.chars().nth(k).unwrap_or('?'))));
        text.extend(choice);
        text.push(Piece::Text(".".into()));
        end += 1;
    }
    (text, parts)
}

/// When editing a card, highlight the same words in its Markdown source. Generated choice
/// letters and speech spanning markup fall back to that choice or question.
pub(super) fn source_range(id: &str, source: &str, state: Option<&QuizState>, read: Range<usize>) -> Option<Range<usize>> {
    let q = quiz::parse(source).ok()?;
    let (text, parts) = narration(&q, id, source, state);
    let mut cursor = source.find(source.lines().find(|l| !l.trim().is_empty())?)?;
    cursor += source[cursor..].find('\n')? + 1;
    for (part, md) in parts.into_iter().zip(std::iter::once(&q.stem).chain(q.choices.iter().map(|c| &c.text))) {
        let mut start = None;
        for line in md.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let at = cursor + source[cursor..].find(line)?;
            start.get_or_insert(at);
            cursor = at + line.len();
        }
        if read.start >= part.end || read.end <= part.start.saturating_sub(3) { continue; }
        let start = start?;
        let raw = &source[start..cursor];
        let begin = read.start.max(part.start);
        let phrase: String = text.chars().skip(begin).take(read.end.min(part.end).saturating_sub(begin)).collect();
        let before: String = text.chars().skip(part.start).take(begin - part.start).collect();
        let span = if !phrase.is_empty() && let Some((at, _)) = raw.match_indices(&phrase).nth(before.matches(&phrase).count()) {
            start + at..start + at + phrase.len()
        } else { start..cursor };
        return Some(source[..span.start].chars().count()..source[..span.end].chars().count());
    }
    None
}

/// Inline equations as Unicode text (`x^2` → `x²`), set like the words around them.
fn shown(rich: &RichText) -> RichText {
    RichText::from_segments(rich.segments().map(|s| {
        if s.marks.math {
            (note_core::math::latex_to_unicode(s.text), Marks { math: false, ..s.marks.clone() })
        } else {
            (s.text.to_owned(), s.marks.clone())
        }
    }))
}

/// Markdown read only: paragraphs, lists, code, equations and tables, in the editor's look.
pub fn markdown(ui: &mut Ui, md: &str, width: f32, size: f32, p: &Palette) {
    markdown_reading(ui, md, width, size, p, None, &mut Vec::new());
}

fn markdown_reading(ui: &mut Ui, md: &str, width: f32, size: f32, p: &Palette, selection: Option<Range<usize>>, rects: &mut Vec<Rect>) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        let blocks = note_core::doc::parse::markdown_to_blocks(md);
        blocks_ui(ui, &blocks, width, size, p, selection.as_ref(), rects);
    });
}

fn blocks_ui(ui: &mut Ui, blocks: &[NewBlock], width: f32, size: f32, p: &Palette, selection: Option<&Range<usize>>, rects: &mut Vec<Rect>) {
    let style = TextStyle { size, bold: false, mono: false, color: p.text, strike: false, line_height: 1.5 };
    let mut number = 0;
    let mut offset = 0;
    for b in blocks {
        let mut label = |ui: &mut Ui, g: std::sync::Arc<egui::Galley>| {
            let resp = ui.label(g.clone());
            if let Some(range) = selection {
                let len = g.text().chars().count();
                let local = range.start.saturating_sub(offset)..range.end.saturating_sub(offset).min(len);
                if !local.is_empty() { rects.extend(super::view::range_rects(&g, resp.rect.min, local)); }
            }
        };
        number = if b.kind == BlockType::Numbered { number + 1 } else { 0 };
        match b.kind {
            BlockType::Code => {
                Frame::new().fill(p.code_bg).corner_radius(CornerRadius::same(8)).inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
                    ui.set_width(width - 24.0);
                    let code = TextStyle { size: 13.0, mono: true, ..style };
                    let g = layout::layout_code(ui, b.text.as_str(), &b.props.language, &code, width - 24.0, &[], p);
                    label(ui, g);
                });
            }
            BlockType::Equation => {
                let resp = ui.vertical_centered(|ui| super::math::show(ui, b.text.as_str(), size + 2.0, p.text));
                if selection.is_some_and(|r| r.start < offset + b.text.char_len() && r.end > offset) { rects.push(resp.response.rect); }
            }
            BlockType::Table => {
                egui::Grid::new(ui.next_auto_id()).striped(true).spacing(vec2(14.0, 6.0)).show(ui, |ui| {
                    let cols = b.rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
                    for (r, row) in b.rows.iter().enumerate() {
                        for cell in row {
                            let s = TextStyle { bold: r == 0 && b.props.header, ..style };
                            ui.label(layout::layout(ui, &shown(cell), &s, p, (width / cols as f32).max(80.0)));
                        }
                        ui.end_row();
                    }
                });
            }
            BlockType::Divider => {
                ui.separator();
            }
            BlockType::Image | BlockType::File | BlockType::Subpage => {}
            BlockType::Bullet | BlockType::Numbered | BlockType::Todo | BlockType::Toggle => {
                ui.horizontal_top(|ui| {
                    let marker = match b.kind {
                        BlockType::Numbered => format!("{number}."),
                        BlockType::Todo => (if b.props.checked { "☑" } else { "☐" }).into(),
                        _ => "•".into(),
                    };
                    ui.allocate_ui_with_layout(vec2(18.0, 0.0), Layout::top_down(Align::Max), |ui| ui.label(Label::new(marker).size(size).color(p.muted)));
                    ui.vertical(|ui| {
                        label(ui, layout::layout(ui, &shown(&b.text), &style, p, width - 26.0));
                        blocks_ui(ui, &b.children, width - 26.0, size, p, None, &mut Vec::new());
                    });
                });
            }
            _ => {
                let s = TextStyle { bold: b.kind == BlockType::Heading, ..style };
                label(ui, layout::layout(ui, &shown(&b.text), &s, p, width));
            }
        }
        if selection.is_some() { offset += shown(&b.text).char_len() + 1; }
        if !b.children.is_empty() && !matches!(b.kind, BlockType::Bullet | BlockType::Numbered | BlockType::Todo | BlockType::Toggle) {
            ui.horizontal_top(|ui| {
                ui.add_space(18.0);
                ui.vertical(|ui| blocks_ui(ui, &b.children, width - 18.0, size, p, None, &mut Vec::new()));
            });
        }
    }
}
