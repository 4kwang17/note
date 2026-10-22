//! Blocks to Markdown (lossy): text colours, highlights and
//! underline are dropped; callouts become quotes; toggles become list items.
//!
//! Page links and sub-page blocks are written as placeholder links
//! (`[page](notes-page:ID)`, `[subpage](notes-subpage:ID)`) that the exporter rewrites to
//! relative file links. Uploaded files are linked as `/api/assets/ID`.

use super::{Block, BlockType};
use crate::rich::{Marks, RichText};

pub const PAGE_LINK_PREFIX: &str = "notes-page:";
pub const SUBPAGE_LINK_PREFIX: &str = "notes-subpage:";

/// Link target of an uploaded file inside exported Markdown.
pub fn asset_url(asset_id: &str) -> String {
    format!("/api/assets/{asset_id}")
}

/// Percent-encodes what would end a Markdown link target early.
fn encode_target(url: &str) -> String {
    let mut out = String::with_capacity(url.len());
    for c in url.chars() {
        match c {
            ' ' => out.push_str("%20"),
            '(' => out.push_str("%28"),
            ')' => out.push_str("%29"),
            '<' => out.push_str("%3C"),
            '>' => out.push_str("%3E"),
            _ => out.push(c),
        }
    }
    out
}

/// Escapes `[`, `]` and `\` in link text and collapses whitespace.
pub fn escape_link_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last_space = false;
    for c in s.chars() {
        if c.is_whitespace() {
            if !last_space {
                out.push(' ');
            }
            last_space = true;
            continue;
        }
        last_space = false;
        if matches!(c, '[' | ']' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn is_word(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_alphanumeric())
}

/// Escapes inline Markdown syntax in plain text.
fn escape_text(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    for (i, &c) in chars.iter().enumerate() {
        let prev = if i > 0 { Some(chars[i - 1]) } else { None };
        let next = chars.get(i + 1).copied();
        match c {
            '\\' | '*' | '`' | '[' | ']' | '<' => {
                out.push('\\');
                out.push(c);
            }
            // `_` only matters at word edges (snake_case stays readable).
            '_' if !(is_word(prev) && is_word(next)) => out.push_str("\\_"),
            '~' if next == Some('~') || prev == Some('~') => out.push_str("\\~"),
            '$' => out.push_str("\\$"),
            _ => out.push(c),
        }
    }
    out
}

/// Escapes what would make the start of a line a block marker.
fn escape_line_start(line: &str) -> String {
    let trimmed = line.trim_start();
    let indent = &line[..line.len() - trimmed.len()];
    let mut chars = trimmed.chars();
    let first = chars.next();
    let rest: String = chars.collect();
    match first {
        Some('#') | Some('>') => format!("{indent}\\{trimmed}"),
        Some('-') | Some('+') | Some('=') if rest.is_empty() || rest.starts_with(' ') || rest.chars().all(|c| c == '-' || c == '=') => {
            format!("{indent}\\{trimmed}")
        }
        Some(d) if d.is_ascii_digit() => {
            // `1. ` / `1) ` would start an ordered list.
            let digits: String = trimmed.chars().take_while(|c| c.is_ascii_digit()).collect();
            let after = &trimmed[digits.len()..];
            if (after.starts_with(". ") || after.starts_with(") ") || after == "." || after == ")") && digits.len() <= 9 {
                format!("{indent}{digits}\\{after}")
            } else {
                line.to_owned()
            }
        }
        _ => line.to_owned(),
    }
}

fn code_span(text: &str) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest + 1);
    if text.starts_with('`') || text.ends_with('`') || (text.starts_with(' ') && text.ends_with(' ') && !text.trim().is_empty()) {
        format!("{fence} {text} {fence}")
    } else {
        format!("{fence}{text}{fence}")
    }
}

#[derive(Clone, PartialEq, Eq)]
enum Delim {
    Link(String),
    Bold,
    Italic,
    Strike,
}

impl Delim {
    fn open(&self) -> &'static str {
        match self {
            Delim::Link(_) => "[",
            Delim::Bold => "**",
            Delim::Italic => "*",
            Delim::Strike => "~~",
        }
    }

    fn close(&self) -> String {
        match self {
            Delim::Link(href) => format!("]({})", encode_target(href)),
            Delim::Bold => "**".into(),
            Delim::Italic => "*".into(),
            Delim::Strike => "~~".into(),
        }
    }
}

fn wanted(m: &Marks) -> Vec<Delim> {
    let mut d = Vec::new();
    if let Some(href) = &m.link {
        d.push(Delim::Link(href.clone()));
    }
    if m.bold {
        d.push(Delim::Bold);
    }
    if m.italic {
        d.push(Delim::Italic);
    }
    if m.strike {
        d.push(Delim::Strike);
    }
    d
}

/// Inline Markdown for formatted text. Newlines (soft breaks) become hard breaks.
pub fn inline_markdown(text: &RichText) -> String {
    // Split edge whitespace off formatted runs: `**a **` would not close.
    let mut pieces: Vec<(String, Marks)> = Vec::new();
    for seg in text.segments() {
        let m = seg.marks;
        let plainish = wanted(m).is_empty() || m.code || m.math || m.page.is_some();
        if plainish {
            pieces.push((seg.text.to_owned(), m.clone()));
            continue;
        }
        let trimmed_start = seg.text.trim_start();
        let lead = &seg.text[..seg.text.len() - trimmed_start.len()];
        let core = trimmed_start.trim_end();
        let trail = &trimmed_start[core.len()..];
        if !lead.is_empty() {
            pieces.push((lead.to_owned(), Marks::default()));
        }
        if !core.is_empty() {
            pieces.push((core.to_owned(), m.clone()));
        }
        if !trail.is_empty() {
            pieces.push((trail.to_owned(), Marks::default()));
        }
    }

    let mut out = String::new();
    let mut active: Vec<Delim> = Vec::new();
    for (text, m) in &pieces {
        let want = if m.page.is_some() { Vec::new() } else { wanted(m) };
        let keep = active.iter().zip(want.iter()).take_while(|(a, w)| a == w).count();
        while active.len() > keep {
            out.push_str(&active.pop().expect("active").close());
        }
        for d in &want[keep..] {
            out.push_str(d.open());
            active.push(d.clone());
        }
        if let Some(page) = &m.page {
            out.push_str(&format!("[page]({PAGE_LINK_PREFIX}{page})"));
        } else if m.math {
            out.push_str(&format!("${}$", text.trim()));
        } else if m.code {
            out.push_str(&code_span(text));
        } else {
            out.push_str(&escape_text(text));
        }
    }
    while let Some(d) = active.pop() {
        out.push_str(&d.close());
    }
    // Soft breaks inside a block.
    out.replace('\n', "\\\n")
}

/// Prefixes every line after the first with `indent` (continuation lines of an item).
fn indent_continuation(text: &str, indent: &str) -> String {
    let mut lines = text.split('\n');
    let mut out = lines.next().unwrap_or("").to_owned();
    for l in lines {
        out.push('\n');
        if !l.is_empty() {
            out.push_str(indent);
        }
        out.push_str(l);
    }
    out
}

fn first_line_escaped(md: &str) -> String {
    let mut lines = md.splitn(2, '\n');
    let first = escape_line_start(lines.next().unwrap_or(""));
    match lines.next() {
        Some(rest) => format!("{first}\n{rest}"),
        None => first,
    }
}

fn table_cell(cell: &RichText) -> String {
    inline_markdown(cell).replace("\\\n", " ").replace('|', "\\|")
}

fn table_markdown(b: &Block) -> String {
    let cols = b.columns().max(1);
    let mut rows: Vec<Vec<String>> = b
        .rows
        .iter()
        .map(|r| {
            let mut cells: Vec<String> = r.iter().map(table_cell).collect();
            cells.resize(cols, String::new());
            cells
        })
        .collect();
    if rows.is_empty() {
        rows.push(vec![String::new(); cols]);
    }
    let join = |cells: &[String]| format!("| {} |", cells.join(" | "));
    let mut lines = vec![join(&rows[0]), join(&vec!["---".to_string(); cols])];
    for r in &rows[1..] {
        lines.push(join(r));
    }
    lines.join("\n")
}

fn fenced(text: &str, info: &str) -> String {
    let longest = text
        .lines()
        .map(|l| l.trim_start().chars().take_while(|c| *c == '`').count())
        .max()
        .unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}{info}\n{text}\n{fence}")
}

fn media_markdown(b: &Block) -> String {
    let url = if !b.props.asset.is_empty() { asset_url(&b.props.asset) } else { b.props.url.trim().to_owned() };
    if url.is_empty() {
        return String::new();
    }
    match b.kind {
        BlockType::Image => format!("![{}]({})", escape_link_text(&b.props.caption), encode_target(&url)),
        _ => {
            let name = if b.props.name.is_empty() { url.clone() } else { b.props.name.clone() };
            format!("[{}]({})", escape_link_text(&name), encode_target(&url))
        }
    }
}

/// Markdown for one block without its children; `None` for an empty paragraph.
fn block_line(b: &Block, number: usize) -> Option<(String, String)> {
    // Returns (markdown, continuation indent for children/extra lines).
    let inline = || first_line_escaped(&inline_markdown(&b.text));
    let md = match b.kind {
        BlockType::Paragraph => {
            if b.text.as_str().trim().is_empty() {
                return None;
            }
            (inline(), String::new())
        }
        BlockType::Heading => (format!("{} {}", "#".repeat(b.props.level.clamp(1, 3) as usize), inline_markdown(&b.text).replace("\\\n", " ")), String::new()),
        BlockType::Bullet | BlockType::Toggle => {
            (format!("- {}", indent_continuation(&inline_markdown(&b.text), "  ")), "  ".into())
        }
        BlockType::Numbered => {
            let marker = format!("{number}. ");
            let indent = " ".repeat(marker.len());
            (format!("{marker}{}", indent_continuation(&inline_markdown(&b.text), &indent)), indent)
        }
        BlockType::Todo => {
            let mark = if b.props.checked { "x" } else { " " };
            (format!("- [{mark}] {}", indent_continuation(&inline_markdown(&b.text), "  ")), "  ".into())
        }
        BlockType::Quote => {
            let body = inline_markdown(&b.text);
            (body.split('\n').map(|l| format!("> {l}").trim_end().to_owned()).collect::<Vec<_>>().join("\n"), String::new())
        }
        BlockType::Callout => {
            let emoji = if b.props.emoji.is_empty() { "💡" } else { &b.props.emoji };
            let body = inline_markdown(&b.text);
            let mut lines = body.split('\n');
            let mut out = format!("> {emoji} {}", lines.next().unwrap_or("")).trim_end().to_owned();
            for l in lines {
                out.push_str(format!("\n> {l}").trim_end());
            }
            (out, String::new())
        }
        BlockType::Code => (fenced(b.text.as_str(), &b.props.language), String::new()),
        // The question as the study site writes it, in a fence other apps show as text.
        BlockType::Quiz => {
            if b.text.as_str().trim().is_empty() {
                return None;
            }
            (fenced(b.text.as_str(), "quiz"), String::new())
        }
        BlockType::Equation => {
            if b.text.as_str().trim().is_empty() {
                return None;
            }
            (format!("$$\n{}\n$$", b.text.as_str().trim()), String::new())
        }
        BlockType::Divider => ("---".into(), String::new()),
        BlockType::Image | BlockType::File => {
            let md = media_markdown(b);
            if md.is_empty() {
                return None;
            }
            (md, String::new())
        }
        BlockType::Table => (table_markdown(b), String::new()),
        BlockType::Subpage => {
            if b.props.page.is_empty() {
                return None;
            }
            (format!("[subpage]({SUBPAGE_LINK_PREFIX}{})", b.props.page), String::new())
        }
    };
    Some(md)
}

fn indent_block(md: &str, indent: &str) -> String {
    md.split('\n')
        .map(|l| if l.is_empty() { String::new() } else { format!("{indent}{l}") })
        .collect::<Vec<_>>()
        .join("\n")
}

fn is_list(kind: BlockType) -> bool {
    kind.is_list()
}

/// Renders sibling blocks; list items of one list are kept together (a tight list).
fn render_list(blocks: &[Block], out: &mut Vec<String>) {
    let mut number = 0;
    let mut prev_kind: Option<BlockType> = None;
    for b in blocks {
        number = if b.kind == BlockType::Numbered {
            if prev_kind == Some(BlockType::Numbered) { number + 1 } else { 1 }
        } else {
            0
        };
        let line = block_line(b, number);
        let tight_with_prev = prev_kind.is_some_and(is_list) && is_list(b.kind) && line.is_some();
        prev_kind = Some(b.kind);
        let Some((md, child_indent)) = line else {
            // An empty paragraph ends a list but adds nothing.
            prev_kind = None;
            render_children(b, "", out, false);
            continue;
        };
        if tight_with_prev && let Some(last) = out.last_mut() {
            last.push('\n');
            last.push_str(&md);
        } else {
            out.push(md);
        }
        render_children(b, &child_indent, out, is_list(b.kind));
    }
}

fn render_children(b: &Block, indent: &str, out: &mut Vec<String>, nested_in_item: bool) {
    if b.children.is_empty() {
        return;
    }
    let mut child_out = Vec::new();
    render_list(&b.children, &mut child_out);
    if nested_in_item && let Some(last) = out.last_mut() {
        // Children of a list item belong to it: indent them under the item.
        for (i, chunk) in child_out.iter().enumerate() {
            let tight = i == 0 && b.children.first().is_some_and(|c| is_list(c.kind));
            last.push_str(if tight { "\n" } else { "\n\n" });
            last.push_str(&indent_block(chunk, indent));
        }
        return;
    }
    out.extend(child_out.into_iter().map(|c| indent_block(&c, indent)));
}

/// Markdown for a page body. Ends with a newline unless empty.
pub fn blocks_to_markdown(blocks: &[Block]) -> String {
    let mut chunks = Vec::new();
    render_list(blocks, &mut chunks);
    let text = chunks.join("\n\n");
    let text = text.trim_end();
    if text.is_empty() { String::new() } else { format!("{text}\n") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::BlockProps;
    use crate::rich::MarkPatch;

    fn block(kind: BlockType, text: &str) -> Block {
        Block { text: RichText::plain(text), ..Block::new(kind) }
    }

    #[test]
    fn inline_formatting() {
        let mut t = RichText::plain("bold and italic code link");
        t.format(0..4, &MarkPatch::Bold(true));
        t.format(9..15, &MarkPatch::Italic(true));
        t.format(16..20, &MarkPatch::Code(true));
        t.format(21..25, &MarkPatch::Link(Some("https://e.com/a b".into())));
        assert_eq!(inline_markdown(&t), "**bold** and *italic* `code` [link](https://e.com/a%20b)");
    }

    #[test]
    fn edge_whitespace_moves_outside_delimiters() {
        let mut t = RichText::plain("a bold b");
        t.format(1..7, &MarkPatch::Bold(true));
        assert_eq!(inline_markdown(&t), "a **bold** b");
    }

    #[test]
    fn nested_marks_share_delimiters() {
        let mut t = RichText::plain("abc");
        t.format(0..3, &MarkPatch::Bold(true));
        t.format(1..2, &MarkPatch::Italic(true));
        assert_eq!(inline_markdown(&t), "**a*b*c**");
    }

    #[test]
    fn escapes() {
        assert_eq!(inline_markdown(&RichText::plain("2*3 [x] snake_case _y_")), "2\\*3 \\[x\\] snake_case \\_y\\_");
        let b = block(BlockType::Paragraph, "# not a heading");
        assert_eq!(blocks_to_markdown(&[b]), "\\# not a heading\n");
    }

    #[test]
    fn page_links_and_math() {
        let mut t = RichText::plain("see Other and x^2");
        t.format(4..9, &MarkPatch::Page(Some("11111111-2222-3333-4444-555555555555".into())));
        t.format(14..17, &MarkPatch::Math(true));
        assert_eq!(inline_markdown(&t), "see [page](notes-page:11111111-2222-3333-4444-555555555555) and $x^2$");
    }

    #[test]
    fn block_mapping() {
        let mut todo = block(BlockType::Todo, "done");
        todo.props.checked = true;
        let mut heading = block(BlockType::Heading, "Title");
        heading.props.level = 2;
        let mut code = block(BlockType::Code, "fn main() {}");
        code.props.language = "rust".into();
        let mut callout = block(BlockType::Callout, "tip");
        callout.props.emoji = "🔥".into();
        let mut img = Block::new(BlockType::Image);
        img.props = BlockProps { asset: "abc".into(), caption: "a [pic]".into(), ..Default::default() };
        let blocks = vec![
            heading,
            block(BlockType::Paragraph, "text"),
            block(BlockType::Bullet, "one"),
            block(BlockType::Bullet, "two"),
            block(BlockType::Numbered, "first"),
            block(BlockType::Numbered, "second"),
            todo,
            block(BlockType::Quote, "quoted"),
            callout,
            code,
            Block::new(BlockType::Divider),
            img,
        ];
        assert_eq!(
            blocks_to_markdown(&blocks),
            "## Title\n\ntext\n\n- one\n- two\n1. first\n2. second\n- [x] done\n\n> quoted\n\n> 🔥 tip\n\n```rust\nfn main() {}\n```\n\n---\n\n![a \\[pic\\]](/api/assets/abc)\n"
        );
    }

    #[test]
    fn nested_lists() {
        let mut parent = block(BlockType::Bullet, "parent");
        parent.children = vec![block(BlockType::Bullet, "child"), block(BlockType::Numbered, "n")];
        let mut num = block(BlockType::Numbered, "top");
        num.children = vec![block(BlockType::Paragraph, "para under item")];
        assert_eq!(
            blocks_to_markdown(&[parent, num]),
            "- parent\n  - child\n  1. n\n1. top\n\n   para under item\n"
        );
    }

    #[test]
    fn tables() {
        let mut t = Block::new(BlockType::Table);
        t.rows = vec![
            vec![RichText::plain("a"), RichText::plain("b|c")],
            vec![RichText::plain("1"), RichText::plain("")],
        ];
        assert_eq!(blocks_to_markdown(&[t]), "| a | b\\|c |\n| --- | --- |\n| 1 |  |\n");
    }

    #[test]
    fn quizzes_are_quiz_fences_and_read_back() {
        let src = "[mcq]\nWhat does this print?\n\n```python\nprint(2)\n```\n\n- [ ] one\n- [x] two\n\nExplanation: Two, as written.";
        let md = blocks_to_markdown(&[block(BlockType::Quiz, src)]);
        assert_eq!(md, format!("````quiz\n{src}\n````\n"));
        let back = crate::doc::parse::markdown_to_blocks(&md);
        assert_eq!(back.len(), 1);
        assert_eq!((back[0].kind, back[0].text.as_str()), (BlockType::Quiz, src));
        assert_eq!(blocks_to_markdown(&[block(BlockType::Quiz, " ")]), "", "an empty quiz writes nothing");
    }

    #[test]
    fn soft_breaks_and_fences() {
        let b = block(BlockType::Paragraph, "line1\nline2");
        assert_eq!(blocks_to_markdown(&[b]), "line1\\\nline2\n");
        let c = block(BlockType::Code, "```inner```");
        assert_eq!(blocks_to_markdown(&[c]), "````\n```inner```\n````\n");
    }
}
