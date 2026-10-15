//! The text buffer the egui `TextEdit` edits: formatted text that records each change as
//! a document operation, so typing (IME composition included) syncs character by
//! character and merges with others' edits.

use std::any::TypeId;
use std::ops::Range;

use egui::TextBuffer;
use egui::text::CharIndex;
use note_core::doc::TextOp;
use note_core::rich::{Marks, RichText};

pub struct RichBuffer<'a> {
    pub text: &'a mut RichText,
    pub ops: &'a mut Vec<TextOp>,
    pub editable: bool,
    /// Plain-text blocks (code, equations) never take marks.
    pub plain: bool,
    /// Marks chosen with a collapsed cursor (⌘B before typing), used by the next insert.
    pub pending: &'a mut Option<Marks>,
}

impl<'a> RichBuffer<'a> {
    /// The buffer behind a `&dyn TextBuffer` the layouter receives.
    pub fn downcast(buf: &dyn TextBuffer) -> Option<&RichText> {
        if buf.type_id() != TypeId::of::<RichBuffer<'static>>() {
            return None;
        }
        // SAFETY: `type_id` says the value behind the trait object is a `RichBuffer` (the
        // lifetime parameter doesn't change the layout), and we only read through `&`.
        let rb = unsafe { &*(buf as *const dyn TextBuffer as *const RichBuffer<'_>) };
        Some(rb.text)
    }
}

impl TextBuffer for RichBuffer<'_> {
    fn is_mutable(&self) -> bool {
        self.editable
    }

    fn as_str(&self) -> &str {
        self.text.as_str()
    }

    fn insert_text(&mut self, text: &str, char_index: CharIndex) -> usize {
        if !self.editable || text.is_empty() {
            return 0;
        }
        let idx = char_index.0.min(self.text.char_len());
        let marks = if self.plain { Marks::default() } else { self.pending.take().unwrap_or_else(|| self.text.marks_for_insert(idx)) };
        let byte = self.text.byte_of_char(idx) as u32;
        let n = self.text.insert(idx, text, marks.clone());
        self.ops.push(TextOp::Insert { byte, text: text.to_owned(), marks });
        n
    }

    fn delete_char_range(&mut self, char_range: Range<CharIndex>) {
        if !self.editable {
            return;
        }
        let len = self.text.char_len();
        let (start, end) = (char_range.start.0.min(len), char_range.end.0.min(len));
        if start >= end {
            return;
        }
        let b0 = self.text.byte_of_char(start);
        let b1 = self.text.byte_of_char(end);
        self.text.delete(start..end);
        self.ops.push(TextOp::Delete { byte: b0 as u32, len: (b1 - b0) as u32 });
    }

    fn type_id(&self) -> TypeId {
        TypeId::of::<RichBuffer<'static>>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use note_core::rich::MarkPatch;

    #[test]
    fn records_ops_in_bytes_and_keeps_marks() {
        let mut text = RichText::plain("한글");
        text.format(0..2, &MarkPatch::Bold(true));
        let mut ops = Vec::new();
        let mut pending = None;
        let mut buf = RichBuffer { text: &mut text, ops: &mut ops, editable: true, plain: false, pending: &mut pending };
        buf.insert_text("!", CharIndex(2));
        buf.delete_char_range(CharIndex(0)..CharIndex(1));
        assert_eq!(text.as_str(), "글!");
        assert!(text.runs()[0].marks.bold, "typing continues the style");
        assert_eq!(ops[0], TextOp::Insert { byte: 6, text: "!".into(), marks: Marks::bold() });
        assert_eq!(ops[1], TextOp::Delete { byte: 0, len: 3 });
    }

    #[test]
    fn downcast_finds_the_text() {
        let mut text = RichText::plain("x");
        let mut ops = Vec::new();
        let mut pending = None;
        let buf = RichBuffer { text: &mut text, ops: &mut ops, editable: true, plain: false, pending: &mut pending };
        let dynbuf: &dyn TextBuffer = &buf;
        assert_eq!(RichBuffer::downcast(dynbuf).map(|t| t.as_str()), Some("x"));
        let s = String::from("y");
        assert!(RichBuffer::downcast(&s).is_none());
    }
}
