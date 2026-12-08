//! Blocks to HTML, for a page hosted on the local network and read in a browser (the server's
//! `hosted` module). Read-only: to-dos show their state, toggles fold as `<details>`, a quiz keeps
//! its answer behind **Show answer**, equations are readable Unicode ([`crate::math`]). Only
//! `http`, `https` and `mailto` links are kept; every text is escaped, and class names come from
//! fixed lists, so nothing in a page can add markup or script.

use super::{Block, BlockType, CALLOUT_COLORS, CALLOUT_DEFAULT};
use crate::rich::{Marks, RichText, TEXT_COLORS};

/// A page a link or sub-page block points to, as the reader can open it.
#[derive(Clone, Debug, PartialEq)]
pub struct PageRef {
    pub href: String,
    pub title: String,
    pub icon: Option<String>,
}

/// Where pages and files are, for the one rendering.
pub trait Links {
    /// A page by id; `None` when the reader can't open it (outside what's hosted, or gone):
    /// a link to it stays text, a sub-page block is left out.
    fn page(&self, id: &str) -> Option<PageRef>;
    /// The address of an uploaded file.
    fn asset(&self, id: &str) -> String;
    /// Attributes for a block's element: none here; the hosted view marks each block with its id
    /// so reading aloud can show where it is.
    fn block_attrs(&self, _block: &Block) -> String {
        String::new()
    }
}

/// Escapes text for HTML content and attribute values.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// Escaped text with its line breaks.
fn lines(s: &str) -> String {
    escape(s).replace('\n', "<br>")
}

/// A link target safe to put in a page: web and mail addresses only.
pub fn safe_url(url: &str) -> Option<&str> {
    let url = url.trim();
    let lower = url.to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:")).then_some(url)
}

/// A page's icon as text: an emoji, or nothing for a symbol (the browser has no symbol font).
pub fn icon_text(icon: Option<&str>) -> String {
    crate::icons::emoji_of(icon).map(escape).unwrap_or_default()
}

/// Inline HTML for formatted text.
pub fn inline_html(text: &RichText, links: &dyn Links) -> String {
    let mut out = String::new();
    for seg in text.segments() {
        out.push_str(&segment(seg.text, seg.marks, links));
    }
    out
}

fn segment(text: &str, m: &Marks, links: &dyn Links) -> String {
    let mut html = if m.math { format!("<span class=\"math\">{}</span>", escape(&crate::math::latex_to_unicode(text))) } else { lines(text) };
    if m.code && !m.math {
        html = format!("<code>{html}</code>");
    }
    for (on, tag) in [(m.strike, "s"), (m.underline, "u"), (m.italic, "em"), (m.bold, "strong")] {
        if on {
            html = format!("<{tag}>{html}</{tag}>");
        }
    }
    if let Some(color) = m.color.as_deref().filter(|c| TEXT_COLORS.contains(c)) {
        html = format!("<span class=\"c-{color}\">{html}</span>");
    }
    if let Some(color) = m.highlight.as_deref().filter(|c| TEXT_COLORS.contains(c)) {
        html = format!("<span class=\"h-{color}\">{html}</span>");
    }
    if let Some(page) = &m.page {
        return match links.page(page) {
            Some(target) => format!("<a class=\"page-link\" href=\"{}\">{html}</a>", escape(&target.href)),
            None => format!("<span class=\"page-link\">{html}</span>"),
        };
    }
    if let Some(url) = m.link.as_deref().and_then(safe_url) {
        html = format!("<a href=\"{}\" target=\"_blank\" rel=\"noopener noreferrer\">{html}</a>", escape(url));
    }
    html
}

/// HTML for a page body.
pub fn blocks_to_html(blocks: &[Block], links: &dyn Links) -> String {
    let mut out = String::new();
    render_list(blocks, links, &mut out);
    out
}

/// The list a block goes in when it sits beside others of its kind.
fn list_tag(kind: BlockType) -> Option<&'static str> {
    match kind {
        BlockType::Bullet => Some("<ul>"),
        BlockType::Numbered => Some("<ol>"),
        BlockType::Todo => Some("<ul class=\"todo\">"),
        _ => None,
    }
}

fn indent_style(b: &Block) -> String {
    if b.props.indent == 0 { String::new() } else { format!(" style=\"margin-left:{}em\"", f32::from(b.props.indent.min(super::MAX_INDENT)) * 1.6) }
}

fn render_list(blocks: &[Block], links: &dyn Links, out: &mut String) {
    let mut i = 0;
    while i < blocks.len() {
        let Some(open) = list_tag(blocks[i].kind) else {
            render_block(&blocks[i], links, out);
            i += 1;
            continue;
        };
        let kind = blocks[i].kind;
        out.push_str(open);
        while i < blocks.len() && blocks[i].kind == kind {
            let b = &blocks[i];
            let class = if kind == BlockType::Todo && b.props.checked { " class=\"checked\"" } else { "" };
            out.push_str(&format!("<li{class}{}{}>", indent_style(b), links.block_attrs(b)));
            if kind == BlockType::Todo {
                // No space after the box: a checked item's line-through would run under it.
                out.push_str(if b.props.checked { "<span class=\"box\">☑</span>" } else { "<span class=\"box\">☐</span>" });
            }
            out.push_str(&inline_html(&b.text, links));
            render_list(&b.children, links, out);
            out.push_str("</li>");
            i += 1;
        }
        out.push_str(if kind == BlockType::Numbered { "</ol>" } else { "</ul>" });
    }
}

fn children(b: &Block, links: &dyn Links, out: &mut String) {
    if !b.children.is_empty() {
        out.push_str("<div class=\"children\">");
        render_list(&b.children, links, out);
        out.push_str("</div>");
    }
}

fn render_block(b: &Block, links: &dyn Links, out: &mut String) {
    let style = format!("{}{}", indent_style(b), links.block_attrs(b));
    match b.kind {
        BlockType::Paragraph | BlockType::Bullet | BlockType::Numbered | BlockType::Todo => {
            if b.text.is_empty() {
                out.push_str(&format!("<p class=\"blank\"{style}></p>"));
            } else {
                out.push_str(&format!("<p{style}>{}</p>", inline_html(&b.text, links)));
            }
            children(b, links, out);
        }
        BlockType::Heading => {
            // The page's title is the `h1`.
            let tag = format!("h{}", b.props.level.clamp(1, 3) + 1);
            out.push_str(&format!("<{tag}{style}>{}</{tag}>", inline_html(&b.text, links)));
            children(b, links, out);
        }
        BlockType::Toggle => {
            out.push_str(&format!("<details class=\"toggle\"{style}><summary>{}</summary>", inline_html(&b.text, links)));
            render_list(&b.children, links, out);
            out.push_str("</details>");
        }
        BlockType::Quote => {
            out.push_str(&format!("<blockquote{style}>{}", inline_html(&b.text, links)));
            children(b, links, out);
            out.push_str("</blockquote>");
        }
        BlockType::Code => {
            let lang = b.props.language.trim();
            let label = if lang.is_empty() { String::new() } else { format!("<span class=\"lang\">{}</span>", escape(lang)) };
            out.push_str(&format!("<div class=\"code\"{style}>{label}<pre><code>{}</code></pre></div>", escape(b.text.as_str())));
        }
        BlockType::Divider => out.push_str(&format!("<hr{style}>")),
        BlockType::Callout => {
            let color = Some(b.props.color.as_str()).filter(|c| CALLOUT_COLORS.contains(c)).unwrap_or(CALLOUT_DEFAULT);
            let emoji = if b.props.emoji.is_empty() { String::new() } else { format!("<span class=\"callout-emoji\">{}</span>", escape(&b.props.emoji)) };
            out.push_str(&format!("<div class=\"callout callout-{color}\"{style}>{emoji}<div class=\"callout-body\">{}", inline_html(&b.text, links)));
            children(b, links, out);
            out.push_str("</div></div>");
        }
        BlockType::Image => {
            let src = if b.props.asset.is_empty() { safe_url(&b.props.url).map(str::to_owned) } else { Some(links.asset(&b.props.asset)) };
            if let Some(src) = src {
                let width = if b.props.width > 0.0 { format!(" style=\"width:{:.1}%\"", (b.props.width.min(1.0) * 100.0)) } else { String::new() };
                let caption = if b.props.caption.trim().is_empty() { String::new() } else { format!("<figcaption>{}</figcaption>", lines(&b.props.caption)) };
                out.push_str(&format!("<figure class=\"image\"{style}><img src=\"{}\" alt=\"{}\" loading=\"lazy\"{width}>{caption}</figure>", escape(&src), escape(&b.props.caption)));
            }
        }
        BlockType::File => {
            let name = if b.props.name.trim().is_empty() { "File" } else { b.props.name.trim() };
            let target = if b.props.asset.is_empty() { safe_url(&b.props.url).map(|u| (u.to_owned(), " target=\"_blank\" rel=\"noopener noreferrer\"")) } else { Some((links.asset(&b.props.asset), " download")) };
            match target {
                Some((href, extra)) => out.push_str(&format!("<p class=\"file\"{style}><a href=\"{}\"{extra}>📎 {}</a></p>", escape(&href), escape(name))),
                None => out.push_str(&format!("<p class=\"file\"{style}>📎 {}</p>", escape(name))),
            }
        }
        BlockType::Table => {
            out.push_str(&format!("<div class=\"table\"{style}><table>"));
            let cols = b.columns();
            // Widths set in Notes, as hints the browser fits to the screen.
            if b.props.widths.iter().any(|w| *w > 0.0) {
                out.push_str("<colgroup>");
                for c in 0..cols {
                    match b.props.widths.get(c) {
                        Some(w) if *w > 0.0 => out.push_str(&format!("<col style=\"width:{w:.0}px\">")),
                        _ => out.push_str("<col>"),
                    }
                }
                out.push_str("</colgroup>");
            }
            for (r, row) in b.rows.iter().enumerate() {
                let cell = if r == 0 && b.props.header { "th" } else { "td" };
                out.push_str("<tr>");
                for c in 0..cols {
                    let text = row.get(c).map(|t| inline_html(t, links)).unwrap_or_default();
                    out.push_str(&format!("<{cell}>{text}</{cell}>"));
                }
                out.push_str("</tr>");
            }
            out.push_str("</table></div>");
        }
        BlockType::Equation => {
            if !b.text.as_str().trim().is_empty() {
                out.push_str(&format!("<div class=\"equation\"{style}>{}</div>", escape(&crate::math::latex_to_unicode(b.text.as_str()))));
            }
        }
        BlockType::Subpage => {
            if let Some(target) = links.page(&b.props.page) {
                let icon = icon_text(target.icon.as_deref());
                let icon = if icon.is_empty() { "📄".to_owned() } else { icon };
                let title = if target.title.trim().is_empty() { "Untitled" } else { target.title.as_str() };
                out.push_str(&format!("<p class=\"subpage\"{style}><a href=\"{}\"><span class=\"icon\">{icon}</span>{}</a></p>", escape(&target.href), escape(title)));
            }
        }
        BlockType::Quiz => quiz(b, &style, out),
    }
}

/// A quiz question with its choices; the answer and why behind **Show answer**. Steps to order
/// and sides to match are listed sorted, so the list doesn't give the answer away.
fn quiz(b: &Block, style: &str, out: &mut String) {
    use crate::quiz::{Kind, answer_text, parse};
    let source = b.text.as_str();
    if source.trim().is_empty() {
        return;
    }
    let Ok(q) = parse(source) else {
        out.push_str(&format!("<div class=\"code\"{style}><pre><code>{}</code></pre></div>", escape(source)));
        return;
    };
    out.push_str(&format!("<div class=\"quiz\"{style}><div class=\"quiz-kind\">{}</div><p class=\"quiz-stem\">{}</p>", q.kind.label(), lines(q.stem.trim())));
    let list = |items: &mut dyn Iterator<Item = String>, out: &mut String| {
        out.push_str("<ul class=\"choices\">");
        for item in items {
            out.push_str(&format!("<li>{}</li>", escape(&item)));
        }
        out.push_str("</ul>");
    };
    match q.kind {
        Kind::Mcq | Kind::Multi => list(&mut q.choices.iter().enumerate().map(|(i, c)| format!("{}. {}", char::from(b'A' + (i % 26) as u8), c.text)), out),
        Kind::Tf => list(&mut ["True", "False"].into_iter().map(str::to_owned), out),
        Kind::Order => {
            let mut steps = q.steps.clone();
            steps.sort();
            list(&mut steps.into_iter(), out);
        }
        Kind::Match => {
            let mut right: Vec<String> = q.pairs.iter().map(|(_, r)| r.clone()).collect();
            right.sort();
            list(&mut q.pairs.iter().zip(right).map(|((l, _), r)| format!("{l}  ·  {r}")), out);
        }
        Kind::Num | Kind::Fill => {}
    }
    let why = if q.explanation.trim().is_empty() { String::new() } else { format!("<p>{}</p>", lines(q.explanation.trim())) };
    out.push_str(&format!("<details class=\"answer\"><summary>Show answer</summary><p><strong>{}</strong></p>{why}</details></div>", escape(&answer_text(&q))));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::BlockProps;
    use crate::rich::MarkPatch;

    struct Hosted;

    impl Links for Hosted {
        fn page(&self, id: &str) -> Option<PageRef> {
            (id == "in").then(|| PageRef { href: "/p/k/in".into(), title: "Inside <b>".into(), icon: Some("🍕".into()) })
        }

        fn asset(&self, id: &str) -> String {
            format!("/p/k/files/{id}")
        }
    }

    fn block(kind: BlockType, text: &str) -> Block {
        Block { text: RichText::plain(text), ..Block::new(kind) }
    }

    #[test]
    fn text_is_escaped_and_formatted() {
        let mut t = RichText::plain("<b>bold</b> & x^2 here");
        t.format(3..7, &MarkPatch::Bold(true));
        t.format(14..17, &MarkPatch::Math(true));
        assert_eq!(inline_html(&t, &Hosted), "&lt;b&gt;<strong>bold</strong>&lt;/b&gt; &amp; <span class=\"math\">x²</span> here");
        assert_eq!(inline_html(&RichText::plain("a\nb"), &Hosted), "a<br>b");
    }

    #[test]
    fn only_web_links_and_palette_colours_are_kept() {
        let mut t = RichText::plain("web js");
        t.format(0..3, &MarkPatch::Link(Some("https://e.com/?a=1&b=\"2\"".into())));
        t.format(4..6, &MarkPatch::Link(Some("javascript:alert(1)".into())));
        assert_eq!(inline_html(&t, &Hosted), "<a href=\"https://e.com/?a=1&amp;b=&quot;2&quot;\" target=\"_blank\" rel=\"noopener noreferrer\">web</a> js");
        // Colours come from the palette only.
        let mut t = RichText::plain("red odd");
        t.format(0..3, &MarkPatch::Color(Some("red".into())));
        t.format(4..7, &MarkPatch::Color(Some("x\" onclick=\"y".into())));
        assert_eq!(inline_html(&t, &Hosted), "<span class=\"c-red\">red</span> odd");
    }

    #[test]
    fn page_links_open_only_what_is_hosted() {
        let mut t = RichText::plain("in out");
        t.format(0..2, &MarkPatch::Page(Some("in".into())));
        t.format(3..6, &MarkPatch::Page(Some("elsewhere".into())));
        assert_eq!(inline_html(&t, &Hosted), "<a class=\"page-link\" href=\"/p/k/in\">in</a> <span class=\"page-link\">out</span>");
        let inside = Block { props: BlockProps::subpage("in"), ..Block::new(BlockType::Subpage) };
        let outside = Block { props: BlockProps::subpage("elsewhere"), ..Block::new(BlockType::Subpage) };
        assert_eq!(blocks_to_html(&[inside, outside], &Hosted), "<p class=\"subpage\"><a href=\"/p/k/in\"><span class=\"icon\">🍕</span>Inside &lt;b&gt;</a></p>");
    }

    #[test]
    fn blocks_lists_and_indents() {
        let mut heading = block(BlockType::Heading, "Title");
        heading.props.level = 1;
        let mut code = block(BlockType::Code, "a < b");
        code.props.language = "rust".into();
        let mut callout = block(BlockType::Callout, "tip");
        callout.props = BlockProps { emoji: "🔥".into(), color: "nope".into(), ..Default::default() };
        let mut toggle = block(BlockType::Toggle, "more");
        toggle.children = vec![block(BlockType::Paragraph, "hidden")];
        let image = Block { props: BlockProps { asset: "a1".into(), width: 0.5, caption: "A pic".into(), ..Default::default() }, ..Block::new(BlockType::Image) };
        let file = Block { props: BlockProps { asset: "f1".into(), name: "notes.pdf".into(), ..Default::default() }, ..Block::new(BlockType::File) };
        let unsafe_image = Block { props: BlockProps { url: "javascript:x".into(), ..Default::default() }, ..Block::new(BlockType::Image) };
        let mut table = Block::new(BlockType::Table);
        table.props.header = true;
        table.rows = vec![vec![RichText::plain("h1"), RichText::plain("h2")], vec![RichText::plain("1")]];
        let html = blocks_to_html(&[heading, code, callout, toggle, image, file, unsafe_image, table, Block::new(BlockType::Divider), block(BlockType::Equation, "\\alpha")], &Hosted);
        assert_eq!(
            html,
            "<h2>Title</h2>\
             <div class=\"code\"><span class=\"lang\">rust</span><pre><code>a &lt; b</code></pre></div>\
             <div class=\"callout callout-blue\"><span class=\"callout-emoji\">🔥</span><div class=\"callout-body\">tip</div></div>\
             <details class=\"toggle\"><summary>more</summary><p>hidden</p></details>\
             <figure class=\"image\"><img src=\"/p/k/files/a1\" alt=\"A pic\" loading=\"lazy\" style=\"width:50.0%\"><figcaption>A pic</figcaption></figure>\
             <p class=\"file\"><a href=\"/p/k/files/f1\" download>📎 notes.pdf</a></p>\
             <div class=\"table\"><table><tr><th>h1</th><th>h2</th></tr><tr><td>1</td><td></td></tr></table></div>\
             <hr>\
             <div class=\"equation\">α</div>"
        );
        // Lists group and nest.
        let mut parent = block(BlockType::Bullet, "one");
        parent.children = vec![block(BlockType::Numbered, "inner")];
        let mut done = block(BlockType::Todo, "done");
        done.props.checked = true;
        let html = blocks_to_html(&[parent, block(BlockType::Bullet, "two"), done, block(BlockType::Todo, "open")], &Hosted);
        assert_eq!(
            html,
            "<ul><li>one<ol><li>inner</li></ol></li><li>two</li></ul><ul class=\"todo\"><li class=\"checked\"><span class=\"box\">☑</span>done</li><li><span class=\"box\">☐</span>open</li></ul>"
        );
        // Indents and blank lines.
        let mut b = block(BlockType::Paragraph, "in");
        b.props.indent = 2;
        assert_eq!(blocks_to_html(&[b, block(BlockType::Paragraph, "")], &Hosted), "<p style=\"margin-left:3.2em\">in</p><p class=\"blank\"></p>");
    }

    #[test]
    fn quizzes_keep_their_answer_folded() {
        let src = "[mcq]\nPick <one>\n\n- [ ] one\n- [x] two\n\nExplanation: Because.";
        let html = blocks_to_html(&[block(BlockType::Quiz, src)], &Hosted);
        assert_eq!(
            html,
            "<div class=\"quiz\"><div class=\"quiz-kind\">Multiple choice</div><p class=\"quiz-stem\">Pick &lt;one&gt;</p>\
             <ul class=\"choices\"><li>A. one</li><li>B. two</li></ul>\
             <details class=\"answer\"><summary>Show answer</summary><p><strong>two</strong></p><p>Because.</p></details></div>"
        );
    }
}
