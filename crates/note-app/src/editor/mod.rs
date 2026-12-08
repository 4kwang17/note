//! The block editor of one page.
//!
//! Blocks render as a flat list of rows (children indented below their parent). Text is
//! edited in place by egui `TextEdit`s over [`buffer::RichBuffer`]; every keystroke turns
//! into a document operation right away. Structural edits (Enter, Backspace at the start,
//! Tab, slash commands, drag and drop) are collected as [`Cmd`]s while drawing and applied
//! afterwards, then the rows are rebuilt from the document.

pub mod buffer;
pub mod find;
pub mod layout;
pub mod math;
pub mod quiz;
pub mod session;
pub mod span;
pub mod view;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use egui::{Galley, Pos2};
use note_core::api::{Access, Bytes, ClientMsg, Cursor, Id, Presence};
use note_core::doc::{Block, BlockProps, BlockType, DocView, MAX_INDENT, NewBlock, Placement, ROOT, TextOp, TextTarget, parse};
use note_core::rich::{MarkPatch, Marks, RichText};
use yrs::{IndexedSequence, Transact};

use crate::net::Net;
pub use session::DocSession;
pub use view::{EditorCtx, EditorEvent, icon_text};

pub use crate::ai::Ask;

/// A block as a row on screen.
#[derive(Clone, Debug)]
pub struct Row {
    pub block: Block,
    pub parent: String,
    /// How far in it is drawn: its place in the tree, plus its own and its parents' indent.
    pub depth: usize,
    /// Position in a run of numbered items (1-based).
    pub number: usize,
    pub has_children: bool,
}

/// A page's blocks as rows, in order, leaving out what's inside closed toggles (`open` are the
/// open ones).
pub fn rows(blocks: &[Block], open: &HashSet<String>) -> Vec<Row> {
    fn walk(list: &[Block], parent: &str, depth: usize, open: &HashSet<String>, rows: &mut Vec<Row>) {
        let mut number = 0;
        for b in list {
            number = if b.kind == BlockType::Numbered { number + 1 } else { 0 };
            let mut block = b.clone();
            let children = std::mem::take(&mut block.children);
            let depth = depth + b.props.indent as usize;
            rows.push(Row { block, parent: parent.to_owned(), depth, number, has_children: !children.is_empty() });
            if b.kind != BlockType::Toggle || open.contains(&b.id) {
                walk(&children, &b.id, depth + 1, open, rows);
            }
        }
    }
    let mut rows = Vec::new();
    walk(blocks, ROOT, 0, open, &mut rows);
    rows
}

/// Where to put the caret when focusing a text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CursorReq {
    At(usize),
    Start,
    End,
    /// Keep the horizontal position when moving between blocks with ↑/↓.
    Above(f32),
    Below(f32),
    /// Select a range.
    Range(usize, usize),
}

/// A structural edit, applied after drawing.
#[derive(Clone, Debug)]
pub enum Cmd {
    Split { id: String, at: usize },
    /// Enter in a code block or quiz: a new paragraph after it.
    ExitBlock { id: String },
    MergeBackward { id: String },
    MergeForward { id: String },
    Indent(Vec<String>),
    Outdent(Vec<String>),
    MoveUp(Vec<String>),
    MoveDown(Vec<String>),
    SetType { id: String, kind: BlockType, props: BlockProps },
    /// A slash command or Markdown shortcut: removes `remove` (char range) from the block,
    /// then converts it (when nothing else is left) or inserts a new block after it.
    Convert { id: String, remove: std::ops::Range<usize>, kind: BlockType, props: BlockProps },
    SetChecked { id: String, checked: bool },
    InsertAfter { after: Option<String>, blocks: Vec<NewBlock>, focus: bool },
    /// Enter in the title, as at the end of a heading: `text` (what followed the caret) starts
    /// a new first block, focused; an empty first line takes the caret instead of another.
    FromTitle { text: String },
    /// Typing, ⌫ or a paste over text selected across blocks: `with` takes its place.
    ReplaceSpan { with: RichText },
    /// A first child (e.g. inside an empty toggle), focused.
    InsertChild { parent: String, block: NewBlock },
    /// Pasted blocks at a caret: the text before stays, the text after follows the paste.
    PasteAt { target: TextTarget, at: usize, blocks: Vec<NewBlock> },
    Delete(Vec<String>),
    Move { ids: Vec<String>, to: Placement },
    Duplicate(Vec<String>),
    Focus { target: TextTarget, at: CursorReq },
    SetStr { id: String, prop: &'static str, value: String },
    SetWidth { id: String, width: f32 },
    Format { target: TextTarget, range: std::ops::Range<usize>, patch: MarkPatch },
    /// Replaces a char range with formatted text (page links, auto-formatting).
    Replace { target: TextTarget, range: std::ops::Range<usize>, with: RichText, caret: Option<usize> },
    TableRow { id: String, at: usize, insert: bool },
    TableCol { id: String, at: usize, insert: bool },
    TableHeader { id: String, on: bool },
    /// A row or column moved to another place, its cells (and a column's width) with it.
    TableMove { id: String, axis: TableAxis, from: usize, to: usize },
    /// A column's width in points; 0 fits it to the page again.
    TableWidth { id: String, col: usize, width: f32 },
    Undo,
    Redo,
}

/// A table's rows or columns, for their handles' menus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TableAxis {
    Row,
    Col,
}

/// A remote person's cursor, as last reported.
#[derive(Clone, Debug)]
pub struct Remote {
    pub presence: Presence,
    pub seen: Instant,
}

/// Slash command menu state.
#[derive(Clone, Debug)]
pub struct Slash {
    pub target: TextTarget,
    /// Char index of the `/`.
    pub at: usize,
    pub query: String,
    pub selected: usize,
    pub anchor: Pos2,
}

/// `[[` page link picker state.
#[derive(Clone, Debug)]
pub struct LinkPicker {
    pub target: TextTarget,
    /// Char index of the first `[`.
    pub at: usize,
    pub query: String,
    pub selected: usize,
    pub anchor: Pos2,
}

/// What the AI features can do here; the page sets it every frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AiFlags {
    /// A provider has a key: rewriting selected text is offered.
    pub available: bool,
    /// ⌃Space (or ✨ beside the caret) suggests how the sentence goes on.
    pub autocomplete: bool,
    /// "Continue writing" in the `/` and block menus.
    pub continue_writing: bool,
}

/// A suggestion asked of the AI, shown under the text it is for.
#[derive(Clone, Debug)]
pub struct Suggestion {
    /// Tells answers to earlier requests apart.
    pub id: u64,
    pub kind: SuggestionKind,
    pub ask: crate::ai::Ask,
    pub state: SuggestionState,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SuggestionKind {
    /// Selected text rewritten; `original` is what it was, so a changed text isn't replaced.
    Rewrite { target: TextTarget, range: std::ops::Range<usize>, original: String },
    /// How the sentence goes on from the caret.
    Complete { target: TextTarget, at: usize },
    /// New paragraphs after a block.
    Continue { after: String },
}

#[derive(Clone, Debug, PartialEq)]
pub enum SuggestionState {
    Loading,
    Ready(String),
    Failed(String),
}

/// Dragging blocks by their handle.
#[derive(Clone, Debug)]
pub struct Drag {
    pub ids: Vec<String>,
    pub target: Option<(String, DropAt)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropAt {
    Before,
    After,
    Inside,
}

pub struct PageEditor {
    pub page_id: Id,
    pub access: Option<Access>,
    pub session: DocSession,
    pub synced: bool,
    /// Showing the body as it was when last open, read-only, until the server's arrives.
    pub preview: bool,
    /// When the page was opened (a quick load shows no "Loading…").
    opened: Instant,
    pub denied: bool,
    pub rows: Vec<Row>,
    dirty: bool,
    /// Sub-pages whose blocks undo or redo brought back (`true`) or took away, for the app.
    history_pages: Vec<(Id, bool)>,
    /// Pasted or duplicated sub-page blocks show copies of their pages: (page, copy), for the
    /// app to make.
    copied_pages: Vec<(Id, Id)>,
    /// Toggles shown open (local, like Notion).
    pub open_toggles: HashSet<String>,
    /// Answers to quiz blocks, by block (local too).
    pub quizzes: HashMap<String, quiz::QuizState>,
    /// The sentence being read aloud: its block and range (`None`: the whole block). The
    /// app sets it every frame; the view highlights it and keeps it in sight.
    pub reading: Option<(String, Option<std::ops::Range<usize>>)>,
    /// The sentence last scrolled into sight.
    ui_reading_shown: Option<(String, Option<std::ops::Range<usize>>)>,
    pub pending_focus: Option<(TextTarget, CursorReq)>,
    /// The focused text and its selection (char offsets), from the last frame.
    pub caret: Option<(TextTarget, usize, usize)>,
    /// A caret to restore after a remote change moved the text.
    pub caret_fix: Option<(TextTarget, usize, usize)>,
    pub pending_marks: Option<Marks>,
    pub slash: Option<Slash>,
    pub picker: Option<LinkPicker>,
    pub selected: Vec<String>,
    /// Anchor of a block selection made with Shift.
    pub select_anchor: Option<String>,
    pub drag: Option<Drag>,
    /// A page moved here from the sidebar: where its sub-page block goes once it arrives.
    pub pending_place: Option<(Id, Placement)>,
    /// Layout of each text last frame (for ↑/↓ and remote cursors).
    pub galleys: HashMap<TextTarget, (Arc<Galley>, Pos2)>,
    pub row_rects: Vec<(String, egui::Rect)>,
    pub remotes: HashMap<u64, Remote>,
    sent_cursor: Option<Option<Cursor>>,
    sent_at: Instant,
    pub cmds: Vec<Cmd>,
    pub composing: bool,
    /// A block whose menu is open.
    pub menu_for: Option<String>,
    /// What is typed in the block menu's search, the action highlighted among the matches,
    /// and Esc asking the menu to close.
    pub(crate) ui_menu_search: Option<String>,
    pub(crate) ui_menu_pick: usize,
    pub(crate) ui_menu_close: bool,
    /// Text being dragged across blocks: the block where it started.
    pub text_drag_from: Option<String>,
    /// A text selection dragged from the space between blocks: its text and where it started.
    pub(crate) ui_gap_drag: Option<(TextTarget, usize)>,
    /// Text selected across blocks, and whether the pointer is still dragging it.
    pub text_span: Option<span::TextSpan>,
    pub(crate) ui_span_drag: bool,
    /// Enter/Tab chose the highlighted `[[` entry (applied when the picker draws).
    pub(crate) ui_choose_link: bool,
    /// The link being edited (⌘K): text, range and URL so far.
    pub(crate) ui_link_edit: Option<(TextTarget, std::ops::Range<usize>, String)>,
    /// ＋ in the gutter inserted a `/` block: open the menu once it is focused.
    pub(crate) ui_open_slash_on_new: bool,
    /// A `/image` or `/file` block to ask a file for, once it exists.
    pub(crate) ui_pick_after: Option<(String, bool)>,
    /// A block to scroll into view (table of contents).
    pub scroll_to: Option<String>,
    /// Find in the page (⌘F), while its bar is open.
    pub find: Option<find::PageFind>,
    /// An image being resized and its width so far.
    pub(crate) ui_resizing: Option<String>,
    pub(crate) ui_resize_width: Option<f32>,
    /// A table row's or column's handle clicked: its menu is open.
    pub(crate) ui_table_menu: Option<(String, TableAxis, usize)>,
    /// A table column whose right edge is being dragged, and its width so far.
    pub(crate) ui_table_resize: Option<(String, usize, f32)>,
    /// The download button of the file block drawn last, for a click on it while selected.
    pub(crate) ui_download: Option<(String, egui::Rect)>,
    /// Where a box selection started, from the top left of the scrolled page.
    pub(crate) ui_marquee: Option<egui::Vec2>,
    /// The block whose handle is pressed: its gutter stays while the pointer leaves the row,
    /// until the drag starts.
    pub(crate) ui_handle_pressed: Option<String>,
    /// The selection the formatting toolbar shows for, and where the toolbar was.
    pub(crate) ui_toolbar: Option<((TextTarget, usize, usize), egui::Rect)>,
    /// What to do with the selection, typed in the toolbar's "Edit with AI" field.
    pub(crate) ui_ai_edit: String,
    /// How much narrower than the column the row being drawn is, for the boxes inside boxes
    /// around it.
    pub(crate) ui_box_inset: f32,
    pub ai: AiFlags,
    /// The suggestion on show (one at a time).
    pub suggestion: Option<Suggestion>,
    next_suggestion: u64,
    /// The caret autocomplete's ✨ is for, kept while the click on it takes the focus.
    pub(crate) ui_complete_at: Option<(TextTarget, usize, egui::Rect)>,
    /// "Continue writing" chosen in the `/` menu: asked once the command is gone.
    pub(crate) ui_continue_after: Option<String>,
    /// ↑, ← or ⌫ at the very start of the body: the caret goes up to the page's title.
    pub(crate) ui_to_title: bool,
    /// Blocks were selected from the keyboard: the text gives up its focus (a focused text
    /// clears the block selection).
    pub(crate) ui_blur: bool,
    /// What this frame's drawing asks the app to do, handed back by `ui`.
    pub(crate) ui_events: Vec<EditorEvent>,
    /// The texts drawn this frame and where; last frame's in `galleys` once drawn.
    pub(crate) ui_drawn: HashMap<TextTarget, (Arc<Galley>, Pos2)>,
}

impl PageEditor {
    pub fn new(page_id: Id, access: Option<Access>) -> PageEditor {
        PageEditor {
            page_id,
            access,
            session: DocSession::new(),
            synced: false,
            preview: false,
            opened: Instant::now(),
            denied: false,
            rows: Vec::new(),
            dirty: true,
            history_pages: Vec::new(),
            copied_pages: Vec::new(),
            open_toggles: HashSet::new(),
            quizzes: HashMap::new(),
            reading: None,
            ui_reading_shown: None,
            pending_focus: None,
            caret: None,
            caret_fix: None,
            pending_marks: None,
            slash: None,
            picker: None,
            selected: Vec::new(),
            select_anchor: None,
            drag: None,
            pending_place: None,
            galleys: HashMap::new(),
            row_rects: Vec::new(),
            remotes: HashMap::new(),
            sent_cursor: None,
            sent_at: Instant::now(),
            cmds: Vec::new(),
            composing: false,
            menu_for: None,
            ui_menu_search: None,
            ui_menu_pick: 0,
            ui_menu_close: false,
            text_drag_from: None,
            ui_gap_drag: None,
            text_span: None,
            ui_span_drag: false,
            ui_choose_link: false,
            ui_link_edit: None,
            ui_open_slash_on_new: false,
            ui_pick_after: None,
            ui_resizing: None,
            ui_resize_width: None,
            ui_table_menu: None,
            ui_table_resize: None,
            ui_download: None,
            ui_marquee: None,
            ui_handle_pressed: None,
            ui_toolbar: None,
            ui_ai_edit: String::new(),
            ui_box_inset: 0.0,
            ai: AiFlags::default(),
            suggestion: None,
            next_suggestion: 0,
            ui_complete_at: None,
            ui_continue_after: None,
            ui_to_title: false,
            ui_blur: false,
            ui_events: Vec::new(),
            ui_drawn: HashMap::new(),
            scroll_to: None,
            find: None,
        }
    }

    /// Whether the ⌘K link field is open.
    pub fn ui_link_edit_open(&self) -> bool {
        self.ui_link_edit.is_some()
    }

    pub fn can_edit(&self) -> bool {
        self.synced && !self.denied && self.access.is_some_and(Access::can_edit)
    }

    pub fn set_access(&mut self, access: Access) {
        self.access = Some(access);
    }

    // -----------------------------------------------------------------------
    // Sync
    // -----------------------------------------------------------------------

    /// Shows `state` (the body when the page was last open) until the server's arrives.
    pub fn show_cached(&mut self, state: &[u8]) {
        if !self.synced && self.session.apply_remote(state).is_ok() {
            self.preview = true;
            self.dirty = true;
        }
    }

    /// The whole body, to show at once when the page opens again.
    pub fn cached_state(&self) -> Vec<u8> {
        self.session.diff_for(&[])
    }

    pub fn subscribe(&mut self, net: &Net) {
        // A preview asks for everything: it is replaced, never merged.
        let sv = if self.preview { DocSession::new().state_vector() } else { self.session.state_vector() };
        net.send(ClientMsg::Subscribe { page: self.page_id, sv: Bytes(sv) });
    }

    /// Whether to show "Loading…" (not for the first moments of a load).
    pub fn slow_to_load(&self) -> bool {
        !self.synced && !self.preview && self.opened.elapsed().as_millis() > 300
    }

    pub fn unsubscribe(&mut self, net: &Net) {
        net.send(ClientMsg::Unsubscribe { page: self.page_id });
    }

    pub fn on_synced(&mut self, net: &Net, update: &[u8], server_sv: &[u8], access: Access) {
        if std::mem::take(&mut self.preview) {
            // The copy shown meanwhile may be one the server no longer has (a vault page
            // rewritten from its file): start over from the server's.
            self.session = DocSession::new();
        }
        self.keep_caret(|s| {
            let _ = s.session.apply_remote(update);
        });
        self.access = Some(access);
        self.denied = false;
        let first = !self.synced;
        self.synced = true;
        // Whatever we have that the server lacks (edits made offline).
        let missing = self.session.diff_for(server_sv);
        self.session.clear_outbox();
        if missing.len() > 2 {
            net.send(ClientMsg::Update { page: self.page_id, update: Bytes(missing) });
        }
        self.dirty = true;
        if first {
            self.rebuild();
        }
    }

    pub fn on_remote_update(&mut self, update: &[u8]) {
        self.keep_caret(|s| {
            if let Err(e) = s.session.apply_remote(update) {
                tracing::warn!("bad update: {e}");
            }
        });
        self.dirty = true;
    }

    pub fn on_denied(&mut self) {
        self.denied = true;
        if std::mem::take(&mut self.preview) {
            self.session = DocSession::new();
            self.dirty = true;
        }
    }

    pub fn on_presence(&mut self, connection: u64, presence: Option<Presence>) {
        match presence {
            Some(p) => {
                self.remotes.insert(connection, Remote { presence: p, seen: Instant::now() });
            }
            None => {
                self.remotes.remove(&connection);
            }
        }
    }

    /// Runs a change to the document, keeping the local caret where it was in the text.
    fn keep_caret(&mut self, change: impl FnOnce(&mut Self)) {
        let Some((target, a, b)) = self.caret.clone() else {
            change(self);
            return;
        };
        let sticky = {
            let txn = self.session.doc.transact();
            self.session.blocks.text_ref(&txn, &target).map(|text| {
                let rich = RichText::from_ytext(&text, &txn);
                // Stick to the next character, or to the previous one at the very end (an
                // index past the last character has nothing after it to stick to).
                let at = |c: usize| {
                    let assoc = if c >= rich.char_len() && c > 0 { yrs::Assoc::Before } else { yrs::Assoc::After };
                    text.sticky_index(&txn, rich.byte_of_char(c) as u32, assoc)
                };
                (at(a), at(b))
            })
        };
        change(self);
        let Some((sa, sb)) = sticky else { return };
        let txn = self.session.doc.transact();
        let Some(text) = self.session.blocks.text_ref(&txn, &target) else { return };
        let rich = RichText::from_ytext(&text, &txn);
        let back = |s: Option<yrs::StickyIndex>, old: usize| -> usize {
            s.and_then(|s| s.get_offset(&txn)).map(|o| rich.char_of_byte(o.index as usize)).unwrap_or(old.min(rich.char_len()))
        };
        let (na, nb) = (back(sa, a), back(sb, b));
        if (na, nb) != (a, b) {
            self.caret_fix = Some((target.clone(), na, nb));
            self.caret = Some((target, na, nb));
        }
    }

    /// Sends local changes and the caret position.
    pub fn flush(&mut self, net: &Net) {
        if let Some(update) = self.session.take_outbox() {
            net.send(ClientMsg::Update { page: self.page_id, update: Bytes(update) });
        }
        let cursor = self.caret.as_ref().map(|(t, a, b)| Cursor { block: t.block.clone(), cell: t.cell, anchor: *b, head: *a });
        let changed = self.sent_cursor.as_ref() != Some(&cursor);
        if self.synced && changed && self.sent_at.elapsed().as_millis() > 80 {
            net.send(ClientMsg::Presence { page: self.page_id, cursor: cursor.clone() });
            self.sent_cursor = Some(cursor);
            self.sent_at = Instant::now();
        }
        // Forget people who went quiet without a goodbye.
        self.remotes.retain(|_, r| r.seen.elapsed().as_secs() < 300);
    }

    // -----------------------------------------------------------------------
    // Rows
    // -----------------------------------------------------------------------

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn view(&self) -> DocView {
        self.session.blocks.read(&self.session.doc.transact())
    }

    /// Re-reads the document into rows (when it changed).
    pub fn rebuild(&mut self) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        self.rows = rows(&self.view().blocks, &self.open_toggles);
        let ids: HashSet<&str> = self.rows.iter().map(|r| r.block.id.as_str()).collect();
        self.selected.retain(|id| ids.contains(id.as_str()));
        if let Some((t, _, _)) = &self.caret
            && !ids.contains(t.block.as_str())
        {
            self.caret = None;
        }
    }

    fn index(&self, id: &str) -> Option<usize> {
        self.rows.iter().position(|r| r.block.id == id)
    }

    pub fn row(&self, id: &str) -> Option<&Row> {
        self.rows.iter().find(|r| r.block.id == id)
    }

    /// Text-bearing rows only, as focus targets in order.
    fn text_rows(&self) -> impl Iterator<Item = (usize, &Row)> {
        self.rows.iter().enumerate().filter(|(_, r)| r.block.kind.has_text())
    }

    /// Points pasted or duplicated sub-page blocks at new pages, copies of theirs: deleting the
    /// original then leaves the copy alone.
    fn copy_subpages(blocks: &mut [NewBlock], copies: &mut Vec<(Id, Id)>) {
        for b in blocks {
            if b.kind == BlockType::Subpage
                && let Ok(page) = b.props.page.parse::<Id>()
            {
                let copy = Id::new_v4();
                b.props.page = copy.to_string();
                copies.push((page, copy));
            }
            Self::copy_subpages(&mut b.children, copies);
        }
    }

    /// Copies of pages to make (see [`Self::copy_subpages`]).
    pub fn take_copied_pages(&mut self) -> Vec<(Id, Id)> {
        std::mem::take(&mut self.copied_pages)
    }

    // -----------------------------------------------------------------------
    // AI suggestions
    // -----------------------------------------------------------------------

    /// Starts a suggestion; the event asks the app to fetch it.
    pub fn suggest(&mut self, kind: SuggestionKind, ask: crate::ai::Ask) -> crate::editor::EditorEvent {
        self.next_suggestion += 1;
        let id = self.next_suggestion;
        self.suggestion = Some(Suggestion { id, kind, ask: ask.clone(), state: SuggestionState::Loading });
        crate::editor::EditorEvent::Suggest { id, ask }
    }

    /// Asks for the same suggestion again.
    pub fn retry_suggestion(&mut self) -> Option<crate::editor::EditorEvent> {
        let s = self.suggestion.take()?;
        Some(self.suggest(s.kind, s.ask))
    }

    /// The app's answer to suggestion `id` (dropped if another was asked for since).
    pub fn suggestion_answered(&mut self, id: u64, state: SuggestionState) {
        if let Some(s) = self.suggestion.as_mut().filter(|s| s.id == id) {
            s.state = state;
        }
    }

    /// Whether a rewrite can still replace its text (it hasn't changed since).
    pub fn rewrite_fits(&self) -> bool {
        match self.suggestion.as_ref().map(|s| &s.kind) {
            Some(SuggestionKind::Rewrite { target, range, original }) => {
                let text = self.text_of(target);
                range.end <= text.char_len() && text.slice(range.clone()).as_str() == original
            }
            _ => false,
        }
    }

    /// Uses the ready suggestion: `replace` puts a rewrite in place of its text, otherwise
    /// it goes in below (a completion goes in at the caret).
    pub fn accept_suggestion(&mut self, replace: bool) {
        let fits = self.rewrite_fits();
        let Some(Suggestion { kind, state: SuggestionState::Ready(text), .. }) = self.suggestion.take() else { return };
        match kind {
            SuggestionKind::Rewrite { target, range, .. } if replace && fits => {
                let with = inline_text(&text);
                let caret = range.start + with.char_len();
                self.cmds.push(Cmd::Replace { target, range, with, caret: Some(caret) });
            }
            SuggestionKind::Rewrite { target, .. } => self.insert_markdown_after(Some(target.block), &text),
            SuggestionKind::Complete { target, at } => {
                let len = self.text_of(&target).char_len();
                let at = at.min(len);
                let with = RichText::plain(text.trim_end());
                let caret = at + with.char_len();
                self.cmds.push(Cmd::Replace { target, range: at..at, with, caret: Some(caret) });
            }
            SuggestionKind::Continue { after } => {
                let after = self.row(&after).map(|r| r.block.id.clone());
                self.insert_markdown_after(after, &text);
            }
        }
    }

    /// Types dictated text at `at` (the caret when recording started), with a space between it
    /// and a word before; at the end of the page when that text is gone.
    pub fn insert_dictation(&mut self, at: Option<(TextTarget, usize)>, text: &str) {
        match at.filter(|(t, _)| self.row(&t.block).is_some_and(|r| r.block.kind.has_text())) {
            Some((target, at)) => {
                let current = self.text_of(&target);
                let at = at.min(current.char_len());
                let before = current.slice(0..at);
                let space = before.as_str().chars().last().is_some_and(|c| !c.is_whitespace());
                let with = RichText::plain(&format!("{}{text}", if space { " " } else { "" }));
                let caret = at + with.char_len();
                self.cmds.push(Cmd::Replace { target, range: at..at, with, caret: Some(caret) });
            }
            None => {
                let after = self.rows.last().map(|r| r.block.id.clone());
                self.cmds.push(Cmd::InsertAfter { after, blocks: vec![NewBlock::paragraph(RichText::plain(text))], focus: true });
            }
        }
        self.mark_dirty();
    }

    fn insert_markdown_after(&mut self, after: Option<String>, md: &str) {
        let blocks = parse::markdown_to_blocks(md);
        if !blocks.is_empty() {
            let after = after.or_else(|| self.rows.last().map(|r| r.block.id.clone()));
            self.cmds.push(Cmd::InsertAfter { after, blocks, focus: false });
        }
    }

    /// The page as Markdown, up to and including the top-level block holding `id`.
    pub fn markdown_until(&self, id: &str) -> String {
        let view = self.view();
        let mut root = id.to_owned();
        while let Some(parent) = self.parent_of(&root).filter(|p| p.as_str() != ROOT) {
            root = parent;
        }
        let end = view.blocks.iter().position(|b| b.id == root).map_or(view.blocks.len(), |i| i + 1);
        note_core::doc::markdown::blocks_to_markdown(&view.blocks[..end])
    }

    /// The whole page as Markdown.
    pub fn markdown(&self) -> String {
        note_core::doc::markdown::blocks_to_markdown(&self.view().blocks)
    }

    /// The text before the caret (earlier blocks too) and after it, for autocomplete.
    pub fn text_around(&self, target: &TextTarget, at: usize) -> (String, String) {
        let text = self.text_of(target);
        let at = at.min(text.char_len());
        let i = self.index(&target.block).unwrap_or(0);
        let mut before: Vec<&str> = self.rows[..i].iter().map(|r| r.block.text.as_str()).filter(|t| !t.is_empty()).collect();
        let head = text.slice(0..at);
        before.push(head.as_str());
        (before.join("\n"), text.slice(at..text.char_len()).as_str().to_owned())
    }

    /// Selects one block from the keyboard, leaving the text: Backspace or Delete again
    /// removes it.
    fn select_block(&mut self, id: String) {
        self.selected = vec![id.clone()];
        self.select_anchor = Some(id);
        self.caret = None;
        self.ui_blur = true;
    }

    /// The pages of the sub-page blocks being dragged by their handles, when only those are
    /// (they can be dropped on the sidebar).
    pub fn dragged_pages(&self) -> Option<Vec<Id>> {
        let drag = self.drag.as_ref()?;
        drag.ids.iter().map(|id| self.row(id).filter(|r| r.block.kind == BlockType::Subpage).and_then(|r| r.block.props.page.parse().ok())).collect()
    }

    /// The sub-page block showing `page`.
    pub fn subpage_block(&self, page: Id) -> Option<String> {
        let page = page.to_string();
        self.rows.iter().find(|r| r.block.kind == BlockType::Subpage && r.block.props.page == page).map(|r| r.block.id.clone())
    }

    /// The text selected in a block or cell, if any.
    pub fn selected_text(&self) -> Option<String> {
        let (target, a, b) = self.caret.as_ref()?;
        let (a, b) = (*a.min(b), *a.max(b));
        (a < b).then(|| self.text_of(target).as_str().chars().skip(a).take(b - a).collect())
    }

    pub fn focus(&mut self, id: &str, at: CursorReq) {
        self.pending_focus = Some((TextTarget::block(id), at));
        self.selected.clear();
    }

    /// Focus the text row before/after `id` (skipping non-text blocks).
    fn neighbour_text(&self, id: &str, forward: bool) -> Option<String> {
        let i = self.index(id)?;
        if forward {
            self.text_rows().find(|(j, _)| *j > i).map(|(_, r)| r.block.id.clone())
        } else {
            self.text_rows().filter(|(j, _)| *j < i).last().map(|(_, r)| r.block.id.clone())
        }
    }

    pub fn focus_neighbour(&mut self, id: &str, forward: bool, at: CursorReq) -> bool {
        // Tables and other non-text blocks are selected instead of skipped over.
        let Some(i) = self.index(id) else { return false };
        let j = if forward { i + 1 } else { i.wrapping_sub(1) };
        if let Some(row) = self.rows.get(j)
            && !row.block.kind.has_text()
        {
            if row.block.kind == BlockType::Table && !row.block.rows.is_empty() {
                let (r, c) = if forward { (0, 0) } else { (row.block.rows.len() - 1, 0) };
                self.pending_focus = Some((TextTarget::cell(&row.block.id, r, c), CursorReq::Start));
            } else {
                self.select_block(row.block.id.clone());
            }
            return true;
        }
        match self.neighbour_text(id, forward) {
            Some(n) => {
                self.focus(&n, at);
                true
            }
            None => false,
        }
    }

    // -----------------------------------------------------------------------
    // Commands
    // -----------------------------------------------------------------------

    /// Applies queued commands; returns whether the document changed.
    pub fn apply_cmds(&mut self) -> bool {
        let cmds = std::mem::take(&mut self.cmds);
        if cmds.is_empty() {
            return false;
        }
        for cmd in cmds {
            self.apply(cmd);
        }
        self.dirty = true;
        self.rebuild();
        true
    }

    fn text_of(&self, target: &TextTarget) -> RichText {
        let txn = self.session.doc.transact();
        self.session.blocks.text_ref(&txn, target).map(|t| RichText::from_ytext(&t, &txn)).unwrap_or_default()
    }

    fn kind_of(&self, id: &str) -> Option<BlockType> {
        self.session.blocks.kind_of(&self.session.doc.transact(), id)
    }

    fn parent_of(&self, id: &str) -> Option<String> {
        self.session.blocks.parent_of(&self.session.doc.transact(), id)
    }

    fn children_of(&self, id: &str) -> Vec<String> {
        self.session.blocks.children_of(&self.session.doc.transact(), id).into_iter().map(|(c, _)| c).collect()
    }

    fn apply(&mut self, cmd: Cmd) {
        let blocks = self.session.blocks.clone();
        match cmd {
            Cmd::Split { id, at } => self.split(&id, at),
            Cmd::ExitBlock { id } => {
                let new_id = {
                    let mut txn = self.session.txn();
                    blocks.insert(&mut txn, &NewBlock::new(BlockType::Paragraph), &Placement::After(id))
                };
                self.focus(&new_id, CursorReq::Start);
            }
            Cmd::MergeBackward { id } => self.merge_backward(&id),
            Cmd::MergeForward { id } => self.merge_forward(&id),
            // Each Tab goes one step in: inside the block above when that's as far in or less
            // (the step is then the nesting, any indent beyond it stays), else by an indent.
            Cmd::Indent(ids) => {
                let mut txn = self.session.txn();
                for id in ids {
                    let parent = blocks.parent_of(&txn, &id).unwrap_or_default();
                    let sibs = blocks.children_of(&txn, &parent);
                    let own = blocks.indent_of(&txn, &id);
                    let prev = sibs.iter().position(|(s, _)| *s == id).filter(|&i| i > 0).map(|i| sibs[i - 1].0.clone());
                    match prev {
                        Some(prev) if blocks.indent_of(&txn, &prev) <= own => {
                            let rest = own - blocks.indent_of(&txn, &prev);
                            blocks.move_block(&mut txn, &id, &Placement::End(prev.clone()));
                            if rest != own {
                                blocks.set_indent(&mut txn, &id, rest);
                            }
                            self.open_toggles.insert(prev);
                        }
                        _ if own < MAX_INDENT => blocks.set_indent(&mut txn, &id, own + 1),
                        _ => {}
                    }
                }
            }
            // Each ⇧Tab one step out: an indent first, then out of the block it's in.
            Cmd::Outdent(ids) => {
                let mut txn = self.session.txn();
                for id in ids.iter().rev() {
                    let own = blocks.indent_of(&txn, id);
                    let parent = blocks.parent_of(&txn, id).unwrap_or_default();
                    if own > 0 {
                        blocks.set_indent(&mut txn, id, own - 1);
                    } else if parent != ROOT {
                        blocks.move_block(&mut txn, id, &Placement::After(parent));
                    }
                }
            }
            Cmd::MoveUp(ids) => {
                let mut txn = self.session.txn();
                for id in &ids {
                    let parent = blocks.parent_of(&txn, id).unwrap_or_default();
                    let sibs = blocks.children_of(&txn, &parent);
                    if let Some(i) = sibs.iter().position(|(s, _)| s == id)
                        && i > 0
                    {
                        blocks.move_block(&mut txn, id, &Placement::Before(sibs[i - 1].0.clone()));
                    }
                }
            }
            Cmd::MoveDown(ids) => {
                let mut txn = self.session.txn();
                for id in ids.iter().rev() {
                    let parent = blocks.parent_of(&txn, id).unwrap_or_default();
                    let sibs = blocks.children_of(&txn, &parent);
                    if let Some(i) = sibs.iter().position(|(s, _)| s == id)
                        && i + 1 < sibs.len()
                    {
                        blocks.move_block(&mut txn, id, &Placement::After(sibs[i + 1].0.clone()));
                    }
                }
            }
            Cmd::SetType { id, kind, props } => {
                let mut txn = self.session.txn();
                blocks.set_type(&mut txn, &id, kind, &props);
                if kind == BlockType::Toggle {
                    self.open_toggles.insert(id.clone());
                }
            }
            Cmd::Convert { id, remove, kind, props } => self.convert(&id, remove, kind, props),
            Cmd::SetChecked { id, checked } => {
                let mut txn = self.session.txn();
                blocks.set_checked(&mut txn, &id, checked);
            }
            Cmd::InsertAfter { after, blocks: new, focus } => {
                let ids = {
                    let mut txn = self.session.txn();
                    let at = match &after {
                        Some(a) => Placement::After(a.clone()),
                        None => Placement::End(ROOT.into()),
                    };
                    blocks.insert_many(&mut txn, &new, &at)
                };
                if focus && let Some((last, nb)) = ids.last().zip(new.last()) {
                    if nb.kind.has_text() {
                        self.focus(last, CursorReq::End);
                    } else {
                        self.select_block(last.clone());
                    }
                }
            }
            Cmd::FromTitle { text } => {
                let empty = self.rows.first().filter(|r| text.is_empty() && r.block.kind == BlockType::Paragraph && r.block.text.is_empty()).map(|r| r.block.id.clone());
                let id = empty.unwrap_or_else(|| {
                    let mut txn = self.session.txn();
                    blocks.insert(&mut txn, &NewBlock::paragraph(RichText::plain(&text)), &Placement::Start(ROOT.into()))
                });
                self.focus(&id, CursorReq::Start);
            }
            Cmd::ReplaceSpan { with } => self.replace_span(&with),
            Cmd::InsertChild { parent, block } => {
                let id = {
                    let mut txn = self.session.txn();
                    blocks.insert(&mut txn, &block, &Placement::Start(parent.clone()))
                };
                self.open_toggles.insert(parent);
                self.focus(&id, CursorReq::Start);
            }
            Cmd::PasteAt { target, at, blocks: new } => self.paste_at(&target, at, new),
            Cmd::Delete(ids) => self.delete(&ids),
            Cmd::Move { ids, to } => {
                let mut txn = self.session.txn();
                let mut place = to;
                for id in &ids {
                    if blocks.move_block(&mut txn, id, &place) {
                        place = Placement::After(id.clone());
                    }
                }
            }
            Cmd::Duplicate(ids) => {
                let view = self.view();
                let mut last = None;
                {
                    let mut txn = self.session.txn();
                    for id in ids.iter().rev() {
                        if let Some(b) = view.find(id) {
                            let mut copy = NewBlock::from_block(b);
                            Self::copy_subpages(std::slice::from_mut(&mut copy), &mut self.copied_pages);
                            last = Some(blocks.insert(&mut txn, &copy, &Placement::After(id.clone())));
                        }
                    }
                }
                if let Some(l) = last {
                    self.select_block(l);
                }
            }
            Cmd::Focus { target, at } => {
                self.pending_focus = Some((target, at));
                self.selected.clear();
            }
            Cmd::SetStr { id, prop, value } => {
                let mut txn = self.session.txn();
                blocks.set_str_prop(&mut txn, &id, prop, &value);
            }
            Cmd::SetWidth { id, width } => {
                let mut txn = self.session.txn();
                blocks.set_width(&mut txn, &id, width);
            }
            Cmd::Format { target, range, patch } => {
                let text = self.text_of(&target);
                let (b0, b1) = (text.byte_of_char(range.start), text.byte_of_char(range.end));
                let mut txn = self.session.txn();
                blocks.apply_text_ops(&mut txn, &target, &[TextOp::Format { byte: b0 as u32, len: (b1 - b0) as u32, patch }]);
            }
            Cmd::Replace { target, range, with, caret } => {
                let text = self.text_of(&target);
                let (b0, b1) = (text.byte_of_char(range.start), text.byte_of_char(range.end));
                let mut ops = vec![TextOp::Delete { byte: b0 as u32, len: (b1 - b0) as u32 }];
                let mut byte = b0 as u32;
                for seg in with.segments() {
                    ops.push(TextOp::Insert { byte, text: seg.text.to_owned(), marks: seg.marks.clone() });
                    byte += seg.text.len() as u32;
                }
                {
                    let mut txn = self.session.txn();
                    blocks.apply_text_ops(&mut txn, &target, &ops);
                }
                if let Some(c) = caret {
                    self.pending_focus = Some((target, CursorReq::At(c)));
                }
            }
            Cmd::TableRow { id, at, insert } => {
                let mut txn = self.session.txn();
                if insert {
                    blocks.table_insert_row(&mut txn, &id, at);
                } else {
                    blocks.table_remove_row(&mut txn, &id, at);
                }
            }
            Cmd::TableCol { id, at, insert } => {
                let mut txn = self.session.txn();
                if insert {
                    blocks.table_insert_col(&mut txn, &id, at);
                } else {
                    blocks.table_remove_col(&mut txn, &id, at);
                }
            }
            Cmd::TableHeader { id, on } => {
                let mut txn = self.session.txn();
                blocks.set_header(&mut txn, &id, on);
            }
            Cmd::TableMove { id, axis, from, to } => {
                let mut txn = self.session.txn();
                match axis {
                    TableAxis::Row => blocks.table_move_row(&mut txn, &id, from, to),
                    TableAxis::Col => blocks.table_move_col(&mut txn, &id, from, to),
                }
            }
            Cmd::TableWidth { id, col, width } => {
                let mut txn = self.session.txn();
                blocks.set_column_width(&mut txn, &id, col, width);
            }
            Cmd::Undo => {
                let before = (self.subpage_ids(), self.caret_text());
                self.session.undo.undo_blocking();
                self.after_history(before);
            }
            Cmd::Redo => {
                let before = (self.subpage_ids(), self.caret_text());
                self.session.undo.redo_blocking();
                self.after_history(before);
            }
        }
    }

    /// The pages the body's sub-page blocks show.
    fn subpage_ids(&self) -> HashSet<Id> {
        let view = self.session.blocks.read(&self.session.doc.transact());
        note_core::doc::extract::subpage_blocks(&view).into_iter().filter_map(|(_, page)| page.parse().ok()).collect()
    }

    /// The text the caret is in.
    fn caret_text(&self) -> Option<String> {
        self.caret.as_ref().map(|(target, _, _)| self.text_of(target).as_str().to_owned())
    }

    fn after_history(&mut self, (subpages_before, text_before): (HashSet<Id>, Option<String>)) {
        let after = self.subpage_ids();
        self.history_pages.extend(after.difference(&subpages_before).map(|p| (*p, true)));
        self.history_pages.extend(subpages_before.difference(&after).map(|p| (*p, false)));
        self.dirty = true;
        self.rebuild();
        // Keep editing in that text, where it changed (after text that came back, where text
        // went), so what is typed next doesn't land inside what came back.
        if let Some((target, a, _)) = self.caret.clone() {
            let now = self.text_of(&target);
            let at = match text_before {
                Some(before) if before != now.as_str() => changed_end(&before, now.as_str()),
                _ => a.min(now.char_len()),
            };
            self.pending_focus = Some((target, CursorReq::At(at)));
        }
    }

    /// Enter: splits the block at `at` (or ends a list on an empty item).
    fn split(&mut self, id: &str, at: usize) {
        let Some(kind) = self.kind_of(id) else { return };
        let text = self.text_of(&TextTarget::block(id));
        let blocks = self.session.blocks.clone();
        let nested = self.parent_of(id).is_some_and(|p| p != ROOT);

        // An empty list item, quote or callout ends it: un-nest first, then become text.
        if text.is_empty() && (kind.is_list() || matches!(kind, BlockType::Quote | BlockType::Callout)) {
            let mut txn = self.session.txn();
            let indent = blocks.indent_of(&txn, id);
            if indent > 0 && kind.is_list() {
                blocks.set_indent(&mut txn, id, indent - 1);
            } else if nested && kind.is_list() {
                let parent = blocks.parent_of(&txn, id).unwrap_or_default();
                blocks.move_block(&mut txn, id, &Placement::After(parent));
            } else {
                blocks.set_type(&mut txn, id, BlockType::Paragraph, &BlockProps::default());
            }
            drop(txn);
            self.focus(id, CursorReq::Start);
            return;
        }

        let new_kind = match kind {
            BlockType::Bullet | BlockType::Numbered | BlockType::Todo | BlockType::Toggle => kind,
            _ => BlockType::Paragraph,
        };
        let at = at.min(text.char_len());
        // Enter at the very start of a non-empty block pushes it down.
        if at == 0 && !text.is_empty() {
            {
                let mut txn = self.session.txn();
                let mut empty = NewBlock::new(if kind.is_list() { kind } else { BlockType::Paragraph });
                empty.props.indent = blocks.indent_of(&txn, id);
                blocks.insert(&mut txn, &empty, &Placement::Before(id.to_owned()));
            }
            self.focus(id, CursorReq::Start);
            return;
        }
        let tail = text.slice(at..text.char_len());
        let (b0, b1) = (text.byte_of_char(at), text.as_str().len());
        let has_children = !self.children_of(id).is_empty();
        let shows_children = kind != BlockType::Toggle || self.open_toggles.contains(id);
        let new_id = {
            let mut txn = self.session.txn();
            if b1 > b0 {
                blocks.apply_text_ops(&mut txn, &TextTarget::block(id), &[TextOp::Delete { byte: b0 as u32, len: (b1 - b0) as u32 }]);
            }
            let mut nb = NewBlock::new(new_kind).with_text(tail);
            if new_kind == BlockType::Heading {
                nb.props.level = 1;
            }
            let place = if has_children && shows_children {
                Placement::Start(id.to_owned())
            } else {
                // Beside this block: as far in.
                nb.props.indent = blocks.indent_of(&txn, id);
                Placement::After(id.to_owned())
            };
            blocks.insert(&mut txn, &nb, &place)
        };
        if new_kind == BlockType::Toggle {
            self.open_toggles.insert(new_id.clone());
        }
        self.focus(&new_id, CursorReq::Start);
    }

    /// Backspace at the start of a block.
    fn merge_backward(&mut self, id: &str) {
        let Some(kind) = self.kind_of(id) else { return };
        let blocks = self.session.blocks.clone();
        // Styled blocks become plain text first (like Notion).
        if kind != BlockType::Paragraph && kind.has_text() {
            {
                let mut txn = self.session.txn();
                blocks.set_type(&mut txn, id, BlockType::Paragraph, &BlockProps::default());
            }
            self.focus(id, CursorReq::Start);
            return;
        }
        let indent = blocks.indent_of(&self.session.doc.transact(), id);
        if indent > 0 {
            {
                let mut txn = self.session.txn();
                blocks.set_indent(&mut txn, id, indent - 1);
            }
            self.focus(id, CursorReq::Start);
            return;
        }
        let Some(i) = self.index(id) else { return };
        let parent = self.parent_of(id).unwrap_or_default();
        // The first child of a block un-nests before merging.
        if parent != ROOT && i > 0 && self.rows[i - 1].block.id == parent {
            {
                let mut txn = self.session.txn();
                blocks.move_block(&mut txn, id, &Placement::After(parent));
            }
            self.focus(id, CursorReq::Start);
            return;
        }
        if i == 0 {
            if parent == ROOT {
                // The caret goes up to the title; an empty first block goes with it (not the
                // only one: a page keeps a block to type in).
                if self.rows.len() > 1 && self.rows[0].block.text.is_empty() && !self.rows[0].has_children {
                    let mut txn = self.session.txn();
                    blocks.remove(&mut txn, id);
                }
                self.ui_to_title = true;
            } else {
                let mut txn = self.session.txn();
                blocks.move_block(&mut txn, id, &Placement::After(parent));
            }
            return;
        }
        let prev = self.rows[i - 1].block.clone();
        let text = self.text_of(&TextTarget::block(id));
        if !prev.kind.has_text() {
            // Select the image, divider or table above instead of merging into it.
            if text.is_empty() {
                let mut txn = self.session.txn();
                blocks.remove(&mut txn, id);
            }
            self.select_block(prev.id);
            return;
        }
        self.join(&prev.id, id, text);
    }

    /// Delete at the end of a block: pulls the next text block up.
    fn merge_forward(&mut self, id: &str) {
        let Some(i) = self.index(id) else { return };
        let Some(next) = self.rows.get(i + 1).map(|r| r.block.clone()) else { return };
        if !next.kind.has_text() {
            self.select_block(next.id);
            return;
        }
        let text = self.text_of(&TextTarget::block(&next.id));
        self.join(id, &next.id, text);
    }

    /// Appends `from`'s text to `into`, moves `from`'s children into its place, deletes it.
    fn join(&mut self, into: &str, from: &str, text: RichText) {
        let blocks = self.session.blocks.clone();
        let into_text = self.text_of(&TextTarget::block(into));
        let join_at = into_text.char_len();
        let plain = self.kind_of(into).is_some_and(BlockType::is_plain_text);
        let children = self.children_of(from);
        {
            let mut txn = self.session.txn();
            let mut byte = into_text.as_str().len() as u32;
            let mut ops = Vec::new();
            for seg in text.segments() {
                let marks = if plain { Marks::default() } else { seg.marks.clone() };
                ops.push(TextOp::Insert { byte, text: seg.text.to_owned(), marks });
                byte += seg.text.len() as u32;
            }
            blocks.apply_text_ops(&mut txn, &TextTarget::block(into), &ops);
            let mut place = Placement::After(from.to_owned());
            for c in &children {
                blocks.move_block(&mut txn, c, &place);
                place = Placement::After(c.clone());
            }
            blocks.remove(&mut txn, from);
        }
        self.focus(into, CursorReq::At(join_at));
    }

    /// Slash commands and Markdown shortcuts.
    fn convert(&mut self, id: &str, remove: std::ops::Range<usize>, kind: BlockType, props: BlockProps) {
        let blocks = self.session.blocks.clone();
        let target = TextTarget::block(id);
        let text = self.text_of(&target);
        let (b0, b1) = (text.byte_of_char(remove.start.min(text.char_len())), text.byte_of_char(remove.end.min(text.char_len())));
        let rest_len = text.char_len() - (remove.end.min(text.char_len()) - remove.start.min(text.char_len()));
        let current = self.kind_of(id).unwrap_or(BlockType::Paragraph);
        let mut txn = self.session.txn();
        if b1 > b0 {
            blocks.apply_text_ops(&mut txn, &target, &[TextOp::Delete { byte: b0 as u32, len: (b1 - b0) as u32 }]);
        }
        // At the start of a block (a shortcut, or `/` before existing text) the block itself
        // turns into the new type; elsewhere the new block goes below.
        let in_place = rest_len == 0 || (kind.has_text() && remove.start == 0);
        let _ = current;
        let converted = if in_place {
            blocks.set_type(&mut txn, id, kind, &props);
            id.to_owned()
        } else {
            blocks.insert(&mut txn, &NewBlock::new(kind).with_props(props), &Placement::After(id.to_owned()))
        };
        if matches!(kind, BlockType::Image | BlockType::File) {
            self.ui_pick_after = Some((converted.clone(), kind == BlockType::Image));
        }
        // A divider (or other block without text) ends in place: keep writing below it.
        if !kind.has_text() && kind != BlockType::Table {
            let next = blocks.insert(&mut txn, &NewBlock::new(BlockType::Paragraph), &Placement::After(converted.clone()));
            drop(txn);
            if matches!(kind, BlockType::Image | BlockType::File | BlockType::Subpage) {
                self.selected.clear();
                self.pending_focus = None;
            } else {
                self.focus(&next, CursorReq::Start);
            }
            return;
        }
        drop(txn);
        if kind == BlockType::Toggle {
            self.open_toggles.insert(converted.clone());
        }
        if kind == BlockType::Table {
            self.pending_focus = Some((TextTarget::cell(&converted, 0, 0), CursorReq::Start));
        } else {
            self.focus(&converted, if in_place { CursorReq::At(remove.start.min(rest_len)) } else { CursorReq::Start });
        }
    }

    fn paste_at(&mut self, target: &TextTarget, at: usize, new: Vec<NewBlock>) {
        if new.is_empty() {
            return;
        }
        let blocks = self.session.blocks.clone();
        let id = target.block.clone();
        let text = self.text_of(target);
        let at = at.min(text.char_len());
        let tail = text.slice(at..text.char_len());
        let mut new = new;
        Self::copy_subpages(&mut new, &mut self.copied_pages);
        let last_ids = {
            let mut txn = self.session.txn();
            let (b0, b1) = (text.byte_of_char(at), text.as_str().len());
            if b1 > b0 {
                blocks.apply_text_ops(&mut txn, target, &[TextOp::Delete { byte: b0 as u32, len: (b1 - b0) as u32 }]);
            }
            // The first pasted paragraph continues the current line.
            let mut start = 0;
            if new[0].kind == BlockType::Paragraph && new[0].children.is_empty() {
                let first = new.remove(0);
                let mut byte = text.byte_of_char(at) as u32;
                let ops: Vec<TextOp> = first
                    .text
                    .segments()
                    .map(|seg| {
                        let op = TextOp::Insert { byte, text: seg.text.to_owned(), marks: seg.marks.clone() };
                        byte += seg.text.len() as u32;
                        op
                    })
                    .collect();
                blocks.apply_text_ops(&mut txn, target, &ops);
                start = 1;
            }
            let _ = start;
            let ids = blocks.insert_many(&mut txn, &new, &Placement::After(id.clone()));
            let after = ids.last().cloned().unwrap_or(id.clone());
            if tail.is_empty() {
                vec![after]
            } else {
                let tail_id = blocks.insert(&mut txn, &NewBlock::paragraph(tail.clone()), &Placement::After(after.clone()));
                vec![tail_id]
            }
        };
        if let Some(last) = last_ids.last() {
            if tail.is_empty() {
                self.focus(last, CursorReq::End);
            } else {
                self.focus(last, CursorReq::Start);
            }
        }
    }

    fn delete(&mut self, ids: &[String]) {
        let blocks = self.session.blocks.clone();
        let first = ids.iter().filter_map(|id| self.index(id)).min();
        {
            let mut txn = self.session.txn();
            for id in ids {
                blocks.remove(&mut txn, id);
            }
            // Never leave a page without a block to type in.
            if blocks.children_of(&txn, ROOT).is_empty() {
                blocks.insert(&mut txn, &NewBlock::new(BlockType::Paragraph), &Placement::End(ROOT.into()));
            }
        }
        self.selected.clear();
        self.dirty = true;
        self.rebuild();
        if let Some(i) = first {
            let target = self.rows.get(i.saturating_sub(1)).filter(|r| r.block.kind.has_text()).map(|r| r.block.id.clone());
            if let Some(t) = target {
                self.focus(&t, CursorReq::End);
            }
        }
    }

    /// Blocks of the selection, in document order, without those inside another selected one.
    pub fn selection_roots(&self) -> Vec<String> {
        let set: HashSet<&str> = self.selected.iter().map(String::as_str).collect();
        let mut out = Vec::new();
        for r in &self.rows {
            if !set.contains(r.block.id.as_str()) {
                continue;
            }
            // Skip when an ancestor is selected too.
            let mut p = r.parent.clone();
            let mut covered = false;
            while p != ROOT {
                if set.contains(p.as_str()) {
                    covered = true;
                    break;
                }
                p = self.row(&p).map(|r| r.parent.clone()).unwrap_or_default();
            }
            if !covered {
                out.push(r.block.id.clone());
            }
        }
        out
    }

    /// The selected blocks (with children) as Markdown.
    pub fn selection_markdown(&self) -> String {
        let view = self.view();
        let blocks: Vec<Block> = self.selection_roots().iter().filter_map(|id| view.find(id).cloned()).collect();
        note_core::doc::markdown::blocks_to_markdown(&blocks)
    }

    /// Ids of `[[links]]` and sub-pages in the body (for "Linked from" freshness).
    pub fn linked_pages(&self) -> Vec<String> {
        note_core::doc::extract::page_links(&self.view())
    }
}

/// Rewritten text for in place of a selection: Markdown's inline formatting is kept when it
/// is one paragraph, otherwise it goes in as written.
fn inline_text(md: &str) -> RichText {
    match parse::markdown_to_blocks(md).as_slice() {
        [one] if one.kind == BlockType::Paragraph && one.children.is_empty() => one.text.clone(),
        _ => RichText::plain(md.trim()),
    }
}

/// Where `before` became `after` (in characters, in `after`): the end of what came in, or
/// where what went was.
fn changed_end(before: &str, after: &str) -> usize {
    let (b, a): (Vec<char>, Vec<char>) = (before.chars().collect(), after.chars().collect());
    let prefix = b.iter().zip(&a).take_while(|(x, y)| x == y).count();
    let room = b.len().min(a.len()) - prefix;
    let suffix = b.iter().rev().zip(a.iter().rev()).take(room).take_while(|(x, y)| x == y).count();
    a.len() - suffix
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor_with(texts: &[(&str, BlockType)]) -> PageEditor {
        let mut ed = PageEditor::new(Id::nil(), Some(Access::Full));
        ed.synced = true;
        {
            let blocks = ed.session.blocks.clone();
            let mut txn = ed.session.txn();
            for (t, k) in texts {
                blocks.insert(&mut txn, &NewBlock::new(*k).with_text(RichText::plain(t)), &Placement::End(ROOT.into()));
            }
        }
        ed.mark_dirty();
        ed.rebuild();
        ed
    }

    fn texts(ed: &PageEditor) -> Vec<(String, BlockType, usize)> {
        ed.rows.iter().map(|r| (r.block.text.as_str().to_owned(), r.block.kind, r.depth)).collect()
    }

    fn id(ed: &PageEditor, i: usize) -> String {
        ed.rows[i].block.id.clone()
    }

    #[test]
    fn enter_splits_and_continues_lists() {
        let mut ed = editor_with(&[("hello world", BlockType::Paragraph), ("item", BlockType::Bullet)]);
        ed.cmds.push(Cmd::Split { id: id(&ed, 0), at: 5 });
        ed.apply_cmds();
        assert_eq!(texts(&ed)[..2], [("hello".into(), BlockType::Paragraph, 0), (" world".into(), BlockType::Paragraph, 0)]);
        assert_eq!(ed.pending_focus, Some((TextTarget::block(&id(&ed, 1)), CursorReq::Start)));

        ed.cmds.push(Cmd::Split { id: id(&ed, 2), at: 4 });
        ed.apply_cmds();
        assert_eq!(texts(&ed)[3], ("".into(), BlockType::Bullet, 0));
        // Enter on the empty item ends the list.
        ed.cmds.push(Cmd::Split { id: id(&ed, 3), at: 0 });
        ed.apply_cmds();
        assert_eq!(texts(&ed)[3], ("".into(), BlockType::Paragraph, 0));
    }

    #[test]
    fn backspace_unstyles_then_merges() {
        let mut ed = editor_with(&[("first", BlockType::Paragraph), ("second", BlockType::Heading)]);
        let second = id(&ed, 1);
        ed.cmds.push(Cmd::MergeBackward { id: second.clone() });
        ed.apply_cmds();
        assert_eq!(texts(&ed)[1].1, BlockType::Paragraph);
        ed.cmds.push(Cmd::MergeBackward { id: second });
        ed.apply_cmds();
        assert_eq!(texts(&ed), vec![("firstsecond".into(), BlockType::Paragraph, 0)]);
        assert_eq!(ed.pending_focus, Some((TextTarget::block(&id(&ed, 0)), CursorReq::At(5))));
    }

    #[test]
    fn tab_nests_and_shift_tab_lifts() {
        let mut ed = editor_with(&[("a", BlockType::Bullet), ("b", BlockType::Bullet), ("c", BlockType::Bullet)]);
        ed.cmds.push(Cmd::Indent(vec![id(&ed, 1), id(&ed, 2)]));
        ed.apply_cmds();
        assert_eq!(texts(&ed).iter().map(|t| t.2).collect::<Vec<_>>(), vec![0, 1, 1]);
        ed.cmds.push(Cmd::Outdent(vec![id(&ed, 1), id(&ed, 2)]));
        ed.apply_cmds();
        assert_eq!(texts(&ed).iter().map(|t| (t.0.clone(), t.2)).collect::<Vec<_>>(), vec![("a".into(), 0), ("b".into(), 0), ("c".into(), 0)]);
    }

    #[test]
    fn tab_goes_in_as_often_as_pressed() {
        let depths = |ed: &PageEditor| texts(ed).iter().map(|t| t.2).collect::<Vec<_>>();
        let mut ed = editor_with(&[("a", BlockType::Paragraph), ("b", BlockType::Paragraph), ("c", BlockType::Paragraph)]);
        let (b, c) = (id(&ed, 1), id(&ed, 2));
        // Inside "a", then further in each time, with nothing above to go inside.
        for want in [1, 2, 3] {
            ed.cmds.push(Cmd::Indent(vec![b.clone()]));
            ed.apply_cmds();
            assert_eq!(depths(&ed), vec![0, want, 0]);
        }
        // "c" steps in one at a time up to "b", then goes inside it.
        for want in [1, 2, 3, 4] {
            ed.cmds.push(Cmd::Indent(vec![c.clone()]));
            ed.apply_cmds();
            assert_eq!(depths(&ed)[2], want);
        }
        assert_eq!(ed.parent_of(&c).as_deref(), Some(b.as_str()), "inside b at last");
        // Enter at the end of "b": the new block lines up with it.
        ed.cmds.push(Cmd::Split { id: b.clone(), at: 1 });
        ed.apply_cmds();
        let new = ed.pending_focus.clone().unwrap().0.block;
        assert_eq!(ed.row(&new).unwrap().depth, 4, "first in b, which has c inside");
        ed.cmds.push(Cmd::Delete(vec![new]));
        ed.apply_cmds();
        // ⇧Tab and ⌫ at the start step back out one at a time; c moves with b.
        ed.cmds.push(Cmd::Outdent(vec![b.clone()]));
        ed.apply_cmds();
        assert_eq!(depths(&ed), vec![0, 2, 3]);
        ed.cmds.push(Cmd::MergeBackward { id: b.clone() });
        ed.apply_cmds();
        assert_eq!(depths(&ed), vec![0, 1, 2]);
        assert_eq!(texts(&ed)[1].0, "b", "not merged yet");
        ed.cmds.push(Cmd::Outdent(vec![b.clone()]));
        ed.apply_cmds();
        assert_eq!(depths(&ed), vec![0, 0, 1]);
    }

    #[test]
    fn slash_convert_in_place_or_after() {
        let mut ed = editor_with(&[("/h1", BlockType::Paragraph), ("keep /todo", BlockType::Paragraph)]);
        ed.cmds.push(Cmd::Convert { id: id(&ed, 0), remove: 0..3, kind: BlockType::Heading, props: BlockProps::heading(1) });
        ed.cmds.push(Cmd::Convert { id: id(&ed, 1), remove: 5..10, kind: BlockType::Todo, props: BlockProps::default() });
        ed.apply_cmds();
        assert_eq!(
            texts(&ed),
            vec![("".into(), BlockType::Heading, 0), ("keep ".into(), BlockType::Paragraph, 0), ("".into(), BlockType::Todo, 0)]
        );
    }

    #[test]
    fn after_an_undo_the_caret_goes_where_the_text_changed() {
        // Deleted text back: after it. New text gone: where it was.
        assert_eq!(changed_end("hello", "hello world"), 11);
        assert_eq!(changed_end("hello day world", "hello world"), 6);
        assert_eq!(changed_end("안녕하세요나다 세계", "안녕하세요나 세계"), 6);
        assert_eq!(changed_end("aaa", "aaaa"), 4, "repeated letters: the end of the run");
        let mut ed = editor_with(&[("hello", BlockType::Paragraph)]);
        let target = TextTarget::block(&id(&ed, 0));
        ed.session.undo_boundary();
        ed.cmds.push(Cmd::Replace { target: target.clone(), range: 3..5, with: RichText::plain(""), caret: None });
        ed.apply_cmds();
        ed.caret = Some((target.clone(), 3, 3));
        ed.cmds.push(Cmd::Undo);
        ed.apply_cmds();
        assert_eq!(ed.pending_focus, Some((target, CursorReq::At(5))), "after the restored “lo”");
    }

    #[test]
    fn undo_reverts_a_split_and_redo_reapplies_it() {
        let mut ed = editor_with(&[("hello world", BlockType::Paragraph)]);
        ed.session.undo_boundary();
        ed.cmds.push(Cmd::Split { id: id(&ed, 0), at: 5 });
        ed.apply_cmds();
        assert_eq!(ed.rows.len(), 2);
        ed.cmds.push(Cmd::Undo);
        ed.apply_cmds();
        assert_eq!(texts(&ed), vec![("hello world".into(), BlockType::Paragraph, 0)]);
        ed.cmds.push(Cmd::Redo);
        ed.apply_cmds();
        assert_eq!(ed.rows.len(), 2);
    }

    #[test]
    fn undo_and_redo_report_the_sub_pages_they_bring_back_or_take_away() {
        let mut ed = editor_with(&[("intro", BlockType::Paragraph)]);
        let page = Id::new_v4();
        ed.cmds.push(Cmd::InsertAfter { after: Some(id(&ed, 0)), blocks: vec![NewBlock::new(BlockType::Subpage).with_props(BlockProps::subpage(&page.to_string()))], focus: false });
        ed.apply_cmds();
        ed.session.undo_boundary();
        ed.cmds.push(Cmd::Delete(vec![id(&ed, 1)]));
        ed.apply_cmds();
        ed.session.undo_boundary();
        assert!(ed.history_pages.is_empty(), "deleting reports through TrashPage");
        ed.cmds.push(Cmd::Undo);
        ed.apply_cmds();
        assert_eq!(std::mem::take(&mut ed.history_pages), vec![(page, true)]);
        ed.cmds.push(Cmd::Redo);
        ed.apply_cmds();
        assert_eq!(std::mem::take(&mut ed.history_pages), vec![(page, false)]);
    }

    #[test]
    fn caret_survives_remote_insert_before_it() {
        let mut a = editor_with(&[("world", BlockType::Paragraph)]);
        let block = id(&a, 0);
        let mut b = PageEditor::new(Id::nil(), Some(Access::Full));
        b.session.apply_remote(&a.session.take_outbox().unwrap()).unwrap();
        b.mark_dirty();
        b.rebuild();
        {
            let blocks = b.session.blocks.clone();
            let mut txn = b.session.txn();
            blocks.apply_text_ops(&mut txn, &TextTarget::block(&block), &[TextOp::Insert { byte: 0, text: "hello ".into(), marks: Marks::default() }]);
        }
        a.caret = Some((TextTarget::block(&block), 3, 5));
        a.on_remote_update(&b.session.take_outbox().unwrap());
        // "world" → "hello world": both ends move, including the one at the very end.
        assert_eq!(a.caret_fix, Some((TextTarget::block(&block), 9, 11)));
    }

    #[test]
    fn backspace_selects_the_block_above_and_leaves_the_text_then_drops_an_empty_first_block() {
        let mut ed = editor_with(&[("", BlockType::Paragraph), ("", BlockType::Divider), ("text", BlockType::Paragraph)]);
        ed.cmds.push(Cmd::MergeBackward { id: id(&ed, 2) });
        ed.apply_cmds();
        assert_eq!(ed.selected, vec![id(&ed, 1)]);
        assert!(ed.ui_blur, "the text gives up the keyboard, or the selection clears");
        // An empty first block goes; the caret moves on.
        let second = id(&ed, 1);
        let _ = second;
        ed.cmds.push(Cmd::MergeBackward { id: id(&ed, 0) });
        ed.apply_cmds();
        assert_eq!(texts(&ed), vec![("".into(), BlockType::Divider, 0), ("text".into(), BlockType::Paragraph, 0)]);
        assert!(ed.ui_to_title, "the caret goes up to the title");
        // The only block stays; text in the first block stays too.
        for text in ["", "kept"] {
            let mut ed = editor_with(&[(text, BlockType::Paragraph)]);
            ed.cmds.push(Cmd::MergeBackward { id: id(&ed, 0) });
            ed.apply_cmds();
            assert_eq!(texts(&ed), vec![(text.into(), BlockType::Paragraph, 0)]);
            assert!(ed.ui_to_title);
        }
    }

    #[test]
    fn duplicated_and_pasted_sub_page_blocks_show_copies_of_their_pages() {
        let mut ed = editor_with(&[("intro", BlockType::Paragraph)]);
        let page = Id::new_v4();
        let subpage = NewBlock::new(BlockType::Subpage).with_props(BlockProps::subpage(&page.to_string()));
        ed.cmds.push(Cmd::InsertAfter { after: Some(id(&ed, 0)), blocks: vec![subpage.clone()], focus: false });
        ed.apply_cmds();
        assert!(ed.take_copied_pages().is_empty(), "a new block is no copy");
        ed.cmds.push(Cmd::Duplicate(vec![id(&ed, 1)]));
        ed.apply_cmds();
        let copies = ed.take_copied_pages();
        assert_eq!(copies.len(), 1);
        assert_eq!(copies[0].0, page);
        let shown: Vec<String> = ed.rows.iter().map(|r| r.block.props.page.clone()).collect();
        assert_eq!(shown, vec![String::new(), page.to_string(), copies[0].1.to_string()]);
        ed.cmds.push(Cmd::PasteAt { target: TextTarget::block(&id(&ed, 0)), at: 5, blocks: vec![subpage] });
        ed.apply_cmds();
        let copies = ed.take_copied_pages();
        assert_eq!(copies.len(), 1);
        assert!(ed.rows.iter().any(|r| r.block.props.page == copies[0].1.to_string()));
    }
}
