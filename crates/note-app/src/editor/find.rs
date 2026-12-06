//! Find in the page (⌘F): every place the text looked for is, in page order, and the one being
//! looked at. The view shades them in the text (`layout::layout_with`) and scrolls to the one
//! chosen; the page's find bar (`ui/page.rs`) edits the query and steps through them.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use egui::{Galley, Pos2};
use note_core::doc::{BlockType, TextTarget};

use super::Row;

#[derive(Default)]
pub struct PageFind {
    pub query: String,
    pub case_sensitive: bool,
    /// Every match, in page order: the text it's in and its char range there.
    pub matches: Vec<(TextTarget, Range<usize>)>,
    /// Where each text's matches are in `matches` (each text is drawn every frame).
    by_target: HashMap<TextTarget, Range<usize>>,
    /// The match being looked at, in `matches`.
    pub active: usize,
    /// Bring the active match into sight on the next frame.
    pub reveal: bool,
    /// Give the query field the keyboard on the next frame.
    pub focus_query: bool,
    /// Where the caret was last in the page (a text and a char in it): a new query starts
    /// looking from there.
    pub from: Option<(TextTarget, usize)>,
}

impl PageFind {
    /// Finds the query in `texts` (each with its target, in page order). The match being looked
    /// at stays where it is (the same text and place) while the page is edited, or keeps its
    /// place in the list when it's gone.
    pub fn sync<'a>(&mut self, texts: impl IntoIterator<Item = (TextTarget, &'a str)>) {
        let before = self.matches.get(self.active).cloned();
        self.matches.clear();
        self.by_target.clear();
        if !self.query.is_empty() {
            for (target, text) in texts {
                // Byte ranges to char ranges, counting chars once along the text.
                let (mut byte, mut chars, first) = (0, 0, self.matches.len());
                for (start, end) in crate::ui::code_edit::find_matches(text, &self.query, self.case_sensitive) {
                    chars += text[byte..start].chars().count();
                    let len = text[start..end].chars().count();
                    self.matches.push((target.clone(), chars..chars + len));
                    (byte, chars) = (end, chars + len);
                }
                if self.matches.len() > first {
                    self.by_target.insert(target, first..self.matches.len());
                }
            }
        }
        self.active = before.and_then(|b| self.matches.iter().position(|m| *m == b)).unwrap_or(self.active).min(self.matches.len().saturating_sub(1));
    }

    /// Looks at the next (`delta` 1) or previous (-1) match, round the end, and brings it into
    /// sight.
    pub fn step(&mut self, delta: isize) {
        let n = self.matches.len();
        if n > 0 {
            self.active = (self.active as isize + delta).rem_euclid(n as isize) as usize;
            self.reveal = true;
        }
    }

    /// The matches in `target`, each with whether it's the one being looked at.
    pub fn in_target(&self, target: &TextTarget) -> Vec<(Range<usize>, bool)> {
        let Some(at) = self.by_target.get(target).filter(|_| !self.query.is_empty()) else { return Vec::new() };
        at.clone().map(|k| (self.matches[k].1.clone(), k == self.active)).collect()
    }

    /// Looks at the first match at or after `from` (or the first one, past the last) and brings
    /// it into sight.
    pub fn look_from_caret(&mut self, rows: &[Row]) {
        let here = self.from.as_ref().and_then(|(t, at)| Some((place(rows, t)?, *at)));
        self.active = here.and_then(|(here, at)| self.matches.iter().position(|(t, r)| place(rows, t).is_some_and(|p| p > here || (p == here && r.start >= at)))).unwrap_or(0);
        self.reveal = true;
    }

    pub fn active(&self) -> Option<&(TextTarget, Range<usize>)> {
        self.matches.get(self.active)
    }

    /// "2 of 5", "No matches", or nothing before anything is typed.
    pub fn count(&self) -> String {
        match (self.query.is_empty(), self.matches.len()) {
            (true, _) => String::new(),
            (false, 0) => "No matches".into(),
            (false, n) => format!("{} of {n}", self.active + 1),
        }
    }
}

/// Where a text is in the page: its row, then its cell (the block's own text first).
fn place(rows: &[Row], target: &TextTarget) -> Option<(usize, usize, usize)> {
    let row = rows.iter().position(|r| r.block.id == target.block)?;
    let (r, c) = target.cell.map_or((0, 0), |(r, c)| (r + 1, c));
    Some((row, r, c))
}

/// The page's texts as drawn last frame, in page order: blocks and table cells shown as text
/// (an equation or a quiz shows its rendering instead, a closed toggle hides what's in it).
pub fn texts<'a>(rows: &'a [Row], galleys: &HashMap<TextTarget, (Arc<Galley>, Pos2)>) -> Vec<(TextTarget, &'a str)> {
    let mut out = Vec::new();
    for row in rows {
        let block = TextTarget::block(&row.block.id);
        if galleys.contains_key(&block) {
            out.push((block, row.block.text.as_str()));
        }
        if row.block.kind == BlockType::Table {
            for (r, cells) in row.block.rows.iter().enumerate() {
                for (c, cell) in cells.iter().enumerate() {
                    let target = TextTarget::cell(&row.block.id, r, c);
                    if galleys.contains_key(&target) {
                        out.push((target, cell.as_str()));
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(query: &str, texts: &[(&str, &str)]) -> PageFind {
        let mut f = PageFind { query: query.into(), ..Default::default() };
        f.sync(texts.iter().map(|(id, t)| (TextTarget::block(id), *t)));
        f
    }

    #[test]
    fn matches_are_char_ranges_in_page_order_without_case() {
        let f = found("feynman", &[("a", "Richard Feynman"), ("b", "파인만 Feynman’s and FEYNMAN")]);
        let at: Vec<_> = f.matches.iter().map(|(t, r)| (t.block.as_str(), r.clone())).collect();
        assert_eq!(at, [("a", 8..15), ("b", 4..11), ("b", 18..25)], "chars, not bytes, after Korean");
        assert_eq!(f.count(), "1 of 3");
        assert_eq!(found("Feynman", &[("a", "feynman")]).matches.len(), 1);
        let mut exact = PageFind { query: "Feynman".into(), case_sensitive: true, ..Default::default() };
        exact.sync([(TextTarget::block("a"), "feynman Feynman")]);
        assert_eq!(exact.matches.len(), 1);
        assert_eq!(found("zzz", &[("a", "abc")]).count(), "No matches");
        assert_eq!(found("", &[("a", "abc")]).count(), "");
    }

    #[test]
    fn stepping_goes_round_and_the_active_match_stays_put_through_edits() {
        let mut f = found("ab", &[("a", "ab ab"), ("b", "ab")]);
        f.step(-1);
        assert_eq!((f.active, f.reveal), (2, true), "back from the first is the last");
        f.step(1);
        assert_eq!(f.active, 0);
        f.step(1);
        assert_eq!(f.in_target(&TextTarget::block("a")), [(0..2, false), (3..5, true)]);
        // A match added before it in another text: still the one looked at, further down the list.
        f.sync([(TextTarget::block("z"), "ab"), (TextTarget::block("a"), "ab ab!"), (TextTarget::block("b"), "ab")]);
        assert_eq!((f.active, f.active().map(|(t, r)| (t.block.clone(), r.clone()))), (2, Some(("a".into(), 3..5))));
        // It's gone: the same place in the list.
        f.sync([(TextTarget::block("a"), "ab"), (TextTarget::block("b"), "ab ab ab")]);
        assert_eq!(f.active, 2);
        f.sync([(TextTarget::block("a"), "x")]);
        assert_eq!((f.matches.len(), f.active), (0, 0));
    }
}
