//! Text selected across blocks: a drag from one text into another selects from where it
//! started to the pointer, the blocks between whole, instead of selecting the blocks.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use note_core::doc::{Block, Placement, TextOp, TextTarget};
use note_core::rich::{Marks, RichText};

use super::{CursorReq, PageEditor};

/// A place in the page: a block and a char offset in its text (0 in a block without text).
pub type Point = (String, usize);

#[derive(Clone, Debug, PartialEq)]
pub struct TextSpan {
    /// Where the selection started; it stays while `head` follows the pointer.
    pub anchor: Point,
    pub head: Point,
}

impl PageEditor {
    /// The span's rows, first to last, each with the part of its text it covers (`None`: a
    /// block without text, covered whole).
    pub fn span_parts(&self) -> Option<Vec<(usize, Option<Range<usize>>)>> {
        let s = self.text_span.as_ref()?;
        let (a, b) = ((self.index(&s.anchor.0)?, s.anchor.1), (self.index(&s.head.0)?, s.head.1));
        let ((i, x), (j, y)) = if a <= b { (a, b) } else { (b, a) };
        let parts = (i..=j).map(|k| {
            let row = &self.rows[k];
            let len = row.block.text.char_len();
            let range = row.block.kind.has_text().then(|| {
                let start = if k == i { x.min(len) } else { 0 };
                let end = if k == j { y.min(len) } else { len };
                start..end.max(start)
            });
            (k, range)
        });
        Some(parts.collect())
    }

    /// Where the text is kept once the span is gone, and the caret goes: its first block at
    /// the span's start, or its last at 0 when the first has no text.
    pub(crate) fn span_start(&self) -> Option<Point> {
        let parts = self.span_parts()?;
        match parts.first()? {
            (k, Some(r)) => Some((self.rows[*k].block.id.clone(), r.start)),
            _ => parts.last().and_then(|(k, r)| r.as_ref().map(|_| (self.rows[*k].block.id.clone(), 0))),
        }
    }

    /// Where the span ends: its last text at the span's end (for → and ↓).
    pub(crate) fn span_end(&self) -> Option<Point> {
        let parts = self.span_parts()?;
        parts.iter().rev().find_map(|(k, r)| r.as_ref().map(|r| (self.rows[*k].block.id.clone(), r.end)))
    }

    /// The span as Markdown: its first and last blocks cut to the selected text, nested as
    /// on the page.
    pub fn span_markdown(&self) -> String {
        let Some(parts) = self.span_parts() else { return String::new() };
        // Children shown as rows of their own come from the rows; a closed toggle's go whole.
        let open: HashSet<&str> = self.rows.iter().map(|r| r.parent.as_str()).collect();
        let mut flat: Vec<(Option<usize>, Block)> = Vec::new();
        let mut path: Vec<(usize, &str)> = Vec::new();
        for (k, range) in &parts {
            let row = &self.rows[*k];
            while path.last().is_some_and(|(_, id)| *id != row.parent) {
                path.pop();
            }
            let mut b = row.block.clone();
            if open.contains(b.id.as_str()) {
                b.children.clear();
            }
            if let Some(r) = range {
                b.text = b.text.slice(r.clone());
            }
            flat.push((path.last().map(|(i, _)| *i), b));
            path.push((flat.len() - 1, row.block.id.as_str()));
        }
        let mut top = Vec::new();
        while let Some((parent, b)) = flat.pop() {
            match parent {
                Some(p) => flat[p].1.children.insert(0, b),
                None => top.insert(0, b),
            }
        }
        note_core::doc::markdown::blocks_to_markdown(&top)
    }

    /// Replaces the span with `with`: the blocks it covers go, what is left of its first and
    /// last texts joins into one, and the caret goes after `with`. Children shown below the
    /// span stay, moved up out of the blocks that go.
    pub(crate) fn replace_span(&mut self, with: &RichText) {
        let Some(parts) = self.span_parts() else { return };
        self.text_span = None;
        let (first, last) = (parts[0].clone(), parts[parts.len() - 1].clone());
        let id_at = |k: usize| self.rows[k].block.id.clone();
        // The text kept, the part of it that goes, what follows it from the last block, and
        // the rows that go.
        let (keep, cut, tail, gone): (String, Range<usize>, RichText, Vec<usize>) = match (&first.1, &last.1) {
            (Some(a), _) if first.0 == last.0 => (id_at(first.0), a.clone(), RichText::new(), Vec::new()),
            (Some(a), b) => {
                let len = self.rows[first.0].block.text.char_len();
                let tail = b.as_ref().map(|b| self.rows[last.0].block.text.slice(b.end..self.rows[last.0].block.text.char_len())).unwrap_or_default();
                (id_at(first.0), a.start..len, tail, parts[1..].iter().map(|(k, _)| *k).collect())
            }
            (None, Some(b)) => (id_at(last.0), 0..b.end, RichText::new(), parts[..parts.len() - 1].iter().map(|(k, _)| *k).collect()),
            (None, None) => (String::new(), 0..0, RichText::new(), parts.iter().map(|(k, _)| *k).collect()),
        };
        let blocks = self.session.blocks.clone();
        let target = TextTarget::block(&keep);
        let text = if keep.is_empty() { RichText::new() } else { self.text_of(&target) };
        let plain = self.kind_of(&keep).is_some_and(note_core::doc::BlockType::is_plain_text);
        let end = last.0;
        {
            let mut txn = self.session.txn();
            // Last first, so a child's survivors are under its parent by the time that goes.
            let mut parent: HashMap<String, String> = HashMap::new();
            for &k in gone.iter().rev() {
                let id = self.rows[k].block.id.clone();
                let stay: Vec<String> = self.rows.iter().enumerate().filter(|(n, r)| *n > end && parent.get(&r.block.id).unwrap_or(&r.parent) == &id).map(|(_, r)| r.block.id.clone()).collect();
                let up = parent.get(&id).cloned().unwrap_or_else(|| self.rows[k].parent.clone());
                let mut place = Placement::After(id.clone());
                for c in stay {
                    blocks.move_block(&mut txn, &c, &place);
                    parent.insert(c.clone(), up.clone());
                    place = Placement::After(c);
                }
            }
            for &k in &gone {
                blocks.remove(&mut txn, &self.rows[k].block.id);
            }
            if !keep.is_empty() {
                let (b0, b1) = (text.byte_of_char(cut.start), text.byte_of_char(cut.end));
                let mut ops = vec![TextOp::Delete { byte: b0 as u32, len: (b1 - b0) as u32 }];
                let mut byte = b0 as u32;
                for seg in with.segments().chain(tail.segments()) {
                    let marks = if plain { Marks::default() } else { seg.marks.clone() };
                    ops.push(TextOp::Insert { byte, text: seg.text.to_owned(), marks });
                    byte += seg.text.len() as u32;
                }
                blocks.apply_text_ops(&mut txn, &target, &ops);
            }
        }
        self.selected.clear();
        if !keep.is_empty() {
            self.pending_focus = Some((target, CursorReq::At(cut.start + with.char_len())));
        }
    }
}

#[cfg(test)]
mod tests {
    use note_core::api::{Access, Id};
    use note_core::doc::{BlockType, NewBlock, ROOT};

    use super::*;
    use crate::editor::Cmd;

    /// Blocks as (text, kind, depth below the one before: 0 a sibling of the top, 1 a child).
    fn editor_with(blocks: &[(&str, BlockType, bool)]) -> PageEditor {
        let mut ed = PageEditor::new(Id::nil(), Some(Access::Full));
        ed.synced = true;
        {
            let store = ed.session.blocks.clone();
            let mut txn = ed.session.txn();
            let mut last_top = String::new();
            for (t, k, child) in blocks {
                let at = if *child { Placement::End(last_top.clone()) } else { Placement::End(ROOT.into()) };
                let id = store.insert(&mut txn, &NewBlock::new(*k).with_text(RichText::plain(t)), &at);
                if !child {
                    last_top = id;
                }
            }
        }
        ed.mark_dirty();
        ed.rebuild();
        ed
    }

    fn texts(ed: &PageEditor) -> Vec<(String, usize)> {
        ed.rows.iter().map(|r| (r.block.text.as_str().to_owned(), r.depth)).collect()
    }

    fn at(ed: &PageEditor, i: usize, c: usize) -> Point {
        (ed.rows[i].block.id.clone(), c)
    }

    #[test]
    fn a_span_copies_and_deletes_across_blocks() {
        use BlockType::*;
        let mut ed = editor_with(&[("one", Paragraph, false), ("two", Heading, false), ("three", Paragraph, false), ("four", Paragraph, false)]);
        // Dragged upwards: from "thr|ee" back to "o|ne".
        ed.text_span = Some(TextSpan { anchor: at(&ed, 2, 3), head: at(&ed, 0, 1) });
        assert_eq!(ed.span_parts().unwrap(), [(0, Some(1..3)), (1, Some(0..3)), (2, Some(0..3))]);
        assert_eq!(ed.span_markdown(), "ne\n\n# two\n\nthr\n");
        assert_eq!(ed.span_start(), Some(at(&ed, 0, 1)));
        assert_eq!(ed.span_end(), Some(at(&ed, 2, 3)));

        ed.replace_span(&RichText::plain("X"));
        ed.mark_dirty();
        ed.rebuild();
        assert_eq!(texts(&ed), [("oXee".into(), 0), ("four".into(), 0)]);
        assert_eq!(ed.pending_focus, Some((TextTarget::block(&ed.rows[0].block.id), CursorReq::At(2))));
        assert!(ed.text_span.is_none());
    }

    #[test]
    fn children_below_a_span_stay_when_their_parent_goes() {
        use BlockType::*;
        // "two" holds "a" and "b"; the span runs from "one" into "a", so "two" goes but "b"
        // (shown below the span) stays.
        let mut ed = editor_with(&[("one", Paragraph, false), ("two", Bullet, false), ("a", Bullet, true), ("b", Bullet, true), ("three", Paragraph, false)]);
        assert_eq!(texts(&ed).iter().map(|t| t.1).collect::<Vec<_>>(), [0, 0, 1, 1, 0]);
        ed.text_span = Some(TextSpan { anchor: at(&ed, 0, 2), head: at(&ed, 2, 1) });
        ed.cmds.push(Cmd::ReplaceSpan { with: RichText::new() });
        ed.apply_cmds();
        assert_eq!(texts(&ed), [("on".into(), 0), ("b".into(), 0), ("three".into(), 0)]);
    }

    #[test]
    fn a_span_from_an_image_keeps_the_text_after_it() {
        use BlockType::*;
        let mut ed = editor_with(&[("", Image, false), ("hello", Paragraph, false)]);
        ed.text_span = Some(TextSpan { anchor: at(&ed, 1, 2), head: at(&ed, 0, 0) });
        assert_eq!(ed.span_start(), Some(at(&ed, 1, 0)));
        ed.cmds.push(Cmd::ReplaceSpan { with: RichText::new() });
        ed.apply_cmds();
        assert_eq!(texts(&ed), [("llo".into(), 0)]);
    }
}
