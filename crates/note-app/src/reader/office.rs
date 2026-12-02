//! Word (`.docx`), OpenDocument (`.odt`, `.odp`) and PowerPoint (`.pptx`) files: zips of XML,
//! read for their text, lists, tables and pictures (not their layout). Element names are matched
//! without their namespaces, which files name differently.

use std::collections::HashMap;
use std::io::{Cursor, Read};

use roxmltree::Node;

use super::{Deck, Doc, Part, Run, Slide};

/// Largest part of a zip read (a document's XML, a picture).
const MAX_ENTRY: u64 = 256 * 1024 * 1024;
/// Most XML elements read from one part (a guard against files made to hang a reader).
const MAX_NODES: u32 = 20_000_000;

/// The start of a Word 97–2003, Excel 97–2003 or PowerPoint 97–2003 file.
const OLD_OFFICE: &[u8] = b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1";

struct Zip<'a> {
    zip: zip::ZipArchive<Cursor<&'a [u8]>>,
}

impl<'a> Zip<'a> {
    fn open(data: &'a [u8], what: &str) -> Result<Zip<'a>, String> {
        if data.starts_with(OLD_OFFICE) {
            return Err(format!("This is an older {what} (from Office 97–2003), which Notes can't read. Open it in another app."));
        }
        zip::ZipArchive::new(Cursor::new(data)).map(|zip| Zip { zip }).map_err(|_| format!("Notes couldn't read this {what}: it may be damaged."))
    }

    fn bytes(&mut self, name: &str) -> Option<Vec<u8>> {
        let mut file = self.zip.by_name(name.trim_start_matches('/')).ok()?;
        let mut out = Vec::new();
        (&mut file).take(MAX_ENTRY).read_to_end(&mut out).ok()?;
        Some(out)
    }

    fn text(&mut self, name: &str) -> Option<String> {
        self.bytes(name).map(|b| String::from_utf8_lossy(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&b)).into_owned())
    }

    fn names(&self) -> Vec<String> {
        self.zip.file_names().filter_map(Result::ok).map(|n| n.into_owned()).collect()
    }
}

fn parse(text: &str) -> Option<roxmltree::Document<'_>> {
    roxmltree::Document::parse_with_options(text, roxmltree::ParsingOptions { allow_dtd: true, nodes_limit: MAX_NODES, ..Default::default() }).ok()
}

/// An attribute by its name without namespace.
fn attr<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes().find(|a| a.name() == name).map(|a| a.value())
}

fn is(node: Node, name: &str) -> bool {
    node.is_element() && node.tag_name().name() == name
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|c| is(*c, name))
}

fn children<'a, 'i>(node: Node<'a, 'i>, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children().filter(move |c| is(*c, name))
}

fn descendant<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.descendants().find(|c| is(*c, name))
}

/// A Word on/off property (`<w:b/>`, `<w:b w:val="0"/>`).
fn on(props: Option<Node>, name: &str) -> bool {
    props.and_then(|p| child(p, name)).is_some_and(|n| !matches!(attr(n, "val"), Some("0" | "false" | "none" | "off")))
}

/// A relationships file (`_rels/x.xml.rels`): id → path of the part it names, inside the zip.
fn relationships(zip: &mut Zip, part: &str) -> HashMap<String, (String, String)> {
    let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
    let rels = if dir.is_empty() { format!("_rels/{file}.rels") } else { format!("{dir}/_rels/{file}.rels") };
    let mut out = HashMap::new();
    let Some(text) = zip.text(&rels) else { return out };
    let Some(doc) = parse(&text) else { return out };
    for rel in doc.descendants().filter(|n| is(*n, "Relationship")) {
        if attr(rel, "TargetMode") == Some("External") {
            continue;
        }
        if let (Some(id), Some(target)) = (attr(rel, "Id"), attr(rel, "Target")) {
            out.insert(id.to_owned(), (resolve(dir, target), attr(rel, "Type").unwrap_or_default().to_owned()));
        }
    }
    out
}

/// `target` from a part in `dir`, as a path inside the zip (`../media/a.png` from `ppt/slides`
/// is `ppt/media/a.png`).
fn resolve(dir: &str, target: &str) -> String {
    let mut parts: Vec<&str> = if target.starts_with('/') { Vec::new() } else { dir.split('/').filter(|s| !s.is_empty()).collect() };
    for seg in target.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

/// Joins runs that look the same, and drops empty ones.
fn tidy(runs: Vec<Run>) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    for r in runs.into_iter().filter(|r| !r.text.is_empty()) {
        match out.last_mut() {
            Some(last) if (last.bold, last.italic, last.underline, last.strike, last.code) == (r.bold, r.italic, r.underline, r.strike, r.code) => last.text.push_str(&r.text),
            _ => out.push(r),
        }
    }
    out
}

/// A Word or OpenDocument text file.
pub fn read_document(data: &[u8]) -> Result<Doc, String> {
    let mut zip = Zip::open(data, "document")?;
    if let Some(main) = main_part(&mut zip, "officeDocument").filter(|p| zip.names().contains(p)) {
        return docx(&mut zip, &main);
    }
    if zip.names().iter().any(|n| n == "content.xml") {
        return odf_text(&mut zip);
    }
    Err("Notes couldn't find the text in this document.".into())
}

/// The package's main part (`word/document.xml`), from `_rels/.rels`.
fn main_part(zip: &mut Zip, kind: &str) -> Option<String> {
    relationships(zip, "").into_values().find(|(_, t)| t.ends_with(&format!("/{kind}"))).map(|(p, _)| p)
}

// ---- Word ----------------------------------------------------------------------------------

#[derive(Default)]
struct Style {
    name: String,
    based_on: Option<String>,
    outline: Option<u8>,
    numbering: Option<(String, u8)>,
}

/// A list level's numbering: its format (`decimal`, `bullet`…), text (`%1.`) and first number.
#[derive(Clone)]
struct Level {
    format: String,
    text: String,
    start: u32,
}

struct Word {
    styles: HashMap<String, Style>,
    /// numId → its levels.
    lists: HashMap<String, Vec<Level>>,
    /// numId → the count at each level.
    counts: HashMap<String, Vec<u32>>,
    rels: HashMap<String, (String, String)>,
}

fn docx(zip: &mut Zip, main: &str) -> Result<Doc, String> {
    let text = zip.text(main).ok_or("Notes couldn't read this document's text.")?;
    let xml = parse(&text).ok_or("Notes couldn't read this document: its text is damaged.")?;
    let mut word = Word { styles: word_styles(zip, main), lists: word_lists(zip, main), counts: HashMap::new(), rels: relationships(zip, main) };
    let mut doc = Doc::default();
    let body = descendant(xml.root(), "body").ok_or("This document has no text.")?;
    word_blocks(&mut word, zip, body, &mut doc);
    Ok(doc)
}

fn word_styles(zip: &mut Zip, main: &str) -> HashMap<String, Style> {
    let mut out = HashMap::new();
    let path = relationships(zip, main).into_values().find(|(_, t)| t.ends_with("/styles")).map_or_else(|| "word/styles.xml".to_owned(), |(p, _)| p);
    let Some(text) = zip.text(&path) else { return out };
    let Some(xml) = parse(&text) else { return out };
    for s in xml.descendants().filter(|n| is(*n, "style")) {
        let Some(id) = attr(s, "styleId") else { continue };
        let ppr = child(s, "pPr");
        let numbering = ppr.and_then(|p| child(p, "numPr")).and_then(|n| Some((attr(child(n, "numId")?, "val")?.to_owned(), child(n, "ilvl").and_then(|l| attr(l, "val")).and_then(|v| v.parse().ok()).unwrap_or(0))));
        out.insert(
            id.to_owned(),
            Style {
                name: child(s, "name").and_then(|n| attr(n, "val")).unwrap_or(id).to_lowercase(),
                based_on: child(s, "basedOn").and_then(|n| attr(n, "val")).map(str::to_owned),
                outline: ppr.and_then(|p| child(p, "outlineLvl")).and_then(|n| attr(n, "val")).and_then(|v| v.parse().ok()),
                numbering,
            },
        );
    }
    out
}

fn word_lists(zip: &mut Zip, main: &str) -> HashMap<String, Vec<Level>> {
    let mut out = HashMap::new();
    let path = relationships(zip, main).into_values().find(|(_, t)| t.ends_with("/numbering")).map_or_else(|| "word/numbering.xml".to_owned(), |(p, _)| p);
    let Some(text) = zip.text(&path) else { return out };
    let Some(xml) = parse(&text) else { return out };
    let mut abstracts: HashMap<&str, Vec<Level>> = HashMap::new();
    for a in xml.descendants().filter(|n| is(*n, "abstractNum")) {
        let Some(id) = attr(a, "abstractNumId") else { continue };
        let mut levels = vec![Level { format: "bullet".into(), text: "•".into(), start: 1 }; 9];
        for l in children(a, "lvl") {
            let Some(i) = attr(l, "ilvl").and_then(|v| v.parse::<usize>().ok()).filter(|i| *i < 9) else { continue };
            levels[i] = Level {
                format: child(l, "numFmt").and_then(|n| attr(n, "val")).unwrap_or("decimal").to_owned(),
                text: child(l, "lvlText").and_then(|n| attr(n, "val")).unwrap_or_default().to_owned(),
                start: child(l, "start").and_then(|n| attr(n, "val")).and_then(|v| v.parse().ok()).unwrap_or(1),
            };
        }
        abstracts.insert(id, levels);
    }
    for n in xml.descendants().filter(|n| is(*n, "num")) {
        if let (Some(id), Some(levels)) = (attr(n, "numId"), child(n, "abstractNumId").and_then(|a| attr(a, "val")).and_then(|a| abstracts.get(a))) {
            out.insert(id.to_owned(), levels.clone());
        }
    }
    out
}

impl Word {
    /// A paragraph style's heading level (1–4), following the styles it's based on.
    fn heading(&self, style: &str) -> Option<u8> {
        let mut id = Some(style.to_owned());
        for _ in 0..8 {
            let s = self.styles.get(id.as_deref()?)?;
            if s.name == "title" {
                return Some(1);
            }
            if let Some(n) = s.name.strip_prefix("heading ").and_then(|n| n.trim().parse::<u8>().ok()) {
                return Some(n.clamp(1, 4));
            }
            if let Some(level) = s.outline.filter(|l| *l < 9) {
                return Some((level + 1).min(4));
            }
            id = s.based_on.clone();
        }
        None
    }

    fn style_numbering(&self, style: &str) -> Option<(String, u8)> {
        let mut id = Some(style.to_owned());
        for _ in 0..8 {
            let s = self.styles.get(id.as_deref()?)?;
            if s.numbering.is_some() {
                return s.numbering.clone();
            }
            id = s.based_on.clone();
        }
        None
    }

    /// The marker of the next item of list `num` at `level`: counts it, and starts the levels
    /// below over.
    fn marker(&mut self, num: &str, level: u8) -> Option<String> {
        let levels = self.lists.get(num)?;
        let level = usize::from(level).min(8);
        let counts = self.counts.entry(num.to_owned()).or_insert_with(|| levels.iter().map(|l| l.start.saturating_sub(1)).collect());
        counts[level] += 1;
        for (deeper, l) in counts.iter_mut().zip(levels).skip(level + 1) {
            *deeper = l.start.saturating_sub(1);
        }
        let this = &levels[level];
        if this.format == "none" {
            return None;
        }
        if this.format == "bullet" {
            // Bullets drawn with symbol fonts (Wingdings, Symbol) aren't characters to show.
            let c = this.text.chars().next().filter(|c| !('\u{F000}'..='\u{F0FF}').contains(c) && !c.is_whitespace());
            return Some(c.map_or("•".to_owned(), |c| c.to_string()));
        }
        let mut text = if this.text.is_empty() { format!("%{}.", level + 1) } else { this.text.clone() };
        for (i, (count, l)) in counts.iter().zip(levels).enumerate().take(level + 1) {
            text = text.replace(&format!("%{}", i + 1), &number(*count, &l.format));
        }
        Some(text)
    }
}

/// A list number in a numbering format.
fn number(n: u32, format: &str) -> String {
    let letters = |upper: bool| {
        let mut s = String::new();
        let mut k = n.max(1);
        while k > 0 {
            k -= 1;
            let c = (b'a' + (k % 26) as u8) as char;
            s.insert(0, if upper { c.to_ascii_uppercase() } else { c });
            k /= 26;
        }
        s
    };
    let roman = |upper: bool| {
        let mut s = String::new();
        let mut k = n.min(3999);
        for (v, r) in [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")] {
            while k >= v {
                s.push_str(r);
                k -= v;
            }
        }
        if upper { s.to_uppercase() } else { s }
    };
    match format {
        "lowerLetter" => letters(false),
        "upperLetter" => letters(true),
        "lowerRoman" => roman(false),
        "upperRoman" => roman(true),
        "ganada" => ["가", "나", "다", "라", "마", "바", "사", "아", "자", "차", "카", "타", "파", "하"].get((n.max(1) as usize - 1) % 14).copied().unwrap_or("가").to_owned(),
        _ => n.to_string(),
    }
}

/// The paragraphs and tables of a body (or a cell, or a content control).
fn word_blocks(word: &mut Word, zip: &mut Zip, node: Node, doc: &mut Doc) {
    for n in node.children().filter(Node::is_element) {
        match n.tag_name().name() {
            "p" => word_paragraph(word, zip, n, doc),
            "tbl" => {
                let rows: Vec<Vec<String>> = children(n, "tr")
                    .map(|tr| {
                        children(tr, "tc")
                            .map(|tc| {
                                let mut cell = Doc::default();
                                word_blocks(word, zip, tc, &mut cell);
                                cell.text().trim().to_owned()
                            })
                            .collect()
                    })
                    .filter(|r: &Vec<String>| !r.is_empty())
                    .collect();
                if !rows.is_empty() {
                    doc.parts.push(Part::Table(rows));
                }
            }
            "sdt" => {
                if let Some(content) = child(n, "sdtContent") {
                    word_blocks(word, zip, content, doc);
                }
            }
            "customXml" | "ins" | "moveTo" => word_blocks(word, zip, n, doc),
            _ => {}
        }
    }
}

fn word_paragraph(word: &mut Word, zip: &mut Zip, p: Node, doc: &mut Doc) {
    let ppr = child(p, "pPr");
    let style = ppr.and_then(|n| child(n, "pStyle")).and_then(|n| attr(n, "val")).unwrap_or_default().to_owned();
    let mut runs = Vec::new();
    let mut pictures = Vec::new();
    word_runs(p, &mut runs, &mut pictures);
    let runs = tidy(runs);
    // A paragraph's own list, else its style's; numId 0 takes a style's list off.
    let own = ppr.and_then(|n| child(n, "numPr")).map(|n| (child(n, "numId").and_then(|i| attr(i, "val")).map(str::to_owned), child(n, "ilvl").and_then(|l| attr(l, "val")).and_then(|v| v.parse::<u8>().ok())));
    let list = match own {
        Some((Some(id), level)) => Some((id, level.unwrap_or(0))),
        Some((None, level)) => word.style_numbering(&style).map(|(id, l)| (id, level.unwrap_or(l))),
        None => word.style_numbering(&style),
    }
    .filter(|(id, _)| id != "0");
    let indent = ppr.and_then(|n| child(n, "ind")).and_then(|n| attr(n, "left").or_else(|| attr(n, "start"))).and_then(|v| v.parse::<i32>().ok()).map_or(0, |twips| (twips / 720).clamp(0, 6) as u8);
    let heading = word.heading(&style);
    let quote = word.styles.get(&style).is_some_and(|s| s.name.contains("quote"));
    if !runs.is_empty() || pictures.is_empty() {
        match (heading, list) {
            (Some(level), None) if !runs.is_empty() => doc.parts.push(Part::Heading(level, runs)),
            (_, Some((num, level))) => {
                let marker = word.marker(&num, level);
                doc.parts.push(Part::Para { runs, indent: level + 1, marker, quote });
            }
            _ => {
                // Empty paragraphs are spacing: one at a time is enough, and none at the start.
                let spaced = match doc.parts.last() {
                    None => true,
                    Some(Part::Para { runs, .. }) => runs.is_empty(),
                    _ => false,
                };
                if !(runs.is_empty() && spaced) {
                    doc.parts.push(Part::Para { runs, indent, marker: None, quote });
                }
            }
        }
    }
    for id in pictures {
        if let Some(data) = word.rels.get(&id).map(|(path, _)| path.clone()).and_then(|path| zip.bytes(&path)) {
            let part = doc.picture(data);
            doc.parts.push(part);
        }
    }
}

/// The runs of a paragraph (in links, insertions, fields and content controls too), and the
/// relationship ids of its pictures.
fn word_runs(node: Node, runs: &mut Vec<Run>, pictures: &mut Vec<String>) {
    for n in node.children().filter(Node::is_element) {
        match n.tag_name().name() {
            "r" => {
                let rpr = child(n, "rPr");
                let style = Run {
                    text: String::new(),
                    bold: on(rpr, "b"),
                    italic: on(rpr, "i"),
                    underline: on(rpr, "u"),
                    strike: on(rpr, "strike") || on(rpr, "dstrike"),
                    code: false,
                };
                let mut text = String::new();
                for c in n.children().filter(Node::is_element) {
                    match c.tag_name().name() {
                        "t" => text.push_str(c.text().unwrap_or_default()),
                        "tab" | "ptab" => text.push('\t'),
                        "br" | "cr" => text.push('\n'),
                        "noBreakHyphen" => text.push('-'),
                        "drawing" | "pict" | "object" => {
                            for blip in c.descendants().filter(|d| is(*d, "blip") || is(*d, "imagedata")) {
                                if let Some(id) = attr(blip, "embed").or_else(|| attr(blip, "id")) {
                                    pictures.push(id.to_owned());
                                }
                            }
                        }
                        "AlternateContent" => word_runs(c, runs, pictures),
                        _ => {}
                    }
                }
                runs.push(Run { text, ..style });
            }
            "hyperlink" | "ins" | "moveTo" | "smartTag" | "fldSimple" | "customXml" | "bdo" | "dir" => word_runs(n, runs, pictures),
            "sdt" => {
                if let Some(content) = child(n, "sdtContent") {
                    word_runs(content, runs, pictures);
                }
            }
            "AlternateContent" => {
                if let Some(choice) = child(n, "Choice").or_else(|| child(n, "Fallback")) {
                    word_runs(choice, runs, pictures);
                }
            }
            _ => {}
        }
    }
}

// ---- OpenDocument --------------------------------------------------------------------------

/// Text styles by name (bold, italic, underline, strike-through), and list styles by name
/// (whether each level is numbered).
struct Odf {
    text: HashMap<String, Run>,
    lists: HashMap<String, Vec<bool>>,
    /// Paragraph style → its parent, to find headings and titles.
    parents: HashMap<String, String>,
}

fn odf_styles(zip: &mut Zip) -> Odf {
    let mut odf = Odf { text: HashMap::new(), lists: HashMap::new(), parents: HashMap::new() };
    for part in ["styles.xml", "content.xml"] {
        let Some(text) = zip.text(part) else { continue };
        let Some(xml) = parse(&text) else { continue };
        for s in xml.descendants().filter(|n| is(*n, "style")) {
            let Some(name) = attr(s, "name") else { continue };
            if let Some(parent) = attr(s, "parent-style-name") {
                odf.parents.insert(name.to_owned(), parent.to_owned());
            }
            if let Some(t) = child(s, "text-properties") {
                let run = Run {
                    text: String::new(),
                    bold: attr(t, "font-weight").is_some_and(|w| w == "bold" || w.parse::<u32>().is_ok_and(|n| n >= 600)),
                    italic: attr(t, "font-style").is_some_and(|s| s == "italic" || s == "oblique"),
                    underline: attr(t, "text-underline-style").is_some_and(|s| s != "none"),
                    strike: attr(t, "text-line-through-style").is_some_and(|s| s != "none"),
                    code: false,
                };
                odf.text.insert(name.to_owned(), run);
            }
        }
        for l in xml.descendants().filter(|n| is(*n, "list-style")) {
            let Some(name) = attr(l, "name") else { continue };
            let mut levels = vec![false; 10];
            for level in l.children().filter(Node::is_element) {
                if let Some(i) = attr(level, "level").and_then(|v| v.parse::<usize>().ok()).filter(|i| (1..=10).contains(i)) {
                    levels[i - 1] = level.tag_name().name() == "list-level-style-number";
                }
            }
            odf.lists.insert(name.to_owned(), levels);
        }
    }
    odf
}

impl Odf {
    fn heading(&self, style: &str) -> Option<u8> {
        let mut name = style.to_owned();
        for _ in 0..8 {
            let lower = name.to_lowercase().replace("_20_", " ");
            if lower == "title" {
                return Some(1);
            }
            if let Some(n) = lower.strip_prefix("heading ").and_then(|n| n.trim().parse::<u8>().ok()) {
                return Some(n.clamp(1, 4));
            }
            name = self.parents.get(&name)?.clone();
        }
        None
    }
}

fn odf_text(zip: &mut Zip) -> Result<Doc, String> {
    let styles = odf_styles(zip);
    let text = zip.text("content.xml").ok_or("Notes couldn't read this document's text.")?;
    let xml = parse(&text).ok_or("Notes couldn't read this document: its text is damaged.")?;
    let body = descendant(xml.root(), "text").or_else(|| descendant(xml.root(), "body")).ok_or("This document has no text.")?;
    let mut doc = Doc::default();
    odf_blocks(&styles, zip, body, &mut doc, &mut OdfList::default());
    Ok(doc)
}

/// Where we are in lists: their depth, style and counts.
#[derive(Default)]
struct OdfList {
    depth: u8,
    style: Option<String>,
    counts: Vec<u32>,
}

fn odf_blocks(styles: &Odf, zip: &mut Zip, node: Node, doc: &mut Doc, list: &mut OdfList) {
    for n in node.children().filter(Node::is_element) {
        match n.tag_name().name() {
            "h" => {
                let (runs, pictures) = odf_runs(styles, n);
                let level = attr(n, "outline-level").and_then(|v| v.parse::<u8>().ok()).unwrap_or(1).clamp(1, 4);
                if !runs.is_empty() {
                    doc.parts.push(Part::Heading(level, runs));
                }
                odf_pictures(zip, pictures, doc);
            }
            "p" => {
                let (runs, pictures) = odf_runs(styles, n);
                let heading = attr(n, "style-name").and_then(|s| styles.heading(s));
                if list.depth > 0 {
                    // A list item's first paragraph has the marker; the next ones line up with it.
                    let first = n.prev_sibling_element().is_none();
                    let numbered = list.style.as_ref().and_then(|s| styles.lists.get(s)).is_some_and(|l| l[usize::from(list.depth - 1).min(9)]);
                    let marker = first.then(|| if numbered { format!("{}.", list.counts.last().copied().unwrap_or(1)) } else { "•".to_owned() });
                    doc.parts.push(Part::Para { runs, indent: list.depth, marker, quote: false });
                } else if let (Some(level), false) = (heading, runs.is_empty()) {
                    doc.parts.push(Part::Heading(level, runs));
                } else if !runs.is_empty() || pictures.is_empty() {
                    doc.parts.push(Part::para(runs));
                }
                odf_pictures(zip, pictures, doc);
            }
            "list" => {
                let style = attr(n, "style-name").map(str::to_owned).or_else(|| list.style.clone());
                let outer = std::mem::replace(list, OdfList { depth: list.depth + 1, style, counts: list.counts.clone() });
                list.counts.push(0);
                for item in n.children().filter(|c| is(*c, "list-item") || is(*c, "list-header")) {
                    if let Some(c) = list.counts.last_mut() {
                        *c += 1;
                    }
                    odf_blocks(styles, zip, item, doc, list);
                }
                *list = outer;
            }
            "table" => {
                let mut rows = Vec::new();
                for row in n.descendants().filter(|r| is(*r, "table-row")) {
                    let mut cells = Vec::new();
                    for cell in row.children().filter(|c| is(*c, "table-cell") || is(*c, "covered-table-cell")) {
                        let repeat = attr(cell, "number-columns-repeated").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).min(64);
                        let mut inner = Doc::default();
                        odf_blocks(styles, zip, cell, &mut inner, &mut OdfList::default());
                        let text = inner.text().trim().to_owned();
                        cells.extend(std::iter::repeat_n(text, repeat));
                    }
                    rows.push(cells);
                }
                if !rows.is_empty() {
                    doc.parts.push(Part::Table(rows));
                }
            }
            "section" | "index-body" | "table-of-content" | "illustration-index" | "alphabetical-index" | "user-index" | "bibliography" => odf_blocks(styles, zip, n, doc, list),
            "frame" => odf_pictures(zip, frame_pictures(n), doc),
            _ => {}
        }
    }
}

fn frame_pictures(n: Node) -> Vec<String> {
    n.descendants().filter(|d| is(*d, "image")).filter_map(|d| attr(d, "href").map(str::to_owned)).collect()
}

fn odf_pictures(zip: &mut Zip, pictures: Vec<String>, doc: &mut Doc) {
    for href in pictures {
        if let Some(data) = zip.bytes(href.trim_start_matches("./")) {
            let part = doc.picture(data);
            doc.parts.push(part);
        }
    }
}

/// A paragraph's runs (through spans and links), and the pictures in it.
fn odf_runs(styles: &Odf, p: Node) -> (Vec<Run>, Vec<String>) {
    fn walk(styles: &Odf, node: Node, style: &Run, runs: &mut Vec<Run>, pictures: &mut Vec<String>) {
        for n in node.children() {
            if n.is_text() {
                // Runs of spaces in XML text are one space, as ODF says.
                let mut text = String::new();
                for c in n.text().unwrap_or_default().chars() {
                    let c = if c.is_whitespace() { ' ' } else { c };
                    if !(c == ' ' && text.ends_with(' ')) {
                        text.push(c);
                    }
                }
                runs.push(Run { text, ..style.clone() });
                continue;
            }
            if !n.is_element() {
                continue;
            }
            match n.tag_name().name() {
                "span" | "a" | "meta" | "ruby" | "ruby-base" => {
                    let inner = attr(n, "style-name").and_then(|s| styles.text.get(s)).map_or_else(|| style.clone(), |s| Run { bold: s.bold || style.bold, italic: s.italic || style.italic, underline: s.underline || style.underline, strike: s.strike || style.strike, ..style.clone() });
                    walk(styles, n, &inner, runs, pictures);
                }
                "s" => runs.push(Run { text: " ".repeat(attr(n, "c").and_then(|c| c.parse().ok()).unwrap_or(1).min(200)), ..style.clone() }),
                "tab" => runs.push(Run { text: "\t".into(), ..style.clone() }),
                "line-break" => runs.push(Run { text: "\n".into(), ..style.clone() }),
                "frame" => pictures.extend(frame_pictures(n)),
                // Footnotes' text, bookmarks, changes and annotations aren't in the line.
                _ => {}
            }
        }
    }
    let base = attr(p, "style-name").and_then(|s| styles.text.get(s)).cloned().unwrap_or_default();
    let (mut runs, mut pictures) = (Vec::new(), Vec::new());
    walk(styles, p, &base, &mut runs, &mut pictures);
    (tidy(runs), pictures)
}

// ---- Slides --------------------------------------------------------------------------------

/// A PowerPoint or OpenDocument presentation.
pub fn read_deck(data: &[u8]) -> Result<Deck, String> {
    let mut zip = Zip::open(data, "slide deck")?;
    if let Some(main) = main_part(&mut zip, "officeDocument").filter(|p| zip.names().contains(p)) {
        return pptx(&mut zip, &main);
    }
    if zip.names().iter().any(|n| n == "content.xml") {
        return odp(&mut zip);
    }
    Err("Notes couldn't find the slides in this file.".into())
}

fn pptx(zip: &mut Zip, main: &str) -> Result<Deck, String> {
    let rels = relationships(zip, main);
    let text = zip.text(main).ok_or("Notes couldn't read this slide deck.")?;
    let xml = parse(&text).ok_or("Notes couldn't read this slide deck: it's damaged.")?;
    // Each `sldId` has a number (`id`) and a relationship (`r:id`, the same name in a namespace).
    let mut paths: Vec<String> = xml.descendants().filter(|n| is(*n, "sldId")).filter_map(|n| n.attributes().find(|a| a.name() == "id" && a.namespace().is_some()).and_then(|a| rels.get(a.value())).map(|(p, _)| p.clone())).collect();
    if paths.is_empty() {
        // No list (or one we can't follow): the slide files in their numbers' order.
        let mut found: Vec<(u32, String)> = zip.names().into_iter().filter_map(|n| n.strip_prefix("ppt/slides/slide").and_then(|r| r.strip_suffix(".xml")).and_then(|k| k.parse().ok()).map(|k| (k, n.clone()))).collect();
        found.sort();
        paths = found.into_iter().map(|(_, n)| n).collect();
    }
    let mut deck = Deck::default();
    for path in paths {
        let Some(text) = zip.text(&path) else { continue };
        let Some(xml) = parse(&text) else { continue };
        let rels = relationships(zip, &path);
        let mut slide = Slide { hidden: attr(xml.root_element(), "show") == Some("0"), ..Default::default() };
        if let Some(tree) = descendant(xml.root(), "spTree") {
            let mut media = Vec::new();
            shapes(tree, &mut slide, &mut media);
            for id in media {
                if let Some(data) = rels.get(&id).and_then(|(p, _)| zip.bytes(p)) {
                    deck.media.push(data);
                    slide.parts.push(Part::Picture(deck.media.len() - 1));
                }
            }
        }
        // The speaker's notes: the body of the notes page.
        if let Some((notes, _)) = rels.values().find(|(_, t)| t.ends_with("/notesSlide"))
            && let Some(text) = zip.text(notes)
            && let Some(xml) = parse(&text)
        {
            for sp in xml.descendants().filter(|n| is(*n, "sp")) {
                if placeholder(sp).as_deref() == Some("body")
                    && let Some(body) = child(sp, "txBody")
                {
                    slide.notes.extend(children(body, "p").map(|p| super::plain(&slide_runs(p))).filter(|t| !t.trim().is_empty()));
                }
            }
        }
        deck.slides.push(slide);
    }
    Ok(deck)
}

/// A shape's placeholder type: `title`, `body`… (`obj` for a placeholder that doesn't say).
fn placeholder(sp: Node) -> Option<String> {
    let ph = descendant(child(sp, "nvSpPr")?, "ph")?;
    Some(attr(ph, "type").unwrap_or("obj").to_owned())
}

/// The shapes of a slide, in order: titles, text, tables, and the ids of its pictures.
fn shapes(tree: Node, slide: &mut Slide, media: &mut Vec<String>) {
    for n in tree.children().filter(Node::is_element) {
        match n.tag_name().name() {
            "sp" => {
                let kind = placeholder(n);
                let Some(body) = child(n, "txBody") else { continue };
                match kind.as_deref() {
                    Some("title" | "ctrTitle") => {
                        let title: Vec<String> = children(body, "p").map(|p| super::plain(&slide_runs(p))).filter(|t| !t.trim().is_empty()).collect();
                        if slide.title.is_empty() {
                            slide.title = title.join(" ");
                        } else {
                            slide.parts.push(Part::Heading(2, vec![Run::plain(title.join(" "))]));
                        }
                    }
                    // Slide numbers, dates and footers repeat on every slide.
                    Some("sldNum" | "dt" | "ftr" | "hdr") => {}
                    kind => {
                        let bulleted = matches!(kind, Some("body" | "obj"));
                        let mut counts = [0u32; 9];
                        for p in children(body, "p") {
                            let runs = slide_runs(p);
                            if runs.is_empty() {
                                continue;
                            }
                            let ppr = child(p, "pPr");
                            let level = ppr.and_then(|n| attr(n, "lvl")).and_then(|v| v.parse::<usize>().ok()).unwrap_or(0).min(8);
                            let marker = match ppr {
                                Some(pp) if child(pp, "buNone").is_some() => None,
                                Some(pp) if child(pp, "buAutoNum").is_some() => {
                                    counts[level] += 1;
                                    counts[level + 1..].iter_mut().for_each(|c| *c = 0);
                                    Some(format!("{}.", counts[level]))
                                }
                                Some(pp) if child(pp, "buChar").is_some() => Some(child(pp, "buChar").and_then(|b| attr(b, "char")).filter(|c| !c.chars().any(|c| ('\u{F000}'..='\u{F0FF}').contains(&c))).unwrap_or("•").to_owned()),
                                _ if bulleted => Some("•".to_owned()),
                                _ => None,
                            };
                            slide.parts.push(Part::Para { runs, indent: level as u8 + u8::from(marker.is_some()), marker, quote: false });
                        }
                    }
                }
            }
            "pic" => {
                if let Some(id) = descendant(n, "blip").and_then(|b| attr(b, "embed")) {
                    media.push(id.to_owned());
                }
            }
            "graphicFrame" => {
                if let Some(table) = descendant(n, "tbl") {
                    let rows: Vec<Vec<String>> = children(table, "tr").map(|tr| children(tr, "tc").map(|tc| children(child(tc, "txBody").unwrap_or(tc), "p").map(|p| super::plain(&slide_runs(p))).collect::<Vec<_>>().join("\n")).collect()).collect();
                    if !rows.is_empty() {
                        slide.parts.push(Part::Table(rows));
                    }
                }
            }
            "grpSp" => shapes(n, slide, media),
            "AlternateContent" => {
                if let Some(choice) = child(n, "Fallback").or_else(|| child(n, "Choice")) {
                    shapes(choice, slide, media);
                }
            }
            _ => {}
        }
    }
}

/// A slide paragraph's runs.
fn slide_runs(p: Node) -> Vec<Run> {
    let mut runs = Vec::new();
    for r in p.children().filter(Node::is_element) {
        match r.tag_name().name() {
            "r" | "fld" => {
                let rpr = child(r, "rPr");
                let flag = |name: &str| rpr.and_then(|n| attr(n, name)).is_some_and(|v| v == "1" || v == "true");
                runs.push(Run {
                    text: child(r, "t").and_then(|t| t.text()).unwrap_or_default().to_owned(),
                    bold: flag("b"),
                    italic: flag("i"),
                    underline: rpr.and_then(|n| attr(n, "u")).is_some_and(|u| u != "none"),
                    strike: rpr.and_then(|n| attr(n, "strike")).is_some_and(|s| s != "noStrike"),
                    code: false,
                });
            }
            "br" => runs.push(Run::plain("\n")),
            _ => {}
        }
    }
    tidy(runs)
}

fn odp(zip: &mut Zip) -> Result<Deck, String> {
    let styles = odf_styles(zip);
    let text = zip.text("content.xml").ok_or("Notes couldn't read this slide deck.")?;
    let xml = parse(&text).ok_or("Notes couldn't read this slide deck: it's damaged.")?;
    let mut deck = Deck::default();
    for page in xml.descendants().filter(|n| is(*n, "page") && n.parent_element().is_some_and(|p| is(p, "presentation"))) {
        let mut slide = Slide::default();
        let mut doc = Doc::default();
        for frame in page.children().filter(|c| is(*c, "frame") || is(*c, "custom-shape") || is(*c, "g")) {
            let class = attr(frame, "class").unwrap_or_default();
            if let Some(tb) = child(frame, "text-box").or_else(|| (!is(frame, "frame")).then_some(frame)) {
                if class == "title" && slide.title.is_empty() {
                    slide.title = tb.descendants().filter(|n| is(*n, "p")).map(|p| super::plain(&odf_runs(&styles, p).0)).collect::<Vec<_>>().join(" ");
                    continue;
                }
                let start = doc.parts.len();
                odf_blocks(&styles, zip, tb, &mut doc, &mut OdfList::default());
                if class == "outline" {
                    // The body's paragraphs are its bullet points.
                    for part in &mut doc.parts[start..] {
                        if let Part::Para { marker: m @ None, indent, .. } = part {
                            *m = Some("•".into());
                            *indent = (*indent).max(1);
                        }
                    }
                }
            } else {
                odf_pictures(zip, frame_pictures(frame), &mut doc);
            }
        }
        if let Some(notes) = child(page, "notes") {
            for frame in notes.descendants().filter(|n| is(*n, "frame") && attr(*n, "class") == Some("notes")) {
                slide.notes.extend(frame.descendants().filter(|n| is(*n, "p")).map(|p| super::plain(&odf_runs(&styles, p).0)).filter(|t| !t.trim().is_empty()));
            }
        }
        // The slide's pictures move into the deck's.
        let offset = deck.media.len();
        deck.media.append(&mut doc.media);
        slide.parts = doc.parts.into_iter().map(|p| if let Part::Picture(i) = p { Part::Picture(i + offset) } else { p }).collect();
        deck.slides.push(slide);
    }
    Ok(deck)
}

#[cfg(test)]
mod tests {
    use super::super::samples;
    use super::*;

    #[test]
    fn a_word_document_reads_with_headings_lists_tables_and_pictures() {
        let mut doc = read_document(&samples::docx()).unwrap();
        // Two empty paragraphs in a row are one space.
        assert_eq!(doc.parts.iter().filter(|p| matches!(p, Part::Para { runs, .. } if runs.is_empty())).count(), 1);
        doc.parts.retain(|p| !matches!(p, Part::Para { runs, .. } if runs.is_empty()));
        assert_eq!(doc.parts[0], Part::Heading(1, vec![Run::plain("Field trip")]));
        let Part::Para { runs, .. } = &doc.parts[1] else { panic!("{:?}", doc.parts[1]) };
        assert_eq!(runs, &vec![Run::plain("We leave at "), Run { text: "nine".into(), bold: true, ..Default::default() }, Run::plain(", back by five.")]);
        assert_eq!(doc.parts[2], Part::Heading(2, vec![Run::plain("Bring")]));
        assert!(matches!(&doc.parts[3], Part::Para { marker: Some(m), indent: 1, .. } if m == "1."));
        assert!(matches!(&doc.parts[4], Part::Para { marker: Some(m), indent: 1, .. } if m == "2."));
        assert!(matches!(&doc.parts[5], Part::Para { marker: Some(m), indent: 2, .. } if m == "a)"), "{:?}", doc.parts[5]);
        assert!(matches!(&doc.parts[6], Part::Para { marker: Some(m), indent: 1, .. } if m == "•"));
        assert_eq!(doc.parts[7], Part::Table(vec![vec!["Who".into(), "Lunch".into()], vec!["Kim".into(), "Gimbap".into()]]));
        assert_eq!(doc.parts[8], Part::Picture(0));
        assert!(doc.media[0].starts_with(b"\x89PNG"));
        assert!(doc.text().contains("한국어도"), "{}", doc.text());
        assert!(!doc.text().contains("deleted"), "deleted text stays out");
    }

    #[test]
    fn an_opendocument_text_reads_too() {
        let doc = read_document(&samples::odt()).unwrap();
        assert_eq!(doc.parts[0], Part::Heading(1, vec![Run::plain("Minutes")]));
        let Part::Para { runs, .. } = &doc.parts[1] else { panic!() };
        assert_eq!(runs, &vec![Run::plain("Agreed: "), Run { text: "ship it".into(), italic: true, ..Default::default() }]);
        assert!(matches!(&doc.parts[2], Part::Para { marker: Some(m), indent: 1, runs, .. } if m == "1." && super::super::plain(runs) == "First"));
        assert!(matches!(&doc.parts[3], Part::Para { marker: Some(m), .. } if m == "2."));
        assert_eq!(doc.parts[4], Part::Table(vec![vec!["a".into(), "b".into()]]));
    }

    #[test]
    fn slides_read_in_order_with_titles_bullets_pictures_and_notes() {
        let deck = read_deck(&samples::pptx()).unwrap();
        assert_eq!(deck.slides.len(), 2);
        assert_eq!(deck.slides[0].title, "Quarterly review");
        assert_eq!(deck.slides[0].parts, vec![Part::para(vec![Run::plain("Kim · March")])]);
        let second = &deck.slides[1];
        assert_eq!(second.title, "Numbers");
        assert!(matches!(&second.parts[0], Part::Para { marker: Some(m), indent: 1, .. } if m == "•"));
        assert!(matches!(&second.parts[1], Part::Para { marker: Some(m), indent: 2, runs, .. } if m == "•" && runs[0].bold));
        assert_eq!(second.parts[2], Part::Picture(0));
        assert_eq!(second.notes, vec!["Say the numbers slowly.".to_owned()]);
        assert!(deck.slides[1].hidden && !deck.slides[0].hidden);
    }

    #[test]
    fn old_office_files_and_other_zips_say_what_they_are() {
        let old = [OLD_OFFICE, b"rest of an old file".as_slice()].concat();
        assert!(read_document(&old).unwrap_err().contains("97–2003"));
        assert!(read_deck(&old).unwrap_err().contains("97–2003"));
        assert!(read_document(b"not a zip").is_err());
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("hello.txt", zip::write::SimpleFileOptions::default()).unwrap();
        std::io::Write::write_all(&mut zip, b"hi").unwrap();
        let other = zip.finish().unwrap().into_inner();
        assert!(read_document(&other).is_err());
        assert!(read_deck(&other).is_err());
    }

    #[test]
    fn paths_and_numbers() {
        assert_eq!(resolve("ppt/slides", "../media/image1.png"), "ppt/media/image1.png");
        assert_eq!(resolve("word", "media/a.png"), "word/media/a.png");
        assert_eq!(resolve("word", "/word/media/a.png"), "word/media/a.png");
        assert_eq!(number(28, "lowerLetter"), "ab");
        assert_eq!(number(14, "upperRoman"), "XIV");
        assert_eq!(number(3, "ganada"), "다");
        assert_eq!(number(7, "decimal"), "7");
    }
}
