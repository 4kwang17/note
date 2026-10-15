//! HTML to blocks: single `.html` files, Notion's HTML export and other HTML notes.
//!
//! A recursive walk over the parsed DOM (no Markdown in between), following the
//! conventions of [`crate::doc::parse`]: a list item's first paragraph is its text and the
//! rest its children, a quote's leading paragraphs are its text. Block elements end the
//! paragraph in progress; inline elements and `style="…"` / Notion colour classes become
//! [`Marks`]. Whitespace collapses like in a browser except in `pre` (and `white-space:
//! pre*`). Notion exports (`<article class="page">`) take the title, icon and properties
//! from the header and the blocks from `div.page-body`, with its figures (callouts,
//! equations, links to pages, bookmarks) mapped to blocks.

use scraper::{ElementRef, Html, Node};

use crate::doc::{BlockProps, BlockType, NewBlock};
use crate::rich::{Marks, RichText, TEXT_COLORS};

/// A page read from an HTML document. Links and image sources are kept as written
/// (relative paths included); the import planner resolves them.
#[derive(Clone, Debug, Default)]
pub struct HtmlPage {
    pub title: Option<String>,
    pub icon: Option<String>,
    pub blocks: Vec<NewBlock>,
}

/// Elements deeper than this are read as flat paragraphs (no stack overflow on hostile input).
const MAX_DEPTH: usize = 200;

/// Elements skipped with everything inside them.
const IGNORED: &[&str] = &[
    "head", "title", "script", "style", "noscript", "template", "svg", "iframe", "form", "button", "nav", "footer", "input", "select", "textarea", "object",
    "embed", "canvas", "audio", "video", "map", "meta", "link", "base", "frameset", "frame", "dialog",
];

/// Block containers walked transparently (they only end the paragraph in progress).
const CONTAINERS: &[&str] = &[
    "p",
    "div",
    "section",
    "article",
    "main",
    "body",
    "html",
    "header",
    "address",
    "center",
    "dl",
    "dt",
    "dd",
    "figcaption",
    "summary",
    "hgroup",
    "fieldset",
    "legend",
    "caption",
    "thead",
    "tbody",
    "tfoot",
    "tr",
    "td",
    "th",
];

/// Elements that end a paragraph when content is read flat (too deep, or a layout check).
const BLOCK_LIKE: &[&str] =
    &["h1", "h2", "h3", "h4", "h5", "h6", "ul", "ol", "menu", "li", "blockquote", "pre", "table", "figure", "details", "aside", "hr", "img"];

fn name<'a>(el: ElementRef<'a>) -> &'a str {
    el.value().name()
}

fn has_class(el: ElementRef, class: &str) -> bool {
    el.value().classes().any(|c| c == class)
}

fn is_block(n: &str) -> bool {
    CONTAINERS.contains(&n) || BLOCK_LIKE.contains(&n)
}

/// `hidden` or `display: none`.
fn hidden(el: ElementRef) -> bool {
    el.attr("hidden").is_some() || el.attr("style").is_some_and(|s| s.to_ascii_lowercase().replace(' ', "").contains("display:none"))
}

/// First element below `el` (or `el` itself) matching `pred`.
fn find<'a>(el: ElementRef<'a>, pred: impl Fn(ElementRef<'a>) -> bool) -> Option<ElementRef<'a>> {
    el.descendent_elements().find(|e| pred(*e))
}

enum Visit<'a> {
    Open(ElementRef<'a>),
    Close(ElementRef<'a>),
    Text(&'a str),
}

/// Iterative pre-order walk below `root` (no recursion, whatever the depth). The callback's
/// result on `Open` says whether to enter the element; every opened element is closed.
fn traverse<'a>(root: ElementRef<'a>, mut f: impl FnMut(Visit<'a>) -> bool) {
    let mut cur = root.first_child();
    while let Some(n) = cur {
        let descend = match n.value() {
            Node::Text(t) => {
                f(Visit::Text(t));
                false
            }
            Node::Element(_) => ElementRef::wrap(n).is_some_and(|e| f(Visit::Open(e))),
            _ => false,
        };
        if descend && let Some(c) = n.first_child() {
            cur = Some(c);
            continue;
        }
        let mut x = n;
        cur = loop {
            if let Some(e) = ElementRef::wrap(x) {
                f(Visit::Close(e));
            }
            if let Some(s) = x.next_sibling() {
                break Some(s);
            }
            match x.parent() {
                Some(p) if p.id() != root.id() => x = p,
                _ => break None,
            }
        };
    }
}

/// Text content with whitespace collapsed and trimmed (titles, labels, captions).
fn collapse_text(el: ElementRef, skip_icons: bool) -> String {
    let mut out = String::new();
    traverse(el, |v| {
        match v {
            Visit::Open(e) => {
                let n = name(e);
                if IGNORED.contains(&n) || skip_icons && has_class(e, "icon") {
                    return false;
                }
                if n == "br" || is_block(n) {
                    out.push(' ');
                }
            }
            Visit::Close(e) => {
                if is_block(name(e)) {
                    out.push(' ');
                }
            }
            Visit::Text(t) => out.push_str(t),
        }
        true
    });
    out.replace(['\u{feff}', '\u{200b}'], "").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Raw text (whitespace kept, `br` as a newline), for code.
fn raw_text(el: ElementRef) -> String {
    let mut out = String::new();
    traverse(el, |v| {
        match v {
            Visit::Open(e) => {
                if IGNORED.contains(&name(e)) {
                    return false;
                }
                if name(e) == "br" {
                    out.push('\n');
                }
            }
            Visit::Close(_) => {}
            Visit::Text(t) => out.push_str(t),
        }
        true
    });
    out.replace("\r\n", "\n")
}

/// LaTeX source of a KaTeX / MathML formula (`annotation encoding="application/x-tex"`).
fn tex_of(el: ElementRef) -> Option<String> {
    let ann = find(el, |e| name(e) == "annotation" && e.attr("encoding").is_some_and(|enc| enc.contains("tex")))?;
    let tex = raw_text(ann).trim().to_owned();
    (!tex.is_empty()).then_some(tex)
}

/// The emoji starting `s` (with joiners, variation selectors and skin tones) and the
/// number of chars to drop with it, including the whitespace after it.
fn leading_emoji(s: &str) -> Option<(String, usize)> {
    let is_emoji = |c: char| {
        let cp = c as u32;
        (0x1F000..=0x1FAFF).contains(&cp) || (0x2600..=0x27BF).contains(&cp) || (0x2B00..=0x2BFF).contains(&cp)
    };
    let first = s.chars().next()?;
    if !is_emoji(first) {
        return None;
    }
    let mut end = 0;
    for (i, c) in s.char_indices() {
        let cp = c as u32;
        let joined = s[..i].ends_with('\u{200D}') && is_emoji(c);
        if i == 0 || c == '\u{200D}' || (0xFE00..=0xFE0F).contains(&cp) || (0x1F3FB..=0x1F3FF).contains(&cp) || joined {
            end = i + c.len_utf8();
        } else {
            break;
        }
    }
    let emoji = &s[..end];
    let spaces = s[end..].chars().take_while(|c| c.is_whitespace()).count();
    Some((emoji.to_owned(), emoji.chars().count() + spaces))
}

/// Notion colour name (`highlight-teal`, `block-color-red`): `Some(None)` resets the colour,
/// `None` is not a colour.
fn notion_color(c: &str) -> Option<Option<String>> {
    match c {
        "default" => Some(None),
        "teal" => Some(Some("green".into())),
        "grey" => Some(Some("gray".into())),
        c if TEXT_COLORS.contains(&c) => Some(Some(c.into())),
        _ => None,
    }
}

/// Nearest palette colour of a CSS colour by hue (`Some(None)`: default, i.e. black text
/// or a white/transparent background; `None`: not understood, keep the inherited one).
fn css_color(val: &str, background: bool) -> Option<Option<String>> {
    let v = val.trim().to_ascii_lowercase();
    let named = |c: &str| Some(Some(c.to_owned()));
    let rgb = match v.as_str() {
        "transparent" | "none" | "initial" | "unset" | "currentcolor" | "black" | "white" | "windowtext" => return Some(None),
        "gray" | "grey" | "silver" | "darkgray" | "darkgrey" | "lightgray" | "lightgrey" | "dimgray" | "dimgrey" | "slategray" => {
            return named("gray");
        }
        "brown" | "chocolate" | "sienna" | "saddlebrown" | "tan" | "peru" => return named("brown"),
        "orange" | "darkorange" | "coral" | "orangered" => return named("orange"),
        "yellow" | "gold" | "goldenrod" | "khaki" | "lightyellow" => return named("yellow"),
        "green" | "lime" | "limegreen" | "darkgreen" | "seagreen" | "forestgreen" | "olive" | "teal" | "lightgreen" => return named("green"),
        "blue" | "navy" | "darkblue" | "royalblue" | "steelblue" | "skyblue" | "dodgerblue" | "cyan" | "aqua" | "lightblue" => {
            return named("blue");
        }
        "purple" | "violet" | "indigo" | "darkviolet" | "orchid" | "plum" | "lavender" => {
            return named("purple");
        }
        "pink" | "hotpink" | "deeppink" | "magenta" | "fuchsia" | "lightpink" => {
            return named("pink");
        }
        "red" | "darkred" | "maroon" | "crimson" | "tomato" | "firebrick" => return named("red"),
        v => {
            if let Some(hex) = v.strip_prefix('#') {
                let digits: Vec<u8> = hex.chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect::<Option<_>>()?;
                match digits.len() {
                    3 | 4 => (digits[0] * 17, digits[1] * 17, digits[2] * 17),
                    6 | 8 => (digits[0] * 16 + digits[1], digits[2] * 16 + digits[3], digits[4] * 16 + digits[5]),
                    _ => return None,
                }
            } else {
                let args = v.strip_prefix("rgba(").or_else(|| v.strip_prefix("rgb("))?;
                let args: Vec<f32> =
                    args.trim_end_matches(')').split([',', ' ', '/']).filter(|a| !a.is_empty()).map(|a| a.parse().ok()).collect::<Option<_>>()?;
                if args.len() < 3 {
                    return None;
                }
                if args.get(3).is_some_and(|a| *a == 0.0) {
                    return Some(None);
                }
                let ch = |x: f32| x.clamp(0.0, 255.0) as u8;
                (ch(args[0]), ch(args[1]), ch(args[2]))
            }
        }
    };
    let (r, g, b) = (rgb.0 as f32 / 255.0, rgb.1 as f32 / 255.0, rgb.2 as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    let d = max - min;
    let s = if d == 0.0 { 0.0 } else { d / (1.0 - (2.0 * l - 1.0).abs()) };
    if s < 0.15 {
        let default = if background { l > 0.95 || l < 0.1 } else { l < 0.3 || l > 0.95 };
        return Some((!default).then(|| "gray".to_owned()));
    }
    if !background && l < 0.12 || background && l > 0.98 {
        return Some(None);
    }
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let name = match h {
        h if !(12.0..345.0).contains(&h) || h < 36.0 => {
            if s < 0.45 {
                "brown"
            } else if h < 12.0 || h >= 345.0 {
                "red"
            } else {
                "orange"
            }
        }
        h if h < 70.0 => "yellow",
        h if h < 165.0 => "green",
        h if h < 250.0 => "blue",
        h if h < 290.0 => "purple",
        _ => "pink",
    };
    Some(Some(name.to_owned()))
}

/// Inherited inline state: marks and whether whitespace is kept.
#[derive(Clone, Default)]
struct Style {
    marks: Marks,
    pre: bool,
}

impl Style {
    /// The style inside `el`: its tag, Notion colour classes and inline `style`.
    fn apply(&self, el: ElementRef) -> Style {
        let mut s = self.clone();
        let n = name(el);
        let m = &mut s.marks;
        match n {
            "b" | "strong" => m.bold = true,
            "i" | "em" | "cite" | "dfn" | "var" => m.italic = true,
            "u" | "ins" => m.underline = true,
            "s" | "del" | "strike" => m.strike = true,
            "code" | "kbd" | "samp" | "tt" => m.code = true,
            "mark" => {
                // Notion writes coloured text as `<mark class="highlight-red">`.
                if !el.value().classes().any(|c| c.starts_with("highlight-")) {
                    m.highlight = Some("yellow".into());
                }
            }
            "a" => {
                if let Some(href) = el.attr("href").map(str::trim)
                    && !href.is_empty()
                    && !href.to_ascii_lowercase().starts_with("javascript:")
                {
                    m.link = Some(href.to_owned());
                }
            }
            "font" => {
                if let Some(c) = el.attr("color").and_then(|c| css_color(c, false)) {
                    m.color = c;
                }
            }
            _ => {}
        }
        for class in el.value().classes() {
            // Block colours on a callout are its background, not a text highlight.
            let color = class.strip_prefix("highlight-").or_else(|| if n == "figure" { None } else { class.strip_prefix("block-color-") });
            let Some(color) = color else { continue };
            match color.strip_suffix("_background") {
                Some(bg) => {
                    if let Some(c) = notion_color(bg) {
                        m.highlight = c;
                    }
                }
                None => {
                    if let Some(c) = notion_color(color) {
                        m.color = c;
                    }
                }
            }
        }
        let Some(css) = el.attr("style") else {
            return s;
        };
        for decl in css.split(';') {
            let Some((prop, val)) = decl.split_once(':') else {
                continue;
            };
            let prop = prop.trim().to_ascii_lowercase();
            let val = val.trim().trim_end_matches("!important").trim().to_ascii_lowercase();
            let m = &mut s.marks;
            match prop.as_str() {
                "font-weight" => match val.as_str() {
                    "bold" | "bolder" => m.bold = true,
                    "normal" | "lighter" => m.bold = false,
                    v => {
                        if let Ok(w) = v.parse::<u32>() {
                            m.bold = w >= 600;
                        }
                    }
                },
                "font-style" => m.italic = val.starts_with("italic") || val.starts_with("oblique"),
                "text-decoration" | "text-decoration-line" => {
                    m.underline |= val.contains("underline");
                    m.strike |= val.contains("line-through");
                }
                "color" => {
                    if let Some(c) = css_color(&val, false) {
                        m.color = c;
                    }
                }
                "background-color" | "background" => {
                    if let Some(c) = val.split_whitespace().find_map(|v| css_color(v, true)) {
                        m.highlight = c;
                    }
                }
                "white-space" => s.pre = val.starts_with("pre") || val == "break-spaces",
                _ => {}
            }
        }
        s
    }
}

/// Blocks collected so far plus the paragraph in progress.
#[derive(Default)]
struct Ctx {
    blocks: Vec<NewBlock>,
    inline: RichText,
}

impl Ctx {
    /// Ends the paragraph in progress (dropped when blank).
    fn flush(&mut self) {
        let text = std::mem::take(&mut self.inline).trimmed();
        if !text.is_empty() {
            self.blocks.push(NewBlock::paragraph(text));
        }
    }

    fn push(&mut self, block: NewBlock) {
        self.flush();
        self.blocks.push(block);
    }

    fn finish(mut self) -> Vec<NewBlock> {
        self.flush();
        self.blocks
    }

    /// Appends a text node, collapsing whitespace unless `style.pre`.
    fn text(&mut self, s: &str, style: &Style) {
        let mut out = String::with_capacity(s.len());
        let mut last = self.inline.as_str().chars().next_back();
        for c in s.chars() {
            let c = match c {
                '\u{feff}' | '\u{200b}' => continue,
                '\u{a0}' => ' ',
                '\r' if style.pre => continue,
                c if !style.pre && c.is_ascii_whitespace() => {
                    if matches!(last, None | Some(' ' | '\n')) {
                        continue;
                    }
                    ' '
                }
                c => c,
            };
            out.push(c);
            last = Some(c);
        }
        self.inline.push_str(&out, style.marks.clone());
    }

    /// A `<br>`: a newline, without the space before it.
    fn newline(&mut self) {
        if self.inline.as_str().ends_with(' ') {
            let n = self.inline.char_len();
            self.inline.delete(n - 1..n);
        }
        self.inline.push_str("\n", Marks::default());
    }
}

/// Splits off a leading paragraph as the text of a list item, callout, heading…
fn split_first(mut blocks: Vec<NewBlock>) -> (RichText, Vec<NewBlock>) {
    if blocks.first().is_some_and(|b| b.kind == BlockType::Paragraph && b.children.is_empty()) {
        let first = blocks.remove(0);
        (first.text, blocks)
    } else {
        (RichText::new(), blocks)
    }
}

/// Text of blocks (and their children) joined with newlines, for table cells.
fn join_text(blocks: &[NewBlock], out: &mut RichText) {
    for b in blocks {
        if !b.text.is_empty() {
            if !out.is_empty() {
                out.push_str("\n", Marks::default());
            }
            out.append(&b.text);
        }
        join_text(&b.children, out);
    }
}

fn link_paragraph(label: &str, href: &str) -> NewBlock {
    NewBlock::paragraph(RichText::styled(label, Marks { link: Some(href.to_owned()), ..Default::default() }))
}

fn significant(n: &Node) -> bool {
    match n {
        Node::Element(_) => true,
        Node::Text(t) => !t.trim().is_empty(),
        _ => false,
    }
}

/// To-do state of an element starting with a checkbox: `<input type="checkbox">`, Notion's
/// `div.checkbox-on|off`, Evernote's `<en-todo>` (possibly inside a `p`/`label`/`span`).
fn leading_checkbox(el: ElementRef) -> Option<bool> {
    let mut cur = el;
    for _ in 0..4 {
        let first = ElementRef::wrap(cur.children().find(|c| significant(c.value()))?)?;
        let attr_on = |a: &str| first.attr(a).is_some_and(|v| !v.eq_ignore_ascii_case("false"));
        match name(first) {
            "input" if first.attr("type").is_some_and(|t| t.eq_ignore_ascii_case("checkbox")) => {
                return Some(attr_on("checked"));
            }
            "en-todo" => {
                return Some(first.attr("checked").is_some_and(|v| v.eq_ignore_ascii_case("true")));
            }
            _ if has_class(first, "checkbox") => return Some(has_class(first, "checkbox-on")),
            "p" | "label" | "span" => cur = first,
            _ => return None,
        }
    }
    None
}

/// Rows of a table with whether they come from `thead`.
fn table_rows(table: ElementRef) -> Vec<(ElementRef, bool)> {
    let mut rows = Vec::new();
    for c in table.child_elements() {
        match name(c) {
            "tr" => rows.push((c, false)),
            "thead" | "tbody" | "tfoot" => rows.extend(c.child_elements().filter(|r| name(*r) == "tr").map(|r| (r, name(c) == "thead"))),
            _ => {}
        }
    }
    rows
}

fn cells_of<'a>(row: ElementRef<'a>) -> impl Iterator<Item = ElementRef<'a>> {
    row.child_elements().filter(|c| matches!(name(*c), "td" | "th"))
}

/// A table used for layout (web pages, e-mails) rather than data: its cells are walked as
/// containers instead.
fn is_layout_table(table: ElementRef, rows: &[(ElementRef, bool)]) -> bool {
    if table.attr("role").is_some_and(|r| r == "presentation" || r == "none") {
        return true;
    }
    if table.descendent_elements().skip(1).any(|e| name(e) == "table") {
        return true;
    }
    let cols = rows.iter().map(|(r, _)| cells_of(*r).count()).max().unwrap_or(0);
    (rows.len() == 1 || cols == 1)
        && rows.iter().flat_map(|(r, _)| cells_of(*r)).any(|c| {
            c.descendent_elements()
                .skip(1)
                .any(|e| matches!(name(e), "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "ul" | "ol" | "pre" | "blockquote" | "img" | "hr"))
        })
}

/// Code language from `language-xxx` / `lang-xxx` classes on `pre` or its `code`.
fn code_language(pre: ElementRef) -> String {
    let code = pre.child_elements().find(|c| name(*c) == "code");
    let parent = pre.parent().and_then(ElementRef::wrap);
    let mut found = None;
    for el in [Some(pre), code].into_iter().flatten() {
        found = found.or_else(|| el.attr("data-language").or_else(|| el.attr("data-lang")).map(str::to_owned));
        for c in el.value().classes() {
            if let Some(l) = c.strip_prefix("language-").or_else(|| c.strip_prefix("lang-")) {
                found = found.or_else(|| Some(l.to_owned()));
            }
        }
    }
    // GitHub: <div class="highlight highlight-source-rust"><pre>
    if let Some(p) = parent {
        for c in p.value().classes() {
            if let Some(l) = c.strip_prefix("highlight-source-") {
                found = found.or_else(|| Some(l.to_owned()));
            }
        }
    }
    let lang = found.unwrap_or_default().trim().to_lowercase();
    match lang.as_str() {
        "plain" | "plaintext" | "text" | "none" | "nohighlight" => String::new(),
        _ => lang,
    }
}

struct Walker {
    /// A Notion export: `.icon` elements are decoration, figures have Notion's classes.
    notion: bool,
}

impl Walker {
    /// Walks the child nodes of `el` (at `depth`) into `ctx`.
    fn children(&self, el: ElementRef, style: &Style, ctx: &mut Ctx, depth: usize) {
        self.children_except(el, |_| false, style, ctx, depth);
    }

    fn children_except(&self, el: ElementRef, skip: impl Fn(ElementRef) -> bool, style: &Style, ctx: &mut Ctx, depth: usize) {
        for c in el.children() {
            match c.value() {
                Node::Text(t) => ctx.text(t, style),
                Node::Element(_) => {
                    if let Some(e) = ElementRef::wrap(c)
                        && !skip(e)
                    {
                        self.element(e, style, ctx, depth + 1);
                    }
                }
                _ => {}
            }
        }
    }

    /// Too deep for recursion: the content as paragraphs, split at block elements.
    fn flat(&self, el: ElementRef, style: &Style, ctx: &mut Ctx) {
        if IGNORED.contains(&name(el)) {
            return;
        }
        ctx.flush();
        traverse(el, |v| {
            match v {
                Visit::Open(e) => {
                    let n = name(e);
                    if IGNORED.contains(&n) || hidden(e) {
                        return false;
                    }
                    if n == "br" {
                        ctx.newline();
                    } else if is_block(n) {
                        ctx.flush();
                    }
                }
                Visit::Close(e) => {
                    if is_block(name(e)) {
                        ctx.flush();
                    }
                }
                Visit::Text(t) => ctx.text(t, style),
            }
            true
        });
        ctx.flush();
    }

    fn element(&self, el: ElementRef, style: &Style, ctx: &mut Ctx, depth: usize) {
        if depth > MAX_DEPTH {
            return self.flat(el, style, ctx);
        }
        let n = name(el);
        if IGNORED.contains(&n) || hidden(el) || self.notion && has_class(el, "icon") {
            return;
        }
        let style = &style.apply(el);
        // KaTeX / MathML formulas: display ones are equation blocks, others inline math.
        if (has_class(el, "katex-display") || n == "math" && el.attr("display") == Some("block"))
            && let Some(tex) = tex_of(el)
        {
            return ctx.push(NewBlock::new(BlockType::Equation).with_text(RichText::plain(&tex)));
        }
        if (n == "math" || has_class(el, "katex") || has_class(el, "notion-text-equation-token"))
            && let Some(tex) = tex_of(el)
        {
            return ctx.inline.push_str(&tex, Marks { math: true, ..Default::default() });
        }
        match n {
            "br" => ctx.newline(),
            "hr" => ctx.push(NewBlock::new(BlockType::Divider)),
            "img" => self.image(el, ctx),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => self.heading(el, n.as_bytes()[1] - b'0', style, ctx, depth),
            "ul" | "ol" | "menu" => self.list(el, n == "ol", style, ctx, depth),
            "li" => self.item(el, BlockType::Bullet, style, ctx, depth),
            "blockquote" => self.quote(el, style, ctx, depth),
            "pre" => self.code(el, ctx),
            "table" => self.table(el, style, ctx, depth),
            "figure" => self.figure(el, style, ctx, depth),
            "details" => {
                let block = self.toggle(el, style, depth);
                ctx.push(block);
            }
            "aside" => self.callout(el, style, ctx, depth),
            "p" | "div" if leading_checkbox(el).is_some() => self.item(el, BlockType::Todo, style, ctx, depth),
            _ if CONTAINERS.contains(&n) => {
                ctx.flush();
                self.children(el, style, ctx, depth);
                ctx.flush();
            }
            _ => {
                // Notion multi-select values are adjacent spans.
                if self.notion && has_class(el, "selected-value") && !ctx.inline.as_str().trim().is_empty() {
                    ctx.inline.push_str(", ", Marks::default());
                }
                self.children(el, style, ctx, depth);
            }
        }
    }

    fn image(&self, el: ElementRef, ctx: &mut Ctx) {
        let src = [el.attr("src"), el.attr("data-src")].into_iter().flatten().map(str::trim).find(|s| !s.is_empty());
        let Some(src) = src else { return };
        // Tracking pixels.
        if el.attr("width") == Some("1") && el.attr("height") == Some("1") {
            return;
        }
        ctx.push(NewBlock::new(BlockType::Image).with_props(BlockProps { url: src.to_owned(), ..Default::default() }));
    }

    fn heading(&self, el: ElementRef, level: u8, style: &Style, ctx: &mut Ctx, depth: usize) {
        ctx.flush();
        let mut sub = Ctx::default();
        self.children(el, style, &mut sub, depth);
        let (text, rest) = split_first(sub.finish());
        if !text.is_empty() {
            ctx.blocks.push(NewBlock::new(BlockType::Heading).with_text(text).with_props(BlockProps::heading(level)));
        }
        ctx.blocks.extend(rest);
    }

    fn list(&self, el: ElementRef, ordered: bool, style: &Style, ctx: &mut Ctx, depth: usize) {
        ctx.flush();
        let kind = if ordered { BlockType::Numbered } else { BlockType::Bullet };
        // Index in ctx.blocks of the last item, for lists nested directly in the list.
        let mut last: Option<usize> = None;
        for c in el.children() {
            match c.value() {
                Node::Text(t) if !t.trim().is_empty() => {
                    ctx.text(t, style);
                    last = None;
                }
                Node::Element(_) => {
                    let Some(e) = ElementRef::wrap(c) else {
                        continue;
                    };
                    match name(e) {
                        "li" if depth < MAX_DEPTH => {
                            self.item(e, kind, style, ctx, depth + 1);
                            last = ctx.blocks.len().checked_sub(1);
                        }
                        "ul" | "ol" | "menu" if last.is_some() => {
                            let mut sub = Ctx::default();
                            self.element(e, style, &mut sub, depth + 1);
                            if let Some(item) = last.and_then(|i| ctx.blocks.get_mut(i)) {
                                item.children.extend(sub.finish());
                            }
                        }
                        _ => {
                            self.element(e, style, ctx, depth + 1);
                            ctx.flush();
                            last = None;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// A list item (or a `p`/`div` starting with a checkbox): the first paragraph is its
    /// text, the rest its children. An item holding only a `details` is that toggle.
    fn item(&self, el: ElementRef, kind: BlockType, style: &Style, ctx: &mut Ctx, depth: usize) {
        let style = &style.apply(el);
        let mut sig = el.children().filter(|c| significant(c.value()));
        if let (Some(only), None) = (sig.next(), sig.next())
            && let Some(d) = ElementRef::wrap(only)
            && name(d) == "details"
        {
            return self.element(d, style, ctx, depth + 1);
        }
        let checkbox = match el.attr("role") {
            Some("checkbox") => Some(el.attr("aria-checked") == Some("true")),
            _ => leading_checkbox(el),
        };
        let (kind, checked) = match checkbox {
            Some(checked) => (BlockType::Todo, checked),
            None => (kind, false),
        };
        let mut sub = Ctx::default();
        self.children(el, style, &mut sub, depth);
        let (text, rest) = split_first(sub.finish());
        let mut block = NewBlock::new(kind).with_text(text).with_children(rest);
        block.props.checked = checked;
        ctx.push(block);
    }

    /// Leading paragraphs joined with newlines are the text, other blocks children.
    fn quote(&self, el: ElementRef, style: &Style, ctx: &mut Ctx, depth: usize) {
        ctx.flush();
        let mut sub = Ctx::default();
        self.children(el, style, &mut sub, depth);
        let mut text = RichText::new();
        let mut rest = Vec::new();
        for b in sub.finish() {
            if b.kind == BlockType::Paragraph && b.children.is_empty() && rest.is_empty() {
                if !text.is_empty() {
                    text.push_str("\n", Marks::default());
                }
                text.append(&b.text);
            } else {
                rest.push(b);
            }
        }
        if !text.is_empty() || !rest.is_empty() {
            ctx.push(NewBlock::new(BlockType::Quote).with_text(text).with_children(rest));
        }
    }

    fn code(&self, el: ElementRef, ctx: &mut Ctx) {
        let mut text = raw_text(el);
        if text.ends_with('\n') {
            text.pop();
        }
        let props = BlockProps { language: code_language(el), ..Default::default() };
        ctx.push(NewBlock::new(BlockType::Code).with_text(RichText::plain(&text)).with_props(props));
    }

    /// Inline rich text of a table cell (its blocks' texts joined with newlines).
    fn cell(&self, el: ElementRef, style: &Style, depth: usize) -> RichText {
        let mut sub = Ctx::default();
        self.children(el, &style.apply(el), &mut sub, depth);
        let mut out = RichText::new();
        join_text(&sub.finish(), &mut out);
        out
    }

    fn table(&self, el: ElementRef, style: &Style, ctx: &mut Ctx, depth: usize) {
        ctx.flush();
        let rows = table_rows(el);
        if is_layout_table(el, &rows) {
            self.children(el, style, ctx, depth);
            return ctx.flush();
        }
        let mut cells: Vec<Vec<RichText>> = Vec::new();
        let mut header = false;
        for (i, (row, in_thead)) in rows.iter().enumerate() {
            let mut out = Vec::new();
            let mut all_th = true;
            for cell in cells_of(*row) {
                all_th &= name(cell) == "th";
                out.push(self.cell(cell, style, depth + 2));
                let span: usize = cell.attr("colspan").and_then(|s| s.trim().parse().ok()).unwrap_or(1);
                out.extend(std::iter::repeat_n(RichText::new(), span.clamp(1, 50) - 1));
            }
            if i == 0 {
                header = *in_thead || all_th && !out.is_empty();
            }
            if !out.is_empty() {
                cells.push(out);
            }
        }
        if cells.is_empty() {
            return;
        }
        let cols = cells.iter().map(Vec::len).max().unwrap_or(1);
        for r in &mut cells {
            r.resize(cols, RichText::new());
        }
        let mut block = NewBlock::table(cells.len(), cols);
        block.rows = cells;
        block.props.header = header;
        ctx.push(block);
    }

    /// Notion's page properties (`table.properties`) as a 2-column table without header.
    fn properties(&self, el: ElementRef) -> Option<NewBlock> {
        let rows: Vec<Vec<RichText>> = table_rows(el)
            .into_iter()
            .filter_map(|(row, _)| {
                let key = row.child_elements().find(|c| name(*c) == "th")?;
                let value = row.child_elements().find(|c| name(*c) == "td");
                let value = value.map(|v| self.cell(v, &Style::default(), 4)).unwrap_or_default();
                Some(vec![RichText::plain(&collapse_text(key, true)), value])
            })
            .collect();
        if rows.is_empty() {
            return None;
        }
        let mut block = NewBlock::table(rows.len(), 2);
        block.rows = rows;
        block.props.header = false;
        Some(block)
    }

    fn figure(&self, el: ElementRef, style: &Style, ctx: &mut Ctx, depth: usize) {
        if has_class(el, "callout") {
            return self.callout(el, style, ctx, depth);
        }
        if has_class(el, "equation")
            && let Some(tex) = tex_of(el)
        {
            return ctx.push(NewBlock::new(BlockType::Equation).with_text(RichText::plain(&tex)));
        }
        // Notion links to pages and files: a paragraph that is one link.
        if (has_class(el, "link-to-page") || has_class(el, "file"))
            && let Some(a) = find(el, |e| name(e) == "a" && e.attr("href").is_some())
            && let Some(href) = a.attr("href")
        {
            let mut label = collapse_text(a, true);
            if label.is_empty() {
                label = href.rsplit('/').next().unwrap_or(href).to_owned();
            }
            return ctx.push(link_paragraph(&label, href));
        }
        if has_class(el, "bookmark")
            && let Some(a) = find(el, |e| name(e) == "a" && e.attr("href").is_some())
            && let Some(href) = a.attr("href")
        {
            let title = find(el, |e| has_class(e, "bookmark-title")).map(|t| collapse_text(t, true)).filter(|t| !t.is_empty());
            return ctx.push(link_paragraph(title.as_deref().unwrap_or(href), href));
        }
        ctx.flush();
        let is_caption = |e: ElementRef| name(e) == "figcaption";
        let caption = el.child_elements().find(|e| is_caption(*e)).map(|c| self.cell(c, style, depth + 1)).unwrap_or_default().trimmed();
        let mut sub = Ctx::default();
        self.children_except(el, is_caption, style, &mut sub, depth);
        let mut blocks = sub.finish();
        if !caption.is_empty() {
            match blocks.iter_mut().find(|b| b.kind == BlockType::Image && b.props.caption.is_empty()) {
                Some(img) => img.props.caption = caption.as_str().to_owned(),
                None => blocks.push(NewBlock::paragraph(caption)),
            }
        }
        ctx.blocks.extend(blocks);
    }

    /// `details`: the `summary` is the text, the rest children.
    fn toggle(&self, el: ElementRef, style: &Style, depth: usize) -> NewBlock {
        let summary = el.child_elements().find(|c| name(*c) == "summary");
        let mut text = RichText::new();
        let mut children = Vec::new();
        if let Some(s) = summary {
            let mut sub = Ctx::default();
            self.children(s, &style.apply(s), &mut sub, depth + 1);
            let mut blocks = sub.finish();
            if blocks.first().is_some_and(|b| matches!(b.kind, BlockType::Paragraph | BlockType::Heading) && b.children.is_empty()) {
                text = blocks.remove(0).text;
            }
            children = blocks;
        }
        let mut sub = Ctx::default();
        self.children_except(el, |e| summary.is_some_and(|s| s.id() == e.id()), style, &mut sub, depth);
        children.extend(sub.finish());
        NewBlock::new(BlockType::Toggle).with_text(text).with_children(children)
    }

    /// `aside` or Notion's `figure.callout`: emoji from its `.icon` or a leading emoji.
    fn callout(&self, el: ElementRef, style: &Style, ctx: &mut Ctx, depth: usize) {
        ctx.flush();
        let mut emoji = find(el, |e| has_class(e, "icon") && name(e) != "img").map(|i| collapse_text(i, false)).unwrap_or_default();
        let mut sub = Ctx::default();
        self.children_except(el, |e| has_class(e, "icon"), style, &mut sub, depth);
        let (mut text, rest) = split_first(sub.finish());
        if emoji.is_empty()
            && let Some((e, skip)) = leading_emoji(text.as_str())
        {
            emoji = e;
            text = text.slice(skip..text.char_len());
        }
        if emoji.is_empty() {
            emoji = "💡".into();
        }
        ctx.push(NewBlock::new(BlockType::Callout).with_text(text).with_props(BlockProps { emoji, ..Default::default() }).with_children(rest));
    }
}

/// Converts an HTML document (or fragment) to blocks.
pub fn html_to_page(html: &str) -> HtmlPage {
    let doc = Html::parse_document(html);
    let root = doc.root_element();
    let html_title = find(root, |e| name(e) == "title").map(|t| collapse_text(t, false)).filter(|t| !t.is_empty());
    // Strict enough not to catch WordPress pages (`article.page`, `h1.page-title`).
    let notion = root.descendent_elements().any(|e| {
        name(e) == "div" && has_class(e, "page-body")
            || name(e) == "article" && has_class(e, "page") && find(e, |t| name(t) == "h1" && has_class(t, "page-title")).is_some()
    });
    let walker = Walker { notion };
    let style = Style::default();
    let mut ctx = Ctx::default();
    let mut page = HtmlPage::default();
    if notion {
        let article = find(root, |e| name(e) == "article" && has_class(e, "page")).unwrap_or(root);
        page.title = find(article, |e| has_class(e, "page-title")).map(|t| collapse_text(t, true)).filter(|t| !t.is_empty()).or(html_title);
        page.icon = find(article, |e| has_class(e, "page-header-icon"))
            .and_then(|h| find(h, |e| has_class(e, "icon")))
            .filter(|i| name(*i) != "img")
            .map(|i| collapse_text(i, false))
            .filter(|t| !t.is_empty());
        if let Some(props) = find(article, |e| name(e) == "table" && has_class(e, "properties"))
            && let Some(block) = walker.properties(props)
        {
            ctx.blocks.push(block);
        }
        match find(article, |e| has_class(e, "page-body")) {
            Some(body) => walker.children(body, &style, &mut ctx, 1),
            None => walker.children_except(article, |e| name(e) == "header", &style, &mut ctx, 1),
        }
    } else {
        let body = find(root, |e| matches!(name(e), "main" | "article")).or_else(|| find(root, |e| name(e) == "body")).unwrap_or(root);
        walker.element(body, &style, &mut ctx, 0);
        page.title = html_title;
    }
    page.blocks = ctx.finish();
    // The title repeated as the first heading.
    if let Some(title) = &page.title
        && let Some(first) = page.blocks.first()
        && first.kind == BlockType::Heading
        && first.props.level == 1
        && first.children.is_empty()
        && first.text.as_str().trim() == title.trim()
    {
        page.blocks.remove(0);
    }
    page
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(blocks: &[NewBlock]) -> Vec<BlockType> {
        blocks.iter().map(|b| b.kind).collect()
    }

    /// Marks of the first char of `s` in `text` (asserting they cover all of `s`).
    fn marks_of<'a>(text: &'a RichText, s: &str) -> &'a Marks {
        let byte = text.as_str().find(s).unwrap_or_else(|| panic!("no {s:?} in {:?}", text.as_str()));
        let start = text.char_of_byte(byte);
        let marks = text.marks_of_char(start).expect("marks");
        assert!((start..start + s.chars().count()).all(|i| text.marks_of_char(i) == Some(marks)), "{s:?} has mixed marks");
        marks
    }

    const GENERIC: &str = r#"<!DOCTYPE html>
<html>
<head>
  <title>Trip Notes</title>
  <style>body { color: red }</style>
  <script>alert("x")</script>
</head>
<body>
  <nav><a href="/">Home</a></nav>
  <h1>Trip Notes</h1>
  <p>Some   <b>bold</b>, <em>italic</em>, <u>under</u>, <del>gone</del>,
     <code>x = 1</code>, <mark>marked</mark> and a <a href="Other%20Page%2012ab.html">link</a>.<br>
     Second line <a href="javascript:void(0)">no link</a>
     <span style="font-weight:700;color:#e03e3e">red bold</span></p>
  Loose text in body
  <h2>Lists</h2>
  <ul>
    <li>One
      <ul><li>Nested <i>child</i></li></ul>
    </li>
    <li><input type="checkbox" checked> Done task</li>
    <li><input type="checkbox"> Open task</li>
  </ul>
  <ol><li><p>First</p><p>More of first</p></li><li>Second</li></ol>
  <h4>Small heading</h4>
  <blockquote><p>Quoted one</p><p>Quoted two</p><ul><li>in quote</li></ul></blockquote>
  <pre class="language-Rust"><code>fn main() {
    println!("hi");
}
</code></pre>
  <hr>
  <table>
    <tr><th>Name</th><th>Qty</th></tr>
    <tr><td>Apple</td><td><b>3</b></td></tr>
    <tr><td>Pear</td></tr>
  </table>
  <figure><img src="img/photo.png" alt="ignored"><figcaption>A <i>photo</i></figcaption></figure>
  <p>Before <img src="data:image/png;base64,AAAA"> after</p>
  <details><summary>Click me</summary><p>Hidden body</p></details>
  <aside>🔥 Hot tip</aside>
  <footer>Copyright</footer>
</body>
</html>"#;

    #[test]
    fn generic_document() {
        let page = html_to_page(GENERIC);
        assert_eq!(page.title.as_deref(), Some("Trip Notes"));
        assert_eq!(page.icon, None);
        let b = &page.blocks;
        assert_eq!(
            kinds(b),
            vec![
                BlockType::Paragraph,
                BlockType::Paragraph,
                BlockType::Heading,
                BlockType::Bullet,
                BlockType::Todo,
                BlockType::Todo,
                BlockType::Numbered,
                BlockType::Numbered,
                BlockType::Heading,
                BlockType::Quote,
                BlockType::Code,
                BlockType::Divider,
                BlockType::Table,
                BlockType::Image,
                BlockType::Paragraph,
                BlockType::Image,
                BlockType::Paragraph,
                BlockType::Toggle,
                BlockType::Callout,
            ]
        );

        // Inline marks, whitespace collapsing, <br>.
        let p = &b[0].text;
        assert_eq!(p.as_str(), "Some bold, italic, under, gone, x = 1, marked and a link.\nSecond line no link red bold");
        assert!(marks_of(p, "bold").bold);
        assert!(marks_of(p, "italic").italic);
        assert!(marks_of(p, "under").underline);
        assert!(marks_of(p, "gone").strike);
        assert!(marks_of(p, "x = 1").code);
        assert_eq!(marks_of(p, "marked").highlight.as_deref(), Some("yellow"));
        assert_eq!(marks_of(p, "link").link.as_deref(), Some("Other%20Page%2012ab.html"));
        assert!(marks_of(p, "Second line no link").link.is_none());
        let red = marks_of(p, "red bold");
        assert!(red.bold);
        assert_eq!(red.color.as_deref(), Some("red"));
        assert_eq!(b[1].text.as_str(), "Loose text in body");

        // Lists: nested children, todos, multi-paragraph items.
        assert_eq!(b[2].props.level, 2);
        assert_eq!(b[3].text.as_str(), "One");
        assert_eq!(b[3].children.len(), 1);
        assert_eq!(b[3].children[0].kind, BlockType::Bullet);
        assert_eq!(b[3].children[0].text.as_str(), "Nested child");
        assert!(b[4].props.checked);
        assert_eq!(b[4].text.as_str(), "Done task");
        assert!(!b[5].props.checked);
        assert_eq!(b[6].text.as_str(), "First");
        assert_eq!(b[6].children[0].text.as_str(), "More of first");
        assert_eq!(b[8].props.level, 3);

        // Quote: leading paragraphs joined, the list a child.
        assert_eq!(b[9].text.as_str(), "Quoted one\nQuoted two");
        assert_eq!(kinds(&b[9].children), vec![BlockType::Bullet]);

        // Code keeps whitespace, drops one trailing newline.
        assert_eq!(b[10].props.language, "rust");
        assert_eq!(b[10].text.as_str(), "fn main() {\n    println!(\"hi\");\n}");

        // Table: th header, padded rows, marks in cells.
        let t = &b[12];
        assert!(t.props.header);
        assert_eq!(t.rows.len(), 3);
        assert!(t.rows.iter().all(|r| r.len() == 2));
        assert_eq!(t.rows[1][1].as_str(), "3");
        assert!(marks_of(&t.rows[1][1], "3").bold);
        assert_eq!(t.rows[2][1].as_str(), "");

        // Images: figcaption, data: URI split out of its paragraph.
        assert_eq!(b[13].props.url, "img/photo.png");
        assert_eq!(b[13].props.caption, "A photo");
        assert_eq!(b[14].text.as_str(), "Before");
        assert!(b[15].props.url.starts_with("data:image/png"));
        assert_eq!(b[16].text.as_str(), "after");

        assert_eq!(b[17].text.as_str(), "Click me");
        assert_eq!(b[17].children[0].text.as_str(), "Hidden body");
        assert_eq!(b[18].props.emoji, "🔥");
        assert_eq!(b[18].text.as_str(), "Hot tip");

        // Nothing from head, nav, script, footer.
        let all: String = b.iter().map(|b| b.text.as_str().to_owned()).collect();
        assert!(!all.contains("alert") && !all.contains("Home") && !all.contains("Copyright") && !all.contains("color"));
    }

    #[test]
    fn main_article_selection() {
        let html = "<html><head><title>Blog</title></head><body><header><h1>Site name</h1></header><div class=sidebar>Ads</div>\
                    <main><h1>Post title</h1><p>Body text</p></main><div>After</div></body></html>";
        let page = html_to_page(html);
        assert_eq!(page.title.as_deref(), Some("Blog"));
        assert_eq!(kinds(&page.blocks), vec![BlockType::Heading, BlockType::Paragraph]);
        assert_eq!(page.blocks[0].text.as_str(), "Post title");

        let page = html_to_page("<body><article><p>A</p></article><article><p>B</p></article></body>");
        assert_eq!(page.blocks.len(), 1);
        assert_eq!(page.blocks[0].text.as_str(), "A");
        assert_eq!(page.title, None);
    }

    #[test]
    fn whitespace_and_fragments() {
        let page = html_to_page("  <div>\n  a\n  <span> b </span>  c<div>d</div>e<br><br>  </div><p>&nbsp;</p><p> x&nbsp;&nbsp;y </p>");
        let texts: Vec<&str> = page.blocks.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(texts, vec!["a b c", "d", "e", "x  y"]);
        assert!(html_to_page("").blocks.is_empty());
        assert!(html_to_page("<<<>>><p></b></i>unclosed <ul><li>x").blocks.len() >= 2);
        // Lists written directly inside lists (Google Docs, old editors) nest under the previous item.
        let page = html_to_page("<ul><li>a</li><ul><li>b</li></ul><li>c</li></ul>");
        assert_eq!(kinds(&page.blocks), vec![BlockType::Bullet, BlockType::Bullet]);
        assert_eq!(page.blocks[0].children[0].text.as_str(), "b");
    }

    #[test]
    fn styles_and_colors() {
        let html = r#"<b style="font-weight:normal" id="docs-internal-guid-1"><p><span style="font-weight:400;color:#000000;background-color:transparent">plain</span>
            <span style="font-style:italic;text-decoration:line-through;background-color:#fff59d">hi</span>
            <span style="color:rgb(55, 53, 47)">dark</span> <span style="color:#3366cc">blue</span> <font color="green">g</font></p></b>
            <p><mark class="highlight-teal">teal</mark> <mark class="highlight-pink_background">bg</mark></p>"#;
        let page = html_to_page(html);
        let p = &page.blocks[0].text;
        assert!(marks_of(p, "plain").is_plain());
        let hi = marks_of(p, "hi");
        assert!(hi.italic && hi.strike && !hi.bold);
        assert_eq!(hi.highlight.as_deref(), Some("yellow"));
        assert!(marks_of(p, "dark").is_plain());
        assert_eq!(marks_of(p, "blue").color.as_deref(), Some("blue"));
        assert_eq!(marks_of(p, "g").color.as_deref(), Some("green"));
        let n = &page.blocks[1].text;
        assert_eq!(marks_of(n, "teal"), &Marks { color: Some("green".into()), ..Default::default() });
        assert_eq!(marks_of(n, "bg"), &Marks { highlight: Some("pink".into()), ..Default::default() });
    }

    #[test]
    fn todos_outside_lists_and_layout_tables() {
        let html = r#"<div><input type="checkbox" checked="checked"/>Evernote done</div><div><en-todo checked="false"/>Evernote open</div>
            <ul><li role="checkbox" aria-checked="true">Docs item</li></ul>
            <table role="presentation"><tr><td><h2>Inside layout</h2><p>Para</p></td></tr></table>
            <table><thead><tr><td>H</td><td colspan="2">Wide</td></tr></thead><tbody><tr><td>1</td><td>2</td><td>3</td></tr></tbody></table>"#;
        let b = html_to_page(html).blocks;
        assert_eq!(kinds(&b), vec![BlockType::Todo, BlockType::Todo, BlockType::Todo, BlockType::Heading, BlockType::Paragraph, BlockType::Table]);
        assert!(b[0].props.checked && !b[1].props.checked && b[2].props.checked);
        assert_eq!(b[1].text.as_str(), "Evernote open");
        assert!(b[5].props.header);
        assert_eq!(b[5].rows[0].len(), 3);
    }

    #[test]
    fn deep_nesting_does_not_overflow() {
        let n = 2_000;
        let html = format!("{}deep{}", "<div><blockquote><ul><li>".repeat(n), "</li></ul></blockquote></div>".repeat(n));
        let page = std::thread::Builder::new().stack_size(1 << 20).spawn(move || html_to_page(&html)).expect("spawn").join().expect("no overflow");
        fn depth(b: &[NewBlock]) -> usize {
            b.iter().map(|b| 1 + depth(&b.children)).max().unwrap_or(0)
        }
        assert!(depth(&page.blocks) <= MAX_DEPTH);
        fn text(b: &[NewBlock]) -> String {
            b.iter().map(|b| format!("{}{}", b.text.as_str(), text(&b.children))).collect()
        }
        assert!(text(&page.blocks).contains("deep"));
        let html = format!("<p>{}x{}</p>", "<span>".repeat(5_000), "</span>".repeat(5_000));
        assert_eq!(html_to_page(&html).blocks[0].text.as_str(), "x");
    }

    /// Modelled on a page from Notion's "HTML" export.
    const NOTION: &str = r#"<html><head><meta http-equiv="Content-Type" content="text/html; charset=utf-8"/><title>Project Plan</title><style>
/* cspell:disable-file */
/* webkit printing magic: print all background colors */
html { -webkit-print-color-adjust: exact; }
.page-title { font-size: 2.5rem; font-weight: 700; }
</style></head><body><article id="1a2b3c4d-0000-4000-8000-000000000001" class="page sans"><header><img class="page-cover-image" src="https://www.notion.so/images/page-cover/gradients_2.png" style="object-position:center 50%"/><div class="page-header-icon page-header-icon-with-cover"><span class="icon">🚀</span></div><h1 class="page-title">Project Plan</h1><p class="page-description"></p><table class="properties"><tbody><tr class="property-row property-row-created_time"><th><span class="icon property-icon"><svg role="graphics-symbol" viewBox="0 0 16 16" style="width:14px;height:14px;display:block;fill:rgba(55, 53, 47, 0.45)" class="typesCreatedAt"><path d="M8 15.126C11.8623 15.126"></path></svg></span>Created</th><td><time>@March 3, 2024 2:15 PM</time></td></tr><tr class="property-row property-row-multi_select"><th><span class="icon property-icon"><svg role="graphics-symbol" viewBox="0 0 16 16" class="typesMultipleSelect"><path d="M1.91 5.5"></path></svg></span>Tags</th><td><span class="selected-value select-value-color-blue">Work</span><span class="selected-value select-value-color-red">Urgent</span></td></tr></tbody></table></header><div class="page-body"><p id="b0000001" class="">Intro with <strong>bold</strong>, <mark class="highlight-red">red text</mark>, <mark class="highlight-yellow_background">marked</mark> and <span class="notion-text-equation-token" contenteditable="false" tabindex="0" style="user-select:all;-webkit-user-select:all;-moz-user-select:all"><span></span><span><span class="katex"><span class="katex-mathml"><math xmlns="http://www.w3.org/1998/Math/MathML"><semantics><mrow><msup><mi>x</mi><mn>2</mn></msup></mrow><annotation encoding="application/x-tex">x^2</annotation></semantics></math></span><span class="katex-html" aria-hidden="true"><span class="base"><span class="strut" style="height:0.8141em;"></span><span class="mord"><span class="mord mathnormal">x</span></span></span></span></span></span><span>﻿</span></span>.</p><ul id="b0000002" class="to-do-list"><li><div class="checkbox checkbox-on"></div> <span class="to-do-children-checked">Write spec</span><div class="indented"><p id="b0000003" class="">Details here</p></div></li></ul><ul id="b0000004" class="to-do-list"><li><div class="checkbox checkbox-off"></div> <span class="to-do-children-unchecked">Review</span></li></ul><ul id="b0000005" class="toggle"><li><details open=""><summary>More info</summary><p id="b0000006" class="">Hidden text</p></details></li></ul><figure class="block-color-gray_background callout" style="white-space:pre-wrap;display:flex" id="b0000007"><div style="font-size:1.5em"><span class="icon">⚠️</span></div><div style="width:100%"><p id="b0000008" class="">Careful <em>here</em></p><p id="b0000009" class="">Second para</p></div></figure><figure id="b0000010" class="equation"><style>@import url('https://cdnjs.cloudflare.com/ajax/libs/KaTeX/0.16.9/katex.min.css')</style><div class="equation-container"><span class="katex-display"><span class="katex"><span class="katex-mathml"><math xmlns="http://www.w3.org/1998/Math/MathML" display="block"><semantics><mrow><mi>E</mi><mo>=</mo><mi>m</mi><msup><mi>c</mi><mn>2</mn></msup></mrow><annotation encoding="application/x-tex">E = mc^2</annotation></semantics></math></span><span class="katex-html" aria-hidden="true"><span class="base"><span class="mord mathnormal">E</span></span></span></span></span></div></figure><figure id="b0000011" class="image"><a href="Project%20Plan%201a2b3c4d/diagram.png"><img style="width:672px" src="Project%20Plan%201a2b3c4d/diagram.png"/></a><figcaption>Architecture</figcaption></figure><figure id="b0000012" class="link-to-page"><a href="Project%20Plan%201a2b3c4d/Meeting%20Notes%205e6f7a8b.html"><span class="icon">📄</span>Meeting Notes</a></figure><pre id="b0000013" class="code"><code class="language-JavaScript">function hi() {
  return 1;
}</code></pre><div id="b0000014" class="column-list"><div id="b0000015" style="width:50%" class="column"><p id="b0000016" class="">Left</p></div><div id="b0000017" style="width:50%" class="column"><p id="b0000018" class="block-color-blue">Right</p></div></div><figure id="b0000019" class="bookmark source"><a href="https://example.com" class="bookmark source"><div class="bookmark-info"><div class="bookmark-text"><div class="bookmark-title">Example Domain</div><div class="bookmark-description">An example.</div></div><div class="bookmark-href"><img src="https://example.com/favicon.ico" class="icon bookmark-icon"/>https://example.com</div></div></a></figure><figure id="b0000020" class="file"><a href="Project%20Plan%201a2b3c4d/report.pdf"><span class="icon">📎</span>report.pdf</a></figure><table id="b0000021" class="simple-table"><thead class="simple-table-header"><tr id="r1"><th id="c1" class="simple-table-header-color simple-table-header">Name</th><th id="c2" class="simple-table-header-color simple-table-header">Qty</th></tr></thead><tbody><tr id="r2"><td id="c1" class="">Apple</td><td id="c2" class="">3</td></tr></tbody></table><div id="b0000022" class="collection-content"><h4 class="collection-title">Tasks</h4><table class="collection-content"><thead><tr><th><span class="icon property-icon"><svg role="graphics-symbol" viewBox="0 0 16 16" class="typesTitle"><path d="M0.637695"></path></svg></span>Name</th><th><span class="icon property-icon"><svg viewBox="0 0 16 16"><path d="M8"></path></svg></span>Status</th></tr></thead><tbody><tr id="row1"><td class="cell-title"><a href="Tasks%209c8d/Ship%20it%201f2e.html"><span class="icon">📄</span>Ship it</a></td><td class="cell-status"><span class="status-value select-value-color-green"><div class="status-dot status-dot-color-green"></div>Done</span></td></tr></tbody></table></div><ul id="b0000023" class="bulleted-list"><li style="list-style-type:disc">Parent<ul id="b0000024" class="bulleted-list"><li style="list-style-type:circle">Child</li></ul></li></ul><ol type="1" id="b0000025" class="numbered-list" start="1"><li>First</li></ol><blockquote id="b0000026" class="">Quoted<br/>line</blockquote><hr id="b0000027"/><p id="b0000028" class="">
</p></div></article><span class="sans" style="font-size:14px;padding-top:2em"></span></body></html>"#;

    #[test]
    fn notion_export() {
        let page = html_to_page(NOTION);
        assert_eq!(page.title.as_deref(), Some("Project Plan"));
        assert_eq!(page.icon.as_deref(), Some("🚀"));
        let b = &page.blocks;
        assert_eq!(
            kinds(b),
            vec![
                BlockType::Table,
                BlockType::Paragraph,
                BlockType::Todo,
                BlockType::Todo,
                BlockType::Toggle,
                BlockType::Callout,
                BlockType::Equation,
                BlockType::Image,
                BlockType::Paragraph,
                BlockType::Code,
                BlockType::Paragraph,
                BlockType::Paragraph,
                BlockType::Paragraph,
                BlockType::Paragraph,
                BlockType::Table,
                BlockType::Heading,
                BlockType::Table,
                BlockType::Bullet,
                BlockType::Numbered,
                BlockType::Quote,
                BlockType::Divider,
            ]
        );

        // Properties.
        let props = &b[0];
        assert!(!props.props.header);
        let cells: Vec<Vec<&str>> = props.rows.iter().map(|r| r.iter().map(RichText::as_str).collect()).collect();
        assert_eq!(cells, vec![vec!["Created", "@March 3, 2024 2:15 PM"], vec!["Tags", "Work, Urgent"]]);

        // Inline marks and the inline equation.
        let p = &b[1].text;
        assert_eq!(p.as_str(), "Intro with bold, red text, marked and x^2.");
        assert_eq!(marks_of(p, "red text"), &Marks { color: Some("red".into()), ..Default::default() });
        assert_eq!(marks_of(p, "marked"), &Marks { highlight: Some("yellow".into()), ..Default::default() });
        assert_eq!(marks_of(p, "x^2"), &Marks { math: true, ..Default::default() });

        // To-dos with children, toggle, callout.
        assert!(b[2].props.checked);
        assert_eq!(b[2].text.as_str(), "Write spec");
        assert_eq!(b[2].children[0].text.as_str(), "Details here");
        assert!(!b[3].props.checked);
        assert_eq!(b[3].text.as_str(), "Review");
        assert_eq!(b[4].text.as_str(), "More info");
        assert_eq!(b[4].children[0].text.as_str(), "Hidden text");
        assert_eq!(b[5].props.emoji, "⚠️");
        assert_eq!(b[5].text.as_str(), "Careful here");
        assert!(marks_of(&b[5].text, "here").italic);
        assert!(b[5].text.segments().all(|s| s.marks.highlight.is_none()));
        assert_eq!(b[5].children[0].text.as_str(), "Second para");

        assert_eq!(b[6].text.as_str(), "E = mc^2");
        assert_eq!(b[7].props.url, "Project%20Plan%201a2b3c4d/diagram.png");
        assert_eq!(b[7].props.caption, "Architecture");

        // Link to page: one link spanning the whole paragraph.
        let link: Vec<_> = b[8].text.segments().collect();
        assert_eq!(link.len(), 1);
        assert_eq!(link[0].text, "Meeting Notes");
        assert_eq!(link[0].marks.link.as_deref(), Some("Project%20Plan%201a2b3c4d/Meeting%20Notes%205e6f7a8b.html"));

        assert_eq!(b[9].props.language, "javascript");
        assert_eq!(b[9].text.as_str(), "function hi() {\n  return 1;\n}");

        // Columns flattened, colour class on a block.
        assert_eq!(b[10].text.as_str(), "Left");
        assert_eq!(b[11].text.as_str(), "Right");
        assert_eq!(marks_of(&b[11].text, "Right").color.as_deref(), Some("blue"));

        // Bookmark and file: link paragraphs.
        assert_eq!(b[12].text.as_str(), "Example Domain");
        assert_eq!(marks_of(&b[12].text, "Example Domain").link.as_deref(), Some("https://example.com"));
        assert_eq!(b[13].text.as_str(), "report.pdf");
        assert_eq!(marks_of(&b[13].text, "report.pdf").link.as_deref(), Some("Project%20Plan%201a2b3c4d/report.pdf"));

        // Simple table and the database view.
        assert!(b[14].props.header);
        assert_eq!(b[14].rows[1][0].as_str(), "Apple");
        assert_eq!(b[15].text.as_str(), "Tasks");
        let db = &b[16];
        assert!(db.props.header);
        assert_eq!(db.rows[0][0].as_str(), "Name");
        assert_eq!(db.rows[0][1].as_str(), "Status");
        assert_eq!(db.rows[1][0].as_str(), "Ship it");
        assert_eq!(marks_of(&db.rows[1][0], "Ship it").link.as_deref(), Some("Tasks%209c8d/Ship%20it%201f2e.html"));
        assert_eq!(db.rows[1][1].as_str(), "Done");

        assert_eq!(b[17].text.as_str(), "Parent");
        assert_eq!(b[17].children[0].text.as_str(), "Child");
        assert_eq!(b[18].text.as_str(), "First");
        assert_eq!(b[19].text.as_str(), "Quoted\nline");
    }
}
