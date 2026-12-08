//! Drawing the editor and turning input into edits.

use std::collections::HashMap;

use egui::text::{CCursor, CCursorRange};
use egui::text_edit::TextEditState;
use egui::{Align2, Color32, CornerRadius, EventFilter, Frame, Id as EguiId, Key, KeyboardShortcut, Margin, Modifiers, Pos2, Rect, Response, Sense, Stroke, TextEdit, Ui, Vec2, pos2, vec2};
use egui_material_icons::icons::*;
use note_core::api::{Id, Page};
use note_core::doc::{BlockProps, BlockType, CALLOUT_COLORS, CALLOUT_DEFAULT, NewBlock, Placement, ROOT, TextTarget, parse};
use note_core::rich::{MarkPatch, Marks, RichText, TEXT_COLORS};

use super::buffer::RichBuffer;
use super::layout::{TextStyle, layout_code, layout_with};
use super::{Cmd, CursorReq, Drag, DropAt, LinkPicker, PageEditor, Slash, SuggestionKind, SuggestionState, TableAxis};
use crate::ai::{Ask, REWRITES};
use crate::theme::{Palette, bold, font};
use crate::ui::images::{ImageCache, ImageState};

/// Width of the text column.
pub const COLUMN: f32 = 720.0;
const GUTTER: f32 = 52.0;
const MARKER: f32 = 26.0;
/// Between a list marker and its text.
const MARKER_GAP: f32 = 8.0;
/// One level in: blocks inside a list item start where its text does.
const INDENT: f32 = MARKER + MARKER_GAP;

/// What the editor needs from the app.
pub struct EditorCtx<'a> {
    pub palette: &'a Palette,
    pub pages: &'a HashMap<Id, Page>,
    pub images: &'a mut ImageCache,
    /// The open page's workspace allows creating pages here.
    pub can_create_pages: bool,
    /// A page dragged from the sidebar, and whether it was let go this frame.
    pub page_drag: Option<(Id, bool)>,
}

/// Things only the app can do, asked for by the editor.
#[derive(Debug)]
pub enum EditorEvent {
    OpenPage(Id),
    /// A `/page` block was inserted for this new page id.
    CreateSubpage(Id),
    /// `[[` → "Create page": make a page next to this one and link it.
    CreateLinkedPage { id: Id, title: String },
    /// A sub-page block was deleted: its page goes to the trash.
    TrashPage(Id),
    /// Undo or redo brought back (`true`) or took away these sub-page blocks.
    HistoryPages(Vec<(Id, bool)>),
    /// Pasted or duplicated sub-page blocks: (page, copy) to make.
    CopyPages(Vec<(Id, Id)>),
    /// The caret goes up to the page's title (at its end).
    FocusTitle,
    /// A page from the sidebar was dropped here: it becomes a sub-page, its block at `to`.
    DropPage { page: Id, to: Placement },
    /// Pick a file for an image or file block.
    PickFile { block: String, image: bool },
    /// Files dropped on the page.
    UploadFiles { after: Option<String>, files: Vec<(String, Vec<u8>)> },
    SaveAsset { asset: String, name: String },
    /// Open a file in the computer's app for it.
    OpenAsset { asset: String, name: String, editable: bool },
    OpenUrl(String),
    /// Fetch AI suggestion `id` (see [`PageEditor::suggestion_answered`]).
    Suggest { id: u64, ask: Ask },
    /// "Ask AI about this" on selected text: the Ask AI panel, with the text quoted.
    AskAbout(String),
    /// Something to tell the user.
    Toast(String),
}

struct SlashItem {
    title: &'static str,
    hint: &'static str,
    keys: &'static [&'static str],
    icon: egui_material_icons::MaterialIcon,
    action: SlashAction,
}

#[derive(Clone)]
enum SlashAction {
    Block(BlockType, u8),
    Subpage,
    PageLink,
    InlineEquation,
    /// AI writes what comes next.
    ContinueWriting,
}

fn slash_items() -> Vec<SlashItem> {
    use BlockType::*;
    vec![
        SlashItem { title: "Text", hint: "Plain text", keys: &["text", "paragraph", "plain", "본문", "텍스트"], icon: ICON_TEXT_FIELDS, action: SlashAction::Block(Paragraph, 0) },
        SlashItem { title: "Heading 1", hint: "Big section heading", keys: &["h1", "heading", "title", "제목"], icon: ICON_FORMAT_H1, action: SlashAction::Block(Heading, 1) },
        SlashItem { title: "Heading 2", hint: "Medium section heading", keys: &["h2", "heading", "subtitle", "제목"], icon: ICON_FORMAT_H2, action: SlashAction::Block(Heading, 2) },
        SlashItem { title: "Heading 3", hint: "Small section heading", keys: &["h3", "heading", "제목"], icon: ICON_FORMAT_H3, action: SlashAction::Block(Heading, 3) },
        SlashItem { title: "Bulleted list", hint: "A simple bulleted list", keys: &["bullet", "ul", "list", "-", "목록"], icon: ICON_FORMAT_LIST_BULLETED, action: SlashAction::Block(Bullet, 0) },
        SlashItem { title: "Numbered list", hint: "A list with numbering", keys: &["numbered", "ol", "1.", "list", "번호"], icon: ICON_FORMAT_LIST_NUMBERED, action: SlashAction::Block(Numbered, 0) },
        SlashItem { title: "To-do list", hint: "Track tasks with a checklist", keys: &["todo", "task", "checkbox", "[]", "할일", "체크"], icon: ICON_CHECK_BOX, action: SlashAction::Block(Todo, 0) },
        SlashItem { title: "Toggle list", hint: "Hide and show content inside", keys: &["toggle", "collapse", "토글"], icon: ICON_ARROW_RIGHT, action: SlashAction::Block(Toggle, 0) },
        SlashItem { title: "Quote", hint: "Capture a quote", keys: &["quote", "blockquote", "인용"], icon: ICON_FORMAT_QUOTE, action: SlashAction::Block(Quote, 0) },
        SlashItem { title: "Callout", hint: "Make writing stand out", keys: &["callout", "note", "tip", "콜아웃"], icon: ICON_LIGHTBULB, action: SlashAction::Block(Callout, 0) },
        SlashItem { title: "Code", hint: "Capture a code snippet", keys: &["code", "snippet", "```", "코드"], icon: ICON_CODE, action: SlashAction::Block(Code, 0) },
        SlashItem { title: "Divider", hint: "Visually divide blocks", keys: &["divider", "hr", "line", "---", "구분선"], icon: ICON_HORIZONTAL_RULE, action: SlashAction::Block(Divider, 0) },
        SlashItem { title: "Table", hint: "Rows and columns", keys: &["table", "grid", "표"], icon: ICON_TABLE, action: SlashAction::Block(Table, 0) },
        SlashItem { title: "Image", hint: "Upload an image", keys: &["image", "picture", "photo", "이미지", "사진"], icon: ICON_IMAGE, action: SlashAction::Block(Image, 0) },
        SlashItem { title: "File", hint: "Upload a file", keys: &["file", "upload", "attachment", "파일"], icon: ICON_ATTACH_FILE, action: SlashAction::Block(File, 0) },
        SlashItem { title: "Equation", hint: "A LaTeX block equation", keys: &["equation", "math", "latex", "formula", "수식"], icon: ICON_FUNCTIONS, action: SlashAction::Block(Equation, 0) },
        SlashItem { title: "Quiz", hint: "A question to answer and check", keys: &["quiz", "question", "test", "퀴즈", "문제"], icon: ICON_QUIZ, action: SlashAction::Block(Quiz, 0) },
        SlashItem { title: "Inline equation", hint: "LaTeX inside text", keys: &["ieq", "inline", "math", "latex", "$"], icon: ICON_SQUARE_FOOT, action: SlashAction::InlineEquation },
        SlashItem { title: "Page", hint: "A sub-page inside this page", keys: &["page", "subpage", "new", "페이지"], icon: ICON_DESCRIPTION, action: SlashAction::Subpage },
        SlashItem { title: "Link to page", hint: "Link another page", keys: &["link", "mention", "[[", "링크"], icon: ICON_LINK, action: SlashAction::PageLink },
    ]
}

/// The `/` menu's items matching `query`; "Continue writing" only when `ai_continue`.
fn slash_matches(query: &str, ai_continue: bool) -> Vec<SlashItem> {
    let q = query.trim().to_lowercase();
    let ai = SlashItem { title: "Continue writing", hint: "AI writes what comes next", keys: &["ai", "continue", "write", "계속", "続け"], icon: ICON_AUTO_AWESOME, action: SlashAction::ContinueWriting };
    slash_items()
        .into_iter()
        .chain(ai_continue.then_some(ai))
        .filter(|it| q.is_empty() || it.title.to_lowercase().contains(&q) || it.keys.iter().any(|k| k.starts_with(&q)))
        .collect()
}

/// Pages for the `[[` picker, best matches first.
fn page_matches<'a>(pages: &'a HashMap<Id, Page>, query: &str, exclude: Id) -> Vec<&'a Page> {
    let q = query.trim().to_lowercase();
    let mut list: Vec<(usize, &Page)> = pages
        .values()
        .filter(|p| p.is_live() && p.id != exclude)
        .filter_map(|p| {
            let t = p.display_title().to_lowercase();
            if q.is_empty() {
                Some((2, p))
            } else if t.starts_with(&q) {
                Some((0, p))
            } else if t.contains(&q) {
                Some((1, p))
            } else {
                None
            }
        })
        .collect();
    list.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.updated_at.cmp(&a.1.updated_at)));
    list.into_iter().take(8).map(|(_, p)| p).collect()
}

/// Shows a page icon (emoji or Material Symbol) at the given size.
pub fn icon_text(icon: Option<&str>, size: f32) -> egui::RichText {
    match icon {
        Some(i) if i.starts_with("ms:") => {
            let glyph = crate::ui::icons::symbol(&i[3..]).unwrap_or(ICON_DESCRIPTION.codepoint);
            egui::RichText::new(glyph).family(ICON_DESCRIPTION.font_family()).size(size)
        }
        Some(e) => egui::RichText::new(e).size(size),
        None => egui::RichText::new(ICON_DESCRIPTION.codepoint).family(ICON_DESCRIPTION.font_family()).size(size),
    }
}

fn icon(i: egui_material_icons::MaterialIcon, size: f32) -> egui::RichText {
    i.rich_text().size(size)
}

/// A small frameless icon button.
/// Takes a plain Enter. `consume_key(Modifiers::NONE, Enter)` would take ⇧Enter too (egui
/// ignores an extra ⇧), which is a new line in the text, not a new block.
fn consume_enter(i: &mut egui::InputState) -> bool {
    let n = i.events.len();
    i.events.retain(|e| !matches!(e, egui::Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if modifiers.is_none()));
    i.events.len() != n
}

fn icon_button(ui: &mut Ui, i: egui_material_icons::MaterialIcon, size: f32, color: Color32, tip: &str) -> Response {
    ui.add(egui::Button::new(icon(i, size).color(color)).frame_when_inactive(false).min_size(vec2(size + 6.0, size + 6.0))).on_hover_text(tip)
}

/// A typeset equation, centred; one wider than the column scrolls sideways.
fn equation(ui: &mut Ui, id: &str, source: &str, size: f32, color: Color32) {
    if super::math::measure(ui.ctx(), source, size).x > ui.available_width() {
        egui::ScrollArea::horizontal().id_salt(("equation-scroll", id)).show(ui, |ui| super::math::show(ui, source, size, color));
    } else {
        ui.vertical_centered(|ui| super::math::show(ui, source, size, color));
    }
}

/// What a new quiz block shows before anything is written: the format, as an example.
const QUIZ_HINT: &str = "[mcq]
The question?

- [ ] A wrong answer
- [x] The right answer

Explanation: Why it is right.";

/// Inside a callout's box: left of its text (past the bar), and above and below.
const BOX_PAD: Vec2 = vec2(18.0, 12.0);
/// The bar on a box's left: its thick left border.
const BOX_BAR: f32 = 5.0;
/// Outside it, above and below.
const BOX_GAP: f32 = 8.0;
/// How far a box reaches past the text column, so text inside keeps clear of its edge (the
/// padding and the border).
const BOX_RIGHT: f32 = BOX_PAD.x + 1.0;

/// A callout's box, open while the blocks in it are laid out.
struct CalloutBox {
    depth: usize,
    shape: egui::layers::ShapeIdx,
    top: f32,
    left: f32,
    width: f32,
    color: Color32,
}

impl CalloutBox {
    /// Draws the box down to `bottom` (its last row's): a tint of its
    /// colour, a border mixed from it, and a bar on the left; then leaves room below. Returns
    /// its bottom, where a box around it ends at the earliest.
    fn close(self, ui: &mut Ui, bottom: f32, p: &Palette) -> f32 {
        let rect = Rect::from_min_max(pos2(self.left, self.top), pos2(self.left + self.width + BOX_RIGHT, bottom + BOX_PAD.y));
        let card = p.card;
        // The bar is the box's left border, curving into its rounded corners: the box in the
        // border's colour, its left corners in the bar's, and the tint inside both.
        let inside = Rect::from_min_max(pos2(rect.left() + BOX_BAR, rect.top() + 1.0), pos2(rect.right() - 1.0, rect.bottom() - 1.0));
        let bar = Rect::from_min_max(rect.min, pos2(rect.left() + 12.0, rect.bottom()));
        let shapes = vec![
            egui::Shape::rect_filled(rect, CornerRadius::same(12), p.border.lerp_to_gamma(self.color, 0.28)),
            egui::Shape::rect_filled(bar, CornerRadius { nw: 12, sw: 12, ne: 0, se: 0 }, self.color),
            egui::Shape::rect_filled(inside, CornerRadius { nw: 7, sw: 7, ne: 11, se: 11 }, card.lerp_to_gamma(self.color, 0.065)),
        ];
        ui.painter().set(self.shape, egui::Shape::Vec(shapes));
        ui.add_space(BOX_PAD.y + BOX_GAP);
        rect.bottom()
    }
}

/// Rectangles covering chars `range` of a galley laid out at `pos`, one per line.
pub(crate) fn range_rects(g: &egui::Galley, pos: Pos2, range: std::ops::Range<usize>) -> Vec<Rect> {
    let mut out = Vec::new();
    let mut start = 0;
    for row in &g.rows {
        let glyphs = row.row.glyphs.len();
        let (a, b) = (range.start.max(start), range.end.min(start + glyphs));
        if a < b {
            let x = |i: usize| row.pos.x + row.x_offset(egui::epaint::text::CharIndex(i - start));
            out.push(Rect::from_x_y_ranges(x(a)..=x(b), row.rect().y_range()).translate(pos.to_vec2()));
        }
        start += row.char_count_including_newline().0;
    }
    out
}

/// Shades a clickable box a little while it is pointed at.
fn hover_shade(ui: &Ui, resp: &Response, p: &Palette) {
    if resp.hovered() {
        let shade = if p.dark { Color32::from_white_alpha(8) } else { Color32::from_black_alpha(10) };
        ui.painter().rect_filled(resp.rect, CornerRadius::same(6), shade);
    }
}

impl PageEditor {
    fn text_id(&self, target: &TextTarget) -> EguiId {
        EguiId::unique(("block-text", self.page_id, target))
    }

    /// Where what row `i` shows ends on the right: the end of the longest line for text, the
    /// edge of the box for the rest (`drawn`, the row as laid out).
    fn content_right(&self, i: usize, drawn: Rect) -> f32 {
        let block = &self.rows[i].block;
        let flowing = matches!(block.kind, BlockType::Paragraph | BlockType::Heading | BlockType::Bullet | BlockType::Numbered | BlockType::Todo | BlockType::Toggle | BlockType::Quote);
        match self.ui_drawn.get(&TextTarget::block(&block.id)) {
            // An empty line still has a little to take hold of.
            Some((g, pos)) if flowing => (pos.x + g.rect.right().max(MARKER)).min(drawn.right()),
            _ => drawn.right(),
        }
    }

    /// Draws the page body; returns what the app should do.
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut EditorCtx) -> Vec<EditorEvent> {
        self.rebuild();
        let editable = self.can_edit();
        if !self.synced && !self.preview {
            if self.slow_to_load() {
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(egui::RichText::new("Loading…").color(cx.palette.muted));
                });
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            }
            return std::mem::take(&mut self.ui_events);
        }

        if std::mem::take(&mut self.ui_blur) {
            ui.memory_mut(egui::Memory::stop_text_input);
        }
        // Find looks through the texts as they were drawn last frame.
        if self.find.is_some() {
            let texts = super::find::texts(&self.rows, &self.galleys);
            if let Some(f) = self.find.as_mut() {
                f.sync(texts);
            }
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.ui_handle_pressed = None;
            self.ui_gap_drag = None;
        }
        // Text selected across blocks: a press elsewhere ends it, a block that went with it too.
        if (!self.ui_span_drag && ui.input(|i| i.pointer.primary_pressed())) || self.span_parts().is_none() {
            self.text_span = None;
            self.ui_span_drag = false;
        }
        self.span_drag_ui(ui);
        self.span_keys(ui);
        // A composition ends with its text's focus.
        if self.composing && ui.memory(|m| m.focused().is_none()) {
            self.composing = false;
            self.session.composing = false;
        }
        self.handle_global_keys(ui, cx.images);

        let pointer = ui.ctx().pointer_hover_pos();
        let hovered_row = pointer.and_then(|p| {
            self.row_rects.iter().find(|(_, r)| p.y >= r.top() && p.y < r.bottom() && p.x >= r.left() - GUTTER && p.x <= r.right() + 40.0).map(|(id, _)| id.clone())
        });
        let mut rects: Vec<(String, Rect)> = Vec::with_capacity(self.rows.len());
        let left = ui.cursor().left();
        // Callouts are boxes holding the blocks inside them:
        // each box is drawn behind its row and theirs once they're laid out.
        let mut boxes: Vec<CalloutBox> = Vec::new();
        let mut last_bottom = ui.cursor().top();
        let p = *cx.palette;
        let span: HashMap<usize, Option<std::ops::Range<usize>>> = self.span_parts().unwrap_or_default().into_iter().collect();

        let mut i = 0;
        while i < self.rows.len() {
            let depth = self.rows[i].depth;
            while boxes.last().is_some_and(|b| b.depth >= depth) {
                let b = boxes.pop().expect("checked");
                last_bottom = b.close(ui, last_bottom, &p);
            }
            let top_space = match (self.rows[i].block.kind, self.rows[i].block.props.level) {
                (BlockType::Heading, 1) => 18.0,
                (BlockType::Heading, 2) => 12.0,
                (BlockType::Heading, _) => 8.0,
                _ => 3.0,
            };
            ui.add_space(top_space);
            let indent = depth as f32 * INDENT;
            if self.rows[i].block.kind == BlockType::Callout {
                let color = p.callout_color(&self.rows[i].block.props.color);
                ui.add_space(BOX_GAP);
                // A box inside another ends short of that one's edge, by its padding.
                let width = (COLUMN - indent - boxes.len() as f32 * BOX_RIGHT).max(200.0);
                boxes.push(CalloutBox { depth, shape: ui.painter().add(egui::Shape::Noop), top: ui.cursor().top(), left: left + indent, width, color });
                ui.add_space(BOX_PAD.y);
            }
            let row_top = ui.cursor().top();
            let id = self.rows[i].block.id.clone();
            let selected = self.selected.contains(&id);

            let span_slot = span.contains_key(&i).then(|| ui.painter().add(egui::Shape::Noop));
            let resp = ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = MARKER_GAP;
                ui.add_space(indent);
                self.ui_box_inset = boxes.len().saturating_sub(1) as f32 * BOX_RIGHT;
                self.row_ui(ui, i, cx);
            });
            let rect = Rect::from_min_max(pos2(left, row_top), pos2(left + ui.available_width().max(resp.response.rect.width()), resp.response.rect.bottom()));
            if let (Some(slot), Some(part)) = (span_slot, span.get(&i)) {
                let rects = match (part, self.ui_drawn.get(&TextTarget::block(&id))) {
                    (Some(range), Some((g, at))) => text_selection_rects(g, *at, range.clone()),
                    // A block without text: all of it.
                    _ => vec![Rect::from_min_max(pos2(rect.left() + indent, rect.top()), rect.max).expand2(vec2(4.0, 1.0))],
                };
                ui.painter().set(slot, egui::Shape::Vec(rects.into_iter().map(|r| egui::Shape::rect_filled(r, CornerRadius::same(2), cx.palette.selection)).collect()));
            }
            if selected {
                ui.painter().rect_filled(rect.expand2(vec2(4.0, 1.0)), CornerRadius::same(4), cx.palette.block_selection);
            }
            // Selected blocks move when dragged by what they show, as by the handle; a click on
            // their text ends the block selection and puts the caret where it was clicked. The
            // space beside and between them is left to selecting (a drag there selects text,
            // across blocks once it reaches another).
            if selected && editable && self.drag.is_none() {
                let body = Rect::from_min_max(pos2(rect.left() + indent, rect.top()), pos2(self.content_right(i, resp.response.rect), rect.bottom()));
                let grab = ui.interact(body, EguiId::unique(("grab", &id)), Sense::click_and_drag());
                if grab.drag_started() {
                    self.drag = Some(Drag { ids: self.selection_roots(), target: None });
                    self.menu_for = None;
                    self.caret = None;
                    ui.memory_mut(egui::Memory::stop_text_input);
                } else if grab.clicked()
                    && let Some(pos) = grab.interact_pointer_pos()
                {
                    if let Some((target, (g, at))) = self.ui_drawn.iter().find(|(t, (g, at))| t.block == id && Rect::from_min_size(*at, g.size()).expand(2.0).contains(pos)) {
                        self.pending_focus = Some((target.clone(), CursorReq::At(g.cursor_from_pos(pos - *at).index.0)));
                        self.selected.clear();
                    } else if self.rows[i].block.kind == BlockType::Subpage
                        && let Ok(page) = self.rows[i].block.props.page.parse::<Id>()
                        && cx.pages.contains_key(&page)
                    {
                        // A page block opens its page, as when it isn't selected; a file block its file.
                        self.ui_events.push(EditorEvent::OpenPage(page));
                    } else if self.rows[i].block.kind == BlockType::File {
                        let download = self.ui_download.as_ref().is_some_and(|(b, r)| *b == id && r.contains(pos));
                        self.file_clicked(i, download);
                    }
                }
            }
            last_bottom = rect.bottom();
            if let Some((above, prev)) = rects.last().cloned() {
                self.gap_ui(ui, Rect::from_min_max(pos2(left, prev.bottom()), pos2(rect.right(), row_top)), &above, &id);
            }
            rects.push((id.clone(), rect));
            if self.scroll_to.as_deref() == Some(id.as_str()) {
                self.scroll_to = None;
                ui.scroll_to_rect(rect.expand2(vec2(0.0, 24.0)), Some(egui::Align::TOP));
            }

            // The hover gutter: ＋ adds a block below, ⋮⋮ opens the menu or drags.
            let show_gutter = editable && [hovered_row.as_deref(), self.menu_for.as_deref(), self.ui_handle_pressed.as_deref()].contains(&Some(id.as_str()));
            if show_gutter && self.drag.is_none() && self.ui_marquee.is_none() && !self.ui_span_drag {
                self.gutter_ui(ui, i, rect, indent, cx);
            }
            i += 1;
        }
        while let Some(b) = boxes.pop() {
            last_bottom = b.close(ui, last_bottom, &p);
        }
        self.row_rects = rects;
        self.galleys = std::mem::take(&mut self.ui_drawn);
        // The match find steps to, brought into sight.
        if let Some(f) = self.find.as_mut().filter(|f| f.reveal) {
            f.reveal = false;
            if let Some((target, range)) = f.active().cloned()
                && let Some((g, pos)) = self.galleys.get(&target)
                && let Some(first) = range_rects(g, *pos, range).first()
                && !ui.clip_rect().contains_rect(*first)
            {
                ui.scroll_to_rect(first.expand(60.0), Some(egui::Align::Center));
            }
        }

        // Click below the last block: keep typing at the end.
        let rest = ui.available_rect_before_wrap();
        let below = Rect::from_min_size(rest.min, vec2(rest.width(), rest.height().max(120.0)));
        let below_resp = ui.interact(below, EguiId::unique(("below", self.page_id)), Sense::click());
        if below_resp.clicked() && editable {
            match self.rows.last() {
                Some(last) if last.block.kind == BlockType::Paragraph && last.block.text.is_empty() && last.depth == 0 => {
                    let id = last.block.id.clone();
                    self.focus(&id, CursorReq::Start);
                }
                _ => self.cmds.push(Cmd::InsertAfter { after: None, blocks: vec![NewBlock::new(BlockType::Paragraph)], focus: true }),
            }
        } else if below_resp.clicked() {
            self.selected.clear();
        }
        ui.allocate_rect(below, Sense::hover());

        self.drag_ui(ui, cx);
        if editable {
            self.page_drop_ui(ui, cx);
            // A page moved here from the sidebar: its block goes where it was dropped.
            if let Some((page, to)) = self.pending_place.clone()
                && let Some(block) = self.subpage_block(page)
            {
                self.pending_place = None;
                self.cmds.push(Cmd::Move { ids: vec![block], to });
            }
        }
        self.remote_cursors_ui(ui, cx);
        self.reading_ui(ui, cx);
        if editable {
            self.slash_ui(ui, cx);
            self.picker_ui(ui, cx);
            self.toolbar_ui(ui, cx);
            self.suggestion_ui(ui, cx);
            self.complete_hint_ui(ui, cx);
            self.drop_files(ui);
            self.paste_image(ui, cx.images);
        } else {
            self.suggestion = None;
        }
        if self.apply_cmds() {
            ui.ctx().request_repaint();
        }
        if std::mem::take(&mut self.ui_to_title) {
            self.caret = None;
            ui.memory_mut(egui::Memory::stop_text_input);
            self.ui_events.push(EditorEvent::FocusTitle);
        }
        // "Continue writing" from the `/` menu asks once its command left the text.
        if let Some(after) = self.ui_continue_after.take() {
            let page = self.markdown_until(&after);
            let asked = self.suggest(SuggestionKind::Continue { after }, Ask::Continue { page });
            self.ui_events.push(asked);
        }
        if let Some((block, image)) = self.ui_pick_after.take() {
            self.ui_events.push(EditorEvent::PickFile { block, image });
        }
        if !self.history_pages.is_empty() {
            self.ui_events.push(EditorEvent::HistoryPages(std::mem::take(&mut self.history_pages)));
        }
        let copies = self.take_copied_pages();
        if !copies.is_empty() {
            self.ui_events.push(EditorEvent::CopyPages(copies));
        }
        std::mem::take(&mut self.ui_events)
    }

    /// Keys that act on the page rather than on one text: undo, block selection.
    fn handle_global_keys(&mut self, ui: &mut Ui, images: &mut ImageCache) {
        let editable = self.can_edit();
        if !editable {
            // Reading a page is enough to copy a picture from it.
            if ui.ctx().memory(|m| m.focused().is_none()) && ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy))) {
                self.copy_picture(ui.ctx(), &self.selection_roots(), images);
            }
            return;
        }
        let cmd = Modifiers::COMMAND;
        // ⌘Z is the page's while the keyboard is on its texts or nowhere; in another field (the
        // title, find, Ask AI, search) it undoes the typing there.
        let ours = || ui.memory(egui::Memory::focused).is_none_or(|f| self.galleys.keys().any(|t| self.text_id(t) == f));
        let pressed = ui.input(|i| i.modifiers.command && (i.key_pressed(Key::Z) || i.key_pressed(Key::Y)));
        let (undo, redo) = if pressed && ours() {
            ui.input_mut(|i| {
                let redo = i.consume_key(cmd | Modifiers::SHIFT, Key::Z) || i.consume_key(cmd, Key::Y);
                let undo = i.consume_key(cmd, Key::Z);
                (undo, redo)
            })
        } else {
            (false, false)
        };
        if undo {
            self.cmds.push(Cmd::Undo);
        }
        // A suggestion on show: Esc drops it, Tab takes a completion, typing on drops one.
        if let Some(s) = &self.suggestion {
            let completion = matches!(s.kind, SuggestionKind::Complete { .. });
            let ready = matches!(s.state, SuggestionState::Ready(_));
            let (esc, tab, typed) = ui.input_mut(|i| {
                (
                    i.consume_key(Modifiers::NONE, Key::Escape),
                    completion && ready && i.consume_key(Modifiers::NONE, Key::Tab),
                    i.events.iter().any(|e| matches!(e, egui::Event::Text(_) | egui::Event::Paste(_))),
                )
            });
            if esc || (typed && completion) {
                self.suggestion = None;
            } else if tab {
                self.accept_suggestion(true);
            }
        }
        if redo {
            self.cmds.push(Cmd::Redo);
        }
        if self.selected.is_empty() || ui.ctx().memory(|m| m.focused().is_some()) {
            return;
        }
        // Block selection mode.
        let roots = self.selection_roots();
        let (del, esc, enter, up, down, sup, sdown, stab, tab, dup, copy, cut, mup, mdown) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::Backspace) || i.consume_key(Modifiers::NONE, Key::Delete),
                i.consume_key(Modifiers::NONE, Key::Escape),
                consume_enter(i),
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::SHIFT, Key::ArrowUp),
                i.consume_key(Modifiers::SHIFT, Key::ArrowDown),
                // ⇧Tab first: a plain Tab pattern takes ⇧Tab too.
                i.consume_key(Modifiers::SHIFT, Key::Tab),
                i.consume_key(Modifiers::NONE, Key::Tab),
                i.consume_key(cmd, Key::D),
                i.events.iter().any(|e| matches!(e, egui::Event::Copy)),
                i.events.iter().any(|e| matches!(e, egui::Event::Cut)),
                i.consume_key(cmd | Modifiers::SHIFT, Key::ArrowUp),
                i.consume_key(cmd | Modifiers::SHIFT, Key::ArrowDown),
            )
        });
        // One image block is copied as its picture, for other apps; a cut stays Markdown, to move it.
        if cut || (copy && !self.copy_picture(ui.ctx(), &roots, images)) {
            ui.ctx().copy_text(self.selection_markdown());
        }
        if del || cut {
            for id in &roots {
                if let Some(row) = self.row(id)
                    && row.block.kind == BlockType::Subpage
                    && let Ok(page) = row.block.props.page.parse::<Id>()
                {
                    self.ui_events.push(EditorEvent::TrashPage(page));
                }
            }
            self.cmds.push(Cmd::Delete(roots));
            return;
        }
        if esc {
            self.selected.clear();
            return;
        }
        if enter && let Some(first) = roots.first().cloned() {
            if self.row(&first).is_some_and(|r| r.block.kind.has_text()) {
                self.focus(&first, CursorReq::End);
            } else if let Some(row) = self.row(&first)
                && row.block.kind == BlockType::Subpage
                && let Ok(page) = row.block.props.page.parse::<Id>()
            {
                self.ui_events.push(EditorEvent::OpenPage(page));
            }
            return;
        }
        if tab {
            self.cmds.push(Cmd::Indent(roots));
            return;
        }
        if stab {
            self.cmds.push(Cmd::Outdent(roots));
            return;
        }
        if dup {
            self.cmds.push(Cmd::Duplicate(roots));
            return;
        }
        if mup {
            self.cmds.push(Cmd::MoveUp(roots));
            return;
        }
        if mdown {
            self.cmds.push(Cmd::MoveDown(roots));
            return;
        }
        let ids: Vec<String> = self.rows.iter().map(|r| r.block.id.clone()).collect();
        let first = ids.iter().position(|id| self.selected.contains(id));
        let last = ids.iter().rposition(|id| self.selected.contains(id));
        if let (Some(f), Some(l)) = (first, last) {
            if up && f > 0 {
                self.selected = vec![ids[f - 1].clone()];
                self.select_anchor = Some(ids[f - 1].clone());
            } else if down && l + 1 < ids.len() {
                self.selected = vec![ids[l + 1].clone()];
                self.select_anchor = Some(ids[l + 1].clone());
            } else if sup || sdown {
                let anchor = self.select_anchor.as_ref().and_then(|a| ids.iter().position(|x| x == a)).unwrap_or(f);
                let head = if sup { if l > anchor { l - 1 } else { f.saturating_sub(1) } } else if f < anchor { f + 1 } else { (l + 1).min(ids.len() - 1) };
                let (a, b) = (anchor.min(head), anchor.max(head));
                self.selected = ids[a..=b].to_vec();
            }
        }
    }

    /// One block: marker and content.
    fn row_ui(&mut self, ui: &mut Ui, i: usize, cx: &mut EditorCtx) {
        let editable = self.can_edit();
        let p = *cx.palette;
        let kind = self.rows[i].block.kind;
        let id = self.rows[i].block.id.clone();
        let props = self.rows[i].block.props.clone();
        let style = TextStyle::for_block(kind, props.level, props.checked, &p);
        let row_h = style.row_height(ui);
        let content_width = (COLUMN - self.rows[i].depth as f32 * INDENT - self.ui_box_inset).max(200.0);

        match kind {
            BlockType::Bullet | BlockType::Numbered | BlockType::Todo | BlockType::Toggle => {
                let (rect, resp) = ui.allocate_exact_size(vec2(MARKER, row_h), Sense::click());
                let c = rect.center();
                if matches!(kind, BlockType::Todo | BlockType::Toggle) && resp.hovered() {
                    ui.painter().rect_filled(Rect::from_center_size(c, vec2(22.0, 22.0)), CornerRadius::same(4), p.hover);
                }
                match kind {
                    BlockType::Bullet => {
                        let r = 2.8;
                        match self.rows[i].depth % 3 {
                            0 => ui.painter().circle_filled(c, r, p.text),
                            1 => ui.painter().circle_stroke(c, r, Stroke::new(1.2, p.text)),
                            _ => ui.painter().rect_filled(Rect::from_center_size(c, vec2(r * 1.8, r * 1.8)), 0.0, p.text),
                        };
                    }
                    BlockType::Numbered => {
                        let n = self.rows[i].number.max(1);
                        let label = match self.rows[i].depth % 3 {
                            1 => format!("{}.", alpha(n)),
                            2 => format!("{}.", roman(n)),
                            _ => format!("{n}."),
                        };
                        ui.painter().text(pos2(rect.right() - 4.0, c.y), Align2::RIGHT_CENTER, label, font(style.size), p.text);
                    }
                    BlockType::Todo => {
                        let b = Rect::from_center_size(c, vec2(15.0, 15.0));
                        if props.checked {
                            ui.painter().rect_filled(b, CornerRadius::same(3), p.selection.gamma_multiply(3.5));
                            ui.painter().text(b.center(), Align2::CENTER_CENTER, ICON_CHECK.codepoint, egui::FontId::new(13.0, ICON_CHECK.font_family()), Color32::WHITE);
                        } else {
                            let stroke = if resp.hovered() { p.text } else { p.muted };
                            ui.painter().rect_stroke(b, CornerRadius::same(3), Stroke::new(1.4, stroke), egui::StrokeKind::Inside);
                        }
                        if resp.clicked() && editable {
                            self.cmds.push(Cmd::SetChecked { id: id.clone(), checked: !props.checked });
                        }
                    }
                    _ => {
                        let open = self.open_toggles.contains(&id);
                        let glyph = if open { ICON_ARROW_DROP_DOWN } else { ICON_ARROW_RIGHT };
                        let color = if resp.hovered() { p.text } else { p.muted };
                        ui.painter().text(c, Align2::CENTER_CENTER, glyph.codepoint, egui::FontId::new(22.0, glyph.font_family()), color);
                        if resp.clicked() {
                            if open {
                                self.open_toggles.remove(&id);
                            } else {
                                self.open_toggles.insert(id.clone());
                            }
                            self.mark_dirty();
                        }
                    }
                }
                if matches!(kind, BlockType::Todo | BlockType::Toggle) {
                    resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                }
                let hint = if kind == BlockType::Toggle { "Toggle" } else if kind == BlockType::Todo { "To-do" } else { "List" };
                let toggle_empty = kind == BlockType::Toggle && self.open_toggles.contains(&id) && !self.rows[i].has_children;
                if toggle_empty {
                    // Nothing inside an open toggle yet: a hint to start one.
                    ui.vertical(|ui| {
                        self.text_ui(ui, i, TextTarget::block(&id), style, content_width - INDENT, hint, &p);
                        let label = egui::RichText::new(if editable { "Empty toggle. Click to add a block inside." } else { "Empty toggle." }).size(13.5).color(p.faint);
                        if ui.add(egui::Label::new(label).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::Text).clicked() && editable {
                            self.cmds.push(Cmd::InsertChild { parent: id.clone(), block: NewBlock::new(BlockType::Paragraph) });
                        }
                    });
                } else {
                    self.text_ui(ui, i, TextTarget::block(&id), style, content_width - INDENT, hint, &p);
                }
            }
            BlockType::Quote => {
                let start = ui.cursor().min;
                ui.add_space(14.0);
                let out_rect = self.text_ui(ui, i, TextTarget::block(&id), style, content_width - 14.0, "Quote", &p);
                if let Some(r) = out_rect {
                    ui.painter().vline(start.x + 2.0, r.y_range().expand(2.0), Stroke::new(3.0, p.text));
                }
            }
            // The box (its colour from the block menu) is drawn around it and its blocks by the
            // row loop: here just its text, past the bar.
            BlockType::Callout => {
                ui.add_space(BOX_BAR + BOX_PAD.x);
                self.text_ui(ui, i, TextTarget::block(&id), style, content_width - BOX_BAR - BOX_PAD.x, "Type something…", &p);
            }
            BlockType::Code => self.code_ui(ui, i, style, content_width, &p),
            BlockType::Equation => self.equation_ui(ui, i, style, content_width, &p),
            BlockType::Quiz => self.quiz_ui(ui, i, style, content_width, &p),
            BlockType::Divider => {
                let (rect, resp) = ui.allocate_exact_size(vec2(content_width, 22.0), Sense::click());
                ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, p.border));
                // A click selects it (then ⌫ deletes it, ⌘C copies it), like an image.
                if resp.clicked() {
                    self.selected = vec![id.clone()];
                    self.select_anchor = Some(id.clone());
                    ui.memory_mut(egui::Memory::stop_text_input);
                }
            }
            BlockType::Subpage => {
                let page = props.page.parse::<Id>().ok();
                let found = page.and_then(|pid| cx.pages.get(&pid));
                let (text, icon_rt, color, strike) = match found {
                    Some(pg) if pg.is_live() => (pg.display_title().to_owned(), icon_text(pg.icon.as_deref(), 17.0), p.text, false),
                    Some(pg) => (format!("{} (in trash)", pg.display_title()), icon_text(pg.icon.as_deref(), 17.0), p.muted, true),
                    None => ("No access".into(), icon(ICON_LOCK, 17.0), p.muted, false),
                };
                // The whole row lights up on hover, behind the icon and title.
                let bg = ui.painter().add(egui::Shape::Noop);
                let resp = ui
                    .horizontal(|ui| {
                        ui.set_min_height(row_h + 4.0);
                        ui.add(egui::Label::new(icon_rt).selectable(false));
                        let mut t = egui::RichText::new(text).font(bold(15.5)).color(color).underline();
                        if strike {
                            t = t.strikethrough();
                        }
                        ui.add(egui::Label::new(t).selectable(false));
                    })
                    .response;
                // The whole row is one click, not just its icon and title.
                let row = Rect::from_min_size(resp.rect.min - vec2(4.0, 0.0), vec2(content_width + 4.0, resp.rect.height()));
                let resp = ui.interact(row, EguiId::unique(("subpage-row", &id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                if resp.hovered() {
                    ui.painter().set(bg, egui::Shape::rect_filled(row, CornerRadius::same(4), p.hover));
                }
                if resp.clicked()
                    && let Some(pid) = page
                    && found.is_some()
                {
                    self.ui_events.push(EditorEvent::OpenPage(pid));
                }
            }
            BlockType::Image => self.image_ui(ui, i, content_width, cx),
            BlockType::File => self.file_ui(ui, i, content_width, &p),
            BlockType::Table => self.table_ui(ui, i, content_width, &p),
            BlockType::Heading | BlockType::Paragraph => {
                let hint = match (kind, props.level) {
                    (BlockType::Heading, 1) => "Heading 1",
                    (BlockType::Heading, 2) => "Heading 2",
                    (BlockType::Heading, _) => "Heading 3",
                    _ if self.rows.len() == 1 => "Write something, or press '/' for commands…",
                    _ => "Press '/' for commands…",
                };
                self.text_ui(ui, i, TextTarget::block(&id), style, content_width, hint, &p);
            }
        }
    }

    /// Editable formatted text of a block or table cell. Returns where the text is.
    #[expect(clippy::too_many_arguments, reason = "which text (row, target), how it's drawn (style, width, hint, palette)")]
    fn text_ui(
        &mut self,
        ui: &mut Ui,
        row: usize,
        target: TextTarget,
        style: TextStyle,
        width: f32,
        hint: &str,
        p: &Palette,
    ) -> Option<Rect> {
        let editable = self.can_edit();
        let egui_id = self.text_id(&target);
        let kind = self.rows[row].block.kind;
        let plain = kind.is_plain_text();
        self.focus_requests(ui, &target, egui_id);
        let focused_before = ui.memory(|m| m.has_focus(egui_id));
        let before = TextEditState::load(ui.ctx(), egui_id).and_then(|s| s.cursor.char_range());

        if focused_before && editable && self.keys_before(ui, row, &target, before) && std::mem::take(&mut self.ui_blur) {
            // The key selected a block (←/↑ onto an image): leave the text before it draws.
            ui.memory_mut(|m| m.surrender_focus(egui_id));
        }

        let show_hint = focused_before || (self.rows.len() == 1 && target.cell.is_none());
        let mut ops = Vec::new();
        let text_ref: &mut RichText = match target.cell {
            None => &mut self.rows[row].block.text,
            Some((r, c)) => self.rows[row].block.rows.get_mut(r).and_then(|cells| cells.get_mut(c))?,
        };
        let before_text_len = text_ref.char_len();
        let pal = *p;
        // Inline equations read as maths, and as their LaTeX while the text is being edited.
        let math_shown = !focused_before;
        let found = self.find.as_ref().map(|f| f.in_target(&target)).unwrap_or_default();
        let mut layouter = move |ui: &Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
            let rich = RichBuffer::downcast(buf).cloned().unwrap_or_else(|| RichText::plain(buf.as_str()));
            layout_with(ui, &rich, &style, &pal, wrap, math_shown, &found)
        };
        let return_key = Some(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter));
        let output = {
            let mut buf = RichBuffer { text: text_ref, ops: &mut ops, editable, plain, pending: &mut self.pending_marks };
            let mut te = TextEdit::multiline(&mut buf)
                .id(egui_id)
                .frame(Frame::NONE)
                .margin(Margin::ZERO)
                .desired_width(width)
                .desired_rows(1)
                .layouter(&mut layouter)
                .return_key(return_key)
                // Keep Esc: the editor closes menus or selects the block with it.
                .event_filter(EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true })
                .interactive(true);
            if show_hint && editable {
                te = te.hint_text(egui::RichText::new(hint).color(pal.faint).size(style.size));
            }
            te.show(ui)
        };
        let galley_rect = Rect::from_min_size(output.galley_pos, output.galley.size());
        self.ui_drawn.insert(target.clone(), (output.galley.clone(), output.galley_pos));

        if !ops.is_empty() && editable {
            let blocks = self.session.blocks.clone();
            let mut txn = self.session.txn();
            blocks.apply_text_ops(&mut txn, &target, &ops);
        }

        let focused = output.response.response.has_focus();
        // ＋ in the gutter made a `/` block: open the menu on it.
        if focused && self.ui_open_slash_on_new && self.rows[row].block.text.as_str() == "/" && target.cell.is_none() {
            self.ui_open_slash_on_new = false;
            let caret = output.galley.pos_from_cursor(CCursor::new(1)).translate(output.galley_pos.to_vec2());
            self.slash = Some(Slash { target: target.clone(), at: 0, query: String::new(), selected: 0, anchor: caret.left_bottom() });
        }
        if focused {
            if let Some(range) = output.cursor_range {
                let [a, b] = range.sorted_cursors();
                self.caret = Some((target.clone(), range.primary.index.0, range.secondary.index.0));
                let _ = (a, b);
            }
            self.selected.clear();
            self.text_span = None;
            self.track_ime(ui);
        } else if self.caret.as_ref().is_some_and(|(t, _, _)| *t == target) && !ui.memory(|m| m.focused().is_some()) {
            self.caret = None;
        }

        if focused && editable {
            let changed = !ops.is_empty();
            self.keys_after(ui, row, &target, &output, changed, before_text_len);
        }

        // Links: a click opens page links; ⌘-click opens web links.
        let resp = &output.response.response;
        if resp.clicked()
            && let Some(pos) = ui.ctx().pointer_interact_pos()
        {
            let cursor = output.galley.cursor_from_pos(pos - output.galley_pos);
            let rich = match target.cell {
                None => &self.rows[row].block.text,
                Some((r, c)) => &self.rows[row].block.rows[r][c],
            };
            let idx = cursor.index.0;
            let marks = rich.marks_of_char(idx).or_else(|| idx.checked_sub(1).and_then(|j| rich.marks_of_char(j))).cloned();
            if let Some(m) = marks {
                if let Some(pid) = m.page.as_ref().and_then(|s| s.parse::<Id>().ok()) {
                    self.ui_events.push(EditorEvent::OpenPage(pid));
                } else if let Some(url) = &m.link
                    && (ui.input(|i| i.modifiers.command) || !editable)
                {
                    self.ui_events.push(EditorEvent::OpenUrl(url.clone()));
                }
            }
        }
        if resp.hovered()
            && let Some(pos) = ui.ctx().pointer_hover_pos()
        {
            let cursor = output.galley.cursor_from_pos(pos - output.galley_pos);
            let rich = match target.cell {
                None => &self.rows[row].block.text,
                Some((r, c)) => &self.rows[row].block.rows[r][c],
            };
            if let Some(m) = rich.marks_of_char(cursor.index.0) {
                if let Some(url) = &m.link {
                    resp.clone().on_hover_text_at_pointer(format!("{url}\n⌘-click to open"));
                }
                if m.page.is_some() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
            }
        }

        // Dragging a text selection into another block switches to block selection.
        if resp.drag_started() {
            self.text_drag_from = Some(target.block.clone());
        }
        if resp.dragged()
            && let Some(from) = self.text_drag_from.clone()
            && let Some(pos) = ui.ctx().pointer_interact_pos()
        {
            if target.cell.is_some() {
                // From a table cell: the blocks.
                self.drag_into_blocks(ui, &from, pos, egui_id);
            } else if self.row_rects.iter().any(|(id, r)| pos.y >= r.top() && pos.y < r.bottom() && *id != from) {
                let anchor = output.cursor_range.map_or(0, |r| r.secondary.index.0);
                self.start_span(ui, (from, anchor), egui_id);
            }
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.text_drag_from = None;
        }
        Some(galley_rect)
    }

    /// A text selection dragged from `from` reaching another block at `pos` becomes a
    /// selection of the blocks from one to the other.
    fn drag_into_blocks(&mut self, ui: &mut Ui, from: &str, pos: Pos2, text: EguiId) {
        let Some((over, _)) = self.row_rects.iter().find(|(_, r)| pos.y >= r.top() && pos.y < r.bottom()) else { return };
        if over == from {
            return;
        }
        let ids: Vec<String> = self.rows.iter().map(|r| r.block.id.clone()).collect();
        if let (Some(a), Some(b)) = (ids.iter().position(|x| x == from), ids.iter().position(|x| x == over)) {
            let (lo, hi) = (a.min(b), a.max(b));
            self.selected = ids[lo..=hi].to_vec();
            self.select_anchor = Some(from.to_owned());
            ui.memory_mut(|m| m.surrender_focus(text));
            self.caret = None;
        }
    }

    /// A text selection dragged out of its block carries on across blocks: the drag is taken
    /// from the text (which would keep the selection inside itself) and followed from here.
    fn start_span(&mut self, ui: &mut Ui, anchor: super::span::Point, text: EguiId) {
        self.text_span = Some(super::span::TextSpan { head: anchor.clone(), anchor });
        self.ui_span_drag = true;
        self.text_drag_from = None;
        self.ui_gap_drag = None;
        self.selected.clear();
        self.caret = None;
        ui.memory_mut(|m| m.surrender_focus(text));
        ui.ctx().stop_dragging();
        self.span_drag_ui(ui);
    }

    /// The block and character under `pos` (the block below, in the space between two), from
    /// last frame's layout.
    fn point_at(&self, pos: Pos2) -> Option<super::span::Point> {
        let (id, _) = self.row_rects.iter().find(|(_, r)| pos.y < r.bottom()).or(self.row_rects.last())?;
        let at = self.galleys.get(&TextTarget::block(id)).map_or(0, |(g, at)| g.cursor_from_pos(pos - *at).index.0);
        Some((id.clone(), at))
    }

    /// While the drag goes on, the span's end follows the pointer (scrolling near the edges).
    /// Let go in the text it started in, it is an ordinary selection there.
    fn span_drag_ui(&mut self, ui: &mut Ui) {
        if !self.ui_span_drag {
            return;
        }
        if let Some(pos) = ui.ctx().pointer_latest_pos()
            && let Some(head) = self.point_at(pos)
            && let Some(span) = &mut self.text_span
        {
            span.head = head;
            let area = ui.clip_rect();
            let edge = 40.0;
            let speed = if pos.y > area.bottom() - edge { -(pos.y - (area.bottom() - edge)).min(edge) / 2.0 } else if pos.y < area.top() + edge { ((area.top() + edge) - pos.y).min(edge) / 2.0 } else { 0.0 };
            if speed != 0.0 {
                ui.scroll_with_delta(vec2(0.0, speed));
            }
        }
        if ui.input(|i| i.pointer.primary_down()) {
            ui.ctx().request_repaint();
            return;
        }
        self.ui_span_drag = false;
        if let Some(span) = self.text_span.clone()
            && span.anchor.0 == span.head.0
            && self.row(&span.anchor.0).is_some_and(|r| r.block.kind.has_text())
        {
            self.text_span = None;
            self.pending_focus = Some((TextTarget::block(&span.anchor.0), CursorReq::Range(span.anchor.1, span.head.1)));
        }
    }

    /// Keys on text selected across blocks: ⌘C copies it; typing, a paste, ⌫, ⌘X and Enter
    /// replace it; Esc and the arrows leave it.
    fn span_keys(&mut self, ui: &mut Ui) {
        let editable = self.can_edit();
        if self.text_span.is_none() || self.ui_span_drag || ui.memory(|m| m.focused().is_some()) {
            return;
        }
        let (copy, cut, del, esc, enter, back, on, typed, pasted) = ui.input_mut(|i| {
            let typed: String = i.events.iter().filter_map(|e| if let egui::Event::Text(t) = e { Some(t.as_str()) } else { None }).collect();
            let pasted = i.events.iter().find_map(|e| if let egui::Event::Paste(t) = e { Some(t.clone()) } else { None });
            i.events.retain(|e| !matches!(e, egui::Event::Text(_) | egui::Event::Paste(_)));
            (
                i.events.iter().any(|e| matches!(e, egui::Event::Copy)),
                i.events.iter().any(|e| matches!(e, egui::Event::Cut)),
                i.consume_key(Modifiers::NONE, Key::Backspace) || i.consume_key(Modifiers::NONE, Key::Delete),
                i.consume_key(Modifiers::NONE, Key::Escape),
                consume_enter(i),
                i.consume_key(Modifiers::NONE, Key::ArrowLeft) || i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowRight) || i.consume_key(Modifiers::NONE, Key::ArrowDown),
                typed,
                pasted,
            )
        });
        if copy || cut {
            ui.ctx().copy_text(self.span_markdown());
        }
        let start = self.span_start();
        if editable && (del || cut || enter || !typed.is_empty() || pasted.is_some()) {
            let gone: Vec<Id> = self.span_parts().unwrap_or_default().iter().filter_map(|(k, _)| self.rows[*k].block.props.page.parse::<Id>().ok().filter(|_| self.rows[*k].block.kind == BlockType::Subpage)).collect();
            self.ui_events.extend(gone.into_iter().map(EditorEvent::TrashPage));
            self.cmds.push(Cmd::ReplaceSpan { with: RichText::plain(&typed) });
            if let Some((id, at)) = start {
                if enter {
                    self.cmds.push(Cmd::Split { id, at });
                } else if let Some(text) = pasted.filter(|t| !t.is_empty()) {
                    let blocks = if parse::looks_like_markdown(&text) { parse::markdown_to_blocks(&text) } else { parse::plain_to_blocks(&text) };
                    self.cmds.push(Cmd::PasteAt { target: TextTarget::block(&id), at, blocks });
                }
            }
        } else if esc || back || on {
            let to = if on { self.span_end() } else { start };
            self.text_span = None;
            if let Some((id, at)) = to.filter(|_| !esc) {
                self.focus(&id, CursorReq::At(at));
            }
        }
    }

    /// The space between two blocks belongs to their texts, as the space beside a line does:
    /// a click there puts the caret in the nearer one and a drag selects its text from there
    /// (and on across blocks, past it). Box selection starts only beside the column or below the blocks.
    fn gap_ui(&mut self, ui: &mut Ui, gap: Rect, above: &str, below: &str) {
        let (up, down) = (TextTarget::block(above), TextTarget::block(below));
        if gap.height() <= 0.0 || !(self.ui_drawn.contains_key(&up) || self.ui_drawn.contains_key(&down)) {
            return;
        }
        let resp = ui.interact(gap, EguiId::unique(("gap", below)), Sense::click_and_drag());
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }
        // Where it was pressed: a drag starts only once the pointer has moved on from there.
        let Some(pos) = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos()) else { return };
        let near = if pos.y < gap.center().y { [up, down] } else { [down, up] };
        let Some(target) = near.into_iter().find(|t| self.ui_drawn.contains_key(t)) else { return };
        let (g, at) = &self.ui_drawn[&target];
        let here = g.cursor_from_pos(pos - *at).index.0;
        if resp.clicked() {
            self.selected.clear();
            self.pending_focus = Some((target, CursorReq::At(here)));
        } else if resp.drag_started() {
            self.selected.clear();
            self.pending_focus = Some((target.clone(), CursorReq::At(here)));
            self.ui_gap_drag = Some((target, here));
        } else if resp.dragged()
            && let Some((from, anchor)) = self.ui_gap_drag.clone()
            && let Some(pos) = ui.ctx().pointer_interact_pos()
        {
            if self.row_rects.iter().any(|(id, r)| pos.y >= r.top() && pos.y < r.bottom() && *id != from.block) {
                let text = self.text_id(&from);
                self.start_span(ui, (from.block, anchor), text);
            } else if let Some((g, at)) = self.ui_drawn.get(&from).or_else(|| self.galleys.get(&from)) {
                // Still in its own block: the text from where the drag started to the pointer.
                let to = g.cursor_from_pos(pos - *at).index.0;
                self.pending_focus = Some((from, CursorReq::Range(anchor, to)));
            }
        }
    }

    /// Applies a pending focus or caret restore to a text before it is drawn.
    fn focus_requests(&mut self, ui: &mut Ui, target: &TextTarget, egui_id: EguiId) {
        if let Some((t, req)) = self.pending_focus.clone()
            && t == *target
        {
            self.pending_focus = None;
            ui.memory_mut(|m| m.request_focus(egui_id));
            let len = match target.cell {
                None => self.row(&target.block).map_or(0, |r| r.block.text.char_len()),
                Some((r, c)) => self.row(&target.block).and_then(|row| row.block.rows.get(r).and_then(|x| x.get(c))).map_or(0, RichText::char_len),
            };
            let range = match req {
                CursorReq::At(i) => CCursorRange::one(CCursor::new(i.min(len))),
                CursorReq::Start => CCursorRange::one(CCursor::new(0)),
                CursorReq::End => CCursorRange::one(CCursor::new(len)),
                CursorReq::Range(a, b) => CCursorRange::two(CCursor::new(a.min(len)), CCursor::new(b.min(len))),
                CursorReq::Above(x) | CursorReq::Below(x) => {
                    let pos = self.galleys.get(target).map(|(g, gpos)| {
                        let y = if matches!(req, CursorReq::Above(_)) { g.size().y - 2.0 } else { 2.0 };
                        g.cursor_from_pos(vec2(x - gpos.x, y))
                    });
                    CCursorRange::one(pos.unwrap_or(CCursor::new(if matches!(req, CursorReq::Above(_)) { len } else { 0 })))
                }
            };
            // A fresh state: one left from before (an undo, say) may still hold an input
            // method's unfinished character, whose place in the text is gone.
            let mut state = TextEditState::default();
            state.cursor.set_char_range(Some(range));
            state.store(ui.ctx(), egui_id);
            self.caret = Some((target.clone(), range.primary.index.0, range.secondary.index.0));
        }
        if let Some((t, a, b)) = self.caret_fix.clone()
            && t == *target
        {
            self.caret_fix = None;
            if let Some(mut state) = TextEditState::load(ui.ctx(), egui_id) {
                state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(b), CCursor::new(a))));
                state.store(ui.ctx(), egui_id);
            }
        }
    }

    fn track_ime(&mut self, ui: &Ui) {
        ui.input(|i| {
            for e in &i.events {
                if let egui::Event::Ime(ime) = e {
                    match ime {
                        egui::ImeEvent::Preedit { text, .. } => self.composing = !text.is_empty(),
                        egui::ImeEvent::Commit(_) => self.composing = false,
                        _ => {}
                    }
                }
            }
        });
        self.session.composing = self.composing;
    }

    /// Structural keys, taken before the text field sees them. Returns true if one was.
    fn keys_before(&mut self, ui: &mut Ui, row: usize, target: &TextTarget, before: Option<CCursorRange>) -> bool {
        let cmd = Modifiers::COMMAND;
        let id = target.block.clone();
        let kind = self.rows[row].block.kind;
        let len = match target.cell {
            None => self.rows[row].block.text.char_len(),
            Some((r, c)) => self.rows[row].block.rows.get(r).and_then(|x| x.get(c)).map_or(0, RichText::char_len),
        };
        let (cur, sel) = match before {
            Some(r) => {
                let [a, b] = r.sorted_cursors();
                (r.primary.index.0, (a.index.0, b.index.0))
            }
            None => (0, (0, 0)),
        };
        let collapsed = sel.0 == sel.1;

        // Menus take the arrow keys while open.
        if let Some(s) = &mut self.slash
            && s.target == *target
        {
            let n = slash_matches(&s.query, self.ai.continue_writing).len();
            let (up, down, choose, esc) = ui.input_mut(|i| {
                (
                    i.consume_key(Modifiers::NONE, Key::ArrowUp),
                    i.consume_key(Modifiers::NONE, Key::ArrowDown),
                    consume_enter(i) || i.consume_key(Modifiers::NONE, Key::Tab),
                    i.consume_key(Modifiers::NONE, Key::Escape),
                )
            });
            if up {
                s.selected = (s.selected + n.max(1) - 1) % n.max(1);
            }
            if down {
                s.selected = (s.selected + 1) % n.max(1);
            }
            if esc {
                self.slash = None;
            } else if choose {
                let s = s.clone();
                self.run_slash(&s);
                return true;
            }
            if up || down || choose || esc {
                return true;
            }
        }
        if let Some(pk) = &mut self.picker
            && pk.target == *target
        {
            let (up, down, choose, esc) = ui.input_mut(|i| {
                (
                    i.consume_key(Modifiers::NONE, Key::ArrowUp),
                    i.consume_key(Modifiers::NONE, Key::ArrowDown),
                    consume_enter(i) || i.consume_key(Modifiers::NONE, Key::Tab),
                    i.consume_key(Modifiers::NONE, Key::Escape),
                )
            });
            if up {
                pk.selected = pk.selected.saturating_sub(1);
            }
            if down {
                pk.selected += 1;
            }
            if esc {
                self.picker = None;
            } else if choose {
                self.ui_choose_link = true;
            }
            if up || down || choose || esc {
                return true;
            }
        }

        // Inside tables: Tab moves between cells, Enter goes down.
        if let Some((r, c)) = target.cell {
            let rows = self.rows[row].block.rows.len();
            let cols = self.rows[row].block.columns();
            let (stab, tab, enter) = ui.input_mut(|i| {
                (i.consume_key(Modifiers::SHIFT, Key::Tab), i.consume_key(Modifiers::NONE, Key::Tab), !self.composing && i.consume_key(Modifiers::NONE, Key::Enter))
            });
            if tab || stab || enter {
                let (nr, nc) = if tab {
                    if c + 1 < cols { (r, c + 1) } else { (r + 1, 0) }
                } else if stab {
                    if c > 0 { (r, c - 1) } else { (r.saturating_sub(1), cols.saturating_sub(1)) }
                } else {
                    (r + 1, c)
                };
                if nr >= rows {
                    self.cmds.push(Cmd::TableRow { id: id.clone(), at: rows, insert: true });
                }
                self.pending_focus = Some((TextTarget::cell(&id, nr, nc), CursorReq::End));
                return true;
            }
        }

        // ⇧Tab first: a plain Tab pattern takes ⇧Tab too.
        let (stab, tab, esc) = ui.input_mut(|i| (i.consume_key(Modifiers::SHIFT, Key::Tab), i.consume_key(Modifiers::NONE, Key::Tab), i.consume_key(Modifiers::NONE, Key::Escape)));
        if target.cell.is_none() {
            if tab {
                self.cmds.push(Cmd::Indent(vec![id.clone()]));
                self.pending_focus = Some((target.clone(), CursorReq::At(cur)));
                return true;
            }
            if stab {
                self.cmds.push(Cmd::Outdent(vec![id.clone()]));
                self.pending_focus = Some((target.clone(), CursorReq::At(cur)));
                return true;
            }
        }
        if esc {
            self.selected = vec![id.clone()];
            self.select_anchor = Some(id);
            ui.memory_mut(|m| m.surrender_focus(self.text_id(target)));
            self.caret = None;
            return true;
        }

        // ⌘A on an already fully selected (or empty) text selects every block.
        if target.cell.is_none() && (len == 0 || (sel.0 == 0 && sel.1 == len)) && ui.input_mut(|i| i.consume_key(cmd, Key::A)) {
            self.selected = self.rows.iter().map(|r| r.block.id.clone()).collect();
            self.select_anchor = self.selected.first().cloned();
            ui.memory_mut(|m| m.surrender_focus(self.text_id(target)));
            self.caret = None;
            return true;
        }
        // ⌘⌥0–8 turn the block into another type (Notion's shortcuts).
        if target.cell.is_none() {
            let turn = [
                (Key::Num0, BlockType::Paragraph, 0),
                (Key::Num1, BlockType::Heading, 1),
                (Key::Num2, BlockType::Heading, 2),
                (Key::Num3, BlockType::Heading, 3),
                (Key::Num4, BlockType::Todo, 0),
                (Key::Num5, BlockType::Bullet, 0),
                (Key::Num6, BlockType::Numbered, 0),
                (Key::Num7, BlockType::Toggle, 0),
                (Key::Num8, BlockType::Code, 0),
            ];
            for (k, kind_to, level) in turn {
                if ui.input_mut(|i| i.consume_key(cmd | Modifiers::ALT, k)) {
                    let props = if kind_to == BlockType::Heading { BlockProps::heading(level) } else { BlockProps::default() };
                    self.cmds.push(Cmd::SetType { id: id.clone(), kind: kind_to, props });
                    self.pending_focus = Some((target.clone(), CursorReq::At(cur)));
                    return true;
                }
            }
        }

        // Formatting shortcuts.
        let patches: [(Modifiers, Key, MarkPatch); 5] = [
            (cmd, Key::B, MarkPatch::Bold(true)),
            (cmd, Key::I, MarkPatch::Italic(true)),
            (cmd, Key::U, MarkPatch::Underline(true)),
            (cmd | Modifiers::SHIFT, Key::S, MarkPatch::Strike(true)),
            (cmd, Key::E, MarkPatch::Code(true)),
        ];
        if !kind.is_plain_text() {
            for (m, k, patch) in patches {
                if ui.input_mut(|i| i.consume_key(m, k)) {
                    self.toggle_mark(target, sel, patch);
                    return true;
                }
            }
            if ui.input_mut(|i| i.consume_key(cmd, Key::K)) && !collapsed {
                self.ui_link_edit = Some((target.clone(), sel.0..sel.1, String::new()));
                return true;
            }
        }

        // ⌃Space: how the sentence goes on.
        if self.ai.autocomplete && collapsed && target.cell.is_none() && ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Space)) {
            let (before, after) = self.text_around(target, cur);
            let asked = self.suggest(SuggestionKind::Complete { target: target.clone(), at: cur }, Ask::Complete { before, after });
            self.ui_events.push(asked);
            return true;
        }

        // Structural keys at the edges of the text.
        if self.composing {
            return false;
        }
        if target.cell.is_none() {
            let (bs, del, cmd_d, up_move, down_move) = ui.input_mut(|i| {
                (
                    collapsed && cur == 0 && i.consume_key(Modifiers::NONE, Key::Backspace),
                    collapsed && cur == len && i.consume_key(Modifiers::NONE, Key::Delete),
                    i.consume_key(cmd, Key::D),
                    i.consume_key(cmd | Modifiers::SHIFT, Key::ArrowUp),
                    i.consume_key(cmd | Modifiers::SHIFT, Key::ArrowDown),
                )
            });
            if bs {
                self.cmds.push(Cmd::MergeBackward { id });
                return true;
            }
            if del {
                self.cmds.push(Cmd::MergeForward { id });
                return true;
            }
            if cmd_d {
                self.cmds.push(Cmd::Duplicate(vec![id]));
                return true;
            }
            if up_move {
                self.cmds.push(Cmd::MoveUp(vec![id]));
                self.pending_focus = Some((target.clone(), CursorReq::At(cur)));
                return true;
            }
            if down_move {
                self.cmds.push(Cmd::MoveDown(vec![id]));
                self.pending_focus = Some((target.clone(), CursorReq::At(cur)));
                return true;
            }
            // Enter (or ⌘Enter) leaves a code block or quiz, as in any block; ⇧Enter, left to
            // the text, is a new line in it.
            if matches!(kind, BlockType::Code | BlockType::Quiz) && ui.input_mut(|i| i.consume_key(cmd, Key::Enter) || (!i.modifiers.shift && i.consume_key(Modifiers::NONE, Key::Enter))) {
                self.cmds.push(Cmd::ExitBlock { id });
                return true;
            }
        }

        // ↑/↓ on the first/last line and ←/→ at the ends move to the neighbouring block.
        let galley = self.galleys.get(target).map(|(g, _)| g.clone());
        if let Some(g) = galley
            && collapsed
        {
            let cursor = CCursor::new(cur);
            let rect = g.pos_from_cursor(cursor);
            let x = self.galleys.get(target).map_or(0.0, |(_, pos)| pos.x) + rect.left();
            let first_line = rect.top() < 1.0;
            let last_line = rect.bottom() >= g.size().y - 1.0;
            let (up, down, left, right) = ui.input_mut(|i| {
                (
                    first_line && i.consume_key(Modifiers::NONE, Key::ArrowUp),
                    last_line && i.consume_key(Modifiers::NONE, Key::ArrowDown),
                    cur == 0 && i.consume_key(Modifiers::NONE, Key::ArrowLeft),
                    cur == len && i.consume_key(Modifiers::NONE, Key::ArrowRight),
                )
            });
            if let Some((r, c)) = target.cell {
                let rows = self.rows[row].block.rows.len();
                let cols = self.rows[row].block.columns();
                let next = if up && r > 0 {
                    Some((r - 1, c, CursorReq::Above(x)))
                } else if down && r + 1 < rows {
                    Some((r + 1, c, CursorReq::Below(x)))
                } else if left && c > 0 {
                    Some((r, c - 1, CursorReq::End))
                } else if right && c + 1 < cols {
                    Some((r, c + 1, CursorReq::Start))
                } else {
                    None
                };
                if let Some((nr, nc, req)) = next {
                    self.pending_focus = Some((TextTarget::cell(&id, nr, nc), req));
                    return true;
                }
                if up || left {
                    return self.focus_neighbour(&id, false, CursorReq::End);
                }
                if down || right {
                    return self.focus_neighbour(&id, true, CursorReq::Start);
                }
                return false;
            }
            // From the very start of the body up to the title.
            if (up || left) && self.index(&id) == Some(0) {
                self.ui_to_title = true;
                return true;
            }
            if up {
                return self.focus_neighbour(&id, false, CursorReq::Above(x));
            }
            if down {
                return self.focus_neighbour(&id, true, CursorReq::Below(x));
            }
            if left {
                return self.focus_neighbour(&id, false, CursorReq::End);
            }
            if right {
                return self.focus_neighbour(&id, true, CursorReq::Start);
            }
        }

        // Pasting several lines makes blocks.
        let paste = ui.input_mut(|i| {
            let pos = i.events.iter().position(|e| matches!(e, egui::Event::Paste(t) if t.contains('\n')))?;
            match i.events.remove(pos) {
                egui::Event::Paste(t) => Some(t),
                _ => None,
            }
        });
        if let Some(text) = paste {
            if kind.is_plain_text() || target.cell.is_some() {
                // Code keeps the lines; cells flatten them.
                let flat = if target.cell.is_some() { text.replace('\n', " ") } else { text };
                ui.input_mut(|i| i.events.push(egui::Event::Paste(flat)));
                return false;
            }
            let blocks = if parse::looks_like_markdown(&text) { parse::markdown_to_blocks(&text) } else { parse::plain_to_blocks(&text) };
            if !collapsed {
                let target2 = target.clone();
                self.cmds.push(Cmd::Replace { target: target2, range: sel.0..sel.1, with: RichText::new(), caret: None });
            }
            self.cmds.push(Cmd::PasteAt { target: target.clone(), at: sel.0, blocks });
            return true;
        }
        // A URL pasted over a selection links it.
        if !collapsed && !kind.is_plain_text() {
            let url = ui.input_mut(|i| {
                let pos = i.events.iter().position(|e| matches!(e, egui::Event::Paste(t) if is_url(t)))?;
                match i.events.remove(pos) {
                    egui::Event::Paste(t) => Some(t),
                    _ => None,
                }
            });
            if let Some(url) = url {
                self.cmds.push(Cmd::Format { target: target.clone(), range: sel.0..sel.1, patch: MarkPatch::Link(Some(url.trim().to_owned())) });
                return true;
            }
        }
        false
    }

    /// After typing: Enter splits, `/` opens the menu, Markdown shortcuts convert.
    fn keys_after(&mut self, ui: &mut Ui, row: usize, target: &TextTarget, output: &egui::text_edit::TextEditOutput, changed: bool, before_len: usize) {
        let kind = self.rows[row].block.kind;
        let id = target.block.clone();
        let cur = output.cursor_range.map_or(0, |r| r.primary.index.0);
        let text = match target.cell {
            None => self.rows[row].block.text.clone(),
            Some((r, c)) => self.rows[row].block.rows.get(r).and_then(|x| x.get(c)).cloned().unwrap_or_default(),
        };
        let caret_rect = output.galley.pos_from_cursor(CCursor::new(cur)).translate(output.galley_pos.to_vec2());

        if target.cell.is_none() && !matches!(kind, BlockType::Code | BlockType::Quiz) && !self.composing && ui.input_mut(consume_enter) {
            self.slash = None;
            self.picker = None;
            self.cmds.push(Cmd::Split { id, at: cur });
            return;
        }

        if !changed {
            // Close menus when the caret leaves them.
            if let Some(s) = &self.slash
                && s.target == *target
                && (cur <= s.at || cur > text.char_len())
            {
                self.slash = None;
            }
            return;
        }
        let chars: Vec<char> = text.as_str().chars().collect();
        let typed_one = text.char_len() == before_len + 1 && cur > 0;
        let just = if typed_one { chars.get(cur - 1).copied() } else { None };

        // Slash menu: open on `/` at the start or after a space; track the query.
        if !kind.is_plain_text() {
            if just == Some('/') && (cur == 1 || chars.get(cur - 2).is_some_and(|c| c.is_whitespace())) {
                self.slash = Some(Slash { target: target.clone(), at: cur - 1, query: String::new(), selected: 0, anchor: caret_rect.left_bottom() });
                self.picker = None;
                return;
            }
            if let Some(s) = &mut self.slash
                && s.target == *target
            {
                if cur > s.at && chars.get(s.at) == Some(&'/') {
                    s.query = chars[s.at + 1..cur].iter().collect();
                    s.selected = 0;
                    if s.query.chars().count() > 24 || s.query.ends_with("  ") || slash_matches(&s.query, self.ai.continue_writing).is_empty() && s.query.ends_with(' ') {
                        self.slash = None;
                    }
                } else {
                    self.slash = None;
                }
            }
            // `[[` opens the page picker.
            if just == Some('[') && cur >= 2 && chars[cur - 2] == '[' {
                self.picker = Some(LinkPicker { target: target.clone(), at: cur - 2, query: String::new(), selected: 0, anchor: caret_rect.left_bottom() });
                self.slash = None;
                return;
            }
            if let Some(pk) = &mut self.picker
                && pk.target == *target
            {
                if cur >= pk.at + 2 && chars.get(pk.at) == Some(&'[') && chars.get(pk.at + 1) == Some(&'[') {
                    pk.query = chars[pk.at + 2..cur].iter().collect();
                    if pk.query.contains("]]") {
                        self.picker = None;
                    }
                } else {
                    self.picker = None;
                }
            }
        }

        if target.cell.is_some() || !typed_one {
            return;
        }
        // Markdown shortcuts at the start of a block (paragraphs, list items, quotes…).
        let shortcuts_ok = !kind.is_plain_text() && kind != BlockType::Heading;
        if shortcuts_ok && just == Some(' ') {
            let prefix: String = chars[..cur].iter().collect();
            let conv = |k: BlockType, props: BlockProps| Some((k, props));
            let found = match prefix.as_str() {
                "# " => conv(BlockType::Heading, BlockProps::heading(1)),
                "## " => conv(BlockType::Heading, BlockProps::heading(2)),
                "### " => conv(BlockType::Heading, BlockProps::heading(3)),
                "- " | "* " | "+ " => conv(BlockType::Bullet, BlockProps::default()),
                "[] " | "[ ] " => conv(BlockType::Todo, BlockProps::default()),
                "[x] " => conv(BlockType::Todo, BlockProps { checked: true, ..Default::default() }),
                "> " | "\" " => conv(BlockType::Quote, BlockProps::default()),
                ">> " => conv(BlockType::Toggle, BlockProps::default()),
                p if p.len() >= 3 && p.ends_with(". ") && p[..p.len() - 2].chars().all(|c| c.is_ascii_digit()) => conv(BlockType::Numbered, BlockProps::default()),
                _ => None,
            };
            if let Some((k, props)) = found
                && (k != kind || k == BlockType::Heading)
            {
                self.slash = None;
                self.cmds.push(Cmd::Convert { id, remove: 0..cur, kind: k, props });
                return;
            }
        }
        if kind == BlockType::Paragraph && cur == 3 && text.as_str().starts_with("```") {
            self.cmds.push(Cmd::Convert { id, remove: 0..3, kind: BlockType::Code, props: BlockProps::default() });
            return;
        }
        if kind == BlockType::Paragraph && text.as_str() == "---" {
            self.cmds.push(Cmd::Convert { id, remove: 0..3, kind: BlockType::Divider, props: BlockProps::default() });
            return;
        }
        // Inline Markdown: **bold**, *italic*, `code`, ~~strike~~, $math$.
        if !kind.is_plain_text()
            && let Some(c) = just
            && let Some(cmd) = inline_markdown(&text, cur, c, target)
        {
            self.cmds.push(cmd);
        }
    }

    /// Bold etc. on a selection; with a collapsed caret, the next typed text.
    fn toggle_mark(&mut self, target: &TextTarget, sel: (usize, usize), patch: MarkPatch) {
        let text = self.row(&target.block).map(|r| match target.cell {
            None => r.block.text.clone(),
            Some((a, b)) => r.block.rows.get(a).and_then(|x| x.get(b)).cloned().unwrap_or_default(),
        });
        let Some(text) = text else { return };
        if sel.0 == sel.1 {
            let mut m = self.pending_marks.clone().unwrap_or_else(|| text.marks_for_insert(sel.0));
            let on = !patch.holds_in(&m);
            if on { patch.apply(&mut m) } else { patch.cleared().apply(&mut m) }
            self.pending_marks = Some(m);
            return;
        }
        let all = text.all_have(sel.0..sel.1, &patch);
        let p = if all { patch.cleared() } else { patch };
        self.cmds.push(Cmd::Format { target: target.clone(), range: sel.0..sel.1, patch: p });
        self.pending_focus = Some((target.clone(), CursorReq::Range(sel.0, sel.1)));
    }

    fn run_slash(&mut self, s: &Slash) {
        let items = slash_matches(&s.query, self.ai.continue_writing);
        self.slash = None;
        let Some(item) = items.get(s.selected.min(items.len().saturating_sub(1))) else { return };
        let end = s.at + 1 + s.query.chars().count();
        let id = s.target.block.clone();
        match item.action.clone() {
            SlashAction::Block(kind, level) => {
                let mut props = BlockProps::default();
                if kind == BlockType::Heading {
                    props.level = level;
                }
                if kind == BlockType::Callout {
                    props = BlockProps::callout();
                }
                self.cmds.push(Cmd::Convert { id: id.clone(), remove: s.at..end, kind, props });
            }
            SlashAction::Subpage => {
                let page = Id::new_v4();
                self.cmds.push(Cmd::Convert { id, remove: s.at..end, kind: BlockType::Subpage, props: BlockProps::subpage(&page.to_string()) });
                self.ui_events.push(EditorEvent::CreateSubpage(page));
            }
            SlashAction::PageLink => {
                self.cmds.push(Cmd::Replace { target: s.target.clone(), range: s.at..end, with: RichText::plain("[["), caret: Some(s.at + 2) });
                self.picker = Some(LinkPicker { target: s.target.clone(), at: s.at, query: String::new(), selected: 0, anchor: s.anchor });
            }
            SlashAction::InlineEquation => {
                let math = Marks { math: true, ..Default::default() };
                self.cmds.push(Cmd::Replace { target: s.target.clone(), range: s.at..end, with: RichText::styled("x", math), caret: None });
                self.pending_focus = Some((s.target.clone(), CursorReq::Range(s.at, s.at + 1)));
            }
            SlashAction::ContinueWriting => {
                self.cmds.push(Cmd::Replace { target: s.target.clone(), range: s.at..end, with: RichText::new(), caret: Some(s.at) });
                self.ui_continue_after = Some(id);
            }
        }
    }

    fn slash_ui(&mut self, ui: &mut Ui, cx: &mut EditorCtx) {
        let Some(s) = self.slash.clone() else { return };
        let items = slash_matches(&s.query, self.ai.continue_writing);
        if items.is_empty() {
            if s.query.chars().count() > 3 {
                self.slash = None;
            }
            return;
        }
        let p = cx.palette;
        let mut chosen = None;
        egui::Area::new(EguiId::unique(("slash", self.page_id))).order(egui::Order::Foreground).fixed_pos(s.anchor + vec2(0.0, 4.0)).show(ui.ctx(), |ui| {
            Frame::popup(ui.style()).inner_margin(Margin::same(6)).show(ui, |ui| {
                ui.set_width(300.0);
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    ui.label(egui::RichText::new("Basic blocks").size(11.5).color(p.muted));
                    for (k, it) in items.iter().enumerate() {
                        let active = k == s.selected.min(items.len() - 1);
                        let resp = menu_row(ui, it.icon, it.title, Some(it.hint), active, p);
                        if active {
                            resp.scroll_to_me(None);
                        }
                        if resp.clicked() {
                            chosen = Some(k);
                        }
                        if resp.hovered()
                            && let Some(sl) = &mut self.slash
                        {
                            sl.selected = k;
                        }
                    }
                });
            });
        });
        if let Some(k) = chosen {
            let mut s2 = s.clone();
            s2.selected = k;
            self.run_slash(&s2);
        }
    }

    fn picker_ui(&mut self, ui: &mut Ui, cx: &mut EditorCtx) {
        let choose_now = std::mem::take(&mut self.ui_choose_link);
        let Some(pk) = self.picker.clone() else { return };
        let p = cx.palette;
        let matches = page_matches(cx.pages, &pk.query, self.page_id);
        let create = cx.can_create_pages && !pk.query.trim().is_empty();
        let n = matches.len() + usize::from(create);
        if n == 0 {
            return;
        }
        let sel = pk.selected.min(n - 1);
        let mut chosen: Option<usize> = choose_now.then_some(sel);
        egui::Area::new(EguiId::unique(("picker", self.page_id))).order(egui::Order::Foreground).fixed_pos(pk.anchor + vec2(0.0, 4.0)).show(ui.ctx(), |ui| {
            Frame::popup(ui.style()).inner_margin(Margin::same(6)).show(ui, |ui| {
                ui.set_width(320.0);
                ui.label(egui::RichText::new("Link to page").size(11.5).color(p.muted));
                for (k, page) in matches.iter().enumerate() {
                    let resp = page_row(ui, page, k == sel, p);
                    if resp.clicked() {
                        chosen = Some(k);
                    }
                }
                if create {
                    let resp = menu_row(ui, ICON_ADD, &format!("Create \u{201c}{}\u{201d}", pk.query.trim()), Some("New page next to this one"), sel == matches.len(), p);
                    if resp.clicked() {
                        chosen = Some(matches.len());
                    }
                }
            });
        });
        let Some(k) = chosen else { return };
        self.picker = None;
        let end = pk.at + 2 + pk.query.chars().count();
        let (pid, title) = if k < matches.len() {
            (matches[k].id, matches[k].display_title().to_owned())
        } else {
            let id = Id::new_v4();
            let title = pk.query.trim().to_owned();
            self.ui_events.push(EditorEvent::CreateLinkedPage { id, title: title.clone() });
            (id, title)
        };
        let mut link = RichText::styled(&title, Marks { page: Some(pid.to_string()), ..Default::default() });
        link.push_str(" ", Marks::default());
        let caret = pk.at + link.char_len();
        self.cmds.push(Cmd::Replace { target: pk.target.clone(), range: pk.at..end, with: link, caret: Some(caret) });
    }

    /// The floating formatting toolbar over a text selection.
    fn toolbar_ui(&mut self, ui: &mut Ui, cx: &mut EditorCtx) {
        let p = cx.palette;
        // Link editing popup.
        if let Some((target, range, mut url)) = self.ui_link_edit.take() {
            let anchor = self.galleys.get(&target).map(|(g, pos)| *pos + g.pos_from_cursor(CCursor::new(range.start)).left_bottom().to_vec2()).unwrap_or(ui.max_rect().center());
            let mut keep = true;
            egui::Area::new(EguiId::unique(("link-edit", self.page_id))).order(egui::Order::Foreground).fixed_pos(anchor + vec2(0.0, 6.0)).show(ui.ctx(), |ui| {
                Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let r = ui.add(TextEdit::singleline(&mut url).hint_text("Paste a link…").desired_width(260.0).margin(crate::ui::widgets::FIELD_MARGIN));
                        let entered = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                        // Take focus from the text once, when the popup opens.
                        let opened = EguiId::unique(("link-edit-focused", self.page_id));
                        if !ui.ctx().data(|d| d.get_temp::<bool>(opened).unwrap_or(false)) {
                            r.request_focus();
                            ui.ctx().data_mut(|d| d.insert_temp(opened, true));
                        }
                        if entered || ui.button("Link").clicked() {
                            let v = url.trim();
                            let patch = MarkPatch::Link(if v.is_empty() { None } else { Some(normalize_url(v)) });
                            self.cmds.push(Cmd::Format { target: target.clone(), range: range.clone(), patch });
                            self.pending_focus = Some((target.clone(), CursorReq::At(range.end)));
                            keep = false;
                        }
                        if ui.input(|i| i.key_pressed(Key::Escape)) {
                            self.pending_focus = Some((target.clone(), CursorReq::Range(range.start, range.end)));
                            keep = false;
                        }
                    });
                });
            });
            if keep {
                self.ui_link_edit = Some((target, range, url));
            } else {
                ui.ctx().data_mut(|d| d.remove_temp::<bool>(EguiId::unique(("link-edit-focused", self.page_id))));
            }
            return;
        }
        // A click on the toolbar takes the focus (and the caret) from the text: the toolbar
        // stays for its selection while the pointer is on it, one of its menus is open or its
        // "Edit with AI" field is being typed in.
        let ai_field = EguiId::unique(("toolbar-ai", self.page_id));
        let on_toolbar = self.ui_toolbar.as_ref().is_some_and(|(_, rect)| ui.ctx().pointer_hover_pos().is_some_and(|p| rect.contains(p)) || egui::Popup::is_any_open(ui.ctx()) || ui.memory(|m| m.has_focus(ai_field)));
        // A character an input method is putting together is held as a range, not selected; a
        // selection whose text gave the keyboard to another field (find, the title) has none.
        let selection = match self.caret.clone() {
            Some(c) if c.1 != c.2 && !self.composing && ui.memory(|m| m.has_focus(self.text_id(&c.0))) => Some(c),
            _ if on_toolbar => self.ui_toolbar.as_ref().map(|(s, _)| s.clone()),
            _ => None,
        };
        let Some((target, a, b)) = selection else {
            self.ui_toolbar = None;
            return;
        };
        if self.slash.is_some() || self.picker.is_some() || (ui.input(|i| i.pointer.primary_down()) && !on_toolbar) {
            return;
        }
        let Some(row) = self.row(&target.block) else { return };
        if row.block.kind.is_plain_text() {
            return;
        }
        let (kind, level) = (row.block.kind, row.block.props.level);
        let (lo, hi) = (a.min(b), a.max(b));
        let Some((g, pos)) = self.galleys.get(&target).cloned() else { return };
        let top = g.pos_from_cursor(CCursor::new(lo)).translate(pos.to_vec2());
        let text = match target.cell {
            None => row.block.text.clone(),
            Some((r, c)) => row.block.rows.get(r).and_then(|x| x.get(c)).cloned().unwrap_or_default(),
        };
        let marks = text.common_marks(lo..hi);
        let mut action: Option<MarkPatch> = None;
        let mut clear = false;
        let mut turn: Option<(BlockType, u8)> = None;
        let (ai, mut rewrite, mut ask_about, mut instruction) = (self.ai.available, None, false, None);
        // Above the selection, or below it where there is no room above (near the top).
        let height = self.ui_toolbar.as_ref().map_or(120.0, |(_, r)| r.height());
        let above = top.top() - height - 8.0;
        let at = if above >= ui.clip_rect().top() { pos2(top.left(), above) } else { g.pos_from_cursor(CCursor::new(hi)).translate(pos.to_vec2()).left_bottom() + vec2(0.0, 8.0) };
        let at = pos2(at.x.max(ui.clip_rect().left() + 8.0), at.y);
        let shown = egui::Area::new(EguiId::unique(("toolbar", self.page_id))).order(egui::Order::Foreground).fixed_pos(at).show(ui.ctx(), |ui| {
            Frame::popup(ui.style()).inner_margin(Margin::same(6)).show(ui, |ui| {
                // As wide as its row of buttons; the rows above and below fill it.
                ui.set_width(9.0 * 34.0 + 8.0 * 2.0);
                ui.spacing_mut().item_spacing = vec2(2.0, 4.0);
                // What kind of block this is; a click turns it into another.
                if target.cell.is_none() {
                    let is = |k: BlockType, l: u8| k == kind && (k != BlockType::Heading || l == level);
                    let label = egui::RichText::new(format!("{}  {}", kind_icon(kind, level).codepoint, kind_name(kind, level))).size(13.5).color(p.text);
                    let more = egui::RichText::new(ICON_CHEVRON_RIGHT.codepoint).color(p.muted);
                    let kind_btn = ui.add(egui::Button::new(label).right_text(more).frame_when_inactive(false).min_size(vec2(ui.available_width(), 28.0))).on_hover_text("Turn into");
                    egui::Popup::menu(&kind_btn).show(|ui| {
                        ui.label(egui::RichText::new("Turn into").size(11.5).color(p.muted));
                        for (label, k, l) in turn_into_options() {
                            if ui.add(egui::Button::selectable(is(k, l), format!("{}  {label}", kind_icon(k, l).codepoint))).clicked() {
                                turn = Some((k, l));
                            }
                        }
                    });
                    ui.separator();
                }
                ui.horizontal(|ui| {
                    let colored = marks.color.is_some() || marks.highlight.is_some();
                    let color_btn = icon_button(ui, ICON_FORMAT_COLOR_TEXT, 18.0, if colored { p.link } else { p.text }, "Color");
                    egui::Popup::menu(&color_btn).show(|ui| {
                        if let Some(patch) = color_menu(ui, p) {
                            action = Some(patch);
                        }
                    });
                    let ctx = ui.ctx().clone();
                    let keys = |m: Modifiers, k: Key| ctx.format_shortcut(&KeyboardShortcut::new(m, k));
                    let cmd = Modifiers::COMMAND;
                    let mut tb = |ui: &mut Ui, i: egui_material_icons::MaterialIcon, on: bool, tip: &str, patch: MarkPatch| {
                        let color = if on { p.link } else { p.text };
                        if icon_button(ui, i, 18.0, color, tip).clicked() {
                            action = Some(if on { patch.cleared() } else { patch });
                        }
                    };
                    tb(ui, ICON_FORMAT_BOLD, marks.bold, &format!("Bold  {}", keys(cmd, Key::B)), MarkPatch::Bold(true));
                    tb(ui, ICON_FORMAT_ITALIC, marks.italic, &format!("Italic  {}", keys(cmd, Key::I)), MarkPatch::Italic(true));
                    tb(ui, ICON_FORMAT_UNDERLINED, marks.underline, &format!("Underline  {}", keys(cmd, Key::U)), MarkPatch::Underline(true));
                    tb(ui, ICON_STRIKETHROUGH_S, marks.strike, &format!("Strikethrough  {}", keys(cmd | Modifiers::SHIFT, Key::S)), MarkPatch::Strike(true));
                    tb(ui, ICON_CODE, marks.code, &format!("Code  {}", keys(cmd, Key::E)), MarkPatch::Code(true));
                    tb(ui, ICON_FUNCTIONS, marks.math, "Equation", MarkPatch::Math(true));
                    if icon_button(ui, ICON_LINK, 18.0, if marks.link.is_some() { p.link } else { p.text }, &format!("Link  {}", keys(cmd, Key::K))).clicked() {
                        self.ui_link_edit = Some((target.clone(), lo..hi, marks.link.clone().unwrap_or_default()));
                    }
                    if icon_button(ui, ICON_FORMAT_CLEAR, 18.0, p.text, "Clear formatting").clicked() {
                        clear = true;
                    }
                });
                // Rewrite the selection as typed, in one of the usual ways, or ask about it.
                if ai {
                    ui.separator();
                    ui.horizontal(|ui| {
                        let hint = format!("{}  Edit with AI…", ICON_AUTO_AWESOME.codepoint);
                        let field = ui.add(TextEdit::singleline(&mut self.ui_ai_edit).id(ai_field).hint_text(hint).desired_width(ui.available_width() - 32.0).margin(crate::ui::widgets::FIELD_MARGIN));
                        if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !self.ui_ai_edit.trim().is_empty() {
                            instruction = Some(std::mem::take(&mut self.ui_ai_edit).trim().to_owned());
                        }
                        let ai_btn = icon_button(ui, ICON_EXPAND_MORE, 18.0, p.link, "Rewrite with AI");
                        egui::Popup::menu(&ai_btn).width(220.0).show(|ui| {
                            ui.label(egui::RichText::new("Rewrite with AI").size(11.5).color(p.muted));
                            for (k, (label, _)) in REWRITES.iter().enumerate() {
                                if ui.button(*label).clicked() {
                                    rewrite = Some(k);
                                }
                            }
                            ui.separator();
                            if ui.button("Ask AI about this…").clicked() {
                                ask_about = true;
                            }
                        });
                    });
                }
            });
        });
        self.ui_toolbar = Some(((target.clone(), a, b), shown.response.rect));
        let selected = text.slice(lo..hi).as_str().to_owned();
        if let Some(how) = rewrite.map(|k| REWRITES[k].1.to_owned()).or(instruction) {
            let kind = SuggestionKind::Rewrite { target: target.clone(), range: lo..hi, original: selected.clone() };
            let asked = self.suggest(kind, Ask::Rewrite { how, text: selected.clone() });
            self.ui_events.push(asked);
            // The suggestion shows under the text: the toolbar goes.
            self.caret = None;
            self.ui_toolbar = None;
            ui.memory_mut(|m| m.surrender_focus(ai_field));
        }
        if ask_about {
            self.ui_events.push(EditorEvent::AskAbout(selected));
        }
        if clear {
            for patch in [MarkPatch::Bold(false), MarkPatch::Italic(false), MarkPatch::Underline(false), MarkPatch::Strike(false), MarkPatch::Code(false), MarkPatch::Color(None), MarkPatch::Highlight(None)] {
                self.cmds.push(Cmd::Format { target: target.clone(), range: lo..hi, patch });
            }
            self.pending_focus = Some((target, CursorReq::Range(lo, hi)));
        } else if let Some(patch) = action {
            self.cmds.push(Cmd::Format { target: target.clone(), range: lo..hi, patch });
            self.pending_focus = Some((target, CursorReq::Range(lo, hi)));
        } else if let Some((k, l)) = turn {
            self.cmds.push(Cmd::SetType { id: target.block.clone(), kind: k, props: turn_into_props(k, l) });
            self.pending_focus = Some((target, CursorReq::Range(lo, hi)));
        }
    }

    /// The ＋ and ⋮⋮ beside a hovered block.
    fn gutter_ui(&mut self, ui: &mut Ui, i: usize, rect: Rect, indent: f32, cx: &mut EditorCtx) {
        let p = cx.palette;
        let id = self.rows[i].block.id.clone();
        let kind = self.rows[i].block.kind;
        let style = TextStyle::for_block(kind, self.rows[i].block.props.level, false, p);
        let y = rect.top() + style.row_height(ui) / 2.0;
        let x = rect.left() + indent - 6.0;
        let plus = Rect::from_center_size(pos2(x - 34.0, y), vec2(22.0, 24.0));
        let handle = Rect::from_center_size(pos2(x - 12.0, y), vec2(18.0, 24.0));

        let plus_resp = ui.interact(plus, EguiId::unique(("plus", &id)), Sense::click());
        let handle_resp = ui.interact(handle, EguiId::unique(("handle", &id)), Sense::click_and_drag());
        for (r, glyph) in [(&plus_resp, ICON_ADD), (&handle_resp, ICON_DRAG_INDICATOR)] {
            if r.hovered() {
                ui.painter().rect_filled(r.rect, CornerRadius::same(4), p.hover);
            }
            ui.painter().text(r.rect.center(), Align2::CENTER_CENTER, glyph.codepoint, egui::FontId::new(18.0, glyph.font_family()), p.faint);
        }
        let plus_resp = plus_resp.on_hover_text("Click to add a block below");
        let handle_resp = handle_resp.on_hover_text("Drag to move · click for options");
        if plus_resp.clicked() {
            // A new paragraph with the slash menu open, like Notion.
            let new = NewBlock::paragraph(RichText::plain("/"));
            self.cmds.push(Cmd::InsertAfter { after: Some(id.clone()), blocks: vec![new], focus: true });
            self.ui_open_slash_on_new = true;
        }
        if handle_resp.is_pointer_button_down_on() {
            self.ui_handle_pressed = Some(id.clone());
        }
        if handle_resp.drag_started() {
            let ids = if self.selected.contains(&id) { self.selection_roots() } else { vec![id.clone()] };
            self.drag = Some(Drag { ids, target: None });
            self.menu_for = None;
        }
        if handle_resp.clicked() {
            self.menu_for = Some(id.clone());
            self.ui_menu_search = Some(String::new());
            self.ui_menu_pick = 0;
            // Its search takes the focus as it opens.
            ui.ctx().data_mut(|d| d.remove_temp::<bool>(EguiId::unique(("block-menu-search", self.page_id))));
            if !self.selected.contains(&id) {
                self.selected = vec![id.clone()];
            }
        }
        if self.menu_for.as_deref() == Some(id.as_str()) {
            let mut close = false;
            let popup = egui::Popup::new(EguiId::unique(("block-menu", &id)), ui.ctx().clone(), egui::PopupAnchor::from(handle), ui.layer_id())
                .open(true)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                // A menu: sub-menus open as rows, beside it.
                .kind(egui::PopupKind::Menu)
                .layout(egui::Layout::top_down_justified(egui::Align::Min))
                .style(egui::containers::menu::menu_style);
            let shown = popup.show(|ui| {
                let roots = self.selection_roots();
                let targets = if roots.is_empty() { vec![id.clone()] } else { roots };
                if let Some(action) = self.block_menu_ui(ui, &id, kind, &targets, p) {
                    self.run_block_action(ui.ctx(), action, &id, &targets, cx.images);
                    close = true;
                }
                if std::mem::take(&mut self.ui_menu_close) {
                    close = true;
                }
            });
            if close || shown.is_some_and(|r| r.response.should_close()) {
                self.menu_for = None;
                self.ui_menu_search = None;
                ui.ctx().data_mut(|d| d.remove_temp::<bool>(EguiId::unique(("block-menu-search", self.page_id))));
            }
        }
    }

    /// The ⋮⋮ menu: a search over its actions, the block's kind and colour, what can be done
    /// to it, and how long its text is. Returns the action chosen.
    fn block_menu_ui(&mut self, ui: &mut Ui, id: &str, kind: BlockType, targets: &[String], p: &Palette) -> Option<BlockAction> {
        ui.set_min_width(260.0);
        ui.set_max_width(260.0);
        let actions = block_actions(kind, self.one_picture(targets).is_some(), self.ai);
        let mut query = self.ui_menu_search.take().unwrap_or_default();
        let mut chosen = None;

        // The search takes the keys while it has the focus: ↑/↓ pick, Enter runs, Esc clears it or closes.
        let search_id = EguiId::unique(("block-menu-search", self.page_id));
        // Matches at the start of a word first: "red" is Red text before Numbered list.
        let matching = |query: &str| -> Vec<&MenuAction> {
            let q = query.trim().to_lowercase();
            if q.is_empty() {
                return Vec::new();
            }
            let mut found: Vec<&MenuAction> = actions.iter().filter(|a| a.label.to_lowercase().contains(&q)).collect();
            found.sort_by_key(|a| !a.label.to_lowercase().split_whitespace().any(|w| w.starts_with(&q)));
            found
        };
        if ui.memory(|m| m.has_focus(search_id)) {
            let (up, down, enter, esc) = ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::ArrowUp), i.consume_key(Modifiers::NONE, Key::ArrowDown), consume_enter(i), i.consume_key(Modifiers::NONE, Key::Escape)));
            let n = matching(&query).len().max(1);
            if up {
                self.ui_menu_pick = (self.ui_menu_pick + n - 1) % n;
            }
            if down {
                self.ui_menu_pick = (self.ui_menu_pick + 1) % n;
            }
            if enter {
                chosen = matching(&query).get(self.ui_menu_pick).map(|a| a.action.clone());
            }
            if esc {
                if query.is_empty() {
                    self.ui_menu_close = true;
                } else {
                    query.clear();
                }
            }
        }
        // ↑/↓ and Esc stay with the field: egui would move the focus with them.
        let keep = EventFilter { tab: false, horizontal_arrows: true, vertical_arrows: true, escape: true };
        let field = ui.add(TextEdit::singleline(&mut query).id(search_id).hint_text("Search actions…").event_filter(keep).desired_width(f32::INFINITY).margin(crate::ui::widgets::FIELD_MARGIN));
        // Take the focus once, when the menu opens.
        if !ui.ctx().data(|d| d.get_temp::<bool>(search_id).unwrap_or(false)) {
            field.request_focus();
            ui.ctx().data_mut(|d| d.insert_temp(search_id, true));
        }
        if field.changed() {
            self.ui_menu_pick = 0;
        }
        ui.add_space(4.0);

        let found = matching(&query);
        if query.trim().is_empty() {
            let (current, level) = self.row(id).map_or((kind, 0), |r| (r.block.kind, r.block.props.level));
            let name = if targets.len() > 1 { format!("{} blocks", targets.len()) } else { kind_name(current, level).to_owned() };
            ui.label(egui::RichText::new(name).size(11.5).color(p.muted));
            let turns: Vec<&MenuAction> = actions.iter().filter(|a| matches!(a.action, BlockAction::Turn(..))).collect();
            if !turns.is_empty() {
                ui.menu_button(format!("{}  Turn into", ICON_SYNC_ALT.codepoint), |ui| {
                    for a in &turns {
                        let BlockAction::Turn(k, l) = a.action else { continue };
                        let on = k == current && (k != BlockType::Heading || l == level);
                        if ui.add(egui::Button::selectable(on, format!("{}  {}", a.icon.codepoint, kind_name(k, l)))).clicked() {
                            chosen = Some(a.action.clone());
                        }
                    }
                });
            }
            if kind == BlockType::Callout {
                ui.menu_button(format!("{}  Color", ICON_PALETTE.codepoint), |ui| {
                    let current = self.row(id).map(|r| r.block.props.color.clone()).unwrap_or_default();
                    let current = if CALLOUT_COLORS.contains(&current.as_str()) { current } else { CALLOUT_DEFAULT.to_owned() };
                    for name in CALLOUT_COLORS {
                        // Room on the left for a dot of the colour.
                        let resp = ui.add(egui::Button::selectable(current == name, format!("      {}", capitalize(name))));
                        ui.painter().circle_filled(pos2(resp.rect.left() + 13.0, resp.rect.center().y), 5.0, p.callout_color(name));
                        if resp.clicked() {
                            chosen = Some(BlockAction::CalloutColor(name));
                        }
                    }
                });
            } else if actions.iter().any(|a| matches!(a.action, BlockAction::Color(_))) {
                ui.menu_button(format!("{}  Color", ICON_PALETTE.codepoint), |ui| {
                    if let Some(a) = color_menu(ui, p) {
                        chosen = Some(match a {
                            MarkPatch::Highlight(c) => BlockAction::Background(c),
                            MarkPatch::Color(c) => BlockAction::Color(c),
                            _ => return,
                        });
                    }
                });
            }
            ui.separator();
            let mut ai_part = false;
            for a in actions.iter().filter(|a| !matches!(a.action, BlockAction::Turn(..) | BlockAction::Color(_) | BlockAction::Background(_) | BlockAction::CalloutColor(_))) {
                let ai = matches!(a.action, BlockAction::AskAi | BlockAction::ContinueWriting);
                if ai && !ai_part {
                    ui.separator();
                    ai_part = true;
                }
                if menu_item(ui, a, false, p).clicked() {
                    chosen = Some(a.action.clone());
                }
            }
            // How long the text is, as a word processor tells.
            let texts: Vec<&RichText> = targets.iter().filter_map(|t| self.row(t)).filter(|r| r.block.kind.has_text()).map(|r| &r.block.text).collect();
            if !texts.is_empty() {
                ui.separator();
                let words: usize = texts.iter().map(|t| t.as_str().split_whitespace().count()).sum();
                let chars: usize = texts.iter().map(|t| t.as_str().chars().filter(|c| *c != '\n').count()).sum();
                let plural = |n: usize, one: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") };
                ui.label(egui::RichText::new(format!("{}, {}", plural(words, "word"), plural(chars, "character"))).size(11.5).color(p.muted));
            }
        } else {
            if found.is_empty() {
                ui.label(egui::RichText::new("No results").color(p.muted));
            }
            for (k, a) in found.iter().enumerate() {
                if menu_item(ui, a, k == self.ui_menu_pick, p).clicked() {
                    chosen = Some(a.action.clone());
                }
            }
        }
        self.ui_menu_search = Some(query);
        chosen
    }

    /// Does what the block menu chose to the blocks it was opened for (`id`, or the
    /// selection it is in).
    fn run_block_action(&mut self, ctx: &egui::Context, action: BlockAction, id: &str, targets: &[String], images: &mut ImageCache) {
        let with_text: Vec<String> = targets.iter().filter(|t| self.row(t).is_some_and(|r| r.block.kind.has_text())).cloned().collect();
        let format = |patch: MarkPatch, ed: &mut Self| {
            for t in &with_text {
                let Some(row) = ed.row(t) else { continue };
                let len = row.block.text.char_len();
                if !row.block.kind.is_plain_text() && len > 0 {
                    ed.cmds.push(Cmd::Format { target: TextTarget::block(t), range: 0..len, patch: patch.clone() });
                }
            }
        };
        match action {
            BlockAction::Turn(k, level) => {
                let props = turn_into_props(k, level);
                for t in &with_text {
                    self.cmds.push(Cmd::SetType { id: t.clone(), kind: k, props: props.clone() });
                }
            }
            BlockAction::Color(c) => format(MarkPatch::Color(c), self),
            BlockAction::Background(c) => format(MarkPatch::Highlight(c), self),
            BlockAction::CalloutColor(name) => {
                let callouts: Vec<String> = targets.iter().filter(|t| self.row(t).is_some_and(|r| r.block.kind == BlockType::Callout)).cloned().collect();
                for t in callouts {
                    self.cmds.push(Cmd::SetStr { id: t, prop: "color", value: name.to_owned() });
                }
            }
            BlockAction::CopyImage => self.copy_image_chosen(ctx, targets, images),
            BlockAction::CopyMarkdown => {
                self.selected = targets.to_vec();
                ctx.copy_text(self.selection_markdown());
            }
            BlockAction::Duplicate => self.cmds.push(Cmd::Duplicate(targets.to_vec())),
            BlockAction::MoveUp => self.cmds.push(Cmd::MoveUp(targets.to_vec())),
            BlockAction::MoveDown => self.cmds.push(Cmd::MoveDown(targets.to_vec())),
            BlockAction::Delete => {
                for t in targets {
                    if let Some(row) = self.row(t)
                        && row.block.kind == BlockType::Subpage
                        && let Ok(page) = row.block.props.page.parse::<Id>()
                    {
                        self.ui_events.push(EditorEvent::TrashPage(page));
                    }
                }
                self.cmds.push(Cmd::Delete(targets.to_vec()));
            }
            BlockAction::AskAi => {
                self.selected = targets.to_vec();
                self.ui_events.push(EditorEvent::AskAbout(self.selection_markdown()));
            }
            BlockAction::ContinueWriting => self.ui_continue_after = Some(targets.last().cloned().unwrap_or_else(|| id.to_owned())),
        }
    }

    /// Notion's box selection: a drag from empty space beside the column or below the blocks
    /// selects every block the box touches, and a click there clears the selection. Call it
    /// before the page is drawn, so that texts, the space between them, handles and buttons
    /// drawn over `area` keep their own drags.
    pub fn marquee_ui(&mut self, ui: &mut Ui, area: Rect, palette: &Palette) {
        let resp = ui.interact(area, EguiId::unique(("marquee", self.page_id)), Sense::click_and_drag());
        // The page scrolls under the box: keep its start fixed to the page, not the screen.
        let origin = ui.max_rect().min;
        if resp.clicked() {
            self.selected.clear();
        }
        if resp.drag_started()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            self.ui_marquee = Some(pos - origin);
            self.selected.clear();
            self.caret = None;
            if let Some(f) = ui.memory(egui::Memory::focused) {
                ui.memory_mut(|m| m.surrender_focus(f));
            }
        }
        let Some(start) = self.ui_marquee else { return };
        if !resp.dragged() {
            self.ui_marquee = None;
            return;
        }
        let Some(pos) = ui.ctx().pointer_interact_pos() else { return };
        let rect = Rect::from_two_pos(origin + start, pos);
        self.selected = self.row_rects.iter().filter(|(_, r)| r.intersects(rect)).map(|(id, _)| id.clone()).collect();
        self.select_anchor = self.selected.first().cloned();
        let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, EguiId::unique(("marquee-box", self.page_id)))).with_clip_rect(area);
        painter.rect(rect, CornerRadius::same(2), palette.block_selection, Stroke::new(1.0, palette.accent.gamma_multiply(0.6)), egui::StrokeKind::Inside);
        // Near the top or bottom edge, scroll to reach blocks out of view.
        let edge = 40.0;
        let speed = if pos.y > area.bottom() - edge { -(pos.y - (area.bottom() - edge)).min(edge) / 2.0 } else if pos.y < area.top() + edge { ((area.top() + edge) - pos.y).min(edge) / 2.0 } else { 0.0 };
        if speed != 0.0 {
            ui.scroll_with_delta(vec2(0.0, speed));
            ui.ctx().request_repaint();
        }
    }

    /// Drop position while dragging blocks by the handle.
    /// The suggestion on show, under the text it is for: its answer and what to do with it.
    fn suggestion_ui(&mut self, ui: &mut Ui, cx: &mut EditorCtx) {
        let Some(s) = self.suggestion.clone() else { return };
        let p = cx.palette;
        let block = match &s.kind {
            SuggestionKind::Rewrite { target, .. } | SuggestionKind::Complete { target, .. } => target.block.clone(),
            SuggestionKind::Continue { after } => after.clone(),
        };
        // The block went (deleted here or by someone else): so does its suggestion.
        let Some(rect) = self.row_rects.iter().find(|(id, _)| *id == block).map(|(_, r)| *r) else {
            self.suggestion = None;
            return;
        };
        let anchor = match &s.kind {
            SuggestionKind::Complete { target, at } => self.galleys.get(target).map(|(g, pos)| *pos + g.pos_from_cursor(CCursor::new(*at)).left_bottom().to_vec2()).unwrap_or(rect.left_bottom()),
            _ => rect.left_bottom(),
        };
        let width = rect.width().clamp(320.0, 560.0);
        let fits = self.rewrite_fits();
        #[derive(PartialEq)]
        enum Act {
            Replace,
            Insert,
            Retry,
            Discard,
        }
        let mut act = None;
        egui::Area::new(EguiId::unique(("ai-suggestion", self.page_id))).order(egui::Order::Foreground).fixed_pos(anchor + vec2(0.0, 6.0)).show(ui.ctx(), |ui| {
            Frame::popup(ui.style()).inner_margin(Margin::same(10)).show(ui, |ui| {
                ui.set_width(width);
                let title = match s.kind {
                    SuggestionKind::Rewrite { .. } => "AI suggestion",
                    SuggestionKind::Complete { .. } => "Autocomplete",
                    SuggestionKind::Continue { .. } => "Continue writing",
                };
                ui.horizontal(|ui| {
                    ui.label(icon(ICON_AUTO_AWESOME, 15.0).color(p.link));
                    ui.label(egui::RichText::new(title).size(12.0).color(p.muted));
                });
                match &s.state {
                    SuggestionState::Loading => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(egui::RichText::new("Writing…").color(p.muted));
                            if ui.button("Cancel").on_hover_text("Esc").clicked() {
                                act = Some(Act::Discard);
                            }
                        });
                    }
                    SuggestionState::Failed(message) => {
                        ui.add(egui::Label::new(egui::RichText::new(message).color(p.danger)).wrap());
                        ui.horizontal(|ui| {
                            if ui.button("Try again").clicked() {
                                act = Some(Act::Retry);
                            }
                            if ui.button("Close").clicked() {
                                act = Some(Act::Discard);
                            }
                        });
                    }
                    SuggestionState::Ready(text) => {
                        let shown = if matches!(s.kind, SuggestionKind::Complete { .. }) { format!("…{text}") } else { text.clone() };
                        egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                            ui.add(egui::Label::new(egui::RichText::new(shown).color(p.text)).wrap().selectable(true));
                        });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            match s.kind {
                                SuggestionKind::Rewrite { .. } => {
                                    if ui.add_enabled(fits, egui::Button::new("Replace selection")).on_disabled_hover_text("The text changed since you asked").clicked() {
                                        act = Some(Act::Replace);
                                    }
                                    if ui.button("Insert below").clicked() {
                                        act = Some(Act::Insert);
                                    }
                                }
                                SuggestionKind::Complete { .. } => {
                                    if ui.button("Accept").on_hover_text("Tab").clicked() {
                                        act = Some(Act::Replace);
                                    }
                                }
                                SuggestionKind::Continue { .. } => {
                                    if ui.button("Insert").clicked() {
                                        act = Some(Act::Insert);
                                    }
                                }
                            }
                            if ui.button("Try again").clicked() {
                                act = Some(Act::Retry);
                            }
                            if ui.button("Discard").on_hover_text("Esc").clicked() {
                                act = Some(Act::Discard);
                            }
                        });
                    }
                }
            });
        });
        match act {
            Some(Act::Replace) => self.accept_suggestion(true),
            Some(Act::Insert) => self.accept_suggestion(false),
            Some(Act::Retry) => {
                let retried = self.retry_suggestion();
                self.ui_events.extend(retried);
            }
            Some(Act::Discard) => self.suggestion = None,
            None => {}
        }
    }

    /// With autocomplete on: a ✨ beside the caret that suggests how the sentence goes on
    /// (as ⌃Space does).
    fn complete_hint_ui(&mut self, ui: &mut Ui, cx: &mut EditorCtx) {
        if !self.ai.autocomplete || self.suggestion.is_some() {
            self.ui_complete_at = None;
            return;
        }
        let at_caret = match &self.caret {
            // Just past the end of the caret's line.
            Some((target, a, b)) if a == b && target.cell.is_none() => self.galleys.get(target).map(|(g, pos)| {
                let caret = g.pos_from_cursor(CCursor::new(*a));
                let end = g.rows.iter().find(|r| r.rect().y_range().contains(caret.center().y)).map_or(caret.right(), |r| r.rect().right());
                (target.clone(), *a, Rect::from_center_size(pos2(pos.x + end + 20.0, pos.y + caret.center().y), vec2(24.0, 24.0)))
            }),
            _ => None,
        };
        // Pressing the ✨ takes the focus from the text: it stays for the caret it was for.
        let pressed = self.ui_complete_at.clone().filter(|(_, _, r)| ui.input(|i| i.pointer.interact_pos().is_some_and(|p| r.contains(p))));
        let Some((target, at, rect)) = at_caret.or(pressed) else {
            self.ui_complete_at = None;
            return;
        };
        self.ui_complete_at = Some((target.clone(), at, rect));
        let resp = ui.interact(rect, EguiId::unique(("ai-complete", self.page_id)), Sense::click()).on_hover_text("Suggest how this goes on  ⌃Space");
        let color = if resp.hovered() { cx.palette.link } else { cx.palette.faint };
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, ICON_AUTO_AWESOME.codepoint, egui::FontId::new(16.0, ICON_AUTO_AWESOME.font_family()), color);
        if resp.clicked() {
            let (before, after) = self.text_around(&target, at);
            let asked = self.suggest(SuggestionKind::Complete { target: target.clone(), at }, Ask::Complete { before, after });
            self.ui_events.push(asked);
            self.pending_focus = Some((target, CursorReq::At(at)));
        }
    }

    fn drag_ui(&mut self, ui: &mut Ui, cx: &mut EditorCtx) {
        let Some(mut drag) = self.drag.take() else { return };
        let p = cx.palette;
        let pos = ui.ctx().pointer_interact_pos();
        let released = ui.input(|i| i.pointer.any_released());
        if let Some(pos) = pos {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            let mut target = None;
            // Over the sidebar the drop is the sidebar's (sub-page blocks move their pages).
            let over_page = ui.clip_rect().contains(pos);
            for (id, r) in self.row_rects.iter().filter(|_| over_page) {
                if pos.y >= r.top() && pos.y < r.bottom() && !drag.ids.contains(id) {
                    let depth = self.row(id).map_or(0, |row| row.depth) as f32;
                    let content_left = r.left() + depth * INDENT;
                    let at = if pos.y < r.center().y {
                        DropAt::Before
                    } else if pos.x > content_left + 60.0 && self.row(id).is_some_and(|row| row.block.kind.has_text()) {
                        DropAt::Inside
                    } else {
                        DropAt::After
                    };
                    let line_x = if at == DropAt::Inside { content_left + INDENT } else { content_left };
                    let line_y = if at == DropAt::Before { r.top() - 1.0 } else { r.bottom() + 1.0 };
                    ui.painter().line_segment([pos2(line_x, line_y), pos2(r.right(), line_y)], Stroke::new(3.0, p.selection.gamma_multiply(2.5)));
                    target = Some((id.clone(), at));
                    break;
                }
            }
            drag.target = target;
            // Ghost of what is moving.
            let label = match self.row(&drag.ids[0]) {
                Some(r) if drag.ids.len() == 1 && r.block.kind == BlockType::Subpage => r.block.props.page.parse().ok().and_then(|p: Id| cx.pages.get(&p)).map(|p| truncate(p.display_title(), 40)).unwrap_or_default(),
                Some(r) if drag.ids.len() == 1 => truncate(r.block.text.as_str(), 40),
                _ if drag.ids.len() == 1 => String::new(),
                _ => format!("{} blocks", drag.ids.len()),
            };
            egui::Area::new(EguiId::unique("drag-ghost")).order(egui::Order::Tooltip).fixed_pos(pos + vec2(14.0, 6.0)).show(ui.ctx(), |ui| {
                Frame::popup(ui.style()).show(ui, |ui| {
                    ui.label(if label.is_empty() { "Block".to_owned() } else { label });
                });
            });
        }
        if released || !ui.input(|i| i.pointer.primary_down()) {
            if let Some((over, at)) = drag.target {
                let to = match at {
                    DropAt::Before => Placement::Before(over),
                    DropAt::After => Placement::After(over),
                    DropAt::Inside => {
                        self.open_toggles.insert(over.clone());
                        Placement::End(over)
                    }
                };
                self.cmds.push(Cmd::Move { ids: drag.ids, to });
            }
            return;
        }
        self.drag = Some(drag);
    }

    /// A page dragged from the sidebar over the body: a line where its block would go.
    fn page_drop_ui(&mut self, ui: &mut Ui, cx: &mut EditorCtx) {
        let Some((page, released)) = cx.page_drag else { return };
        let Some(pos) = ui.ctx().pointer_interact_pos().filter(|p| ui.clip_rect().contains(*p)) else { return };
        // Between top-level blocks: by the row under the pointer, or after the last one.
        let top: Vec<&(String, Rect)> = self.row_rects.iter().filter(|(id, _)| self.row(id).is_some_and(|r| r.parent == ROOT)).collect();
        let Some(last) = top.last() else { return };
        let hit = top.iter().find(|(_, r)| pos.y < r.bottom());
        let (to, y) = match hit {
            Some((id, r)) if pos.y < r.center().y => (Placement::Before(id.clone()), r.top() - 1.0),
            Some((id, r)) => (Placement::After(id.clone()), r.bottom() + 1.0),
            None => (Placement::After(last.0.clone()), last.1.bottom() + 1.0),
        };
        ui.painter().line_segment([pos2(last.1.left(), y), pos2(last.1.right(), y)], Stroke::new(3.0, cx.palette.selection.gamma_multiply(2.5)));
        if released {
            self.ui_events.push(EditorEvent::DropPage { page, to });
        } else {
            ui.ctx().request_repaint();
        }
    }

    /// The sentence being read aloud: shaded, and scrolled into sight when reading moves to
    /// one out of it.
    fn reading_ui(&mut self, ui: &mut Ui, cx: &mut EditorCtx) {
        let Some((block, range)) = self.reading.clone() else {
            self.ui_reading_shown = None;
            return;
        };
        let rects = match (&range, self.galleys.get(&TextTarget::block(&block))) {
            (Some(r), Some((g, pos))) => {
                let range = if let Some(row) = self.rows.iter().find(|row| row.block.id == block) && row.block.kind == BlockType::Quiz {
                    super::quiz::source_range(&block, row.block.text.as_str(), self.quizzes.get(&block), r.clone()).unwrap_or(0..row.block.text.char_len())
                } else { r.clone() };
                range_rects(g, *pos, range)
            }
            (_, None) if let Some(q) = self.quizzes.get(&block) && !q.reading_rects.is_empty() => q.reading_rects.clone(),
            _ => self.row_rects.iter().find(|(id, _)| *id == block).map(|(_, r)| vec![*r]).unwrap_or_default(),
        };
        for r in &rects {
            ui.painter().rect_filled(r.expand2(vec2(2.0, 1.0)), CornerRadius::same(3), cx.palette.selection);
        }
        if self.ui_reading_shown != self.reading {
            self.ui_reading_shown = self.reading.clone();
            if let Some(first) = rects.first()
                && !ui.clip_rect().contains_rect(*first)
            {
                ui.scroll_to_rect(first.expand(40.0), Some(egui::Align::Center));
            }
        }
    }

    fn remote_cursors_ui(&mut self, ui: &mut Ui, cx: &mut EditorCtx) {
        let p = cx.palette;
        for r in self.remotes.values() {
            let Some(c) = &r.presence.cursor else { continue };
            let target = TextTarget { block: c.block.clone(), cell: c.cell };
            let Some((g, pos)) = self.galleys.get(&target) else { continue };
            let color = p.person(r.presence.color);
            let len = g.text().chars().count();
            let head = g.pos_from_cursor(CCursor::new(c.head.min(len))).translate(pos.to_vec2());
            if c.anchor != c.head {
                let (lo, hi) = (c.anchor.min(c.head).min(len), c.anchor.max(c.head).min(len));
                let a = g.pos_from_cursor(CCursor::new(lo)).translate(pos.to_vec2());
                let b = g.pos_from_cursor(CCursor::new(hi)).translate(pos.to_vec2());
                if (a.top() - b.top()).abs() < 1.0 {
                    ui.painter().rect_filled(Rect::from_min_max(a.left_top(), b.right_bottom()), 2.0, color.gamma_multiply(0.25));
                }
            }
            ui.painter().line_segment([head.left_top(), head.left_bottom()], Stroke::new(2.0, color));
            let name = r.presence.name.split_whitespace().next().unwrap_or("").to_owned();
            let galley = ui.painter().layout_no_wrap(name, font(10.5), Color32::WHITE);
            let label = Rect::from_min_size(head.left_top() - vec2(0.0, galley.size().y + 2.0), galley.size() + vec2(6.0, 2.0));
            ui.painter().rect_filled(label, CornerRadius::same(3), color);
            ui.painter().galley(label.min + vec2(3.0, 1.0), galley, Color32::WHITE);
        }
    }

    /// The image block `ids` comes to, when it is just one with a picture in it.
    fn one_picture(&self, ids: &[String]) -> Option<&BlockProps> {
        let [id] = ids else { return None };
        let block = &self.row(id)?.block;
        (block.kind == BlockType::Image && !(block.props.asset.is_empty() && block.props.url.is_empty())).then_some(&block.props)
    }

    /// Puts the picture of the image block `ids` comes to on the clipboard, at its full size.
    /// False when there's none, or it hasn't loaded.
    fn copy_picture(&self, ctx: &egui::Context, ids: &[String], images: &mut ImageCache) -> bool {
        let Some(props) = self.one_picture(ids) else { return false };
        let uri = if props.asset.is_empty() { props.url.clone() } else { format!("bytes://asset/{}", props.asset) };
        // `#0`: the first frame of an animated picture; the loaders of still ones ignore it.
        let Ok(egui::load::ImagePoll::Ready { image }) = ctx.try_load_image(&format!("{uri}#0"), egui::SizeHint::default()) else { return false };
        ctx.copy_image((*image).clone());
        images.copied = Some((image, props.clone()));
        true
    }

    /// Copy image, chosen from a menu: says so when it can't be done.
    fn copy_image_chosen(&mut self, ctx: &egui::Context, ids: &[String], images: &mut ImageCache) {
        if !self.copy_picture(ctx, ids, images) {
            self.ui_events.push(EditorEvent::Toast("The image hasn't loaded, so it can't be copied.".to_owned()));
        }
    }

    /// ⌘V with a picture on the clipboard (a screenshot): upload it as an image block. One
    /// copied from an image block here brings that block back: same file, caption and width.
    fn paste_image(&mut self, ui: &mut Ui, images: &ImageCache) {
        let Some(image) = ui.input(|i| i.events.iter().find_map(|e| if let egui::Event::PasteImage(image) = e { Some(image.clone()) } else { None })) else { return };
        let after = self.caret.as_ref().map(|(t, _, _)| t.block.clone()).or_else(|| self.selected.last().cloned()).or_else(|| self.rows.last().map(|r| r.block.id.clone()));
        if let Some((_, props)) = images.copied.as_ref().filter(|(copied, _)| copied.size == image.size && copied.pixels == image.pixels) {
            self.cmds.push(Cmd::InsertAfter { after, blocks: vec![NewBlock::new(BlockType::Image).with_props(props.clone())], focus: false });
            return;
        }
        let bytes = image.pixels.iter().flat_map(egui::Color32::to_srgba_unmultiplied).collect();
        let Some(rgba) = image::RgbaImage::from_raw(image.width() as u32, image.height() as u32, bytes) else { return };
        let mut png = std::io::Cursor::new(Vec::new());
        if rgba.write_to(&mut png, image::ImageFormat::Png).is_err() {
            return;
        }
        self.ui_events.push(EditorEvent::UploadFiles { after, files: vec![("Pasted image.png".into(), png.into_inner())] });
    }

    fn drop_files(&mut self, ui: &mut Ui) {
        let dropped = ui.input(|i| i.raw.dropped_files.clone());
        if dropped.is_empty() {
            return;
        }
        let mut files = Vec::new();
        // Notes, tables and folders go to the Import dialog instead.
        for f in dropped.into_iter().filter(|f| !crate::ui::import::importable(f.path())) {
            let Ok(data) = f.bytes() else { continue };
            let name = f.path().file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
            if !data.is_empty() {
                files.push((name, data));
            }
        }
        // Drop below the block under the pointer, else at the end.
        let after = ui
            .ctx()
            .pointer_hover_pos()
            .and_then(|pos| self.row_rects.iter().find(|(_, r)| pos.y >= r.top() && pos.y < r.bottom()).map(|(id, _)| id.clone()))
            .or_else(|| self.rows.last().map(|r| r.block.id.clone()));
        if !files.is_empty() {
            self.ui_events.push(EditorEvent::UploadFiles { after, files });
        }
    }

    fn code_ui(&mut self, ui: &mut Ui, i: usize, style: TextStyle, width: f32, p: &Palette) {
        let editable = self.can_edit();
        let id = self.rows[i].block.id.clone();
        let lang = self.rows[i].block.props.language.clone();
        Frame::new().fill(p.code_bg).corner_radius(CornerRadius::same(6)).inner_margin(Margin { left: 16, right: 16, top: 30, bottom: 14 }).show(ui, |ui| {
            ui.set_width(width - 32.0);
            let top = ui.max_rect().left_top();
            let target = TextTarget::block(&id);
            let egui_id = self.text_id(&target);
            // The language and the copy button show while the block is pointed at or edited.
            let pointer = ui.ctx().pointer_hover_pos();
            let menu_open = egui::Popup::is_id_open(ui.ctx(), EguiId::unique(("lang", &id)));
            let active = menu_open || ui.memory(|m| m.has_focus(egui_id)) || self.row_rects.iter().any(|(r, rect)| *r == id && pointer.is_some_and(|q| rect.contains(q)));
            // Language picker in the corner.
            let lang_rect = Rect::from_min_size(top - vec2(8.0, 26.0), vec2(160.0, 22.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(lang_rect));
            let shown = if lang.is_empty() { "Plain text".to_owned() } else { lang.clone() };
            if editable && active {
                let label = egui::RichText::new(format!("{shown} {}", ICON_EXPAND_MORE.codepoint)).size(11.5).color(p.muted);
                let btn = child.add(egui::Button::new(label).frame_when_inactive(false).min_size(vec2(0.0, 20.0)));
                egui::Popup::menu(&btn).id(EguiId::unique(("lang", &id))).show(|ui| {
                    ui.set_min_width(140.0);
                    egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                        for l in CODE_LANGUAGES {
                            if ui.selectable_label(lang == *l, if l.is_empty() { "Plain text" } else { l }).clicked() {
                                self.cmds.push(Cmd::SetStr { id: id.clone(), prop: "language", value: (*l).to_owned() });
                                ui.close();
                            }
                        }
                    });
                });
            } else if !editable || !lang.is_empty() {
                child.add_space(4.0);
                child.label(egui::RichText::new(shown).size(11.5).color(p.faint));
            }
            // The text itself, highlighted.
            self.focus_requests(ui, &target, egui_id);
            let focused_before = ui.memory(|m| m.has_focus(egui_id));
            let before = TextEditState::load(ui.ctx(), egui_id).and_then(|s| s.cursor.char_range());
            if focused_before && editable {
                self.keys_before(ui, i, &target, before);
            }
            let mut ops = Vec::new();
            let lang2 = lang.clone();
            let (found, pal) = (self.find.as_ref().map(|f| f.in_target(&target)).unwrap_or_default(), *p);
            let mut layouter = move |ui: &Ui, buf: &dyn egui::TextBuffer, wrap: f32| layout_code(ui, buf.as_str(), &lang2, &style, wrap, &found, &pal);
            let output = {
                let mut buf = RichBuffer { text: &mut self.rows[i].block.text, ops: &mut ops, editable, plain: true, pending: &mut self.pending_marks };
                TextEdit::multiline(&mut buf)
                    .id(egui_id)
                    .frame(Frame::NONE)
                    .margin(Margin::ZERO)
                    .desired_width(f32::INFINITY)
                    .desired_rows(1)
                    .layouter(&mut layouter)
                    .lock_focus(true)
                    .show(ui)
            };
            self.ui_drawn.insert(target.clone(), (output.galley.clone(), output.galley_pos));
            if !ops.is_empty() && editable {
                let blocks = self.session.blocks.clone();
                let mut txn = self.session.txn();
                blocks.apply_text_ops(&mut txn, &target, &ops);
            }
            if output.response.response.has_focus()
                && let Some(range) = output.cursor_range
            {
                self.caret = Some((target, range.primary.index.0, range.secondary.index.0));
                self.selected.clear();
            }
            // Copy button.
            if active {
                let copy_rect = Rect::from_min_size(pos2(ui.max_rect().right() - 18.0, top.y - 26.0), vec2(24.0, 22.0));
                let copy = ui.interact(copy_rect, EguiId::unique(("copy-code", &id)), Sense::click()).on_hover_text("Copy code");
                if copy.hovered() {
                    ui.painter().rect_filled(copy_rect, CornerRadius::same(4), p.hover);
                }
                ui.painter().text(copy_rect.center(), Align2::CENTER_CENTER, ICON_CONTENT_COPY.codepoint, egui::FontId::new(15.0, ICON_CONTENT_COPY.font_family()), if copy.hovered() { p.text } else { p.muted });
                if copy.clicked() {
                    ui.ctx().copy_text(self.rows[i].block.text.as_str().to_owned());
                }
            }
        });
    }

    fn equation_ui(&mut self, ui: &mut Ui, i: usize, style: TextStyle, width: f32, p: &Palette) {
        let editable = self.can_edit();
        let id = self.rows[i].block.id.clone();
        let target = TextTarget::block(&id);
        let editing = self.caret.as_ref().is_some_and(|(t, _, _)| *t == target) || self.pending_focus.as_ref().is_some_and(|(t, _)| *t == target);
        let source = self.rows[i].block.text.as_str().to_owned();
        let frame = Frame::new().corner_radius(CornerRadius::same(6)).inner_margin(Margin::symmetric(14, 10));
        if editing || source.trim().is_empty() {
            // The LaTeX source, with the typeset equation under it.
            frame.fill(p.code_bg.gamma_multiply(0.7)).show(ui, |ui| {
                ui.set_width(width - 28.0);
                ui.horizontal_top(|ui| {
                    ui.label(icon(ICON_FUNCTIONS, 18.0).color(p.muted)).on_hover_text("LaTeX equation");
                    self.text_ui(ui, i, target.clone(), style, width - 70.0, "E = mc^2", p);
                });
                if !source.trim().is_empty() {
                    ui.add_space(8.0);
                    equation(ui, &id, &source, 17.0, p.text);
                }
            });
        } else {
            // Read mode: the equation, centred, shaded on hover; click to edit.
            let resp = frame
                .show(ui, |ui| {
                    ui.set_width(width - 28.0);
                    equation(ui, &id, &source, 19.0, p.text);
                })
                .response;
            let click = ui.interact(resp.rect, EguiId::unique(("equation", &id)), Sense::click()).on_hover_text(&source);
            if editable {
                hover_shade(ui, &click, p);
            }
            if click.clicked() && editable {
                self.pending_focus = Some((target, CursorReq::End));
            }
        }
    }

    fn quiz_ui(&mut self, ui: &mut Ui, i: usize, style: TextStyle, width: f32, p: &Palette) {
        let editable = self.can_edit();
        let id = self.rows[i].block.id.clone();
        let target = TextTarget::block(&id);
        let editing = self.caret.as_ref().is_some_and(|(t, _, _)| *t == target) || self.pending_focus.as_ref().is_some_and(|(t, _)| *t == target);
        let source = self.rows[i].block.text.as_str().to_owned();
        let parsed = note_core::quiz::parse(&source);
        match parsed {
            Ok(q) if !editing => {
                let number = self.rows[..=i].iter().filter(|r| r.block.kind == BlockType::Quiz).count();
                let state = self.quizzes.entry(id.clone()).or_default();
                let reading = self.reading.as_ref().filter(|(block, _)| *block == id).and_then(|(_, range)| range.clone());
                if super::quiz::show(ui, &id, &q, &source, number, state, reading, width, editable, p) {
                    self.pending_focus = Some((target, CursorReq::End));
                }
            }
            parsed => {
                // The question's text, in the quiz format; what's missing under it.
                Frame::new().fill(p.code_bg.gamma_multiply(0.7)).corner_radius(CornerRadius::same(6)).inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(width - 28.0);
                        ui.horizontal_top(|ui| {
                            ui.label(icon(ICON_QUIZ, 18.0).color(p.muted)).on_hover_text("Quiz question");
                            self.text_ui(ui, i, target.clone(), style, width - 70.0, QUIZ_HINT, p);
                        });
                        if let Err(e) = parsed
                            && !source.trim().is_empty()
                        {
                            ui.add_space(6.0);
                            ui.label(egui::RichText::new(e).size(13.0).color(p.danger));
                        }
                    });
                });
            }
        }
    }

    fn image_ui(&mut self, ui: &mut Ui, i: usize, width: f32, cx: &mut EditorCtx) {
        let editable = self.can_edit();
        let p = *cx.palette;
        let id = self.rows[i].block.id.clone();
        let props = self.rows[i].block.props.clone();
        ui.vertical(|ui| {
            if props.asset.is_empty() && props.url.is_empty() {
                let resp = Frame::new().fill(p.code_bg).corner_radius(CornerRadius::same(6)).inner_margin(Margin::symmetric(14, 12)).show(ui, |ui| {
                    ui.set_width(width - 28.0);
                    ui.horizontal(|ui| {
                        ui.label(icon(ICON_IMAGE, 20.0).color(p.muted));
                        ui.label(egui::RichText::new(if editable { "Add an image" } else { "Empty image" }).color(p.muted));
                    });
                });
                let click = ui.interact(resp.response.rect, EguiId::unique(("img-add", &id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                hover_shade(ui, &click, &p);
                if click.clicked() && editable {
                    self.ui_events.push(EditorEvent::PickFile { block: id.clone(), image: true });
                }
                return;
            }
            let max_w = width;
            // While its handle is dragged, the width so far; otherwise the one chosen (0: its own size).
            let resizing = self.ui_resizing.as_deref() == Some(id.as_str());
            let frac = if resizing { self.ui_resize_width.unwrap_or(props.width) } else { props.width };
            let w = if frac > 0.0 { (frac * max_w).max(60.0) } else { max_w };
            let source = if props.asset.is_empty() {
                Some(egui::Image::from_uri(props.url.clone()))
            } else {
                match cx.images.get(&props.asset) {
                    ImageState::Ready(bytes) => Some(egui::Image::from_bytes(format!("bytes://asset/{}", props.asset), bytes)),
                    ImageState::Failed => None,
                    ImageState::Loading => {
                        ui.add_sized(vec2(w, 120.0), egui::Spinner::new());
                        return;
                    }
                }
            };
            match source {
                Some(img) => {
                    // A chosen width is that width, larger than the picture itself if need be. Else
                    // its own size, narrowed to the column: not fitted to the space left in the
                    // row, which is a line high (the picture would shrink to nothing).
                    let img = if frac > 0.0 { img.fit_to_exact_size(vec2(w, f32::INFINITY)) } else { img.fit_to_original_size(1.0).max_width(w) };
                    let resp = ui.add(img.corner_radius(CornerRadius::same(4)).sense(Sense::click()));
                    // Drag the right edge to resize; double-click it for the picture's own size.
                    // Kept up while egui has its drag: the picture then no longer has the pointer
                    // (nor the hover, which the handle on top takes anyway).
                    let handle_id = EguiId::unique(("img-resize", &id));
                    if editable && resp.contains_pointer() || resizing || ui.ctx().is_being_dragged(handle_id) {
                        let handle = Rect::from_center_size(pos2(resp.rect.right() - 7.0, resp.rect.center().y), vec2(6.0, (resp.rect.height() * 0.3).clamp(24.0, 80.0)));
                        let h = ui.interact(handle.expand(5.0), handle_id, Sense::click_and_drag()).on_hover_text("Drag to resize, double-click for its own size");
                        ui.painter().rect_filled(handle, CornerRadius::same(3), Color32::from_black_alpha(160));
                        ui.painter().rect_stroke(handle, CornerRadius::same(3), Stroke::new(1.0, Color32::from_white_alpha(200)), egui::StrokeKind::Outside);
                        if h.hovered() || h.dragged() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                        }
                        if h.dragged()
                            && let Some(pos) = ui.ctx().pointer_interact_pos()
                        {
                            self.ui_resizing = Some(id.clone());
                            let frac = ((pos.x - resp.rect.left()) / max_w).clamp(0.1, 1.0);
                            self.ui_resize_width = Some(frac);
                            ui.ctx().request_repaint();
                        }
                        // (A click's release also ends a drag, so the double-click goes first.)
                        if h.double_clicked() {
                            self.cmds.push(Cmd::SetWidth { id: id.clone(), width: 0.0 });
                            (self.ui_resize_width, self.ui_resizing) = (None, None);
                        } else if h.drag_stopped() {
                            if let Some(frac) = self.ui_resize_width.take() {
                                self.cmds.push(Cmd::SetWidth { id: id.clone(), width: frac });
                            }
                            self.ui_resizing = None;
                        }
                    }
                    if resp.clicked() {
                        self.selected = vec![id.clone()];
                        self.select_anchor = Some(id.clone());
                        ui.memory_mut(egui::Memory::stop_text_input);
                    }
                    resp.context_menu(|ui| {
                        if ui.button(format!("{}  Copy image", ICON_IMAGE.codepoint)).clicked() {
                            self.copy_image_chosen(ui.ctx(), std::slice::from_ref(&id), cx.images);
                            ui.close();
                        }
                    });
                }
                None => {
                    ui.label(egui::RichText::new("The image couldn't be loaded").color(p.muted));
                }
            }
            // Caption.
            let mut caption = props.caption.clone();
            // Long captions wrap (Enter doesn't break them).
            let r = ui.add(TextEdit::multiline(&mut caption).desired_rows(1).return_key(None).frame(Frame::NONE).hint_text(if editable { "Add a caption…" } else { "" }).font(font(13.0)).text_color(p.muted).desired_width(w).interactive(editable));
            if r.changed() {
                self.cmds.push(Cmd::SetStr { id: id.clone(), prop: "caption", value: caption });
            }
        });
    }

    fn file_ui(&mut self, ui: &mut Ui, i: usize, width: f32, p: &Palette) {
        let editable = self.can_edit();
        let id = self.rows[i].block.id.clone();
        let props = self.rows[i].block.props.clone();
        // Files open in the computer's app for them (saving there updates the file); programs
        // and scripts are only downloaded.
        let opens = !props.asset.is_empty() && !crate::reader::is_runnable(std::path::Path::new(&props.name));
        let glyph = if props.asset.is_empty() { ICON_ATTACH_FILE } else { crate::ui::files::kind_icon(crate::reader::Kind::of(&props.name)) };
        let mut download = None;
        let resp = Frame::new().fill(p.code_bg).corner_radius(CornerRadius::same(6)).inner_margin(Margin::symmetric(12, 9)).show(ui, |ui| {
            ui.set_width(width - 24.0);
            ui.horizontal(|ui| {
                ui.label(icon(glyph, 18.0).color(p.muted));
                if props.asset.is_empty() && props.url.is_empty() {
                    ui.label(egui::RichText::new(if editable { "Upload a file" } else { "Empty file" }).color(p.muted));
                } else {
                    let name = if props.name.is_empty() { "File".to_owned() } else { props.name.clone() };
                    ui.label(egui::RichText::new(name).color(p.text));
                    let hint = if opens { "· click to open" } else { "· click to download" };
                    ui.label(egui::RichText::new(hint).size(12.0).color(p.faint));
                    if opens {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            download = Some(ui.add(egui::Button::new(icon(ICON_DOWNLOAD, 17.0).color(p.muted)).frame(false)).on_hover_text("Download"));
                        });
                    }
                }
            });
        });
        let click = ui.interact(resp.response.rect, EguiId::unique(("file", &id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        hover_shade(ui, &click, p);
        self.ui_download = download.as_ref().map(|d| (id.clone(), d.rect));
        // The block's own click covers the button too: a click there is the button's.
        let download = download.is_some_and(|d: egui::Response| d.clicked() || (click.clicked() && d.hovered()));
        if download || click.clicked() {
            self.file_clicked(i, download);
        }
    }

    /// A click on a file block (or its download button): opens it in the computer's app for
    /// it, downloads it (a program), opens its link, or asks for a file for an empty one.
    fn file_clicked(&mut self, i: usize, download: bool) {
        let editable = self.can_edit();
        let block = &self.rows[i].block;
        let props = &block.props;
        let opens = !props.asset.is_empty() && !crate::reader::is_runnable(std::path::Path::new(&props.name));
        if download {
            self.ui_events.push(EditorEvent::SaveAsset { asset: props.asset.clone(), name: props.name.clone() });
        } else if opens {
            self.ui_events.push(EditorEvent::OpenAsset { asset: props.asset.clone(), name: props.name.clone(), editable });
        } else if !props.asset.is_empty() {
            self.ui_events.push(EditorEvent::SaveAsset { asset: props.asset.clone(), name: props.name.clone() });
        } else if !props.url.is_empty() {
            self.ui_events.push(EditorEvent::OpenUrl(props.url.clone()));
        } else if editable {
            self.ui_events.push(EditorEvent::PickFile { block: block.id.clone(), image: false });
        }
    }

    /// A table: columns fitted to the page until one is given a width (drag its right edge;
    /// double-click it to fit it again), wider than the page scrolling sideways. While it's
    /// hovered, a handle on the column's top edge and the row's left edge opens a menu (insert,
    /// move, delete), and the bars beside and below add a column and a row.
    fn table_ui(&mut self, ui: &mut Ui, i: usize, width: f32, p: &Palette) {
        ui.vertical(|ui| self.table_in(ui, i, width, p));
    }

    fn table_in(&mut self, ui: &mut Ui, i: usize, width: f32, p: &Palette) {
        let editable = self.can_edit();
        let id = self.rows[i].block.id.clone();
        let rows = self.rows[i].block.rows.len();
        let cols = self.rows[i].block.columns().max(1);
        let header = self.rows[i].block.props.header;
        let fitted = ((width - 30.0) / cols as f32).clamp(80.0, 260.0);
        let mut widths: Vec<f32> = (0..cols).map(|c| self.rows[i].block.props.widths.get(c).copied().filter(|w| *w > 0.0).unwrap_or(fitted)).collect();
        if let Some((rid, c, w)) = &self.ui_table_resize
            && *rid == id
            && *c < cols
        {
            widths[*c] = *w;
        }
        let lefts: Vec<f32> = std::iter::once(0.0).chain(widths.iter().scan(0.0, |x, w| {
            *x += w;
            Some(*x)
        })).collect();
        let total = lefts[cols];
        let style = TextStyle { size: 14.5, bold: false, mono: false, color: p.text, strike: false, line_height: 1.45 };
        let hovered = self.row_rects.iter().any(|(rid, r)| *rid == id && ui.rect_contains_pointer(r.expand(8.0)));
        let menu = self.ui_table_menu.clone().filter(|(t, ..)| *t == id).map(|(_, axis, n)| (axis, n));
        let resizing = self.ui_table_resize.as_ref().is_some_and(|(t, ..)| *t == id);
        let controls = editable && (hovered || menu.is_some() || resizing);
        // Room beside and below for the bars that add a column and a row.
        const BAR: f32 = 18.0;
        let scroll = egui::ScrollArea::horizontal().id_salt(("table-scroll", &id)).show(ui, |ui| ui.vertical(|ui| {
            let start = ui.cursor().min;
            let mut bottoms = Vec::new();
            for r in 0..rows {
                let top = ui.cursor().top();
                // The header's shade goes under its text, drawn after it.
                let shade = ui.painter().add(egui::Shape::Noop);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    for (c, w) in widths.iter().enumerate() {
                        let cell_style = if header && r == 0 { TextStyle { bold: true, ..style } } else { style };
                        Frame::new().inner_margin(Margin::symmetric(8, 6)).show(ui, |ui| {
                            ui.set_width(w - 16.0);
                            self.text_ui(ui, i, TextTarget::cell(&id, r, c), cell_style, w - 16.0, "", p);
                        });
                    }
                });
                let bottom = ui.cursor().top() - ui.spacing().item_spacing.y;
                if header && r == 0 {
                    ui.painter().set(shade, egui::Shape::rect_filled(Rect::from_min_max(pos2(start.x, top), pos2(start.x + total, bottom)), 0.0, p.code_bg.gamma_multiply(0.6)));
                }
                bottoms.push(bottom);
            }
            let bottom = bottoms.last().copied().unwrap_or(start.y);
            let tops: Vec<f32> = std::iter::once(start.y).chain(bottoms.iter().copied()).collect();
            // The row or column whose menu is open, shaded.
            let x = |c: usize| start.x + lefts[c];
            match menu {
                Some((TableAxis::Row, r)) if r < rows => {
                    ui.painter().rect_filled(Rect::from_min_max(pos2(start.x, tops[r]), pos2(start.x + total, tops[r + 1])), 0.0, p.selection.gamma_multiply(0.5));
                }
                Some((TableAxis::Col, c)) if c < cols => {
                    ui.painter().rect_filled(Rect::from_min_max(pos2(x(c), start.y), pos2(x(c + 1), bottom)), 0.0, p.selection.gamma_multiply(0.5));
                }
                _ => {}
            }
            // Grid lines.
            let stroke = Stroke::new(1.0, p.border);
            ui.painter().rect_stroke(Rect::from_min_max(start, pos2(start.x + total, bottom)), 0.0, stroke, egui::StrokeKind::Middle);
            for b in &bottoms[..bottoms.len().saturating_sub(1)] {
                ui.painter().hline(start.x..=start.x + total, *b, stroke);
            }
            for c in 1..cols {
                ui.painter().vline(x(c), start.y..=bottom, stroke);
            }
            if !editable {
                return (start, tops);
            }
            // Each column's right edge resizes it.
            for c in 0..cols {
                let edge = Rect::from_x_y_ranges(x(c + 1) - 3.0..=x(c + 1) + 3.0, start.y..=bottom);
                let resp = ui.interact(edge, EguiId::unique(("table-col-edge", &id, c)), Sense::click_and_drag()).on_hover_text("Drag to resize, double-click to fit the page");
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Splitter, true, "Resize column"));
                if resp.hovered() || resp.dragged() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeColumn);
                    ui.painter().vline(x(c + 1), start.y..=bottom, Stroke::new(2.0, p.accent));
                }
                if resp.dragged()
                    && let Some(pos) = ui.ctx().pointer_interact_pos()
                {
                    let w = (pos.x - x(c)).clamp(*note_core::doc::COLUMN_WIDTH.start(), *note_core::doc::COLUMN_WIDTH.end());
                    self.ui_table_resize = Some((id.clone(), c, w));
                    ui.ctx().request_repaint();
                }
                // (A click's release also ends a drag, so the double-click goes first.)
                if resp.double_clicked() {
                    self.cmds.push(Cmd::TableWidth { id: id.clone(), col: c, width: 0.0 });
                    self.ui_table_resize = None;
                } else if resp.drag_stopped()
                    && let Some((_, _, w)) = self.ui_table_resize.take()
                {
                    self.cmds.push(Cmd::TableWidth { id: id.clone(), col: c, width: w });
                }
            }
            // The bars adding a column beside and a row below. Their room is kept while hidden,
            // so the page doesn't jump when they show.
            let add_col = ui.allocate_rect(Rect::from_min_max(pos2(start.x + total + 4.0, start.y), pos2(start.x + total + BAR, bottom)), Sense::click());
            let add_row = ui.allocate_rect(Rect::from_min_max(pos2(start.x, bottom + 4.0), pos2(start.x + total, bottom + BAR)), Sense::click());
            for (resp, tip, cmd) in [
                (add_col, "Add a column", Cmd::TableCol { id: id.clone(), at: cols, insert: true }),
                (add_row, "Add a row", Cmd::TableRow { id: id.clone(), at: rows, insert: true }),
            ] {
                if !controls {
                    continue;
                }
                let on = resp.hovered();
                ui.painter().rect_filled(resp.rect, CornerRadius::same(3), if on { p.hover } else { p.code_bg.gamma_multiply(0.5) });
                ui.painter().text(resp.rect.center(), Align2::CENTER_CENTER, ICON_ADD.codepoint, egui::FontId::proportional(14.0), if on { p.text } else { p.faint });
                let resp = resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand);
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
                if resp.clicked() {
                    self.cmds.push(cmd);
                }
            }
            (start, tops)
        }).inner);
        if !editable {
            return;
        }
        // The handles, outside the scrolled part so they can sit across its edges.
        let (start, tops) = scroll.inner;
        let view = scroll.inner_rect;
        let bottom = *tops.last().unwrap_or(&start.y);
        let x = |c: usize| start.x + lefts[c];
        let pointer = ui.ctx().pointer_hover_pos().filter(|_| controls);
        let left = start.x.max(view.left());
        let col_handle = |c: usize| Rect::from_center_size(pos2((x(c) + x(c + 1)) / 2.0, start.y), vec2(22.0, 12.0));
        let row_handle = |r: usize| Rect::from_center_size(pos2(left, (tops[r] + tops[r + 1]) / 2.0), vec2(12.0, 22.0));
        let near_col = pointer.filter(|q| (start.y - 14.0..=bottom).contains(&q.y)).and_then(|q| (0..cols).find(|c| (x(*c)..x(c + 1)).contains(&q.x)));
        let near_row = pointer.filter(|q| (left - 16.0..=view.right()).contains(&q.x)).and_then(|q| (0..rows).find(|r| (tops[*r]..tops[r + 1]).contains(&q.y)));
        for (axis, n) in [near_col.map(|c| (TableAxis::Col, c)), near_row.map(|r| (TableAxis::Row, r)), menu].into_iter().flatten() {
            let rect = match axis {
                TableAxis::Col if n < cols => col_handle(n),
                TableAxis::Row if n < rows => row_handle(n),
                _ => continue,
            };
            // (Only the sides of the scrolled part: its rect says nothing of its height.)
            if !(view.left() - 8.0..=view.right() + 8.0).contains(&rect.center().x) {
                continue;
            }
            let (label, tip) = match axis {
                TableAxis::Col => ("Column options", "Click for column options"),
                TableAxis::Row => ("Row options", "Click for row options"),
            };
            let resp = ui.interact(rect.expand(2.0), EguiId::unique(("table-handle", &id, axis, n)), Sense::click()).on_hover_text(tip);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
            let open = menu == Some((axis, n));
            ui.painter().rect(rect, CornerRadius::same(4), if open { p.accent } else if resp.hovered() { p.hover } else { p.card }, Stroke::new(1.0, if open { p.accent } else { p.border }), egui::StrokeKind::Inside);
            // Six dots, along the edge.
            let dot = if open { p.card } else { p.muted };
            for a in [-1.0, 0.0, 1.0] {
                for b in [-1.5, 1.5] {
                    let off = if axis == TableAxis::Col { vec2(a * 4.0, b) } else { vec2(b, a * 4.0) };
                    ui.painter().circle_filled(rect.center() + off, 1.1, dot);
                }
            }
            if resp.clicked() {
                self.ui_table_menu = if open { None } else { Some((id.clone(), axis, n)) };
            }
        }
        let Some((axis, n)) = menu else { return };
        let anchor = match axis {
            TableAxis::Col if n < cols => col_handle(n),
            TableAxis::Row if n < rows => row_handle(n),
            _ => {
                self.ui_table_menu = None;
                return;
            }
        };
        let mut close = false;
        let popup = egui::Popup::new(EguiId::unique(("table-menu", &id)), ui.ctx().clone(), egui::PopupAnchor::from(anchor), ui.layer_id())
            .open(true)
            .width(180.0)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .kind(egui::PopupKind::Menu)
            .layout(egui::Layout::top_down_justified(egui::Align::Min))
            .style(egui::containers::menu::menu_style);
        let set_width = self.rows[i].block.props.widths.get(n).is_some_and(|w| *w > 0.0);
        let shown = popup.show(|ui| {
            let item = |ui: &mut Ui, i: egui_material_icons::MaterialIcon, label: &str, enabled: bool| ui.add_enabled(enabled, egui::Button::new(format!("{}  {label}", i.codepoint)).frame_when_inactive(false).min_size(vec2(ui.available_width(), 0.0))).clicked();
            let (count, cmd_at): (usize, &dyn Fn(usize, bool) -> Cmd) = match axis {
                TableAxis::Row => (rows, &|at, insert| Cmd::TableRow { id: id.clone(), at, insert }),
                TableAxis::Col => (cols, &|at, insert| Cmd::TableCol { id: id.clone(), at, insert }),
            };
            let names = match axis {
                TableAxis::Row => [(ICON_ARROW_UPWARD, "Insert above"), (ICON_ARROW_DOWNWARD, "Insert below"), (ICON_NORTH, "Move up"), (ICON_SOUTH, "Move down"), (ICON_DELETE, "Delete row")],
                TableAxis::Col => [(ICON_ARROW_BACK, "Insert left"), (ICON_ARROW_FORWARD, "Insert right"), (ICON_WEST, "Move left"), (ICON_EAST, "Move right"), (ICON_DELETE, "Delete column")],
            };
            let mut chosen = None;
            if item(ui, names[0].0, names[0].1, true) {
                chosen = Some(cmd_at(n, true));
            }
            if item(ui, names[1].0, names[1].1, true) {
                chosen = Some(cmd_at(n + 1, true));
            }
            if item(ui, names[2].0, names[2].1, n > 0) {
                chosen = Some(Cmd::TableMove { id: id.clone(), axis, from: n, to: n - 1 });
            }
            if item(ui, names[3].0, names[3].1, n + 1 < count) {
                chosen = Some(Cmd::TableMove { id: id.clone(), axis, from: n, to: n + 1 });
            }
            ui.separator();
            match axis {
                TableAxis::Row => {
                    let mut h = header;
                    if ui.checkbox(&mut h, "Header row").changed() {
                        chosen = Some(Cmd::TableHeader { id: id.clone(), on: h });
                    }
                }
                TableAxis::Col => {
                    if item(ui, ICON_FIT_SCREEN, "Fit to page", set_width) {
                        chosen = Some(Cmd::TableWidth { id: id.clone(), col: n, width: 0.0 });
                    }
                }
            }
            ui.separator();
            let delete = egui::RichText::new(format!("{}  {}", names[4].0.codepoint, names[4].1)).color(p.danger);
            if ui.add_enabled(count > 1, egui::Button::new(delete).frame_when_inactive(false).min_size(vec2(ui.available_width(), 0.0))).clicked() {
                chosen = Some(cmd_at(n, false));
            }
            if let Some(cmd) = chosen {
                // The row or column moves with what it holds: its menu follows it.
                if let Cmd::TableMove { to, .. } = &cmd {
                    self.ui_table_menu = Some((id.clone(), axis, *to));
                } else {
                    close = true;
                }
                self.cmds.push(cmd);
            }
        });
        if close || shown.is_some_and(|r| r.response.should_close()) {
            self.ui_table_menu = None;
        }
    }
}

/// `**x**` and friends right after the closing delimiter was typed.
fn inline_markdown(text: &RichText, cur: usize, typed: char, target: &TextTarget) -> Option<Cmd> {
    let chars: Vec<char> = text.as_str().chars().collect();
    let (delim, patch): (&str, MarkPatch) = match typed {
        '*' if cur >= 2 && chars[cur - 2] == '*' => ("**", MarkPatch::Bold(true)),
        '~' if cur >= 2 && chars[cur - 2] == '~' => ("~~", MarkPatch::Strike(true)),
        '`' => ("`", MarkPatch::Code(true)),
        '$' => ("$", MarkPatch::Math(true)),
        '*' | '_' => (if typed == '*' { "*" } else { "_" }, MarkPatch::Italic(true)),
        _ => return None,
    };
    let d: Vec<char> = delim.chars().collect();
    let close_start = cur - d.len();
    // Find the opening delimiter before the content.
    let mut open = None;
    let mut k = close_start;
    while k >= d.len() {
        k -= 1;
        let start = k + 1 - d.len();
        if chars[start..=k] == d[..] {
            open = Some(start);
            break;
        }
        if k < d.len() {
            break;
        }
    }
    let open = open?;
    let content_start = open + d.len();
    if content_start >= close_start {
        return None;
    }
    let content: String = chars[content_start..close_start].iter().collect();
    if content.starts_with(' ') || content.ends_with(' ') || (delim == "*" && content.contains('*')) {
        return None;
    }
    // Italic `*` mustn't be half of a `**`.
    if delim == "*" && open > 0 && chars[open - 1] == '*' {
        return None;
    }
    let mut marks = text.marks_for_insert(content_start);
    patch.apply(&mut marks);
    let styled = RichText::styled(&content, marks);
    let caret = open + content.chars().count();
    Some(Cmd::Replace { target: target.clone(), range: open..cur, with: styled, caret: Some(caret) })
}

fn turn_into_options() -> Vec<(&'static str, BlockType, u8)> {
    vec![
        ("Text", BlockType::Paragraph, 0),
        ("Heading 1", BlockType::Heading, 1),
        ("Heading 2", BlockType::Heading, 2),
        ("Heading 3", BlockType::Heading, 3),
        ("Bulleted list", BlockType::Bullet, 0),
        ("Numbered list", BlockType::Numbered, 0),
        ("To-do list", BlockType::Todo, 0),
        ("Toggle list", BlockType::Toggle, 0),
        ("Quote", BlockType::Quote, 0),
        ("Callout", BlockType::Callout, 0),
        ("Code", BlockType::Code, 0),
        ("Equation", BlockType::Equation, 0),
    ]
}

/// The properties a block turned into `kind` starts with.
fn turn_into_props(kind: BlockType, level: u8) -> BlockProps {
    match kind {
        BlockType::Heading => BlockProps::heading(level),
        BlockType::Callout => BlockProps::callout(),
        _ => BlockProps::default(),
    }
}

/// What a block is called in its menus ("Heading 2", "Page").
fn kind_name(kind: BlockType, level: u8) -> &'static str {
    let is = |k: BlockType, l: u8| k == kind && (k != BlockType::Heading || l == level);
    match turn_into_options().into_iter().find(|(_, k, l)| is(*k, *l)) {
        Some((name, _, _)) => name,
        None => match kind {
            BlockType::Subpage => "Page",
            BlockType::Image => "Image",
            BlockType::File => "File",
            BlockType::Table => "Table",
            BlockType::Divider => "Divider",
            BlockType::Quiz => "Quiz",
            _ => kind.as_str(),
        },
    }
}

/// The `/` menu's icon for a kind of block.
fn kind_icon(kind: BlockType, level: u8) -> egui_material_icons::MaterialIcon {
    let name = kind_name(kind, level);
    slash_items().into_iter().find(|it| it.title == name).map_or(ICON_TEXT_FIELDS, |it| it.icon)
}

/// Something the block menu does to its blocks.
#[derive(Clone, Debug)]
enum BlockAction {
    Turn(BlockType, u8),
    /// The colour of all the text, or of the highlight behind it.
    Color(Option<String>),
    Background(Option<String>),
    CalloutColor(&'static str),
    CopyImage,
    CopyMarkdown,
    Duplicate,
    MoveUp,
    MoveDown,
    Delete,
    AskAi,
    ContinueWriting,
}

/// A row of the block menu, as its search finds it.
struct MenuAction {
    label: String,
    icon: egui_material_icons::MaterialIcon,
    keys: Option<KeyboardShortcut>,
    action: BlockAction,
}

/// Everything the block menu offers for a block of `kind`; the search looks through all of
/// it, the menu itself puts turning and colours in sub-menus.
fn block_actions(kind: BlockType, picture: bool, ai: super::AiFlags) -> Vec<MenuAction> {
    let cmd = Modifiers::COMMAND;
    let item = |label: &str, icon, keys: Option<(Modifiers, Key)>, action| MenuAction { label: label.to_owned(), icon, keys: keys.map(|(m, k)| KeyboardShortcut::new(m, k)), action };
    let mut v = Vec::new();
    if kind.has_text() {
        v.extend(turn_into_options().into_iter().map(|(name, k, l)| item(&format!("Turn into {name}"), kind_icon(k, l), None, BlockAction::Turn(k, l))));
    }
    if kind == BlockType::Callout {
        v.extend(CALLOUT_COLORS.into_iter().map(|c| item(&format!("{} callout", capitalize(c)), ICON_PALETTE, None, BlockAction::CalloutColor(c))));
    } else if kind.has_text() && !kind.is_plain_text() {
        let colors = || std::iter::once(None).chain(TEXT_COLORS.into_iter().map(Some));
        let name = |c: Option<&str>| c.map_or("Default".to_owned(), capitalize);
        v.extend(colors().map(|c| item(&format!("{} text", name(c)), ICON_FORMAT_COLOR_TEXT, None, BlockAction::Color(c.map(str::to_owned)))));
        v.extend(colors().map(|c| item(&format!("{} background", name(c)), ICON_FORMAT_COLOR_FILL, None, BlockAction::Background(c.map(str::to_owned)))));
    }
    if picture {
        v.push(item("Copy image", ICON_IMAGE, Some((cmd, Key::C)), BlockAction::CopyImage));
    }
    v.push(item("Copy as Markdown", ICON_CONTENT_COPY, None, BlockAction::CopyMarkdown));
    v.push(item("Duplicate", ICON_FILE_COPY, Some((cmd, Key::D)), BlockAction::Duplicate));
    v.push(item("Move up", ICON_ARROW_UPWARD, Some((cmd | Modifiers::SHIFT, Key::ArrowUp)), BlockAction::MoveUp));
    v.push(item("Move down", ICON_ARROW_DOWNWARD, Some((cmd | Modifiers::SHIFT, Key::ArrowDown)), BlockAction::MoveDown));
    v.push(item("Delete", ICON_DELETE, Some((Modifiers::NONE, Key::Delete)), BlockAction::Delete));
    if ai.available && kind.has_text() {
        v.push(item("Ask AI", ICON_AUTO_AWESOME, None, BlockAction::AskAi));
    }
    if ai.continue_writing && kind.has_text() {
        v.push(item("Continue writing", ICON_EDIT_NOTE, None, BlockAction::ContinueWriting));
    }
    v
}

/// One action in the block menu: its icon and name, its shortcut on the right.
fn menu_item(ui: &mut Ui, a: &MenuAction, active: bool, p: &Palette) -> Response {
    let mut text = egui::RichText::new(format!("{}  {}", a.icon.codepoint, a.label));
    if matches!(a.action, BlockAction::Delete) {
        text = text.color(p.danger);
    }
    let mut b = egui::Button::selectable(active, text).min_size(vec2(ui.available_width(), 0.0));
    if let Some(k) = &a.keys {
        b = b.shortcut_text(egui::RichText::new(ui.ctx().format_shortcut(k)).size(12.0).color(p.faint));
    }
    ui.add(b)
}

/// Text colours and highlights, as the toolbar and the block menu offer them: the one chosen
/// as a `Color` or `Highlight` patch.
/// as a `Color` or `Highlight` patch. Side by side, a colour's text and background on a row.
fn color_menu(ui: &mut Ui, p: &Palette) -> Option<MarkPatch> {
    let mut chosen = None;
    egui::Grid::new("color-menu").num_columns(2).spacing(vec2(6.0, 2.0)).show(ui, |ui| {
        ui.label(egui::RichText::new("Text color").size(11.5).color(p.muted));
        ui.label(egui::RichText::new("Background").size(11.5).color(p.muted));
        ui.end_row();
        for c in std::iter::once(None).chain(TEXT_COLORS.into_iter().map(Some)) {
            let name = c.map_or("Default".to_owned(), capitalize);
            let text = egui::RichText::new(&name).color(c.map_or(p.text, |c| p.text_color(c)));
            if ui.add(egui::Button::new(text).frame_when_inactive(false).min_size(vec2(100.0, 0.0))).clicked() {
                chosen = Some(MarkPatch::Color(c.map(str::to_owned)));
            }
            let back = egui::RichText::new(&name).background_color(c.map_or(Color32::TRANSPARENT, |c| p.highlight_color(c)));
            if ui.add(egui::Button::new(back).frame_when_inactive(false).min_size(vec2(100.0, 0.0))).clicked() {
                chosen = Some(MarkPatch::Highlight(c.map(str::to_owned)));
            }
            ui.end_row();
        }
    });
    chosen
}

pub const CODE_LANGUAGES: &[&str] = &[
    "", "bash", "c", "cpp", "cs", "css", "go", "html", "java", "js", "json", "kotlin", "lua", "md", "php", "py", "rb", "rs", "sql", "swift", "toml", "ts", "yaml",
];

fn menu_row(ui: &mut Ui, i: egui_material_icons::MaterialIcon, title: &str, hint: Option<&str>, active: bool, p: &Palette) -> Response {
    let h = if hint.is_some() { 42.0 } else { 30.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
    if active || resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(5), p.hover);
    }
    let icon_rect = Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(30.0, 30.0));
    ui.painter().rect_stroke(icon_rect, CornerRadius::same(5), Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    ui.painter().text(icon_rect.center(), Align2::CENTER_CENTER, i.codepoint, egui::FontId::new(18.0, i.font_family()), p.text);
    match hint {
        Some(h) => {
            ui.painter().text(pos2(rect.left() + 44.0, rect.top() + 13.0), Align2::LEFT_CENTER, title, font(14.0), p.text);
            ui.painter().text(pos2(rect.left() + 44.0, rect.top() + 30.0), Align2::LEFT_CENTER, h, font(11.5), p.muted);
        }
        None => {
            ui.painter().text(pos2(rect.left() + 44.0, rect.center().y), Align2::LEFT_CENTER, title, font(14.0), p.text);
        }
    }
    resp
}

fn page_row(ui: &mut Ui, page: &Page, active: bool, p: &Palette) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    if active || resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(5), p.hover);
    }
    let galley = ui.painter().layout_no_wrap(icon_text(page.icon.as_deref(), 15.0).text().to_owned(), egui::FontId::new(15.0, if page.icon.as_deref().is_some_and(|i| !i.starts_with("ms:")) { egui::FontFamily::Proportional } else { ICON_DESCRIPTION.font_family() }), p.muted);
    ui.painter().galley(pos2(rect.left() + 8.0, rect.center().y - galley.size().y / 2.0), galley, p.muted);
    ui.painter().text(pos2(rect.left() + 34.0, rect.center().y), Align2::LEFT_CENTER, truncate(page.display_title(), 40), font(14.0), p.text);
    resp
}

fn alpha(n: usize) -> String {
    let mut n = n;
    let mut s = String::new();
    while n > 0 {
        n -= 1;
        s.insert(0, (b'a' + (n % 26) as u8) as char);
        n /= 26;
    }
    s
}

fn roman(mut n: usize) -> String {
    const TABLE: [(usize, &str); 13] = [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")];
    let mut s = String::new();
    for (v, r) in TABLE {
        while n >= v {
            s.push_str(r);
            n -= v;
        }
    }
    s
}

pub fn truncate(s: &str, max: usize) -> String {
    let s = s.replace('\n', " ");
    if s.chars().count() <= max { s } else { format!("{}…", s.chars().take(max - 1).collect::<String>()) }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

fn is_url(s: &str) -> bool {
    let s = s.trim();
    (s.starts_with("http://") || s.starts_with("https://") || s.starts_with("mailto:")) && !s.contains(char::is_whitespace)
}

fn normalize_url(s: &str) -> String {
    if s.contains("://") || s.starts_with("mailto:") { s.to_owned() } else { format!("https://{s}") }
}

/// Where a text's chars `range` are drawn: the part of its first line from the start, the
/// lines between whole, the part of its last line up to the end (a sliver for an empty one).
fn text_selection_rects(g: &egui::Galley, at: Pos2, range: std::ops::Range<usize>) -> Vec<Rect> {
    let a = g.pos_from_cursor(CCursor::new(range.start)).translate(at.to_vec2());
    let b = g.pos_from_cursor(CCursor::new(range.end)).translate(at.to_vec2());
    let (left, right) = (at.x, at.x + g.size().x.max(6.0));
    if (a.top() - b.top()).abs() < 1.0 {
        let end = if range.is_empty() { a.left() + 6.0 } else { b.left() };
        vec![Rect::from_x_y_ranges(a.left()..=end, a.y_range())]
    } else {
        vec![Rect::from_x_y_ranges(a.left()..=right, a.y_range()), Rect::from_x_y_ranges(left..=right, a.bottom()..=b.top()), Rect::from_x_y_ranges(left..=b.left(), b.y_range())]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_markdown_bold_and_code() {
        let t = TextTarget::block("b");
        let text = RichText::plain("say **hi**");
        match inline_markdown(&text, 10, '*', &t) {
            Some(Cmd::Replace { range, with, caret, .. }) => {
                assert_eq!(range, 4..10);
                assert_eq!(with.as_str(), "hi");
                assert!(with.runs()[0].marks.bold);
                assert_eq!(caret, Some(6));
            }
            other => panic!("unexpected {other:?}"),
        }
        let text = RichText::plain("run `ls`");
        assert!(matches!(inline_markdown(&text, 8, '`', &t), Some(Cmd::Replace { .. })));
        let text = RichText::plain("2 * 3 *");
        assert!(inline_markdown(&text, 7, '*', &t).is_none());
    }
}
