//! Formatted text: a string plus run-length encoded marks (bold, links, page links, …).
//!
//! Offsets in the public API are in `char`s (Unicode scalar values), matching the editor
//! widget. The document stores the same text as a Yjs `Y.Text` whose formatting attributes
//! are the [`Marks`] fields; [`RichText::byte_of_char`] converts to its byte offsets.

use std::ops::Range;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use yrs::types::Attrs;
use yrs::{Any, Out};

/// Attribute keys used in `Y.Text`.
pub mod keys {
    pub const BOLD: &str = "bold";
    pub const ITALIC: &str = "italic";
    pub const UNDERLINE: &str = "underline";
    pub const STRIKE: &str = "strike";
    pub const CODE: &str = "code";
    pub const MATH: &str = "math";
    pub const LINK: &str = "link";
    pub const COLOR: &str = "color";
    pub const HIGHLIGHT: &str = "highlight";
    pub const PAGE: &str = "page";
    pub const ALL: [&str; 10] = [BOLD, ITALIC, UNDERLINE, STRIKE, CODE, MATH, LINK, COLOR, HIGHLIGHT, PAGE];
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// Inline formatting of a run of text.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Marks {
    #[serde(default, skip_serializing_if = "is_false")]
    pub bold: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub italic: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub underline: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub strike: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub code: bool,
    /// Inline equation: the run's text is LaTeX source.
    #[serde(default, skip_serializing_if = "is_false")]
    pub math: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// Text colour name (see `TEXT_COLORS`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Background colour name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight: Option<String>,
    /// `[[page link]]`: the target page id. The run's text is the title it was linked with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
}

/// Named colours for text and highlights (Notion's palette).
pub const TEXT_COLORS: [&str; 9] = ["gray", "brown", "orange", "yellow", "green", "blue", "purple", "pink", "red"];

impl Marks {
    pub fn is_plain(&self) -> bool {
        *self == Marks::default()
    }

    pub fn bold() -> Self {
        Marks { bold: true, ..Default::default() }
    }

    /// The marks typed text takes on when inserted right after a character with these
    /// marks: styles continue, but links, page links and equations end at their edge.
    pub fn continued(&self) -> Marks {
        Marks { link: None, page: None, math: false, ..self.clone() }
    }

    /// Every mark key, absent ones as `null`, so an insert never inherits formatting
    /// from its neighbours in the CRDT.
    pub fn to_attrs(&self) -> Attrs {
        let mut a = Attrs::new();
        let flag = |b: bool| if b { Any::Bool(true) } else { Any::Null };
        let opt = |s: &Option<String>| s.as_deref().map_or(Any::Null, |s| Any::String(Arc::from(s)));
        a.insert(keys::BOLD.into(), flag(self.bold));
        a.insert(keys::ITALIC.into(), flag(self.italic));
        a.insert(keys::UNDERLINE.into(), flag(self.underline));
        a.insert(keys::STRIKE.into(), flag(self.strike));
        a.insert(keys::CODE.into(), flag(self.code));
        a.insert(keys::MATH.into(), flag(self.math));
        a.insert(keys::LINK.into(), opt(&self.link));
        a.insert(keys::COLOR.into(), opt(&self.color));
        a.insert(keys::HIGHLIGHT.into(), opt(&self.highlight));
        a.insert(keys::PAGE.into(), opt(&self.page));
        a
    }

    pub fn from_attrs(attrs: Option<&Attrs>) -> Marks {
        let Some(attrs) = attrs else { return Marks::default() };
        let flag = |k: &str| matches!(attrs.get(k), Some(Any::Bool(true)));
        let text = |k: &str| match attrs.get(k) {
            Some(Any::String(s)) if !s.is_empty() => Some(s.to_string()),
            _ => None,
        };
        Marks {
            bold: flag(keys::BOLD),
            italic: flag(keys::ITALIC),
            underline: flag(keys::UNDERLINE),
            strike: flag(keys::STRIKE),
            code: flag(keys::CODE),
            math: flag(keys::MATH),
            link: text(keys::LINK),
            color: text(keys::COLOR),
            highlight: text(keys::HIGHLIGHT),
            page: text(keys::PAGE),
        }
    }
}

/// A change to one mark, applied over a range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MarkPatch {
    Bold(bool),
    Italic(bool),
    Underline(bool),
    Strike(bool),
    Code(bool),
    Math(bool),
    Link(Option<String>),
    Color(Option<String>),
    Highlight(Option<String>),
    Page(Option<String>),
}

impl MarkPatch {
    pub fn apply(&self, m: &mut Marks) {
        match self {
            MarkPatch::Bold(v) => m.bold = *v,
            MarkPatch::Italic(v) => m.italic = *v,
            MarkPatch::Underline(v) => m.underline = *v,
            MarkPatch::Strike(v) => m.strike = *v,
            MarkPatch::Code(v) => m.code = *v,
            MarkPatch::Math(v) => m.math = *v,
            MarkPatch::Link(v) => m.link = v.clone(),
            MarkPatch::Color(v) => m.color = v.clone(),
            MarkPatch::Highlight(v) => m.highlight = v.clone(),
            MarkPatch::Page(v) => m.page = v.clone(),
        }
    }

    /// Whether `m` already has exactly this patch's value.
    pub fn holds_in(&self, m: &Marks) -> bool {
        let mut copy = m.clone();
        self.apply(&mut copy);
        copy == *m
    }

    /// The same mark, switched off.
    pub fn cleared(&self) -> MarkPatch {
        match self {
            MarkPatch::Bold(_) => MarkPatch::Bold(false),
            MarkPatch::Italic(_) => MarkPatch::Italic(false),
            MarkPatch::Underline(_) => MarkPatch::Underline(false),
            MarkPatch::Strike(_) => MarkPatch::Strike(false),
            MarkPatch::Code(_) => MarkPatch::Code(false),
            MarkPatch::Math(_) => MarkPatch::Math(false),
            MarkPatch::Link(_) => MarkPatch::Link(None),
            MarkPatch::Color(_) => MarkPatch::Color(None),
            MarkPatch::Highlight(_) => MarkPatch::Highlight(None),
            MarkPatch::Page(_) => MarkPatch::Page(None),
        }
    }

    pub fn to_attrs(&self) -> Attrs {
        let flag = |b: bool| if b { Any::Bool(true) } else { Any::Null };
        let opt = |s: &Option<String>| s.as_deref().map_or(Any::Null, |s| Any::String(Arc::from(s)));
        let (k, v) = match self {
            MarkPatch::Bold(v) => (keys::BOLD, flag(*v)),
            MarkPatch::Italic(v) => (keys::ITALIC, flag(*v)),
            MarkPatch::Underline(v) => (keys::UNDERLINE, flag(*v)),
            MarkPatch::Strike(v) => (keys::STRIKE, flag(*v)),
            MarkPatch::Code(v) => (keys::CODE, flag(*v)),
            MarkPatch::Math(v) => (keys::MATH, flag(*v)),
            MarkPatch::Link(v) => (keys::LINK, opt(v)),
            MarkPatch::Color(v) => (keys::COLOR, opt(v)),
            MarkPatch::Highlight(v) => (keys::HIGHLIGHT, opt(v)),
            MarkPatch::Page(v) => (keys::PAGE, opt(v)),
        };
        let mut a = Attrs::new();
        a.insert(k.into(), v);
        a
    }
}

/// `len` characters sharing the same marks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub len: usize,
    pub marks: Marks,
}

/// One run of a [`RichText`] with its position.
#[derive(Clone, Debug)]
pub struct Segment<'a> {
    pub chars: Range<usize>,
    pub bytes: (usize, usize),
    pub text: &'a str,
    pub marks: &'a Marks,
}

/// Text with inline formatting.
///
/// Invariants: the run lengths add up to the number of chars, no run is empty, and
/// neighbouring runs have different marks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RichText {
    text: String,
    runs: Vec<Run>,
}

impl RichText {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn plain(s: &str) -> Self {
        Self::styled(s, Marks::default())
    }

    pub fn styled(s: &str, marks: Marks) -> Self {
        let len = s.chars().count();
        let runs = if len == 0 { Vec::new() } else { vec![Run { len, marks }] };
        RichText { text: s.to_owned(), runs }
    }

    /// Builds text from `(text, marks)` pieces in order.
    pub fn from_segments<S: AsRef<str>>(segments: impl IntoIterator<Item = (S, Marks)>) -> Self {
        let mut out = RichText::new();
        for (s, m) in segments {
            out.push_str(s.as_ref(), m);
        }
        out
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn char_len(&self) -> usize {
        self.runs.iter().map(|r| r.len).sum()
    }

    pub fn runs(&self) -> &[Run] {
        &self.runs
    }

    pub fn segments(&self) -> impl Iterator<Item = Segment<'_>> {
        let mut char_pos = 0;
        let mut byte_pos = 0;
        let text = &self.text;
        self.runs.iter().map(move |run| {
            let start_byte = byte_pos;
            let end_byte = text[start_byte..]
                .char_indices()
                .nth(run.len)
                .map_or(text.len(), |(i, _)| start_byte + i);
            let seg = Segment {
                chars: char_pos..char_pos + run.len,
                bytes: (start_byte, end_byte),
                text: &text[start_byte..end_byte],
                marks: &run.marks,
            };
            char_pos += run.len;
            byte_pos = end_byte;
            seg
        })
    }

    /// Byte offset of the char at `char_idx` (the length for the end).
    pub fn byte_of_char(&self, char_idx: usize) -> usize {
        byte_of_char(&self.text, char_idx)
    }

    /// Char index of a byte offset (rounded down to a char boundary).
    pub fn char_of_byte(&self, byte_idx: usize) -> usize {
        self.text.char_indices().take_while(|(b, _)| *b < byte_idx).count()
    }

    /// Marks of the char at `char_idx`, if any.
    pub fn marks_of_char(&self, char_idx: usize) -> Option<&Marks> {
        let mut pos = 0;
        for run in &self.runs {
            if char_idx < pos + run.len {
                return Some(&run.marks);
            }
            pos += run.len;
        }
        None
    }

    /// The marks text typed at `char_idx` takes: those of the char before, continued
    /// (see [`Marks::continued`]); a link continues only inside it.
    pub fn marks_for_insert(&self, char_idx: usize) -> Marks {
        let before = if char_idx > 0 { self.marks_of_char(char_idx - 1) } else { None };
        let after = self.marks_of_char(char_idx);
        match (before, after) {
            (Some(b), Some(a)) => {
                let mut m = b.continued();
                if b.link.is_some() && b.link == a.link {
                    m.link = b.link.clone();
                }
                m
            }
            (Some(b), None) => b.continued(),
            // At the start, typing takes the first char's styles (but not its link).
            (None, Some(a)) => a.continued(),
            (None, None) => Marks::default(),
        }
    }

    /// Whether every char in `range` has `patch`'s value (false for an empty range).
    pub fn all_have(&self, range: Range<usize>, patch: &MarkPatch) -> bool {
        if range.is_empty() {
            return false;
        }
        self.segments()
            .filter(|s| s.chars.start < range.end && s.chars.end > range.start)
            .all(|s| patch.holds_in(s.marks))
    }

    /// Marks shared by every char in `range` (the first char's marks for an empty range).
    pub fn common_marks(&self, range: Range<usize>) -> Marks {
        let range = if range.is_empty() { range.start..range.start + 1 } else { range };
        let mut iter = self.segments().filter(|s| s.chars.start < range.end && s.chars.end > range.start);
        let Some(first) = iter.next() else { return Marks::default() };
        let mut m = first.marks.clone();
        for s in iter {
            let o = s.marks;
            m.bold &= o.bold;
            m.italic &= o.italic;
            m.underline &= o.underline;
            m.strike &= o.strike;
            m.code &= o.code;
            m.math &= o.math;
            if m.link != o.link {
                m.link = None;
            }
            if m.color != o.color {
                m.color = None;
            }
            if m.highlight != o.highlight {
                m.highlight = None;
            }
            if m.page != o.page {
                m.page = None;
            }
        }
        m
    }

    /// Splits a run so one starts at `at`; returns the index of that run.
    fn split_run_at(&mut self, at: usize) -> usize {
        let mut pos = 0;
        for i in 0..self.runs.len() {
            if at == pos {
                return i;
            }
            let len = self.runs[i].len;
            if at < pos + len {
                let left = at - pos;
                let marks = self.runs[i].marks.clone();
                self.runs[i].len = left;
                self.runs.insert(i + 1, Run { len: len - left, marks });
                return i + 1;
            }
            pos += len;
        }
        self.runs.len()
    }

    fn normalize(&mut self) {
        self.runs.retain(|r| r.len > 0);
        let mut out: Vec<Run> = Vec::with_capacity(self.runs.len());
        for run in self.runs.drain(..) {
            match out.last_mut() {
                Some(last) if last.marks == run.marks => last.len += run.len,
                _ => out.push(run),
            }
        }
        self.runs = out;
    }

    pub fn push_str(&mut self, s: &str, marks: Marks) {
        let len = s.chars().count();
        if len == 0 {
            return;
        }
        self.text.push_str(s);
        self.runs.push(Run { len, marks });
        self.normalize();
    }

    pub fn append(&mut self, other: &RichText) {
        self.text.push_str(&other.text);
        self.runs.extend(other.runs.iter().cloned());
        self.normalize();
    }

    /// Inserts `s` at `char_idx` with `marks`; returns the number of chars inserted.
    pub fn insert(&mut self, char_idx: usize, s: &str, marks: Marks) -> usize {
        let len = s.chars().count();
        if len == 0 {
            return 0;
        }
        let char_idx = char_idx.min(self.char_len());
        let byte = self.byte_of_char(char_idx);
        let i = self.split_run_at(char_idx);
        self.runs.insert(i, Run { len, marks });
        self.normalize();
        self.text.insert_str(byte, s);
        len
    }

    /// Inserts formatted text at `char_idx`.
    pub fn insert_rich(&mut self, char_idx: usize, other: &RichText) {
        let char_idx = char_idx.min(self.char_len());
        let byte = self.byte_of_char(char_idx);
        let i = self.split_run_at(char_idx);
        for (k, run) in other.runs.iter().enumerate() {
            self.runs.insert(i + k, run.clone());
        }
        self.normalize();
        self.text.insert_str(byte, &other.text);
    }

    pub fn delete(&mut self, range: Range<usize>) {
        let len = self.char_len();
        let range = range.start.min(len)..range.end.min(len);
        if range.is_empty() {
            return;
        }
        let (b0, b1) = (self.byte_of_char(range.start), self.byte_of_char(range.end));
        let i = self.split_run_at(range.start);
        let j = self.split_run_at(range.end);
        self.runs.drain(i..j);
        self.normalize();
        self.text.replace_range(b0..b1, "");
    }

    pub fn format(&mut self, range: Range<usize>, patch: &MarkPatch) {
        let len = self.char_len();
        let range = range.start.min(len)..range.end.min(len);
        if range.is_empty() {
            return;
        }
        let i = self.split_run_at(range.start);
        let j = self.split_run_at(range.end);
        for run in &mut self.runs[i..j] {
            patch.apply(&mut run.marks);
        }
        self.normalize();
    }

    /// Removes every mark.
    pub fn strip_marks(&mut self) {
        let len = self.char_len();
        self.runs = if len == 0 { Vec::new() } else { vec![Run { len, marks: Marks::default() }] };
    }

    pub fn slice(&self, range: Range<usize>) -> RichText {
        let mut out = RichText::new();
        for seg in self.segments() {
            let start = seg.chars.start.max(range.start);
            let end = seg.chars.end.min(range.end);
            if start >= end {
                continue;
            }
            let local: String = seg.text.chars().skip(start - seg.chars.start).take(end - start).collect();
            out.push_str(&local, seg.marks.clone());
        }
        out
    }

    /// Keeps `[0, at)` and returns the rest.
    pub fn split_off(&mut self, at: usize) -> RichText {
        let len = self.char_len();
        let at = at.min(len);
        let tail = self.slice(at..len);
        self.delete(at..len);
        tail
    }

    /// Trims whitespace at both ends (keeping marks on what remains).
    pub fn trimmed(&self) -> RichText {
        let chars: Vec<char> = self.text.chars().collect();
        let start = chars.iter().position(|c| !c.is_whitespace()).unwrap_or(chars.len());
        let end = chars.iter().rposition(|c| !c.is_whitespace()).map_or(start, |i| i + 1);
        self.slice(start..end)
    }

    /// Reads a `Y.Text`'s content (embeds, which this app never writes, are skipped).
    pub fn from_ytext<T: yrs::ReadTxn>(text: &yrs::TextRef, txn: &T) -> RichText {
        use yrs::Text;
        use yrs::types::text::YChange;
        let mut out = RichText::new();
        for diff in text.diff(txn, YChange::identity) {
            if let Out::Any(Any::String(s)) = &diff.insert {
                out.push_str(s, Marks::from_attrs(diff.attributes.as_deref()));
            }
        }
        out
    }
}

/// Byte offset of the char at `char_idx` in `s` (the length for the end).
pub fn byte_of_char(s: &str, char_idx: usize) -> usize {
    s.char_indices().nth(char_idx).map_or(s.len(), |(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bold() -> Marks {
        Marks::bold()
    }

    #[test]
    fn insert_delete_keep_runs_normalized() {
        let mut t = RichText::plain("hello world");
        t.format(0..5, &MarkPatch::Bold(true));
        assert_eq!(t.runs().len(), 2);
        t.insert(5, "!!", bold());
        assert_eq!(t.as_str(), "hello!! world");
        assert_eq!(t.runs()[0], Run { len: 7, marks: bold() });
        t.delete(3..9);
        assert_eq!(t.as_str(), "helorld");
        assert_eq!(t.runs()[0].len, 3);
        t.format(0..7, &MarkPatch::Bold(false));
        assert_eq!(t.runs().len(), 1);
        assert!(t.runs()[0].marks.is_plain());
    }

    #[test]
    fn multibyte_offsets() {
        let mut t = RichText::plain("한글 text");
        assert_eq!(t.char_len(), 7);
        assert_eq!(t.byte_of_char(2), 6);
        assert_eq!(t.char_of_byte(6), 2);
        t.insert(2, "입력", Marks::default());
        assert_eq!(t.as_str(), "한글입력 text");
        let tail = t.split_off(4);
        assert_eq!(t.as_str(), "한글입력");
        assert_eq!(tail.as_str(), " text");
    }

    #[test]
    fn marks_for_insert_continue_styles_not_links_and_ranges_share_marks() {
        let mut t = RichText::plain("ab");
        t.format(0..2, &MarkPatch::Link(Some("https://x".into())));
        t.format(0..2, &MarkPatch::Bold(true));
        let m = t.marks_for_insert(2);
        assert!(m.bold);
        assert_eq!(m.link, None);
        let inside = t.marks_for_insert(1);
        assert_eq!(inside.link.as_deref(), Some("https://x"));
        // Slices and the marks a range has in common.
        let t = RichText::from_segments([("ab", bold()), ("cd", Marks::default())]);
        assert_eq!(t.slice(1..3).runs().len(), 2);
        assert!(t.all_have(0..2, &MarkPatch::Bold(true)));
        assert!(!t.all_have(0..3, &MarkPatch::Bold(true)));
        assert!(t.common_marks(0..1).bold);
        assert!(!t.common_marks(0..4).bold);
    }

    #[test]
    fn attrs_round_trip() {
        let m = Marks { bold: true, link: Some("l".into()), page: Some("p".into()), ..Default::default() };
        assert_eq!(Marks::from_attrs(Some(&m.to_attrs())), m);
    }
}
