//! Markdown to blocks, for pasting and importing.
//!
//! The inverse of [`super::markdown`] where it can be: `notes-page:` links become page
//! links again, `/api/assets/ID` images and files point at their upload, a quote starting
//! with an emoji becomes a callout, `$…$` / `$$…$$` become equations.

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use super::markdown::{PAGE_LINK_PREFIX, SUBPAGE_LINK_PREFIX};
use super::{BlockProps, BlockType, NewBlock};
use crate::rich::{Marks, RichText};

/// Asset id of an `/api/assets/ID` link target (relative or absolute).
fn asset_of(url: &str) -> Option<String> {
    let idx = url.find("/api/assets/")?;
    let id = &url[idx + "/api/assets/".len()..];
    let id: String = id.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    (!id.is_empty()).then_some(id)
}

/// First grapheme-ish emoji at the start of `s` followed by a space, e.g. "💡 tip".
fn leading_emoji(s: &str) -> Option<(String, usize)> {
    let first = s.chars().next()?;
    let is_emoji = |c: char| {
        let cp = c as u32;
        (0x1F000..=0x1FAFF).contains(&cp) || (0x2600..=0x27BF).contains(&cp) || (0x2B00..=0x2BFF).contains(&cp)
    };
    if !is_emoji(first) {
        return None;
    }
    // Take the emoji with its joiners and variation selectors.
    let mut end = 0;
    for (i, c) in s.char_indices() {
        let cp = c as u32;
        if i == 0 || c == '\u{200D}' || (0xFE00..=0xFE0F).contains(&cp) || (0x1F3FB..=0x1F3FF).contains(&cp) || is_emoji(c) && s[..i].ends_with('\u{200D}') {
            end = i + c.len_utf8();
        } else {
            break;
        }
    }
    let rest = &s[end..];
    rest.starts_with(' ').then(|| (s[..end].to_owned(), s[..end].chars().count() + 1))
}

#[derive(Default)]
struct Inline {
    text: RichText,
    marks: Vec<MarkFrame>,
    /// Image found in this paragraph: (url, caption).
    images: Vec<(String, String)>,
    image_caption: Option<String>,
    display_math: Option<String>,
}

#[derive(Clone)]
enum MarkFrame {
    Bold,
    Italic,
    Strike,
    Underline,
    Highlight(String),
    Link(String),
    Page(String),
}

impl Inline {
    fn marks(&self) -> Marks {
        let mut m = Marks::default();
        for f in &self.marks {
            match f {
                MarkFrame::Bold => m.bold = true,
                MarkFrame::Italic => m.italic = true,
                MarkFrame::Strike => m.strike = true,
                MarkFrame::Underline => m.underline = true,
                MarkFrame::Highlight(c) => m.highlight = Some(c.clone()),
                MarkFrame::Link(l) => m.link = Some(l.clone()),
                MarkFrame::Page(p) => m.page = Some(p.clone()),
            }
        }
        m
    }

    fn push(&mut self, s: &str) {
        if let Some(cap) = &mut self.image_caption {
            cap.push_str(s);
            return;
        }
        let m = self.marks();
        self.text.push_str(s, m);
    }
}

enum Frame {
    Root(Vec<NewBlock>),
    Quote(Vec<NewBlock>),
    List { ordered: bool },
    Item { kind: BlockType, checked: bool, text: Option<RichText>, children: Vec<NewBlock> },
    Table { rows: Vec<Vec<RichText>>, row: Vec<RichText> },
}

struct Builder {
    frames: Vec<Frame>,
    inline: Option<Inline>,
    code: Option<(String, String)>,
    heading: Option<u8>,
}

impl Builder {
    fn push_block(&mut self, block: NewBlock) {
        for frame in self.frames.iter_mut().rev() {
            match frame {
                Frame::Root(v) | Frame::Quote(v) => {
                    v.push(block);
                    return;
                }
                Frame::Item { text, children, .. } => {
                    // The item's first paragraph is its own text.
                    if text.is_none() && block.kind == BlockType::Paragraph && block.children.is_empty() {
                        *text = Some(block.text);
                    } else {
                        children.push(block);
                    }
                    return;
                }
                Frame::List { .. } | Frame::Table { .. } => continue,
            }
        }
    }

    fn start_inline(&mut self) {
        if self.inline.is_none() {
            self.inline = Some(Inline::default());
        }
    }

    /// Ends the current run of inline content as a paragraph (or heading, image, equation).
    fn finish_inline(&mut self) {
        let Some(inline) = self.inline.take() else { return };
        if let Some(level) = self.heading {
            self.push_block(NewBlock { props: BlockProps::heading(level), ..NewBlock::new(BlockType::Heading).with_text(inline.text.trimmed()) });
            return;
        }
        let text = inline.text;
        let blank = text.as_str().trim().is_empty();
        if let Some(latex) = inline.display_math
            && blank
        {
            self.push_block(NewBlock::new(BlockType::Equation).with_text(RichText::plain(latex.trim())));
            return;
        }
        // A paragraph holding only a sub-page placeholder link is a sub-page block.
        let segments: Vec<_> = text.segments().collect();
        if let [seg] = segments.as_slice()
            && let Some(link) = &seg.marks.link
            && let Some(page) = link.strip_prefix(SUBPAGE_LINK_PREFIX)
        {
            self.push_block(NewBlock::new(BlockType::Subpage).with_props(BlockProps::subpage(page)));
            return;
        }
        if !blank {
            self.push_block(NewBlock::paragraph(text));
        }
        for (url, caption) in inline.images {
            let mut props = BlockProps { caption, ..Default::default() };
            match asset_of(&url) {
                Some(id) => props.asset = id,
                None => props.url = url,
            }
            self.push_block(NewBlock::new(BlockType::Image).with_props(props));
        }
    }

    fn handle(&mut self, event: Event) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(t) => {
                if let Some((_, buf)) = &mut self.code {
                    buf.push_str(&t);
                } else {
                    self.start_inline();
                    self.inline.as_mut().expect("inline").push(&t);
                }
            }
            Event::Code(t) => {
                self.start_inline();
                let inline = self.inline.as_mut().expect("inline");
                let m = Marks { code: true, ..inline.marks() };
                inline.text.push_str(&t, m);
            }
            Event::InlineMath(t) => {
                self.start_inline();
                let inline = self.inline.as_mut().expect("inline");
                inline.text.push_str(&t, Marks { math: true, ..Default::default() });
            }
            Event::DisplayMath(t) => {
                self.start_inline();
                self.inline.as_mut().expect("inline").display_math = Some(t.to_string());
            }
            Event::Html(t) | Event::InlineHtml(t) if self.inline_tag(&t) => {}
            Event::Html(t) | Event::InlineHtml(t) => {
                // Kept as text.
                self.start_inline();
                self.inline.as_mut().expect("inline").push(t.trim_end_matches('\n'));
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some(inline) = &mut self.inline {
                    inline.push("\n");
                }
            }
            Event::Rule => {
                self.finish_inline();
                self.push_block(NewBlock::new(BlockType::Divider));
            }
            Event::TaskListMarker(checked) => {
                if let Some(Frame::Item { kind, checked: c, .. }) = self.frames.last_mut() {
                    *kind = BlockType::Todo;
                    *c = checked;
                }
            }
            Event::FootnoteReference(t) => {
                self.start_inline();
                self.inline.as_mut().expect("inline").push(&format!("[^{t}]"));
            }
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Paragraph => {
                self.finish_inline();
                self.start_inline();
            }
            Tag::Heading { level, .. } => {
                self.finish_inline();
                self.heading = Some(match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    _ => 3,
                });
                self.start_inline();
            }
            Tag::BlockQuote(_) => {
                self.finish_inline();
                self.frames.push(Frame::Quote(Vec::new()));
            }
            Tag::CodeBlock(kind) => {
                self.finish_inline();
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => info.split_whitespace().next().unwrap_or("").to_owned(),
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some((lang, String::new()));
            }
            Tag::List(start) => {
                self.finish_inline();
                self.frames.push(Frame::List { ordered: start.is_some() });
            }
            Tag::Item => {
                self.finish_inline();
                let ordered = matches!(self.frames.last(), Some(Frame::List { ordered: true }));
                let kind = if ordered { BlockType::Numbered } else { BlockType::Bullet };
                self.frames.push(Frame::Item { kind, checked: false, text: None, children: Vec::new() });
            }
            Tag::Table(_) => {
                self.finish_inline();
                self.frames.push(Frame::Table { rows: Vec::new(), row: Vec::new() });
            }
            Tag::TableHead | Tag::TableRow => {}
            Tag::TableCell => self.inline = Some(Inline::default()),
            Tag::Emphasis => self.mark(MarkFrame::Italic),
            Tag::Strong => self.mark(MarkFrame::Bold),
            Tag::Strikethrough => self.mark(MarkFrame::Strike),
            Tag::Link { dest_url, .. } => {
                let frame = match dest_url.strip_prefix(PAGE_LINK_PREFIX) {
                    Some(page) => MarkFrame::Page(page.to_owned()),
                    None => MarkFrame::Link(dest_url.to_string()),
                };
                self.mark(frame);
            }
            Tag::Image { dest_url, .. } => {
                self.start_inline();
                let inline = self.inline.as_mut().expect("inline");
                inline.images.push((dest_url.to_string(), String::new()));
                inline.image_caption = Some(String::new());
            }
            _ => {}
        }
    }

    /// The inline tags exporters write for what Markdown lacks: `<u>`, `<mark>` (Obsidian's
    /// `==highlight==`), `<s>`/`<del>` and `<br>`. Returns whether `tag` was one.
    fn inline_tag(&mut self, tag: &str) -> bool {
        let t = tag.trim().to_ascii_lowercase();
        let name: String = t.trim_start_matches(['<', '/']).chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        let frame = match name.as_str() {
            "u" | "ins" => MarkFrame::Underline,
            "mark" => MarkFrame::Highlight("yellow".into()),
            "s" | "del" | "strike" => MarkFrame::Strike,
            "br" => {
                self.start_inline();
                self.inline.as_mut().expect("inline").push("\n");
                return true;
            }
            _ => return false,
        };
        if t.starts_with("</") {
            if let Some(inline) = &mut self.inline
                && let Some(i) = inline.marks.iter().rposition(|f| std::mem::discriminant(f) == std::mem::discriminant(&frame))
            {
                inline.marks.remove(i);
            }
        } else {
            self.mark(frame);
        }
        true
    }

    fn mark(&mut self, frame: MarkFrame) {
        self.start_inline();
        self.inline.as_mut().expect("inline").marks.push(frame);
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => self.finish_inline(),
            TagEnd::Heading(_) => {
                self.finish_inline();
                self.heading = None;
            }
            TagEnd::BlockQuote(_) => {
                self.finish_inline();
                let Some(Frame::Quote(blocks)) = self.frames.pop() else { return };
                let mut text = RichText::new();
                let mut rest = Vec::new();
                for b in blocks {
                    if b.kind == BlockType::Paragraph && rest.is_empty() {
                        if !text.is_empty() {
                            text.push_str("\n", Marks::default());
                        }
                        text.append(&b.text);
                    } else {
                        rest.push(b);
                    }
                }
                let block = match leading_emoji(text.as_str()) {
                    Some((emoji, skip)) => {
                        let body = text.slice(skip..text.char_len());
                        NewBlock::new(BlockType::Callout).with_text(body).with_props(BlockProps { emoji, ..Default::default() })
                    }
                    None => NewBlock::new(BlockType::Quote).with_text(text),
                };
                self.push_block(block.with_children(rest));
            }
            TagEnd::CodeBlock => {
                if let Some((lang, mut text)) = self.code.take() {
                    if text.ends_with('\n') {
                        text.pop();
                    }
                    if lang == "quiz" {
                        self.push_block(NewBlock::new(BlockType::Quiz).with_text(RichText::plain(&text)));
                        return;
                    }
                    let props = BlockProps { language: lang, ..Default::default() };
                    self.push_block(NewBlock::new(BlockType::Code).with_text(RichText::plain(&text)).with_props(props));
                }
            }
            TagEnd::List(_) => {
                self.finish_inline();
                self.frames.pop();
            }
            TagEnd::Item => {
                self.finish_inline();
                if let Some(Frame::Item { kind, checked, text, children }) = self.frames.pop() {
                    let mut block = NewBlock::new(kind).with_text(text.unwrap_or_default()).with_children(children);
                    block.props.checked = checked;
                    self.push_block(block);
                }
            }
            TagEnd::TableCell => {
                let cell = self.inline.take().map(|i| i.text).unwrap_or_default();
                if let Some(Frame::Table { row, .. }) = self.frames.last_mut() {
                    row.push(cell);
                }
            }
            TagEnd::TableHead | TagEnd::TableRow => {
                if let Some(Frame::Table { rows, row }) = self.frames.last_mut() {
                    rows.push(std::mem::take(row));
                }
            }
            TagEnd::Table => {
                if let Some(Frame::Table { rows, .. }) = self.frames.pop() {
                    let mut block = NewBlock::table(rows.len(), rows.iter().map(Vec::len).max().unwrap_or(1));
                    block.rows = rows;
                    let cols = block.rows.iter().map(Vec::len).max().unwrap_or(1);
                    for r in &mut block.rows {
                        r.resize(cols, RichText::new());
                    }
                    self.push_block(block);
                }
            }
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link => {
                if let Some(inline) = &mut self.inline {
                    inline.marks.pop();
                }
            }
            TagEnd::Image => {
                if let Some(inline) = &mut self.inline
                    && let Some(cap) = inline.image_caption.take()
                    && let Some(last) = inline.images.last_mut()
                {
                    last.1 = cap;
                }
            }
            _ => {}
        }
    }
}

/// Parses Markdown into blocks.
pub fn markdown_to_blocks(md: &str) -> Vec<NewBlock> {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);
    opts.insert(Options::ENABLE_MATH);
    let mut b = Builder { frames: vec![Frame::Root(Vec::new())], inline: None, code: None, heading: None };
    for event in Parser::new_ext(md, opts) {
        b.handle(event);
    }
    b.finish_inline();
    while b.frames.len() > 1 {
        // Unbalanced input can't happen with pulldown-cmark, but never lose content.
        b.end(TagEnd::Item);
        b.frames.pop();
    }
    match b.frames.pop() {
        Some(Frame::Root(blocks)) => blocks,
        _ => Vec::new(),
    }
}

/// Plain pasted text: one paragraph per line (empty lines dropped).
pub fn plain_to_blocks(text: &str) -> Vec<NewBlock> {
    text.lines().filter(|l| !l.trim().is_empty()).map(|l| NewBlock::paragraph(RichText::plain(l.trim_end()))).collect()
}

/// Whether pasted text looks like Markdown (lists, headings, fences, emphasis…).
pub fn looks_like_markdown(text: &str) -> bool {
    text.lines().any(|l| {
        let t = l.trim_start();
        t.starts_with("# ")
            || t.starts_with("## ")
            || t.starts_with("### ")
            || t.starts_with("- ")
            || t.starts_with("* ")
            || t.starts_with("> ")
            || t.starts_with("```")
            || t.starts_with("| ")
            || t.starts_with("[ ] ")
            || t.split_once(". ").is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    }) || text.contains("**")
        || text.contains("](")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::markdown::blocks_to_markdown;
    use crate::doc::{Block, BlockDoc, Placement, ROOT};
    use yrs::{Doc, Transact};

    fn round_trip(md: &str) -> String {
        let doc = Doc::new();
        let bd = BlockDoc::new(&doc);
        let mut txn = doc.transact_mut();
        bd.insert_many(&mut txn, &markdown_to_blocks(md), &Placement::End(ROOT.into()));
        let view = bd.read(&txn);
        blocks_to_markdown(&view.blocks)
    }

    fn kinds(blocks: &[NewBlock]) -> Vec<BlockType> {
        blocks.iter().map(|b| b.kind).collect()
    }

    #[test]
    fn parses_block_types() {
        let blocks = markdown_to_blocks(
            "# Title\n\ntext **bold**\n\n- a\n- [x] done\n\n1. one\n\n> quote\n\n> 💡 tip\n\n```rust\nfn x() {}\n```\n\n---\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n\n$$\nx^2\n$$\n",
        );
        assert_eq!(
            kinds(&blocks),
            vec![
                BlockType::Heading,
                BlockType::Paragraph,
                BlockType::Bullet,
                BlockType::Todo,
                BlockType::Numbered,
                BlockType::Quote,
                BlockType::Callout,
                BlockType::Code,
                BlockType::Divider,
                BlockType::Table,
                BlockType::Equation,
            ]
        );
        assert!(blocks[3].props.checked);
        assert_eq!(blocks[6].props.emoji, "💡");
        assert_eq!(blocks[6].text.as_str(), "tip");
        assert_eq!(blocks[7].props.language, "rust");
        assert_eq!(blocks[9].rows.len(), 2);
    }

    #[test]
    fn round_trips_export() {
        let md = "## Heading\n\nSome **bold** and *it* `code` [link](https://e.com)\n\n- a\n  - nested\n- b\n1. one\n2. two\n- [ ] todo\n\n> 🔥 hot\n\n```js\nlet x = 1\n```\n\n---\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n\n![cap](/api/assets/abc-123)\n\nsee [page](notes-page:11111111-2222-3333-4444-555555555555)\n\n$$\nE=mc^2\n$$\n";
        assert_eq!(round_trip(md), md);
    }

    #[test]
    fn nested_items_and_images() {
        let blocks = markdown_to_blocks("- parent\n  - child\n\n![x](https://e.com/i.png)\n");
        assert_eq!(blocks[0].children[0].text.as_str(), "child");
        assert_eq!(blocks[1].kind, BlockType::Image);
        assert_eq!(blocks[1].props.url, "https://e.com/i.png");
        assert_eq!(blocks[1].props.caption, "x");
        let _ = Block::new(BlockType::Paragraph);
    }

    #[test]
    fn inline_html_marks() {
        let blocks = markdown_to_blocks("a <u>under</u> <mark>hot</mark> <del>gone</del><br>next\n");
        let segs: Vec<(String, Marks)> = blocks[0].text.segments().map(|s| (s.text.to_owned(), s.marks.clone())).collect();
        assert_eq!(blocks[0].text.as_str(), "a under hot gone\nnext");
        assert!(segs.iter().any(|(t, m)| t == "under" && m.underline));
        assert!(segs.iter().any(|(t, m)| t == "hot" && m.highlight.as_deref() == Some("yellow")));
        assert!(segs.iter().any(|(t, m)| t == "gone" && m.strike));
        assert!(segs.iter().any(|(t, m)| t.ends_with("next") && m.is_plain()));
    }

    #[test]
    fn markdown_detection() {
        assert!(looks_like_markdown("- a\n- b"));
        assert!(!looks_like_markdown("just\nlines"));
        assert_eq!(plain_to_blocks("a\n\nb\n").len(), 2);
    }
}
