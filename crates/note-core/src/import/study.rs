//! The study site (its `content/` folder): units, lectures and sub-topics become pages in its
//! look. Its Markdown is the site's own: `:::definition Title` … `:::` boxes become coloured
//! callouts, `![caption](slide:16)` the lecture's slide pictures (from
//! `web/public/assets/slides/`), `## Key takeaways` a box in the unit's colour, and the
//! `## Quiz` section quiz blocks ([`crate::quiz`]). Pictures of diagrams the app drew from
//! the site's inline SVG come as `![caption](diagram:path.png)`.
//!
//! ```text
//! content/<unit>/_unit.md                      title, tagline, icon, order; the unit's text
//! content/<unit>/<NN-lecture>/_lecture.md      title, label (Week 2), summary, source PDFs
//! content/<unit>/<NN-lecture>/<NN-topic>.md    title, slides, summary; lesson, then ## Quiz
//! ```

use std::collections::{BTreeMap, HashSet};

use super::{ASSET_REF, ImportFile, ImportPlan, ImportSource, ImportedPage, PAGE_REF, archive::decode_text, dir_of, name_of};
use crate::doc::{BlockProps, BlockType, NewBlock, parse};
use crate::rich::{Marks, RichText};

/// Where the slide pictures are, from the site's folder.
pub const SLIDES_DIR: &str = "web/public/assets/slides";
/// Pictures the app drew of the site's inline diagrams: `![caption](diagram:path)`.
pub const DIAGRAM: &str = "diagram:";

/// The site's folder inside the import (`""` or `study-site/`), when the files are its
/// `content/`.
pub fn root_of(files: &[&ImportFile]) -> Option<String> {
    files.iter().find_map(|f| {
        let rest = f.path.strip_suffix("/_unit.md")?;
        let (before, _unit) = rest.rsplit_once('/')?;
        let root = before.strip_suffix("content")?;
        (root.is_empty() || root.ends_with('/')).then(|| root.to_owned())
    })
}

/// `key: value` lines between `---` fences at the top, and the text after them.
fn front_matter(text: &str) -> (BTreeMap<String, String>, &str) {
    let mut out = BTreeMap::new();
    let Some(rest) = text.strip_prefix("---\n") else { return (out, text) };
    let Some(end) = rest.find("\n---\n").or_else(|| rest.ends_with("\n---").then(|| rest.len() - 4)) else { return (out, text) };
    for line in rest[..end].lines() {
        if let Some((k, v)) = line.split_once(':') {
            let v = v.trim();
            let v = v.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(v);
            out.insert(k.trim().to_owned(), v.to_owned());
        }
    }
    (out, rest.get(end + 5..).unwrap_or(""))
}

/// A box of the site: its label, emoji and colour (see `crate::doc::CALLOUT_COLORS`).
fn box_kind(kind: &str) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match kind {
        "definition" => ("Definition", "📘", "indigo"),
        "key" => ("Key idea", "🔑", "rose"),
        "example" => ("Example", "🧪", "teal"),
        "intuition" => ("Intuition", "💡", "amber"),
        "pitfall" => ("Common pitfall", "⚠️", "red"),
        "note" => ("Note", "📝", "slate"),
        "tip" => ("Exam tip", "🎯", "green"),
        "algorithm" => ("Algorithm", "⚙️", "violet"),
        "formula" => ("Formula", "🧮", "blue"),
        _ => return None,
    })
}

/// A unit's colour, from its accent: the callout colour nearest it.
fn unit_color(accent: &str) -> &'static str {
    match accent.trim().to_ascii_lowercase().as_str() {
        "#8b5cf6" | "#7c3aed" | "#a855f7" => "violet",
        "#3b82f6" | "#2563eb" | "#0ea5e9" => "blue",
        "#10b981" | "#14b8a6" | "#0d9488" | "#22c55e" => "teal",
        "#f59e0b" | "#f97316" | "#eab308" => "amber",
        "#ef4444" | "#e11d48" | "#f43f5e" => "rose",
        _ => "indigo",
    }
}

/// A unit's icon (the site names Lucide icons) as an emoji.
fn unit_icon(name: &str) -> &'static str {
    match name {
        "scale" => "⚖️",
        "brain" => "🧠",
        "database" => "🗄️",
        "cpu" => "💻",
        "network" => "🌐",
        "code" => "💻",
        "chart" | "bar-chart" => "📊",
        _ => "📚",
    }
}

/// The lecture's PDFs, from `source:` (names may hold commas: each ends in `.pdf`).
fn sources(spec: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for part in spec.split(',') {
        if !cur.is_empty() {
            cur.push(',');
        }
        cur.push_str(part);
        if cur.trim().to_ascii_lowercase().ends_with(".pdf") {
            out.push(cur.trim().to_owned());
            cur.clear();
        }
    }
    out
}

/// The picture of a slide: `slide:16` (of the lecture's first PDF) or `slide:File.pdf#16`.
fn slide_path(root: &str, unit: &str, spec: &str, pdfs: &[String]) -> Option<String> {
    let (file, page) = match spec.rsplit_once('#') {
        Some((file, page)) => {
            let file = file.trim();
            let hit = pdfs.iter().find(|s| *s == file || name_of(s) == name_of(file)).cloned().unwrap_or_else(|| file.to_owned());
            (hit, page)
        }
        None => (pdfs.first()?.clone(), spec),
    };
    let page: u32 = page.trim().parse().ok()?;
    let base = name_of(&file);
    let base = base.strip_suffix(".pdf").or_else(|| base.strip_suffix(".PDF")).unwrap_or(base);
    let base: String = base.chars().fold(String::new(), |mut s, c| {
        if c.is_ascii_alphanumeric() {
            s.push(c);
        } else if !s.ends_with('_') {
            s.push('_');
        }
        s
    });
    Some(format!("{root}{SLIDES_DIR}/{unit}/{base}-p{page:03}.jpg"))
}

/// `<sub>2</sub>` and `<sup>2</sup>` as Unicode where every character has a small form, else
/// the plain text.
fn small_scripts(md: &str) -> String {
    const SUB: (&str, &str) = ("0123456789+-=()aehijklmnoprstuvx", "₀₁₂₃₄₅₆₇₈₉₊₋₌₍₎ₐₑₕᵢⱼₖₗₘₙₒₚᵣₛₜᵤᵥₓ");
    const SUP: (&str, &str) = ("0123456789+-=()in", "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁼⁽⁾ⁱⁿ");
    let mut out = md.to_owned();
    for (tag, (from, to)) in [("sub", SUB), ("sup", SUP)] {
        let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
        while let Some(i) = out.find(&open) {
            let Some(j) = out[i..].find(&close).map(|j| i + j) else { break };
            let inner = &out[i + open.len()..j];
            let small: Option<String> = inner.chars().map(|c| from.chars().position(|f| f == c).and_then(|k| to.chars().nth(k))).collect();
            let replacement = small.unwrap_or_else(|| inner.to_owned());
            out.replace_range(i..j + close.len(), &replacement);
        }
    }
    out
}

/// Inline `<svg>` diagrams (left where the app didn't draw them): dropped, counted.
fn drop_svgs(md: &str, dropped: &mut usize) -> String {
    let mut out = String::with_capacity(md.len());
    let mut rest = md;
    while let Some(i) = rest.find("<svg") {
        let Some(j) = rest[i..].find("</svg>").map(|j| i + j + 6) else { break };
        out.push_str(&rest[..i]);
        *dropped += 1;
        rest = &rest[j..];
    }
    out.push_str(rest);
    out
}

/// What a page needs while its Markdown becomes blocks.
struct Ctx<'a> {
    root: &'a str,
    unit: &'a str,
    pdfs: &'a [String],
    present: &'a HashSet<&'a str>,
    assets: &'a mut Vec<String>,
    missing: &'a mut usize,
    diagrams_dropped: &'a mut usize,
}

impl Ctx<'_> {
    /// Slide and diagram pictures as uploads; ones not in the import are left out.
    fn pictures(&mut self, blocks: Vec<NewBlock>) -> Vec<NewBlock> {
        let mut out = Vec::with_capacity(blocks.len());
        for mut b in blocks {
            if b.kind == BlockType::Image {
                let url = b.props.url.clone();
                let path = if let Some(spec) = url.strip_prefix("slide:") {
                    slide_path(self.root, self.unit, spec, self.pdfs)
                } else {
                    url.strip_prefix(DIAGRAM).map(|p| format!("{}{p}", self.root))
                };
                if let Some(path) = path {
                    if !self.present.contains(path.as_str()) {
                        *self.missing += 1;
                        continue;
                    }
                    if !self.assets.contains(&path) {
                        self.assets.push(path.clone());
                    }
                    b.props.url.clear();
                    b.props.asset = format!("{ASSET_REF}{path}");
                }
            }
            b.children = self.pictures(std::mem::take(&mut b.children));
            out.push(b);
        }
        out
    }

    /// Markdown (no boxes) to blocks.
    fn markdown(&mut self, md: &str) -> Vec<NewBlock> {
        let md = drop_svgs(&small_scripts(md), self.diagrams_dropped);
        let blocks = parse::markdown_to_blocks(&md);
        self.pictures(blocks)
    }

    /// A lesson's Markdown with its `:::kind Title` … `:::` boxes (boxes may hold boxes).
    fn lesson(&mut self, md: &str) -> Vec<NewBlock> {
        let lines: Vec<&str> = md.split_inclusive('\n').collect();
        let inside = fences(&lines);
        let mut out = Vec::new();
        let mut chunk = String::new();
        let mut i = 0;
        while i < lines.len() {
            let Some((kind, title)) = box_start(lines[i]).filter(|_| !inside[i]) else {
                chunk.push_str(lines[i]);
                i += 1;
                continue;
            };
            // Its end: the `:::` that closes it, past any boxes inside.
            let mut depth = 0;
            let mut end = lines.len();
            for (k, l) in lines.iter().enumerate().skip(i + 1) {
                if inside[k] {
                    continue;
                }
                if box_start(l).is_some() {
                    depth += 1;
                } else if l.trim() == ":::" {
                    if depth == 0 {
                        end = k;
                        break;
                    }
                    depth -= 1;
                }
            }
            out.extend(self.markdown(&chunk));
            chunk.clear();
            let text: String = lines[i + 1..end].concat();
            out.push(self.callout(kind, title, &text));
            i = end + 1;
        }
        out.extend(self.markdown(&chunk));
        out
    }

    /// A coloured callout: the label in its colour, the title, and the box's blocks inside.
    fn callout(&mut self, kind: &str, title: &str, text: &str) -> NewBlock {
        let (label, emoji, color) = box_kind(kind).expect("a known box");
        let mut head = RichText::styled(&label.to_uppercase(), Marks { bold: true, color: Some(color.into()), ..Default::default() });
        if !title.is_empty() {
            head.push_str("  ", Marks::default());
            let mut t = parse::markdown_to_blocks(&small_scripts(title)).into_iter().next().map(|b| b.text).unwrap_or_else(|| RichText::plain(title));
            t.format(0..t.char_len(), &crate::rich::MarkPatch::Bold(true));
            head.append(&t);
        }
        let children = into_text(&mut head, self.lesson(text));
        NewBlock::new(BlockType::Callout).with_props(BlockProps { emoji: emoji.into(), color: color.into(), ..Default::default() }).with_text(head).with_children(children)
    }
}

/// A box as one block: its first paragraphs and list items (as `•` and `1.` lines) go into
/// the callout's text under its title; what follows the first other block (a picture, code,
/// a box inside…) stays inside it as blocks.
fn into_text(head: &mut RichText, blocks: Vec<NewBlock>) -> Vec<NewBlock> {
    let mut rest = blocks.into_iter().peekable();
    let (mut prev, mut number) = (None, 0);
    while let Some(b) = rest.next_if(|b| matches!(b.kind, BlockType::Paragraph | BlockType::Bullet | BlockType::Numbered) && b.children.is_empty()) {
        if b.text.as_str().trim().is_empty() {
            continue;
        }
        number = if b.kind == BlockType::Numbered { number + 1 } else { 0 };
        // A line between list items, a blank line between paragraphs.
        let gap = if prev.is_none() || (b.kind != BlockType::Paragraph && prev == Some(b.kind)) { "\n" } else { "\n\n" };
        if !head.as_str().is_empty() {
            head.push_str(gap, Marks::default());
        }
        match b.kind {
            BlockType::Bullet => head.push_str("• ", Marks::default()),
            BlockType::Numbered => head.push_str(&format!("{number}. "), Marks::default()),
            _ => {}
        }
        head.append(&b.text);
        prev = Some(b.kind);
    }
    rest.collect()
}

/// `:::kind Title` opening one of the site's boxes: (kind, title).
fn box_start(line: &str) -> Option<(&str, &str)> {
    let head = line.trim().strip_prefix(":::")?;
    let (kind, title) = head.split_once(char::is_whitespace).unwrap_or((head, ""));
    box_kind(kind).map(|_| (kind, title.trim()))
}

/// Whether each line is inside a ``` or ~~~ fence (fence lines count as inside).
fn fences(lines: &[&str]) -> Vec<bool> {
    let mut open: Option<(char, usize)> = None;
    lines
        .iter()
        .map(|l| {
            let t = l.trim_start();
            let ch = t.chars().next().unwrap_or(' ');
            let run = t.chars().take_while(|c| *c == ch).count();
            let is_fence = matches!(ch, '`' | '~') && run >= 3;
            match open {
                Some((c, n)) => {
                    if is_fence && ch == c && run >= n && t[run..].trim().is_empty() {
                        open = None;
                    }
                    true
                }
                None if is_fence => {
                    open = Some((ch, run));
                    true
                }
                None => false,
            }
        })
        .collect()
}

/// A paragraph in one style.
fn line(text: &str, marks: Marks) -> NewBlock {
    NewBlock::paragraph(RichText::styled(text, marks))
}

fn kicker(text: &str, color: &str) -> NewBlock {
    line(&text.to_uppercase(), Marks { bold: true, color: Some(color.into()), ..Default::default() })
}

fn muted(text: &str) -> NewBlock {
    line(text, Marks { color: Some("gray".into()), ..Default::default() })
}

fn subpage(index: usize) -> NewBlock {
    NewBlock::new(BlockType::Subpage).with_props(BlockProps::subpage(&format!("{PAGE_REF}{index}")))
}

/// Words as the site counts them, for the reading time.
fn words(text: &str) -> usize {
    let mut n = 0;
    let mut in_word = false;
    for c in text.chars() {
        if c.is_alphanumeric() {
            if !in_word {
                n += 1;
            }
            in_word = true;
        } else if !(in_word && matches!(c, '\'' | '’' | '.' | '-')) {
            in_word = false;
        }
    }
    n
}

/// `## Key takeaways` and what follows it (to the next heading) as a box in the unit's colour.
fn takeaways(blocks: Vec<NewBlock>, color: &str) -> Vec<NewBlock> {
    let mut out = Vec::with_capacity(blocks.len());
    let mut iter = blocks.into_iter().peekable();
    while let Some(b) = iter.next() {
        if b.kind == BlockType::Heading && b.props.level <= 2 && b.text.as_str().trim().eq_ignore_ascii_case("key takeaways") {
            let mut inside = Vec::new();
            while iter.peek().is_some_and(|n| !(n.kind == BlockType::Heading && n.props.level <= 2)) {
                inside.push(iter.next().expect("peeked"));
            }
            let mut head = RichText::styled("KEY TAKEAWAYS", Marks { bold: true, color: Some(color.into()), ..Default::default() });
            let inside = into_text(&mut head, inside);
            out.push(NewBlock::new(BlockType::Callout).with_props(BlockProps { emoji: "✅".into(), color: color.into(), ..Default::default() }).with_text(head).with_children(inside));
        } else {
            out.push(b);
        }
    }
    out
}

/// Splits a lesson at its `## Quiz` heading: the lesson, and the quiz section.
fn split_quiz(body: &str) -> (&str, &str) {
    let mut at = 0;
    for l in body.split_inclusive('\n') {
        if l.trim_end().eq_ignore_ascii_case("## quiz") {
            return (&body[..at], &body[at + l.len()..]);
        }
        at += l.len();
    }
    (body, "")
}

/// Plans the study site's pages (see the module docs).
pub fn plan(files: &[&ImportFile], root: &str) -> ImportPlan {
    let mut plan = ImportPlan { source: ImportSource::StudySite, ..Default::default() };
    let content = format!("{root}content/");
    let present: HashSet<&str> = files.iter().map(|f| f.path.as_str()).collect();
    let text_of = |path: &str| files.iter().find(|f| f.path == path).map(|f| decode_text(&f.data).replace("\r\n", "\n"));

    // unit dir → (order, front matter, body); lecture dir → topic files.
    let mut units: Vec<(i64, String, BTreeMap<String, String>, String)> = Vec::new();
    for f in files.iter().filter(|f| f.path.starts_with(&content) && f.path.ends_with("/_unit.md")) {
        let Some(text) = text_of(&f.path) else { continue };
        let (fm, body) = front_matter(&text);
        let order = fm.get("order").and_then(|o| o.trim().parse().ok()).unwrap_or(i64::MAX);
        units.push((order, dir_of(&f.path).to_owned(), fm.clone(), body.trim().to_owned()));
    }
    units.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));

    let (mut n_lectures, mut n_topics, mut n_questions) = (0, 0, 0);
    let (mut missing, mut dropped) = (0usize, 0usize);
    let mut assets: Vec<String> = Vec::new();
    plan.pages.push(ImportedPage { parent: None, title: "Study Hub".into(), icon: Some("🎓".into()), blocks: Vec::new(), path: format!("{root}content"), daily_root: false, daily_date: None });
    let mut unit_pages = Vec::new();

    for (_, unit_dir, ufm, ubody) in &units {
        let unit = name_of(unit_dir);
        let color = unit_color(ufm.get("accent").map_or("", String::as_str));
        let title = ufm.get("title").cloned().unwrap_or_else(|| unit.to_owned());
        let u = plan.pages.len();
        unit_pages.push((u, ufm.get("tagline").cloned().unwrap_or_default()));
        plan.pages.push(ImportedPage { parent: Some(0), title, icon: Some(unit_icon(ufm.get("icon").map_or("", String::as_str)).into()), blocks: Vec::new(), path: unit_dir.clone(), daily_root: false, daily_date: None });
        let mut unit_blocks = Vec::new();
        if let Some(t) = ufm.get("tagline") {
            unit_blocks.push(line(t, Marks { italic: true, color: Some("gray".into()), ..Default::default() }));
        }
        let mut ctx = Ctx { root, unit, pdfs: &[], present: &present, assets: &mut assets, missing: &mut missing, diagrams_dropped: &mut dropped };
        unit_blocks.extend(ctx.lesson(ubody));
        unit_blocks.push(NewBlock::new(BlockType::Heading).with_props(BlockProps::heading(2)).with_text(RichText::plain("Lectures")));

        // Lectures: folders with a `_lecture.md`, in name order.
        let mut lectures: Vec<&str> = files.iter().filter_map(|f| f.path.strip_suffix("/_lecture.md")).filter(|d| dir_of(d) == unit_dir).collect();
        lectures.sort();
        lectures.dedup();
        for lec_dir in lectures {
            let Some(text) = text_of(&format!("{lec_dir}/_lecture.md")) else { continue };
            let (lfm, lbody) = front_matter(&text);
            let pdfs = sources(lfm.get("source").map_or("", String::as_str));
            let label = lfm.get("label").cloned().unwrap_or_default();
            let l = plan.pages.len();
            n_lectures += 1;
            unit_blocks.push(subpage(l));
            let summary = lfm.get("summary").cloned().unwrap_or_default();
            if !label.is_empty() || !summary.is_empty() {
                unit_blocks.push(muted(&[label.as_str(), summary.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" · ")));
            }
            plan.pages.push(ImportedPage { parent: Some(u), title: lfm.get("title").cloned().unwrap_or_else(|| name_of(lec_dir).to_owned()), icon: None, blocks: Vec::new(), path: lec_dir.to_owned(), daily_root: false, daily_date: None });

            let mut lec_blocks = Vec::new();
            if !label.is_empty() {
                lec_blocks.push(kicker(&format!("{label} · Lecture"), color));
            }
            let mut ctx = Ctx { root, unit, pdfs: &pdfs, present: &present, assets: &mut assets, missing: &mut missing, diagrams_dropped: &mut dropped };
            lec_blocks.extend(ctx.lesson(lbody.trim()));
            lec_blocks.push(NewBlock::new(BlockType::Heading).with_props(BlockProps::heading(2)).with_text(RichText::plain("Sub-topics")));

            let mut topics: Vec<&str> = files.iter().map(|f| f.path.as_str()).filter(|p| dir_of(p) == lec_dir && p.ends_with(".md") && !name_of(p).starts_with('_')).collect();
            topics.sort();
            let count = topics.len();
            for (k, path) in topics.into_iter().enumerate() {
                let Some(text) = text_of(path) else { continue };
                let (tfm, tbody) = front_matter(&text);
                let (lesson, quiz) = split_quiz(tbody);
                let questions = crate::quiz::split_section(quiz);
                n_topics += 1;
                n_questions += questions.len();
                let t = plan.pages.len();
                lec_blocks.push(subpage(t));
                if let Some(s) = tfm.get("summary") {
                    lec_blocks.push(muted(s));
                }
                let mut blocks = vec![kicker(&format!("{} · Sub-topic {} of {count}", if label.is_empty() { "Lecture" } else { &label }, k + 1), color)];
                let minutes = (words(lesson) as f64 / 180.0).round().max(1.0) as usize;
                let mut meta = vec![format!("~{minutes} min read")];
                if !questions.is_empty() {
                    meta.push(format!("{} quiz {}", questions.len(), if questions.len() == 1 { "question" } else { "questions" }));
                }
                if let Some(s) = tfm.get("slides").filter(|s| !s.trim().is_empty()) {
                    meta.push(format!("Slides {}", s.trim()));
                }
                blocks.push(muted(&meta.join(" · ")));
                let mut ctx = Ctx { root, unit, pdfs: &pdfs, present: &present, assets: &mut assets, missing: &mut missing, diagrams_dropped: &mut dropped };
                blocks.extend(takeaways(ctx.lesson(lesson.trim()), color));
                if !questions.is_empty() {
                    blocks.push(NewBlock::new(BlockType::Heading).with_props(BlockProps::heading(2)).with_text(RichText::plain("Quiz")));
                    blocks.extend(questions.into_iter().map(|q| NewBlock::new(BlockType::Quiz).with_text(RichText::plain(&q))));
                }
                plan.pages.push(ImportedPage { parent: Some(l), title: tfm.get("title").cloned().unwrap_or_else(|| super::stem_of(path).to_owned()), icon: None, blocks, path: path.to_owned(), daily_root: false, daily_date: None });
            }
            plan.pages[l].blocks = lec_blocks;
        }
        plan.pages[u].blocks = unit_blocks;
    }

    // The home page: what's here, and the units.
    let plural = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let mut home = vec![
        line("Every lecture rewritten as complete, exact, well-explained lessons, with a quiz on every sub-topic to check you really understood it.", Marks::default()),
        muted(&[plural(units.len(), "unit", "units"), plural(n_lectures, "lecture", "lectures"), plural(n_topics, "sub-topic", "sub-topics"), plural(n_questions, "quiz question", "quiz questions")].join(" · ")),
    ];
    for (u, tagline) in unit_pages {
        home.push(subpage(u));
        if !tagline.is_empty() {
            home.push(muted(&tagline));
        }
    }
    plan.pages[0].blocks = home;
    plan.assets = assets;
    if missing > 0 {
        plan.warnings.push(format!("{} not found and left out", plural(missing, "slide picture was", "slide pictures were")));
    }
    if dropped > 0 {
        plan.warnings.push(format!("{} drawn in the lessons {} left out", plural(dropped, "diagram", "diagrams"), if dropped == 1 { "was" } else { "were" }));
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, text: &str) -> ImportFile {
        ImportFile { path: path.into(), data: text.as_bytes().to_vec() }
    }

    fn site() -> Vec<ImportFile> {
        vec![
            file("study-site/content/ethics/_unit.md", "---\ntitle: Data Ethics\ntagline: People and data\naccent: #8b5cf6\nicon: scale\norder: 1\n---\nThis unit treats data analysis as **work done by people**.\n"),
            file("study-site/content/ethics/02-ethics-1/_lecture.md", "---\ntitle: Ethics 1 - Challenges, frameworks\nlabel: Week 2\nsummary: Attitudes and stakeholders.\nsource: 2026-02-Ethics.pdf\n---\nThe first Ethics lecture.\n"),
            file(
                "study-site/content/ethics/02-ethics-1/01-course-map.md",
                "---\ntitle: The course map\nslides: 15-17\nsummary: How the OLM organises topics.\n---\nIntro with CO<sub>2</sub> and x<sup>2</sup>.\n\n## The map\n\n:::definition Open Learner Model (OLM)\nThe unit's spreadsheet of topics.\n\n:::pitfall Inside\nNested box.\n:::\n:::\n\n![The OLM hierarchy](slide:16)\n\n![Missing](slide:99)\n\n<svg viewBox=\"0 0 10 10\"><rect/></svg>\n\n![A diagram](diagram:diagrams/ethics/one.png)\n\n```\n:::not a box\n```\n\n## Key takeaways\n\n- The OLM holds every topic.\n\n## Quiz\n\n### Q1 [mcq]\nWhich region?\n\n- [ ] A\n- [x] B\n\nExplanation: Because B.\n\n### Q2 [tf]\nTrue?\n\nanswer: true\n\nExplanation: Yes.\n",
            ),
            file("study-site/web/public/assets/slides/ethics/2026_02_Ethics-p016.jpg", "JPG"),
            file("study-site/diagrams/ethics/one.png", "PNG"),
            file("study-site/content/ethics/02-ethics-1/notes.txt", "not a page"),
        ]
    }

    #[test]
    fn a_box_is_one_block_up_to_its_first_picture() {
        let blocks = parse::markdown_to_blocks("First *part*.\n\nSecond part.\n\n- one\n- two\n\n1. a\n2. b\n\n![Slide](slide:3)\n\nAfter the picture.\n");
        let mut head = RichText::plain("KEY IDEA  Title");
        let rest = into_text(&mut head, blocks);
        assert_eq!(head.as_str(), "KEY IDEA  Title\nFirst part.\n\nSecond part.\n\n• one\n• two\n\n1. a\n2. b");
        assert!(head.segments().any(|s| s.text == "part" && s.marks.italic), "marks are kept");
        assert_eq!(rest.iter().map(|b| b.kind).collect::<Vec<_>>(), [BlockType::Image, BlockType::Paragraph]);
    }

    #[test]
    fn finds_the_sites_folder() {
        let files = site();
        let refs: Vec<&ImportFile> = files.iter().collect();
        assert_eq!(root_of(&refs).as_deref(), Some("study-site/"));
        let plain = [file("Notes/_unit.md", "x")];
        assert_eq!(root_of(&plain.iter().collect::<Vec<_>>()), None);
    }

    #[test]
    fn units_lectures_and_topics_in_the_sites_look() {
        let files = site();
        let refs: Vec<&ImportFile> = files.iter().collect();
        let plan = plan(&refs, "study-site/");
        assert_eq!(plan.source, ImportSource::StudySite);
        let titles: Vec<&str> = plan.pages.iter().map(|p| p.title.as_str()).collect();
        assert_eq!(titles, ["Study Hub", "Data Ethics", "Ethics 1 - Challenges, frameworks", "The course map"]);
        assert_eq!(plan.pages.iter().map(|p| p.parent).collect::<Vec<_>>(), [None, Some(0), Some(1), Some(2)]);
        assert_eq!(plan.pages[1].icon.as_deref(), Some("⚖️"));
        assert!(plan.pages[0].blocks.iter().any(|b| b.text.as_str() == "1 unit · 1 lecture · 1 sub-topic · 2 quiz questions"));

        let topic = &plan.pages[3].blocks;
        assert_eq!(topic[0].text.as_str(), "WEEK 2 · SUB-TOPIC 1 OF 1");
        assert_eq!(topic[0].text.runs()[0].marks.color.as_deref(), Some("violet"), "the unit's colour");
        assert_eq!(topic[1].text.as_str(), "~1 min read · 2 quiz questions · Slides 15-17");
        assert_eq!(topic[2].text.as_str(), "Intro with CO₂ and x².");

        // The box as one block: its label, title and text; the box inside it.
        let def = topic.iter().find(|b| b.kind == BlockType::Callout && b.props.color == "indigo").expect("the definition box");
        assert_eq!(def.text.as_str(), "DEFINITION  Open Learner Model (OLM)\nThe unit's spreadsheet of topics.");
        assert_eq!(def.props.emoji, "📘");
        assert_eq!(def.children.len(), 1);
        assert!(def.children[0].kind == BlockType::Callout && def.children[0].props.color == "red" && def.children[0].text.as_str() == "COMMON PITFALL  Inside\nNested box.");

        // Slides and diagrams become uploads; a missing slide and an undrawn SVG are left out.
        let images: Vec<&NewBlock> = topic.iter().filter(|b| b.kind == BlockType::Image).collect();
        assert_eq!(images.len(), 2);
        assert_eq!(images[0].props.asset, format!("{ASSET_REF}study-site/web/public/assets/slides/ethics/2026_02_Ethics-p016.jpg"));
        assert_eq!(images[0].props.caption, "The OLM hierarchy");
        assert_eq!(images[1].props.asset, format!("{ASSET_REF}study-site/diagrams/ethics/one.png"));
        assert_eq!(plan.assets.len(), 2);
        assert_eq!(plan.warnings, ["1 slide picture was not found and left out", "1 diagram drawn in the lessons was left out"]);

        // A box marker inside a code fence is code.
        assert!(topic.iter().any(|b| b.kind == BlockType::Code && b.text.as_str() == ":::not a box"));

        // Key takeaways in the unit's colour; then the quiz.
        let take = topic.iter().find(|b| b.text.as_str() == "KEY TAKEAWAYS\n• The OLM holds every topic.").expect("takeaways");
        assert_eq!((take.props.color.as_str(), take.children.len()), ("violet", 0));
        let quiz: Vec<&NewBlock> = topic.iter().filter(|b| b.kind == BlockType::Quiz).collect();
        assert_eq!(quiz.len(), 2);
        assert!(crate::quiz::parse(quiz[1].text.as_str()).is_ok());
        assert!(topic.iter().any(|b| b.kind == BlockType::Heading && b.text.as_str() == "Quiz"));

        // The lecture lists its topics with their summaries; the unit its lectures.
        let lecture = &plan.pages[2].blocks;
        assert_eq!(lecture[0].text.as_str(), "WEEK 2 · LECTURE");
        assert!(lecture.iter().any(|b| b.kind == BlockType::Subpage && b.props.page == format!("{PAGE_REF}3")));
        assert!(lecture.iter().any(|b| b.text.as_str() == "How the OLM organises topics."));
        assert!(plan.pages[1].blocks.iter().any(|b| b.text.as_str() == "Week 2 · Attitudes and stakeholders."));
    }

    #[test]
    fn slide_names_follow_the_site() {
        let pdfs = sources("2026-02-Ethics.pdf, Week 3, part 2.pdf");
        assert_eq!(pdfs, ["2026-02-Ethics.pdf", "Week 3, part 2.pdf"]);
        assert_eq!(slide_path("", "os", "7", &pdfs).as_deref(), Some("web/public/assets/slides/os/2026_02_Ethics-p007.jpg"));
        assert_eq!(slide_path("", "os", "Week 3, part 2.pdf#12", &pdfs).as_deref(), Some("web/public/assets/slides/os/Week_3_part_2-p012.jpg"));
        assert_eq!(slide_path("", "os", "x", &pdfs), None);
    }
}
