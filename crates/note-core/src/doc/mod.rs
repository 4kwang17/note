//! Page bodies as Yjs documents.
//!
//! A page body is one `Y.Doc` holding a single root map, `blocks`, from block id to a
//! block record (a nested `Y.Map`):
//!
//! | key | value |
//! |---|---|
//! | `type` | block type name (see [`BlockType`]) |
//! | `parent` | id of the parent block, `""` at the top level |
//! | `pos` | fractional sort key among siblings ([`crate::position`]) |
//! | `text` | `Y.Text` with [`crate::rich::Marks`] as formatting attributes |
//! | `rows` | tables: `Y.Array` of rows, each a `Y.Array` of `Y.Text` cells |
//! | props | `level`, `checked`, `language`, `emoji`, `color`, `asset`, `url`, `name`, `caption`, `width`, `page`, `header` |
//!
//! Keeping blocks flat (parent + position instead of nested arrays) means moving a block
//! never re-creates it, so a move and a concurrent edit of the same block both survive.
//! Blocks whose parent is gone (a concurrent delete) show at the top level; cycles from
//! concurrent moves are broken the same way.

pub mod extract;
pub mod html;
pub mod markdown;
pub mod parse;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use yrs::types::text::TextPrelim;
use yrs::{Any, Array, ArrayPrelim, ArrayRef, Doc, Map, MapPrelim, MapRef, Out, ReadTxn, Text, TextRef, TransactionMut};

use crate::position::key_between_lenient;
use crate::rich::{MarkPatch, Marks, RichText};

/// Name of the root map.
pub const BLOCKS: &str = "blocks";
/// Parent id of top-level blocks.
pub const ROOT: &str = "";

mod key {
    pub const TYPE: &str = "type";
    pub const PARENT: &str = "parent";
    pub const POS: &str = "pos";
    pub const TEXT: &str = "text";
    pub const ROWS: &str = "rows";
    pub const LEVEL: &str = "level";
    pub const CHECKED: &str = "checked";
    pub const LANGUAGE: &str = "language";
    pub const EMOJI: &str = "emoji";
    pub const COLOR: &str = "color";
    pub const ASSET: &str = "asset";
    pub const URL: &str = "url";
    pub const NAME: &str = "name";
    pub const CAPTION: &str = "caption";
    pub const WIDTH: &str = "width";
    pub const PAGE: &str = "page";
    pub const HEADER: &str = "header";
    pub const INDENT: &str = "indent";
    pub const WIDTHS: &str = "widths";
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BlockType {
    Paragraph,
    Heading,
    Bullet,
    Numbered,
    Todo,
    Toggle,
    Quote,
    Code,
    Divider,
    Callout,
    Image,
    File,
    Table,
    Equation,
    Subpage,
    /// A quiz question ([`crate::quiz`]), its text in the quiz format.
    Quiz,
}

impl BlockType {
    pub const ALL: [BlockType; 16] = [
        BlockType::Paragraph,
        BlockType::Heading,
        BlockType::Bullet,
        BlockType::Numbered,
        BlockType::Todo,
        BlockType::Toggle,
        BlockType::Quote,
        BlockType::Code,
        BlockType::Divider,
        BlockType::Callout,
        BlockType::Image,
        BlockType::File,
        BlockType::Table,
        BlockType::Equation,
        BlockType::Subpage,
        BlockType::Quiz,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            BlockType::Paragraph => "paragraph",
            BlockType::Heading => "heading",
            BlockType::Bullet => "bullet",
            BlockType::Numbered => "numbered",
            BlockType::Todo => "todo",
            BlockType::Toggle => "toggle",
            BlockType::Quote => "quote",
            BlockType::Code => "code",
            BlockType::Divider => "divider",
            BlockType::Callout => "callout",
            BlockType::Image => "image",
            BlockType::File => "file",
            BlockType::Table => "table",
            BlockType::Equation => "equation",
            BlockType::Subpage => "subpage",
            BlockType::Quiz => "quiz",
        }
    }

    pub fn parse(s: &str) -> Option<BlockType> {
        BlockType::ALL.into_iter().find(|t| t.as_str() == s)
    }

    /// Blocks edited as a line of text.
    pub fn has_text(self) -> bool {
        matches!(
            self,
            BlockType::Paragraph
                | BlockType::Heading
                | BlockType::Bullet
                | BlockType::Numbered
                | BlockType::Todo
                | BlockType::Toggle
                | BlockType::Quote
                | BlockType::Code
                | BlockType::Callout
                | BlockType::Equation
                | BlockType::Quiz
        )
    }

    /// Text without formatting, links or page links.
    pub fn is_plain_text(self) -> bool {
        matches!(self, BlockType::Code | BlockType::Equation | BlockType::Quiz)
    }

    /// List-like blocks: Enter continues them, and on an empty item it ends the list.
    pub fn is_list(self) -> bool {
        matches!(self, BlockType::Bullet | BlockType::Numbered | BlockType::Todo | BlockType::Toggle)
    }
}

/// Callout colours, the colours of their boxes.
pub const CALLOUT_COLORS: [&str; 9] = ["indigo", "rose", "teal", "amber", "red", "slate", "green", "violet", "blue"];
/// The colour of a callout that names none.
pub const CALLOUT_DEFAULT: &str = "blue";

/// Block properties; unused ones keep their defaults.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BlockProps {
    /// Heading level, 1–3.
    pub level: u8,
    /// To-do state.
    pub checked: bool,
    /// Code block language.
    pub language: String,
    /// Callout emoji.
    pub emoji: String,
    /// Callout colour by name (`blue`, `indigo`, `red`, `teal`…, see [`CALLOUT_COLORS`]); `""` for
    /// [`CALLOUT_DEFAULT`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub color: String,
    /// Uploaded file (image and file blocks).
    pub asset: String,
    /// External URL (image and file blocks without an upload).
    pub url: String,
    /// File name shown on file blocks.
    pub name: String,
    pub caption: String,
    /// Image width as a fraction of the text column; 0 = natural size.
    pub width: f32,
    /// Target page of a sub-page block.
    pub page: String,
    /// Table: the first row is a header row.
    pub header: bool,
    /// Table: each column's width in points, 0 for one fitted to the page (none: all fitted).
    /// Kept in the vault's sidecars, not in Markdown.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub widths: Vec<f32>,
    /// Steps further in than its place in the tree: Tab where there is no block above to go
    /// inside. Kept in the vault's sidecars, not in Markdown.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub indent: u8,
}

/// The most steps a block goes in with [`BlockProps::indent`].
pub const MAX_INDENT: u8 = 8;

/// The narrowest and widest a table column is set to ([`BlockProps::widths`]).
pub const COLUMN_WIDTH: std::ops::RangeInclusive<f32> = 40.0..=1200.0;

/// A set column width kept in [`COLUMN_WIDTH`]; 0 (or less, or not a number) stays fitted.
fn column_width(w: f64) -> f32 {
    if w.is_nan() || w <= 0.0 { 0.0 } else { (w as f32).clamp(*COLUMN_WIDTH.start(), *COLUMN_WIDTH.end()) }
}

fn is_zero(n: &u8) -> bool {
    *n == 0
}

impl BlockProps {
    pub fn heading(level: u8) -> Self {
        BlockProps { level: level.clamp(1, 3), ..Default::default() }
    }

    pub fn callout() -> Self {
        BlockProps { emoji: "💡".into(), ..Default::default() }
    }

    pub fn subpage(page_id: &str) -> Self {
        BlockProps { page: page_id.into(), ..Default::default() }
    }
}

/// A block as read from the document.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub id: String,
    pub kind: BlockType,
    pub props: BlockProps,
    pub text: RichText,
    /// Table cells, row by row (rectangular: short rows are padded).
    pub rows: Vec<Vec<RichText>>,
    pub children: Vec<Block>,
}

impl Block {
    pub fn new(kind: BlockType) -> Self {
        Block {
            id: String::new(),
            kind,
            props: BlockProps::default(),
            text: RichText::new(),
            rows: Vec::new(),
            children: Vec::new(),
        }
    }

    /// Number of table columns.
    pub fn columns(&self) -> usize {
        self.rows.iter().map(Vec::len).max().unwrap_or(0)
    }
}

/// The whole body, as a tree.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DocView {
    pub blocks: Vec<Block>,
}

impl DocView {
    /// Every block in document order with its depth (0 at the top level).
    pub fn walk(&self) -> Vec<(&Block, usize)> {
        fn visit<'a>(list: &'a [Block], depth: usize, out: &mut Vec<(&'a Block, usize)>) {
            for b in list {
                out.push((b, depth));
                visit(&b.children, depth + 1, out);
            }
        }
        let mut out = Vec::new();
        visit(&self.blocks, 0, &mut out);
        out
    }

    pub fn find(&self, id: &str) -> Option<&Block> {
        fn find<'a>(list: &'a [Block], id: &str) -> Option<&'a Block> {
            for b in list {
                if b.id == id {
                    return Some(b);
                }
                if let Some(found) = find(&b.children, id) {
                    return Some(found);
                }
            }
            None
        }
        find(&self.blocks, id)
    }

    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }
}

/// A block to insert (with its children).
#[derive(Clone, Debug, PartialEq)]
pub struct NewBlock {
    /// Id to use; a fresh one when `None`.
    pub id: Option<String>,
    pub kind: BlockType,
    pub props: BlockProps,
    pub text: RichText,
    pub rows: Vec<Vec<RichText>>,
    pub children: Vec<NewBlock>,
}

impl NewBlock {
    pub fn new(kind: BlockType) -> Self {
        NewBlock { id: None, kind, props: BlockProps::default(), text: RichText::new(), rows: Vec::new(), children: Vec::new() }
    }

    pub fn paragraph(text: RichText) -> Self {
        NewBlock { text, ..NewBlock::new(BlockType::Paragraph) }
    }

    pub fn with_text(mut self, text: RichText) -> Self {
        self.text = text;
        self
    }

    pub fn with_props(mut self, props: BlockProps) -> Self {
        self.props = props;
        self
    }

    pub fn with_children(mut self, children: Vec<NewBlock>) -> Self {
        self.children = children;
        self
    }

    /// An empty table of the given size.
    pub fn table(rows: usize, cols: usize) -> Self {
        NewBlock {
            rows: vec![vec![RichText::new(); cols.max(1)]; rows.max(1)],
            props: BlockProps { header: true, ..Default::default() },
            ..NewBlock::new(BlockType::Table)
        }
    }

    /// A copy of a read block (fresh ids), e.g. to duplicate or paste it.
    pub fn from_block(b: &Block) -> Self {
        NewBlock {
            id: None,
            kind: b.kind,
            props: b.props.clone(),
            text: b.text.clone(),
            rows: b.rows.clone(),
            children: b.children.iter().map(NewBlock::from_block).collect(),
        }
    }
}

/// Where to put a block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Placement {
    /// First child of the parent (`ROOT` for the top level).
    Start(String),
    /// Last child of the parent.
    End(String),
    Before(String),
    After(String),
}

/// A `Y.Text` in a block: its own text, or a table cell.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TextTarget {
    pub block: String,
    pub cell: Option<(usize, usize)>,
}

impl TextTarget {
    pub fn block(id: &str) -> Self {
        TextTarget { block: id.to_owned(), cell: None }
    }

    pub fn cell(id: &str, row: usize, col: usize) -> Self {
        TextTarget { block: id.to_owned(), cell: Some((row, col)) }
    }
}

/// One edit of a `Y.Text`, in byte offsets.
#[derive(Clone, Debug, PartialEq)]
pub enum TextOp {
    Insert { byte: u32, text: String, marks: Marks },
    Delete { byte: u32, len: u32 },
    Format { byte: u32, len: u32, patch: MarkPatch },
}

/// A short random id (62^12 possibilities) for blocks.
pub fn new_block_id() -> String {
    const ALPHABET: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut n = uuid::Uuid::new_v4().as_u128();
    let mut s = String::with_capacity(12);
    for _ in 0..12 {
        s.push(ALPHABET[(n % 62) as usize] as char);
        n /= 62;
    }
    s
}

fn out_str(v: Option<Out>) -> Option<String> {
    match v {
        Some(Out::Any(Any::String(s))) => Some(s.to_string()),
        _ => None,
    }
}

fn out_bool(v: Option<Out>) -> bool {
    matches!(v, Some(Out::Any(Any::Bool(true))))
}

fn out_f64(v: Option<Out>) -> Option<f64> {
    match v {
        Some(Out::Any(Any::Number(yrs::any::Number::Float(n)))) => Some(n),
        Some(Out::Any(Any::Number(yrs::any::Number::Int(n)))) => Some(n as f64),
        _ => None,
    }
}

fn any_str(s: &str) -> Any {
    Any::String(Arc::from(s))
}

/// Typed access to the `blocks` map of a page body.
#[derive(Clone)]
pub struct BlockDoc {
    map: MapRef,
}

impl BlockDoc {
    pub fn new(doc: &Doc) -> Self {
        BlockDoc { map: doc.get_or_insert_map(BLOCKS) }
    }

    pub fn map(&self) -> &MapRef {
        &self.map
    }

    fn record<T: ReadTxn>(&self, txn: &T, id: &str) -> Option<MapRef> {
        match self.map.get(txn, id) {
            Some(Out::YMap(m)) => Some(m),
            _ => None,
        }
    }

    pub fn contains<T: ReadTxn>(&self, txn: &T, id: &str) -> bool {
        self.record(txn, id).is_some()
    }

    pub fn kind_of<T: ReadTxn>(&self, txn: &T, id: &str) -> Option<BlockType> {
        let rec = self.record(txn, id)?;
        Some(out_str(rec.get(txn, key::TYPE)).and_then(|t| BlockType::parse(&t)).unwrap_or(BlockType::Paragraph))
    }

    /// [`BlockProps::indent`] of a block (0 for an unknown one).
    pub fn indent_of<T: ReadTxn>(&self, txn: &T, id: &str) -> u8 {
        self.record(txn, id).and_then(|rec| out_f64(rec.get(txn, key::INDENT))).map_or(0, |n| n.clamp(0.0, MAX_INDENT as f64) as u8)
    }

    /// The parent id (`ROOT` at the top level); `None` for an unknown block.
    pub fn parent_of<T: ReadTxn>(&self, txn: &T, id: &str) -> Option<String> {
        let rec = self.record(txn, id)?;
        let parent = out_str(rec.get(txn, key::PARENT)).unwrap_or_default();
        // A parent that no longer exists means the top level (see the module docs).
        if parent != ROOT && self.record(txn, &parent).is_none() {
            return Some(ROOT.to_owned());
        }
        Some(parent)
    }

    /// `(id, pos)` of a parent's children in order. Blocks whose parent is gone count as
    /// top-level.
    pub fn children_of<T: ReadTxn>(&self, txn: &T, parent: &str) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        for (id, value) in self.map.iter(txn) {
            let Out::YMap(rec) = value else { continue };
            let p = out_str(rec.get(txn, key::PARENT)).unwrap_or_default();
            let effective = if p != ROOT && self.record(txn, &p).is_none() { ROOT.to_owned() } else { p };
            if effective == parent {
                out.push((id.to_owned(), out_str(rec.get(txn, key::POS)).unwrap_or_default()));
            }
        }
        out.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
        out
    }

    /// Ids of `id` and everything under it.
    pub fn subtree<T: ReadTxn>(&self, txn: &T, id: &str) -> Vec<String> {
        let mut kids: HashMap<String, Vec<String>> = HashMap::new();
        for (bid, value) in self.map.iter(txn) {
            if let Out::YMap(rec) = value {
                let p = out_str(rec.get(txn, key::PARENT)).unwrap_or_default();
                kids.entry(p).or_default().push(bid.to_owned());
            }
        }
        let mut out = vec![id.to_owned()];
        let mut seen: HashSet<String> = HashSet::from([id.to_owned()]);
        let mut i = 0;
        while i < out.len() {
            if let Some(list) = kids.get(&out[i]) {
                for k in list {
                    if seen.insert(k.clone()) {
                        out.push(k.clone());
                    }
                }
            }
            i += 1;
        }
        out
    }

    /// Reads the whole body as a tree.
    pub fn read<T: ReadTxn>(&self, txn: &T) -> DocView {
        struct Rec {
            parent: String,
            pos: String,
            block: Block,
        }
        let mut recs: HashMap<String, Rec> = HashMap::new();
        for (id, value) in self.map.iter(txn) {
            let Out::YMap(rec) = value else { continue };
            let kind = out_str(rec.get(txn, key::TYPE)).and_then(|t| BlockType::parse(&t)).unwrap_or(BlockType::Paragraph);
            let text = match rec.get(txn, key::TEXT) {
                Some(Out::YText(t)) => RichText::from_ytext(&t, txn),
                _ => RichText::new(),
            };
            let mut rows: Vec<Vec<RichText>> = Vec::new();
            if let Some(Out::YArray(arr)) = rec.get(txn, key::ROWS) {
                for row in arr.iter(txn) {
                    let mut cells = Vec::new();
                    if let Out::YArray(row) = row {
                        for cell in row.iter(txn) {
                            cells.push(match cell {
                                Out::YText(t) => RichText::from_ytext(&t, txn),
                                _ => RichText::new(),
                            });
                        }
                    }
                    rows.push(cells);
                }
                let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
                for row in &mut rows {
                    row.resize(cols, RichText::new());
                }
            }
            let props = BlockProps {
                level: out_f64(rec.get(txn, key::LEVEL)).map_or(1, |n| n.clamp(1.0, 3.0) as u8),
                checked: out_bool(rec.get(txn, key::CHECKED)),
                language: out_str(rec.get(txn, key::LANGUAGE)).unwrap_or_default(),
                emoji: out_str(rec.get(txn, key::EMOJI)).unwrap_or_default(),
                color: out_str(rec.get(txn, key::COLOR)).unwrap_or_default(),
                asset: out_str(rec.get(txn, key::ASSET)).unwrap_or_default(),
                url: out_str(rec.get(txn, key::URL)).unwrap_or_default(),
                name: out_str(rec.get(txn, key::NAME)).unwrap_or_default(),
                caption: out_str(rec.get(txn, key::CAPTION)).unwrap_or_default(),
                width: out_f64(rec.get(txn, key::WIDTH)).map_or(0.0, |w| w.clamp(0.0, 1.0) as f32),
                page: out_str(rec.get(txn, key::PAGE)).unwrap_or_default(),
                header: out_bool(rec.get(txn, key::HEADER)),
                widths: read_widths(txn, &rec),
                indent: out_f64(rec.get(txn, key::INDENT)).map_or(0, |n| n.clamp(0.0, MAX_INDENT as f64) as u8),
            };
            recs.insert(
                id.to_owned(),
                Rec {
                    parent: out_str(rec.get(txn, key::PARENT)).unwrap_or_default(),
                    pos: out_str(rec.get(txn, key::POS)).unwrap_or_default(),
                    block: Block { id: id.to_owned(), kind, props, text, rows, children: Vec::new() },
                },
            );
        }

        let mut kids: HashMap<String, Vec<(String, String)>> = HashMap::new();
        for (id, rec) in &recs {
            let parent = if rec.parent != ROOT && !recs.contains_key(&rec.parent) { ROOT } else { rec.parent.as_str() };
            kids.entry(parent.to_owned()).or_default().push((rec.pos.clone(), id.clone()));
        }
        for list in kids.values_mut() {
            list.sort();
        }

        fn build(id: &str, recs: &mut HashMap<String, Rec>, kids: &HashMap<String, Vec<(String, String)>>, seen: &mut HashSet<String>) -> Option<Block> {
            let mut block = recs.remove(id)?.block;
            if let Some(list) = kids.get(id) {
                for (_, child) in list {
                    if seen.insert(child.clone())
                        && let Some(b) = build(child, recs, kids, seen)
                    {
                        block.children.push(b);
                    }
                }
            }
            Some(block)
        }

        let mut seen: HashSet<String> = HashSet::new();
        let mut blocks = Vec::new();
        for (_, id) in kids.get(ROOT).cloned().unwrap_or_default() {
            if seen.insert(id.clone())
                && let Some(b) = build(&id, &mut recs, &kids, &mut seen)
            {
                blocks.push(b);
            }
        }
        // Whatever is left sits in a cycle: lift it to the top level, in position order.
        let mut rest: Vec<(String, String)> = recs.iter().map(|(id, r)| (r.pos.clone(), id.clone())).collect();
        rest.sort();
        for (_, id) in rest {
            if seen.insert(id.clone())
                && let Some(b) = build(&id, &mut recs, &kids, &mut seen)
            {
                blocks.push(b);
            }
        }
        DocView { blocks }
    }

    /// Parent and sort key for a new or moved block. `moving` is excluded from the siblings.
    fn place<T: ReadTxn>(&self, txn: &T, at: &Placement, moving: Option<&str>) -> (String, String) {
        let siblings_of = |parent: &str| -> Vec<(String, String)> {
            self.children_of(txn, parent).into_iter().filter(|(id, _)| Some(id.as_str()) != moving).collect()
        };
        match at {
            Placement::Start(parent) => {
                let sibs = siblings_of(parent);
                let first = sibs.first().map(|s| s.1.as_str());
                (parent.clone(), key_between_lenient(None, first))
            }
            Placement::End(parent) => {
                let sibs = siblings_of(parent);
                let last = sibs.last().map(|s| s.1.as_str());
                (parent.clone(), key_between_lenient(last, None))
            }
            Placement::Before(sib) | Placement::After(sib) => {
                let parent = self.parent_of(txn, sib).unwrap_or_else(|| ROOT.to_owned());
                let sibs = siblings_of(&parent);
                let Some(i) = sibs.iter().position(|s| &s.0 == sib) else {
                    let last = sibs.last().map(|s| s.1.as_str());
                    return (parent, key_between_lenient(last, None));
                };
                let pos = sibs[i].1.clone();
                let key = if matches!(at, Placement::Before(_)) {
                    // The nearest earlier sibling with a strictly smaller key.
                    let prev = sibs[..i].iter().rev().map(|s| s.1.as_str()).find(|k| *k < pos.as_str());
                    key_between_lenient(prev, Some(&pos))
                } else {
                    let next = sibs[i + 1..].iter().map(|s| s.1.as_str()).find(|k| *k > pos.as_str());
                    key_between_lenient(Some(&pos), next)
                };
                (parent, key)
            }
        }
    }

    fn write_text(txn: &mut TransactionMut, text: &TextRef, rich: &RichText) {
        let mut byte = 0u32;
        for seg in rich.segments() {
            text.insert_with_attributes(txn, byte, seg.text, seg.marks.to_attrs());
            byte += seg.text.len() as u32;
        }
    }

    fn write_props(txn: &mut TransactionMut, rec: &MapRef, kind: BlockType, p: &BlockProps) {
        if p.indent > 0 {
            rec.insert(txn, key::INDENT, Any::from(p.indent.min(MAX_INDENT) as f64));
        }
        match kind {
            BlockType::Heading => {
                rec.insert(txn, key::LEVEL, Any::from(p.level.clamp(1, 3) as f64));
            }
            BlockType::Todo => {
                rec.insert(txn, key::CHECKED, Any::Bool(p.checked));
            }
            BlockType::Code => {
                rec.insert(txn, key::LANGUAGE, any_str(&p.language));
            }
            BlockType::Callout => {
                rec.insert(txn, key::EMOJI, any_str(if p.emoji.is_empty() { "💡" } else { &p.emoji }));
                if !p.color.is_empty() {
                    rec.insert(txn, key::COLOR, any_str(&p.color));
                }
            }
            BlockType::Image | BlockType::File => {
                rec.insert(txn, key::ASSET, any_str(&p.asset));
                rec.insert(txn, key::URL, any_str(&p.url));
                rec.insert(txn, key::NAME, any_str(&p.name));
                rec.insert(txn, key::CAPTION, any_str(&p.caption));
                if p.width > 0.0 {
                    rec.insert(txn, key::WIDTH, Any::from(p.width as f64));
                }
            }
            BlockType::Subpage => {
                rec.insert(txn, key::PAGE, any_str(&p.page));
            }
            BlockType::Table => {
                rec.insert(txn, key::HEADER, Any::Bool(p.header));
                if p.widths.iter().any(|w| *w > 0.0) {
                    write_widths(txn, rec, &p.widths);
                }
            }
            _ => {}
        }
    }

    fn write_rows(txn: &mut TransactionMut, rec: &MapRef, rows: &[Vec<RichText>]) {
        let arr: ArrayRef = rec.insert(txn, key::ROWS, ArrayPrelim::default());
        for (r, row) in rows.iter().enumerate() {
            let cells: ArrayRef = arr.insert(txn, r as u32, ArrayPrelim::default());
            for (c, cell) in row.iter().enumerate() {
                let t: TextRef = cells.insert(txn, c as u32, TextPrelim::new(""));
                Self::write_text(txn, &t, cell);
            }
        }
    }

    fn write_block(&self, txn: &mut TransactionMut, b: &NewBlock, parent: &str, pos: &str) -> String {
        let id = b.id.clone().unwrap_or_else(new_block_id);
        let rec: MapRef = self.map.insert(txn, id.as_str(), MapPrelim::default());
        rec.insert(txn, key::TYPE, any_str(b.kind.as_str()));
        rec.insert(txn, key::PARENT, any_str(parent));
        rec.insert(txn, key::POS, any_str(pos));
        Self::write_props(txn, &rec, b.kind, &b.props);
        if b.kind.has_text() || !b.text.is_empty() {
            let t: TextRef = rec.insert(txn, key::TEXT, TextPrelim::new(""));
            let mut text = b.text.clone();
            if b.kind.is_plain_text() {
                text.strip_marks();
            }
            Self::write_text(txn, &t, &text);
        }
        if b.kind == BlockType::Table {
            let rows = if b.rows.is_empty() { vec![vec![RichText::new(); 2]; 2] } else { b.rows.clone() };
            Self::write_rows(txn, &rec, &rows);
        }
        let keys = crate::position::keys_between(None, None, b.children.len());
        for (child, key) in b.children.iter().zip(keys) {
            self.write_block(txn, child, &id, &key);
        }
        id
    }

    /// Inserts a block (and its children); returns its id.
    pub fn insert(&self, txn: &mut TransactionMut, block: &NewBlock, at: &Placement) -> String {
        let (parent, pos) = self.place(txn, at, None);
        self.write_block(txn, block, &parent, &pos)
    }

    /// Inserts consecutive siblings; returns their ids in order. Their places are worked out
    /// once (placing each after the last read every block each time: a page's blocks cost the
    /// square of their number).
    pub fn insert_many(&self, txn: &mut TransactionMut, blocks: &[NewBlock], at: &Placement) -> Vec<String> {
        let Some((first, rest)) = blocks.split_first() else { return Vec::new() };
        let (parent, pos) = self.place(txn, at, None);
        let next = self.children_of(txn, &parent).into_iter().map(|(_, p)| p).find(|p| *p > pos);
        let keys = crate::position::keys_between(Some(&pos), next.as_deref(), rest.len());
        let mut ids = vec![self.write_block(txn, first, &parent, &pos)];
        for (b, key) in rest.iter().zip(keys) {
            ids.push(self.write_block(txn, b, &parent, &key));
        }
        ids
    }

    /// Removes a block and everything under it.
    pub fn remove(&self, txn: &mut TransactionMut, id: &str) {
        for bid in self.subtree(txn, id) {
            self.map.remove(txn, &bid);
        }
    }

    /// Moves a block (with its children). Refuses to move a block into itself or its
    /// own subtree.
    pub fn move_block(&self, txn: &mut TransactionMut, id: &str, at: &Placement) -> bool {
        let Some(rec) = self.record(txn, id) else { return false };
        let target_parent = match at {
            Placement::Start(p) | Placement::End(p) => p.clone(),
            Placement::Before(s) | Placement::After(s) => {
                if s == id {
                    return false;
                }
                self.parent_of(txn, s).unwrap_or_else(|| ROOT.to_owned())
            }
        };
        if target_parent != ROOT && self.subtree(txn, id).contains(&target_parent) {
            return false;
        }
        let (parent, pos) = self.place(txn, at, Some(id));
        rec.insert(txn, key::PARENT, any_str(&parent));
        rec.insert(txn, key::POS, any_str(&pos));
        true
    }

    /// Changes a block's type, keeping its text (formatting is dropped for code and
    /// equations) and setting the new type's props.
    pub fn set_type(&self, txn: &mut TransactionMut, id: &str, kind: BlockType, props: &BlockProps) {
        let Some(rec) = self.record(txn, id) else { return };
        rec.insert(txn, key::TYPE, any_str(kind.as_str()));
        Self::write_props(txn, &rec, kind, props);
        if kind.has_text() {
            let text = self.ensure_text(txn, id);
            if kind.is_plain_text() {
                let len = text.len(txn);
                if len > 0 {
                    let mut clear = yrs::types::Attrs::new();
                    for k in crate::rich::keys::ALL {
                        clear.insert(k.into(), Any::Null);
                    }
                    text.format(txn, 0, len, clear);
                }
            }
        }
        if kind == BlockType::Table && !matches!(rec.get(txn, key::ROWS), Some(Out::YArray(_))) {
            Self::write_rows(txn, &rec, &vec![vec![RichText::new(); 2]; 2]);
        }
    }

    pub fn set_checked(&self, txn: &mut TransactionMut, id: &str, checked: bool) {
        if let Some(rec) = self.record(txn, id) {
            rec.insert(txn, key::CHECKED, Any::Bool(checked));
        }
    }

    /// Sets a string prop (`language`, `emoji`, `color`, `asset`, `url`, `name`, `caption`, `page`).
    pub fn set_str_prop(&self, txn: &mut TransactionMut, id: &str, prop: &str, value: &str) {
        if let Some(rec) = self.record(txn, id) {
            rec.insert(txn, prop, any_str(value));
        }
    }

    /// An image's width as a fraction of the text column; 0 (or less) goes back to its own size.
    pub fn set_width(&self, txn: &mut TransactionMut, id: &str, width: f32) {
        if let Some(rec) = self.record(txn, id) {
            if width > 0.0 {
                rec.insert(txn, key::WIDTH, Any::from(width.clamp(0.05, 1.0) as f64));
            } else {
                rec.remove(txn, key::WIDTH);
            }
        }
    }

    pub fn set_indent(&self, txn: &mut TransactionMut, id: &str, indent: u8) {
        if let Some(rec) = self.record(txn, id) {
            rec.insert(txn, key::INDENT, Any::from(indent.min(MAX_INDENT) as f64));
        }
    }

    pub fn set_header(&self, txn: &mut TransactionMut, id: &str, header: bool) {
        if let Some(rec) = self.record(txn, id) {
            rec.insert(txn, key::HEADER, Any::Bool(header));
        }
    }

    /// The block's `Y.Text`, created if missing.
    pub fn ensure_text(&self, txn: &mut TransactionMut, id: &str) -> TextRef {
        let rec = self.record(txn, id).expect("block exists");
        match rec.get(txn, key::TEXT) {
            Some(Out::YText(t)) => t,
            _ => rec.insert(txn, key::TEXT, TextPrelim::new("")),
        }
    }

    pub fn text_ref<T: ReadTxn>(&self, txn: &T, target: &TextTarget) -> Option<TextRef> {
        let rec = self.record(txn, &target.block)?;
        match target.cell {
            None => match rec.get(txn, key::TEXT) {
                Some(Out::YText(t)) => Some(t),
                _ => None,
            },
            Some((r, c)) => {
                let Some(Out::YArray(rows)) = rec.get(txn, key::ROWS) else { return None };
                let Some(Out::YArray(row)) = rows.get(txn, r as u32) else { return None };
                match row.get(txn, c as u32) {
                    Some(Out::YText(t)) => Some(t),
                    _ => None,
                }
            }
        }
    }

    fn text_for_write(&self, txn: &mut TransactionMut, target: &TextTarget) -> Option<TextRef> {
        match target.cell {
            None if self.contains(txn, &target.block) => Some(self.ensure_text(txn, &target.block)),
            None => None,
            Some(_) => self.text_ref(txn, target),
        }
    }

    /// Applies text edits made in the editor. Offsets are clamped to the text, so edits
    /// racing a concurrent change never panic.
    pub fn apply_text_ops(&self, txn: &mut TransactionMut, target: &TextTarget, ops: &[TextOp]) {
        let Some(text) = self.text_for_write(txn, target) else { return };
        for op in ops {
            let len = text.len(txn);
            match op {
                TextOp::Insert { byte, text: s, marks } => {
                    text.insert_with_attributes(txn, (*byte).min(len), s, marks.to_attrs());
                }
                TextOp::Delete { byte, len: n } => {
                    let start = (*byte).min(len);
                    let n = (*n).min(len - start);
                    if n > 0 {
                        text.remove_range(txn, start, n);
                    }
                }
                TextOp::Format { byte, len: n, patch } => {
                    let start = (*byte).min(len);
                    let n = (*n).min(len - start);
                    if n > 0 {
                        text.format(txn, start, n, patch.to_attrs());
                    }
                }
            }
        }
    }

    /// Replaces a text's whole content.
    pub fn set_text(&self, txn: &mut TransactionMut, target: &TextTarget, rich: &RichText) {
        let Some(text) = self.text_for_write(txn, target) else { return };
        let len = text.len(txn);
        if len > 0 {
            text.remove_range(txn, 0, len);
        }
        Self::write_text(txn, &text, rich);
    }

    fn rows_ref<T: ReadTxn>(&self, txn: &T, id: &str) -> Option<ArrayRef> {
        match self.record(txn, id)?.get(txn, key::ROWS) {
            Some(Out::YArray(a)) => Some(a),
            _ => None,
        }
    }

    pub fn table_insert_row(&self, txn: &mut TransactionMut, id: &str, at: usize) {
        let Some(rows) = self.rows_ref(txn, id) else { return };
        let cols = rows
            .iter(txn)
            .map(|r| if let Out::YArray(r) = r { r.len(txn) } else { 0 })
            .max()
            .unwrap_or(1)
            .max(1);
        let at = (at as u32).min(rows.len(txn));
        let row: ArrayRef = rows.insert(txn, at, ArrayPrelim::default());
        for c in 0..cols {
            let _: TextRef = row.insert(txn, c, TextPrelim::new(""));
        }
    }

    pub fn table_remove_row(&self, txn: &mut TransactionMut, id: &str, at: usize) {
        let Some(rows) = self.rows_ref(txn, id) else { return };
        if rows.len(txn) > 1 && (at as u32) < rows.len(txn) {
            rows.remove(txn, at as u32);
        }
    }

    pub fn table_insert_col(&self, txn: &mut TransactionMut, id: &str, at: usize) {
        let Some(rows) = self.rows_ref(txn, id) else { return };
        let list: Vec<ArrayRef> = rows.iter(txn).filter_map(|r| if let Out::YArray(r) = r { Some(r) } else { None }).collect();
        for row in list {
            let at = (at as u32).min(row.len(txn));
            let _: TextRef = row.insert(txn, at, TextPrelim::new(""));
        }
        // The new column starts fitted; the set widths stay with their columns.
        self.edit_widths(txn, id, |w| {
            if at <= w.len() {
                w.insert(at, 0.0);
            }
        });
    }

    pub fn table_remove_col(&self, txn: &mut TransactionMut, id: &str, at: usize) {
        let Some(rows) = self.rows_ref(txn, id) else { return };
        let list: Vec<ArrayRef> = rows.iter(txn).filter_map(|r| if let Out::YArray(r) = r { Some(r) } else { None }).collect();
        let cols = list.iter().map(|r| r.len(txn)).max().unwrap_or(0);
        if cols <= 1 {
            return;
        }
        for row in list {
            if (at as u32) < row.len(txn) {
                row.remove(txn, at as u32);
            }
        }
        self.edit_widths(txn, id, |w| {
            if at < w.len() {
                w.remove(at);
            }
        });
    }

    /// Moves a row to another place (`to` counts the rows as they are), its cells with it.
    pub fn table_move_row(&self, txn: &mut TransactionMut, id: &str, from: usize, to: usize) {
        let Some(rows) = self.rows_ref(txn, id) else { return };
        let n = rows.len(txn) as usize;
        if from >= n || to >= n || from == to {
            return;
        }
        // A Y.Array can't move an item: the row is read, removed and written again.
        let cells: Vec<RichText> = match rows.get(txn, from as u32) {
            Some(Out::YArray(row)) => row.iter(txn).map(|c| if let Out::YText(t) = c { RichText::from_ytext(&t, txn) } else { RichText::new() }).collect(),
            _ => return,
        };
        rows.remove(txn, from as u32);
        let row: ArrayRef = rows.insert(txn, to as u32, ArrayPrelim::default());
        for (c, cell) in cells.iter().enumerate() {
            let t: TextRef = row.insert(txn, c as u32, TextPrelim::new(""));
            Self::write_text(txn, &t, cell);
        }
    }

    /// Moves a column to another place (`to` counts the columns as they are), with its width.
    pub fn table_move_col(&self, txn: &mut TransactionMut, id: &str, from: usize, to: usize) {
        let Some(rows) = self.rows_ref(txn, id) else { return };
        let list: Vec<ArrayRef> = rows.iter(txn).filter_map(|r| if let Out::YArray(r) = r { Some(r) } else { None }).collect();
        let cols = list.iter().map(|r| r.len(txn)).max().unwrap_or(0) as usize;
        if from >= cols || to >= cols || from == to {
            return;
        }
        for row in list {
            let len = row.len(txn) as usize;
            let cell = match row.get(txn, from as u32) {
                Some(Out::YText(t)) => RichText::from_ytext(&t, txn),
                _ => RichText::new(),
            };
            if from < len {
                row.remove(txn, from as u32);
            }
            let at = (to as u32).min(row.len(txn));
            let t: TextRef = row.insert(txn, at, TextPrelim::new(""));
            Self::write_text(txn, &t, &cell);
        }
        self.edit_widths(txn, id, |w| {
            w.resize(w.len().max(cols), 0.0);
            let moved = w.remove(from);
            w.insert(to, moved);
        });
    }

    /// Sets one column's width in points (0: fitted to the page again).
    pub fn set_column_width(&self, txn: &mut TransactionMut, id: &str, col: usize, width: f32) {
        let width = column_width(f64::from(width));
        self.edit_widths(txn, id, |w| {
            if w.len() <= col {
                w.resize(col + 1, 0.0);
            }
            w[col] = width;
        });
    }

    /// Changes a table's column widths; the list goes when no column has one set.
    fn edit_widths(&self, txn: &mut TransactionMut, id: &str, f: impl FnOnce(&mut Vec<f32>)) {
        let Some(rec) = self.record(txn, id) else { return };
        let mut widths = read_widths(txn, &rec);
        let before = widths.clone();
        f(&mut widths);
        while widths.last() == Some(&0.0) {
            widths.pop();
        }
        if widths == before {
            return;
        }
        if widths.is_empty() {
            rec.remove(txn, key::WIDTHS);
        } else {
            write_widths(txn, &rec, &widths);
        }
    }
}

fn read_widths<T: ReadTxn>(txn: &T, rec: &MapRef) -> Vec<f32> {
    match rec.get(txn, key::WIDTHS) {
        Some(Out::Any(Any::Array(a))) => a.iter().map(|w| out_f64(Some(Out::Any(w.clone()))).map_or(0.0, column_width)).collect(),
        _ => Vec::new(),
    }
}

fn write_widths(txn: &mut TransactionMut, rec: &MapRef, widths: &[f32]) {
    let list: Vec<Any> = widths.iter().map(|w| Any::from(f64::from(column_width(f64::from(*w))))).collect();
    rec.insert(txn, key::WIDTHS, Any::Array(list.into()));
}

/// A fresh document with one empty paragraph (what a new page starts with).
pub fn seed_empty_doc(doc: &Doc) {
    use yrs::Transact;
    let blocks = BlockDoc::new(doc);
    let mut txn = doc.transact_mut();
    if blocks.map().len(&txn) == 0 {
        blocks.insert(&mut txn, &NewBlock::new(BlockType::Paragraph), &Placement::End(ROOT.into()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yrs::{Transact, Update, updates::decoder::Decode};

    fn para(s: &str) -> NewBlock {
        NewBlock::paragraph(RichText::plain(s))
    }

    fn texts(view: &DocView) -> Vec<(String, usize)> {
        view.walk().iter().map(|(b, d)| (b.text.as_str().to_owned(), *d)).collect()
    }

    #[test]
    fn insert_move_remove_and_order() {
        let doc = Doc::new();
        let bd = BlockDoc::new(&doc);
        let mut txn = doc.transact_mut();
        let a = bd.insert(&mut txn, &para("a"), &Placement::End(ROOT.into()));
        let c = bd.insert(&mut txn, &para("c"), &Placement::After(a.clone()));
        bd.insert(&mut txn, &para("b"), &Placement::Before(c.clone()));
        bd.insert(&mut txn, &para("child"), &Placement::End(c.clone()));
        bd.insert(&mut txn, &para("first"), &Placement::Start(ROOT.into()));
        let view = bd.read(&txn);
        assert_eq!(
            texts(&view),
            vec![("first".into(), 0), ("a".into(), 0), ("b".into(), 0), ("c".into(), 0), ("child".into(), 1)]
        );
        drop(txn);

        // Moves, removes, and no moves into a block's own subtree.
        let doc = Doc::new();
        let bd = BlockDoc::new(&doc);
        let mut txn = doc.transact_mut();
        let a = bd.insert(&mut txn, &para("a"), &Placement::End(ROOT.into()));
        let b = bd.insert(&mut txn, &para("b"), &Placement::End(ROOT.into()));
        let c = bd.insert(&mut txn, &para("c"), &Placement::End(b.clone()));
        assert!(bd.move_block(&mut txn, &a, &Placement::End(c.clone())));
        assert!(!bd.move_block(&mut txn, &b, &Placement::End(a.clone())), "no moves into own subtree");
        let view = bd.read(&txn);
        assert_eq!(texts(&view), vec![("b".into(), 0), ("c".into(), 1), ("a".into(), 2)]);
        bd.remove(&mut txn, &b);
        assert!(bd.read(&txn).is_empty());
    }

    #[test]
    fn concurrent_edits_merge() {
        let d1 = Doc::with_client_id(1);
        let d2 = Doc::with_client_id(2);
        let b1 = BlockDoc::new(&d1);
        let b2 = BlockDoc::new(&d2);
        let id = {
            let mut t = d1.transact_mut();
            b1.insert(&mut t, &para("hello"), &Placement::End(ROOT.into()))
        };
        let sync = |from: &Doc, to: &Doc| {
            let update = from.transact().encode_state_as_update_v1(&to.transact().state_vector());
            to.transact_mut().apply_update(Update::decode_v1(&update).unwrap()).unwrap();
        };
        sync(&d1, &d2);
        // d1 types at the end, d2 bolds the start and moves the block under a new one.
        {
            let mut t = d1.transact_mut();
            b1.apply_text_ops(&mut t, &TextTarget::block(&id), &[TextOp::Insert { byte: 5, text: " world".into(), marks: Marks::default() }]);
        }
        {
            let mut t = d2.transact_mut();
            b2.apply_text_ops(&mut t, &TextTarget::block(&id), &[TextOp::Format { byte: 0, len: 5, patch: MarkPatch::Bold(true) }]);
            let p = b2.insert(&mut t, &para("parent"), &Placement::Start(ROOT.into()));
            b2.move_block(&mut t, &id, &Placement::End(p));
        }
        sync(&d1, &d2);
        sync(&d2, &d1);
        let v1 = b1.read(&d1.transact());
        let v2 = b2.read(&d2.transact());
        assert_eq!(v1, v2);
        let moved = v1.find(&id).unwrap();
        assert_eq!(moved.text.as_str(), "hello world");
        assert!(moved.text.runs()[0].marks.bold);
        assert_eq!(v1.blocks[0].children[0].id, id);
    }

    #[test]
    fn tables_and_types() {
        let doc = Doc::new();
        let bd = BlockDoc::new(&doc);
        let mut txn = doc.transact_mut();
        let t = bd.insert(&mut txn, &NewBlock::table(2, 2), &Placement::End(ROOT.into()));
        bd.apply_text_ops(&mut txn, &TextTarget::cell(&t, 1, 1), &[TextOp::Insert { byte: 0, text: "x".into(), marks: Marks::default() }]);
        bd.table_insert_col(&mut txn, &t, 1);
        bd.table_insert_row(&mut txn, &t, 0);
        let view = bd.read(&txn);
        let table = &view.blocks[0];
        assert_eq!(table.rows.len(), 3);
        assert_eq!(table.columns(), 3);
        assert_eq!(table.rows[2][2].as_str(), "x");

        let p = bd.insert(&mut txn, &NewBlock::paragraph(RichText::styled("code", Marks::bold())), &Placement::End(ROOT.into()));
        bd.set_type(&mut txn, &p, BlockType::Code, &BlockProps { language: "rust".into(), ..Default::default() });
        let view = bd.read(&txn);
        let code = view.find(&p).unwrap();
        assert_eq!(code.kind, BlockType::Code);
        assert_eq!(code.props.language, "rust");
        assert!(code.text.runs()[0].marks.is_plain());
        let _ = txn.encode_update_v1();
    }

    #[test]
    fn table_columns_keep_their_widths_and_cells_when_moved() {
        let doc = Doc::new();
        let bd = BlockDoc::new(&doc);
        let mut txn = doc.transact_mut();
        let t = bd.insert(&mut txn, &NewBlock::table(2, 3), &Placement::End(ROOT.into()));
        for c in 0..3 {
            bd.set_text(&mut txn, &TextTarget::cell(&t, 0, c), &RichText::plain(["a", "b", "c"][c]));
        }
        let read = |txn: &TransactionMut| {
            let b = bd.read(txn).blocks[0].clone();
            (b.rows[0].iter().map(|c| c.as_str().to_owned()).collect::<Vec<_>>().join(""), b.props.widths)
        };
        // Set, kept in range; a column added before shifts them, one removed takes its own.
        bd.set_column_width(&mut txn, &t, 1, 200.0);
        bd.set_column_width(&mut txn, &t, 2, 5.0);
        assert_eq!(read(&txn), ("abc".into(), vec![0.0, 200.0, 40.0]));
        bd.table_insert_col(&mut txn, &t, 0);
        assert_eq!(read(&txn), ("abc".into(), vec![0.0, 0.0, 200.0, 40.0]));
        bd.table_remove_col(&mut txn, &t, 0);
        assert_eq!(read(&txn), ("abc".into(), vec![0.0, 200.0, 40.0]));
        // A column moved takes its width and cells; a row moved its cells.
        bd.table_move_col(&mut txn, &t, 1, 0);
        assert_eq!(read(&txn), ("bac".into(), vec![200.0, 0.0, 40.0]));
        bd.table_move_row(&mut txn, &t, 0, 1);
        assert_eq!(bd.read(&txn).blocks[0].rows[1][0].as_str(), "b");
        // Fitted again: the list goes.
        bd.set_column_width(&mut txn, &t, 0, 0.0);
        bd.set_column_width(&mut txn, &t, 2, 0.0);
        assert!(read(&txn).1.is_empty());
        // Sidecars keep them; Markdown doesn't.
        bd.set_column_width(&mut txn, &t, 1, 150.0);
        let b = bd.read(&txn).blocks[0].clone();
        let json = serde_json::to_string(&b.props).unwrap();
        assert_eq!(serde_json::from_str::<BlockProps>(&json).unwrap().widths, vec![0.0, 150.0]);
        assert!(!markdown::blocks_to_markdown(&[b]).contains("150"));
    }

    #[test]
    fn indent_and_image_width_are_kept_in_range() {
        let doc = Doc::new();
        let bd = BlockDoc::new(&doc);
        let mut txn = doc.transact_mut();
        let mut nb = para("in");
        nb.props.indent = 2;
        let a = bd.insert(&mut txn, &nb, &Placement::End(ROOT.into()));
        assert_eq!(bd.indent_of(&txn, &a), 2);
        // Turning it into another kind keeps it; it stops at the most.
        bd.set_type(&mut txn, &a, BlockType::Bullet, &BlockProps::default());
        bd.set_indent(&mut txn, &a, 200);
        let view = bd.read(&txn);
        assert_eq!((view.blocks[0].kind, view.blocks[0].props.indent), (BlockType::Bullet, MAX_INDENT));
        // Saved only when there is one; sidecars without it still read.
        let json = serde_json::to_string(&view.blocks[0].props).unwrap();
        assert!(json.contains("\"indent\":8"), "{json}");
        assert!(!serde_json::to_string(&BlockProps::default()).unwrap().contains("indent"));
        let old: BlockProps = serde_json::from_str(&serde_json::to_string(&BlockProps::default()).unwrap()).unwrap();
        assert_eq!(old.indent, 0);
        // Markdown doesn't hold it.
        assert_eq!(markdown::blocks_to_markdown(&view.blocks).trim(), "- in");
        drop(txn);

        // An image's width is set, kept in range and cleared.
        let doc = Doc::new();
        let bd = BlockDoc::new(&doc);
        let mut txn = doc.transact_mut();
        let a = bd.insert(&mut txn, &NewBlock::new(BlockType::Image), &Placement::End(ROOT.into()));
        let width = |txn: &TransactionMut| bd.read(txn).blocks[0].props.width;
        assert_eq!(width(&txn), 0.0, "its own size to begin with");
        bd.set_width(&mut txn, &a, 0.4);
        assert!((width(&txn) - 0.4).abs() < 1e-6);
        bd.set_width(&mut txn, &a, 3.0);
        assert_eq!(width(&txn), 1.0, "no wider than the column");
        bd.set_width(&mut txn, &a, 0.01);
        assert_eq!(width(&txn), 0.05);
        // 0 takes it off: its own size again.
        bd.set_width(&mut txn, &a, 0.0);
        assert_eq!(width(&txn), 0.0);
        assert!(bd.record(&txn, &a).unwrap().get(&txn, key::WIDTH).is_none());
    }
}
