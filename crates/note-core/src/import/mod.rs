//! Importing notes: exports of this app (pages, files, the calendar and health logs), Notion
//! exports (Markdown & CSV, or HTML), Obsidian vaults and other folders of Markdown, single
//! Markdown, text, HTML and CSV files, iCalendar (`.ics`) files, and the study site's lessons
//! ([`study`]).
//!
//! [`plan_import`] reads the files into an [`ImportPlan`]: pages (parents first) with their
//! blocks, the archive files they use, calendar events and health log rows. Links between
//! pages and to files are placeholders ([`PAGE_REF`], [`ASSET_REF`]) that whoever creates
//! the pages swaps for real ids.
//!
//! Folders become the tree. A folder's page is `Name/Name.md` (this app's export, Obsidian's
//! folder notes) or `Name.md` beside the folder (Notion, which also suffixes every name with
//! a 32-digit id). In a Notion export, `Name.csv` beside a folder is a database: a page with
//! the database as a spreadsheet file (`Name.xlsx`, made from the CSV with every row), whose
//! sub-pages are its rows, the pages in the folder. In other folders of notes, a folder
//! without a page of its own becomes an empty page holding its contents.
//!
//! A page's first `# heading` is its title (`# 🚀 Title` also sets the icon). A paragraph that
//! is only a link to one of the page's sub-pages becomes a sub-page block; sub-pages nothing
//! links to get one at the end (the "## Sub-pages" list this app's export writes is dropped).
//! Relative links, `[[wikilinks]]` and links to notion.so pages that are part of the import
//! become page links; images and files inside the import become uploads.

pub mod archive;
pub mod data;
pub mod html;
pub mod ics;
pub mod study;
pub mod syntax;
pub mod table;
pub mod xlsx;

use std::collections::{HashMap, HashSet};

use base64::Engine as _;
use chrono::{DateTime, NaiveDate, Utc};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::api::EventInput;
use crate::doc::{BlockProps, BlockType, NewBlock, parse};
use crate::rich::{Marks, RichText};
use archive::decode_text;
use data::HealthRow;
use syntax::{Properties, WIKILINK};

/// A file of the import (POSIX path relative to its root).
#[derive(Clone, Debug)]
pub struct ImportFile {
    pub path: String,
    pub data: Vec<u8>,
}

/// Page links point at `PAGE_REF` + the index of the target in [`ImportPlan::pages`].
pub const PAGE_REF: &str = "import-page:";
/// Uploads point at `ASSET_REF` + the path of the file.
pub const ASSET_REF: &str = "import-asset:";

/// What the files look like, for the person importing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportSource {
    /// An export of this app.
    Notes,
    Notion,
    Obsidian,
    #[default]
    Markdown,
    Html,
    Spreadsheet,
    Text,
    Calendar,
    /// The study site's lessons and quizzes ([`study`]).
    StudySite,
}

impl ImportSource {
    pub fn label(self) -> &'static str {
        match self {
            ImportSource::Notes => "Notes export",
            ImportSource::Notion => "Notion export",
            ImportSource::Obsidian => "Obsidian vault",
            ImportSource::Markdown => "Markdown",
            ImportSource::Html => "HTML",
            ImportSource::Spreadsheet => "CSV",
            ImportSource::Text => "Text",
            ImportSource::Calendar => "Calendar",
            ImportSource::StudySite => "Study site",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ImportedPage {
    /// Index of the parent in [`ImportPlan::pages`] (always earlier), `None` at the top.
    pub parent: Option<usize>,
    pub title: String,
    pub icon: Option<String>,
    pub blocks: Vec<NewBlock>,
    /// The file it was read from (the folder, for a page made for a folder).
    pub path: String,
    /// The "Daily notes" page of an export.
    pub daily_root: bool,
    /// A daily note of an export.
    pub daily_date: Option<NaiveDate>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImportedEvent {
    pub input: EventInput,
    /// The page it links to, as an index into [`ImportPlan::pages`].
    pub page: Option<usize>,
}

#[derive(Clone, Debug, Default)]
pub struct ImportPlan {
    pub source: ImportSource,
    /// Parents before their children.
    pub pages: Vec<ImportedPage>,
    /// Paths of the files the pages use (see [`ImportPlan::file`]).
    pub assets: Vec<String>,
    /// Files that were written inside pages (`data:` images).
    pub inline_files: Vec<ImportFile>,
    pub events: Vec<ImportedEvent>,
    /// Health log rows of an export, with the member who logged them.
    pub health: Vec<HealthRow>,
    /// What was left out or changed, in words.
    pub warnings: Vec<String>,
}

impl ImportPlan {
    /// The bytes of an asset path, from the import's files or the inline ones.
    pub fn file<'a>(&'a self, files: &'a [ImportFile], path: &str) -> Option<&'a [u8]> {
        self.inline_files.iter().chain(files).find(|f| f.path == path).map(|f| f.data.as_slice())
    }

    /// Who logged the health rows, with how many each, in order of appearance.
    pub fn health_members(&self) -> Vec<(String, usize)> {
        let mut out: Vec<(String, usize)> = Vec::new();
        for row in &self.health {
            match out.iter_mut().find(|(m, _)| *m == row.member) {
                Some((_, n)) => *n += 1,
                None => out.push((row.member.clone(), 1)),
            }
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.pages.is_empty() && self.events.is_empty() && self.health.is_empty()
    }
}

/// How to read times.
#[derive(Clone, Debug)]
pub struct PlanOptions {
    /// The importer's time zone (floating calendar times, sleep times of an export).
    pub zone: Option<chrono_tz::Tz>,
    pub now: DateTime<Utc>,
    /// The files are a vault this app keeps (see `crate::vault`): only Markdown files are
    /// pages, named by their file, and every folder is a page.
    pub vault: bool,
}

/// A time zone by its IANA name (`Asia/Seoul`).
pub fn zone(name: &str) -> Option<chrono_tz::Tz> {
    name.parse().ok()
}

impl Default for PlanOptions {
    fn default() -> Self {
        PlanOptions { zone: None, now: Utc::now(), vault: false }
    }
}

// ---------------------------------------------------------------------------
// Paths and names
// ---------------------------------------------------------------------------

fn dir_of(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..i])
}

fn name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn ext_of(path: &str) -> String {
    let name = name_of(path);
    name.rfind('.').filter(|i| *i > 0).map(|i| name[i + 1..].to_lowercase()).unwrap_or_default()
}

/// The file name without its extension.
fn stem_of(path: &str) -> &str {
    let name = name_of(path);
    match name.rfind('.').filter(|i| *i > 0) {
        Some(i) => &name[..i],
        None => name,
    }
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() { name.to_owned() } else { format!("{dir}/{name}") }
}

/// The 32-digit id Notion appends to names: `Page 0123…cdef`.
fn notion_id(name: &str) -> Option<&str> {
    let i = name.len().checked_sub(32)?;
    let id = name.get(i..)?;
    (id.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) && name[..i].ends_with(' ')).then_some(id)
}

/// A name without Notion's id (and the `_all` of a database's full CSV).
fn strip_notion_id(name: &str) -> &str {
    let name = name.strip_suffix("_all").unwrap_or(name);
    match notion_id(name) {
        Some(id) => name[..name.len() - id.len()].trim_end(),
        None => name,
    }
}

/// Resolves `href` (relative, percent-encoded) against the directory of `from`.
fn resolve(from: &str, href: &str) -> Option<String> {
    if href.contains("://") || href.starts_with('#') || href.starts_with("mailto:") || href.starts_with('/') || href.starts_with("data:") {
        return None;
    }
    let href = href.split(['#', '?']).next().unwrap_or(href);
    let decoded = percent_decode(href);
    let mut parts: Vec<&str> = dir_of(from).split('/').filter(|s| !s.is_empty()).collect();
    for seg in decoded.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    Some(parts.join("/"))
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(hex) = s.get(i + 1..i + 3)
            && let Ok(b) = u8::from_str_radix(hex, 16)
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn is_emoji_start(c: char) -> bool {
    let cp = c as u32;
    (0x1F000..=0x1FAFF).contains(&cp) || (0x2600..=0x27BF).contains(&cp) || (0x2B00..=0x2BFF).contains(&cp) || (0x2190..=0x21FF).contains(&cp) || (0x2300..=0x23FF).contains(&cp)
}

/// The emoji a string starts with (with its joiners and modifiers) and its length in bytes.
fn leading_emoji(s: &str) -> Option<usize> {
    let mut chars = s.chars();
    let first = chars.next()?;
    if !is_emoji_start(first) {
        return None;
    }
    let mut end = first.len_utf8();
    let mut joined = false;
    for c in chars {
        let cp = c as u32;
        if c == '\u{200D}' || (0xFE00..=0xFE0F).contains(&cp) || (0x1F3FB..=0x1F3FF).contains(&cp) || (0xE0020..=0xE007F).contains(&cp) || (joined && is_emoji_start(c)) || (0x1F1E6..=0x1F1FF).contains(&cp) && end == 4 {
            joined = c == '\u{200D}';
            end += c.len_utf8();
        } else {
            break;
        }
    }
    Some(end)
}

/// An emoji at the start of a title, as the page icon.
fn split_icon(title: &str) -> (Option<String>, String) {
    match leading_emoji(title) {
        Some(end) => match title[end..].strip_prefix(' ') {
            Some(rest) => (Some(title[..end].to_owned()), rest.to_owned()),
            None => (None, title.to_owned()),
        },
        None => (None, title.to_owned()),
    }
}

/// A whole-string emoji (front matter `icon:`), else `None`.
fn only_emoji(s: &str) -> Option<String> {
    let s = s.trim();
    (leading_emoji(s) == Some(s.len())).then(|| s.to_owned())
}

/// Splits the leading `# title` (after blank lines) off a page file.
fn title_and_body(md: &str) -> (Option<String>, &str) {
    let mut offset = 0;
    for line in md.split_inclusive('\n') {
        if line.trim().is_empty() {
            offset += line.len();
            continue;
        }
        if let Some(title) = line.strip_prefix("# ") {
            return (Some(title.trim().to_owned()), &md[offset + line.len()..]);
        }
        break;
    }
    (None, md)
}

/// Drops a trailing "## Sub-pages" list whose items all link to `children` (this app's
/// export lists the sub-pages no block links to there).
fn strip_subpage_list(body: &str, from: &str, children: &HashSet<String>) -> String {
    let Some(idx) = body.rfind("\n## Sub-pages\n").map(|i| i + 1).or_else(|| body.starts_with("## Sub-pages\n").then_some(0)) else {
        return body.to_owned();
    };
    let list = &body[idx + "## Sub-pages\n".len()..];
    let all_children = list.lines().filter(|l| !l.trim().is_empty()).all(|l| {
        let l = l.trim();
        l.starts_with("- [") && l.ends_with(')') && l.rfind("](").and_then(|i| resolve(from, &l[i + 2..l.len() - 1])).is_some_and(|target| children.contains(&target))
    });
    if all_children { body[..idx].trim_end().to_owned() } else { body.to_owned() }
}

/// `assets/{uuid}-{name}`, as this app's export writes uploads.
fn is_export_asset(path: &str) -> bool {
    let name = name_of(path);
    dir_of(path).rsplit('/').next() == Some("assets") && name.len() > 37 && name.as_bytes()[36] == b'-' && crate::api::Id::parse_str(&name[..36]).is_ok()
}

fn file_name_of(path: &str) -> String {
    let name = name_of(path);
    // Exported files are `assets/{uuid}-{name}`: drop the id.
    if is_export_asset(path) { name[37..].to_owned() } else { name.to_owned() }
}

/// The file name to show for an imported upload.
pub fn asset_file_name(path: &str) -> String {
    file_name_of(path)
}

// ---------------------------------------------------------------------------
// Planning
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Markdown,
    Html,
    Csv,
    Text,
}

fn kind_of(path: &str) -> Option<Kind> {
    match ext_of(path).as_str() {
        "md" | "markdown" | "mdown" | "mkd" => Some(Kind::Markdown),
        "html" | "htm" => Some(Kind::Html),
        "csv" | "tsv" => Some(Kind::Csv),
        "txt" | "text" => Some(Kind::Text),
        _ => None,
    }
}

/// Whether planning reads what's in the file (notes, tables, calendars, archives). Of other
/// files it needs only the path, to see whether a page uses them.
pub fn reads_contents(path: &str) -> bool {
    kind_of(path).is_some() || matches!(ext_of(path).as_str(), "ics" | "zip")
}

/// A page to make: from a file, or for a folder (`kind` is `None`).
struct Node {
    path: String,
    kind: Option<Kind>,
    /// File or folder name without extension and Notion id.
    name: String,
    /// Archive order, for exports.
    order: usize,
}

/// What the files are.
struct Shape {
    notes: bool,
    notion: bool,
    /// Obsidian's syntax (`==`, `%%`, `^id`) is read.
    obsidian: bool,
    /// An Obsidian vault (it has `.obsidian/`): notes are named by their file.
    vault: bool,
    /// The folder a Notes export's data sits in (`""` at the root).
    data_root: Option<String>,
}

fn shape(files: &[&ImportFile], obsidian_folder: bool) -> Shape {
    let notion = files.iter().any(|f| f.path.split('/').any(|seg| notion_id(strip_ext_any(seg).strip_suffix("_all").unwrap_or(strip_ext_any(seg))).is_some()));
    // `Calendar.md` or `Health/Sleep.md` at the root, or one folder down (a zipped folder).
    let data_root = files.iter().find_map(|f| {
        let rest = f.path.strip_suffix(crate::export::CALENDAR_FILE).or_else(|| f.path.strip_suffix("Health/Sleep.md"))?;
        (rest.is_empty() || (rest.ends_with('/') && !rest[..rest.len() - 1].contains('/'))).then(|| rest.trim_end_matches('/').to_owned())
    });
    let notes = !notion && (data_root.is_some() || files.iter().any(|f| is_export_asset(&f.path) || name_of(&f.path) == crate::export::ERRORS_FILE));
    let wikilinks = files.iter().any(|f| kind_of(&f.path) == Some(Kind::Markdown) && f.data.windows(2).any(|w| w == b"[["));
    Shape { notes, notion, obsidian: obsidian_folder || (!notes && !notion && wikilinks), vault: obsidian_folder, data_root }
}

fn strip_ext_any(name: &str) -> &str {
    stem_of(name)
}

/// Reads files into an import plan (see the module docs).
pub fn plan_import(files: &[ImportFile], opts: &PlanOptions) -> ImportPlan {
    let (plan, read) = plan_files(files, opts, &HashSet::new(), Read::default());
    if !opts.vault {
        return plan;
    }
    // A vault's files no note shows (pictures and documents in a folder without a note): their
    // folders become pages showing them, so nothing in the vault is out of sight.
    let used: HashSet<&str> = plan.assets.iter().map(String::as_str).collect();
    let loose: HashSet<String> = files
        .iter()
        .map(|f| f.path.as_str())
        .filter(|p| !archive::is_ignored(p) && !dir_of(p).is_empty() && !used.contains(p) && ext_of(p) != "md" && !p.starts_with(&format!("{}/", crate::vault::ASSETS_DIR)))
        .map(str::to_owned)
        .collect();
    if loose.is_empty() {
        return plan;
    }
    plan_files(files, opts, &loose, read).0
}

/// Pages as read (before their links are resolved) by path, with what they were read with
/// (their sub-pages' paths, the columns of the database above): a vault's second pass takes
/// them instead of reading the notes again.
type Read = HashMap<String, ReadPage>;
type ReadPage = (HashSet<String>, Option<Vec<String>>, ImportedPage, Vec<String>);

/// `plan_import`, with `loose`: files no note shows, which their folder's page shows (a vault).
/// Pages read by a first pass are in `reuse`; the pages read are returned for the next (a
/// vault's only).
fn plan_files(files: &[ImportFile], opts: &PlanOptions, loose: &HashSet<String>, mut reuse: Read) -> (ImportPlan, Read) {
    let obsidian_folder = opts.vault || files.iter().any(|f| f.path.split('/').any(|s| s == ".obsidian"));
    let files: Vec<&ImportFile> = files.iter().filter(|f| !archive::is_ignored(&f.path)).collect();
    if !opts.vault
        && let Some(root) = study::root_of(&files)
    {
        return (study::plan(&files, &root), Read::default());
    }
    let shape = if opts.vault { Shape { notes: false, notion: false, obsidian: true, vault: true, data_root: None } } else { shape(&files, obsidian_folder) };
    let mut plan = ImportPlan::default();
    let mut warnings: Vec<String> = Vec::new();

    // A Notes export's calendar and health logs.
    let mut data_paths: HashSet<String> = HashSet::new();
    let mut calendar_rows: Vec<(String, data::CalendarRow)> = Vec::new();
    if shape.notes
        && let Some(root) = &shape.data_root
    {
        let calendar = join(root, crate::export::CALENDAR_FILE);
        if let Some(f) = files.iter().find(|f| f.path == calendar) {
            calendar_rows = data::parse_calendar(&decode_text(&f.data)).into_iter().map(|r| (calendar.clone(), r)).collect();
            data_paths.insert(calendar);
        }
        let mut bad = 0;
        for kind in ["Sleep", "Diet", "Workouts"] {
            let path = join(root, &format!("Health/{kind}.md"));
            if let Some(f) = files.iter().find(|f| f.path == path) {
                let (rows, n) = data::parse_health(kind, &decode_text(&f.data), opts.zone);
                plan.health.extend(rows);
                bad += n;
                data_paths.insert(path);
            }
        }
        if bad > 0 {
            warnings.push(format!("{bad} health log {} couldn't be read and {} left out", plural(bad, "row", "rows"), if bad == 1 { "was" } else { "were" }));
        }
    }

    // Calendars.
    let mut ics_files = 0;
    for f in files.iter().filter(|f| ext_of(&f.path) == "ics") {
        ics_files += 1;
        let read = ics::parse_ics(&decode_text(&f.data), opts.zone, opts.now);
        plan.events.extend(read.events.into_iter().map(|input| ImportedEvent { input, page: None }));
        for w in read.warnings {
            warnings.push(if files.len() > 1 { format!("{}: {w}", name_of(&f.path)) } else { w });
        }
    }

    // Page files. Of a Notion database's two CSVs, the one with every row (`_all`).
    let all_paths: HashSet<&str> = files.iter().map(|f| f.path.as_str()).collect();
    let page_files: Vec<(usize, &ImportFile, Kind)> = files
        .iter()
        .enumerate()
        .filter(|(_, f)| !data_paths.contains(&f.path) && name_of(&f.path) != crate::export::ERRORS_FILE)
        .filter_map(|(i, f)| kind_of(&f.path).map(|k| (i, *f, k)))
        .filter(|(_, _, k)| !opts.vault || *k == Kind::Markdown)
        .filter(|(_, f, k)| {
            !(*k == Kind::Csv && shape.notion && !f.path.ends_with("_all.csv") && all_paths.contains(format!("{}_all.csv", f.path.strip_suffix(".csv").unwrap_or(&f.path)).as_str()))
        })
        .collect();
    let by_file: HashMap<&str, &ImportFile> = files.iter().map(|f| (f.path.as_str(), *f)).collect();

    // Folders that hold page files, and which file is each folder's page.
    let mut dirs: HashSet<String> = HashSet::new();
    for f in &files {
        let mut d = dir_of(&f.path);
        while !d.is_empty() && dirs.insert(d.to_owned()) {
            d = dir_of(d);
        }
    }
    let mut nodes: Vec<Node> = Vec::new();
    let mut dir_page: HashMap<String, usize> = HashMap::new();
    let mut folder_of: HashMap<usize, String> = HashMap::new();
    for (order, f, kind) in &page_files {
        let stem = stem_of(&f.path);
        let stem = if *kind == Kind::Csv { stem.strip_suffix("_all").unwrap_or(stem) } else { stem };
        let n = nodes.len();
        nodes.push(Node { path: f.path.clone(), kind: Some(*kind), name: strip_notion_id(stem).to_owned(), order: *order });
        let dir = dir_of(&f.path);
        // `Name/Name.md`, then `Name.md` beside `Name/` (newer Notion exports leave the id
        // off the folder: `Name 1a2b….md` beside `Name/`, or shorten it to its first and last
        // four digits when names repeat: beside `Name 1a2b-cdef/`).
        let inside = dir.rsplit('/').next() == Some(stem) && !dir.is_empty();
        let beside = join(dir, stem);
        let beside = match notion_id(stem) {
            Some(id) if shape.notion && !dirs.contains(&beside) => {
                let short = join(dir, &format!("{} {}-{}", strip_notion_id(stem), &id[..4], &id[28..]));
                if dirs.contains(&short) { short } else { join(dir, strip_notion_id(stem)) }
            }
            _ => beside,
        };
        if inside && *kind != Kind::Csv {
            dir_page.insert(dir.to_owned(), n);
            folder_of.insert(n, dir.to_owned());
        } else if dirs.contains(&beside) && !dir_page.contains_key(&beside) {
            dir_page.insert(beside.clone(), n);
            folder_of.insert(n, beside);
        } else if dirs.contains(&beside) && *kind != Kind::Csv {
            // A page and a database CSV both beside the folder: the page wins.
            let other = dir_page[&beside];
            if nodes[other].kind == Some(Kind::Csv) && folder_of.get(&other) == Some(&beside) {
                folder_of.remove(&other);
                dir_page.insert(beside.clone(), n);
                folder_of.insert(n, beside);
            }
        }
    }
    // Other notes' folders become pages of their own.
    if !shape.notes && !shape.notion {
        let page_dirs: HashSet<String> = page_files
            .iter()
            .flat_map(|(_, f, _)| {
                let mut out = Vec::new();
                let mut d = dir_of(&f.path);
                while !d.is_empty() {
                    out.push(d.to_owned());
                    d = dir_of(d);
                }
                out
            })
            .chain(loose.iter().flat_map(|p| {
                let mut out = Vec::new();
                let mut d = dir_of(p);
                while !d.is_empty() {
                    out.push(d.to_owned());
                    d = dir_of(d);
                }
                out
            }))
            .collect();
        let mut missing: Vec<String> = page_dirs.into_iter().filter(|d| !dir_page.contains_key(d)).collect();
        missing.sort();
        for d in missing {
            let n = nodes.len();
            nodes.push(Node { path: d.clone(), kind: None, name: strip_notion_id(name_of(&d)).to_owned(), order: usize::MAX });
            dir_page.insert(d.clone(), n);
            folder_of.insert(n, d);
        }
    }

    // Parents: the nearest folder above with a page.
    let parent_of = |n: usize| -> Option<usize> {
        let node = &nodes[n];
        let mut d = match folder_of.get(&n) {
            Some(folder) => dir_of(folder).to_owned(),
            None => dir_of(&node.path).to_owned(),
        };
        loop {
            if let Some(&p) = dir_page.get(&d)
                && p != n
            {
                return Some(p);
            }
            if d.is_empty() {
                return None;
            }
            d = dir_of(&d).to_owned();
        }
    };
    let parents: Vec<Option<usize>> = (0..nodes.len()).map(parent_of).collect();
    let depth = |mut n: usize| {
        let mut d = 0;
        while let Some(p) = parents[n] {
            n = p;
            d += 1;
            if d > 1000 {
                break;
            }
        }
        d
    };
    // Parents first; siblings in the export's order, else by name.
    let mut order: Vec<usize> = (0..nodes.len()).collect();
    order.sort_by_cached_key(|&n| {
        let node = &nodes[n];
        let key = if shape.notes { (node.order, Vec::new()) } else { (0, crate::position::name_order(&node.name)) };
        (depth(n), key, node.path.clone())
    });
    let index_of: HashMap<usize, usize> = order.iter().enumerate().map(|(i, n)| (*n, i)).collect();
    let parent_index: Vec<Option<usize>> = order.iter().map(|n| parents[*n].map(|p| index_of[&p])).collect();
    let nodes: Vec<&Node> = order.iter().map(|n| &nodes[*n]).collect();

    // Lookups for links.
    let mut idx = Index::default();
    for (i, node) in nodes.iter().enumerate() {
        idx.page_by_path.insert(node.path.clone(), i);
        if node.kind == Some(Kind::Csv) {
            // Both CSVs of a Notion database lead to its page.
            let short = node.path.replace("_all.csv", ".csv");
            idx.page_by_path.entry(short).or_insert(i);
        }
        idx.page_by_name.entry(node.name.to_lowercase()).or_insert(i);
        let no_ext = if node.kind.is_some() { node.path[..node.path.len() - ext_of(&node.path).len() - 1].to_owned() } else { node.path.clone() };
        // The path and each tail of it after a `/`, for the first page that has it.
        let lower = no_ext.to_lowercase();
        idx.page_paths.entry(lower.clone()).or_insert(i);
        for (at, _) in lower.match_indices('/') {
            idx.page_paths.entry(lower[at + 1..].to_owned()).or_insert(i);
        }
        for seg in node.path.split('/') {
            if let Some(id) = notion_id(stem_of(seg).strip_suffix("_all").unwrap_or(stem_of(seg)))
                && (seg == name_of(&node.path) || folder_of_index(&folder_of, &order, i).is_some_and(|f| name_of(&f) == seg))
            {
                idx.page_by_notion.entry(id.to_owned()).or_insert(i);
            }
        }
    }
    for f in &files {
        idx.files.insert(f.path.clone());
        let name = name_of(&f.path).to_lowercase();
        match idx.file_by_name.get(&name) {
            Some(existing) if existing.len() <= f.path.len() => {}
            _ => {
                idx.file_by_name.insert(name, f.path.clone());
            }
        }
    }

    let mut children: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
    for (i, p) in parent_index.iter().enumerate() {
        if let Some(p) = p {
            children[*p].push(i);
        }
    }

    // Read each page (on every core: parsing is most of the work), then link them in order.
    // A vault's first pass keeps what it read for the second (which only adds folders).
    let keep = opts.vault && loose.is_empty();
    let earlier: Vec<_> = nodes.iter().map(|n| reuse.remove(&n.path)).collect();
    let read: Vec<_> = earlier
        .into_par_iter()
        .enumerate()
        .map(|(i, earlier)| {
            let node = nodes[i];
            let mut warnings = Vec::new();
            let child_paths: HashSet<String> = children[i].iter().map(|c| nodes[*c].path.clone()).collect();
            let parent_csv = parent_index[i].filter(|p| nodes[*p].kind == Some(Kind::Csv)).and_then(|p| by_file.get(nodes[p].path.as_str())).and_then(|f| table::read_csv(&decode_text(&f.data), false)).map(|t| t.header);
            let page = match (node.kind, earlier) {
                (_, Some((c, h, page, w))) if c == child_paths && h == parent_csv => {
                    warnings = w;
                    page
                }
                (None, _) => ImportedPage { parent: None, title: node.name.clone(), icon: None, blocks: Vec::new(), path: node.path.clone(), daily_root: false, daily_date: None },
                (Some(kind), _) => {
                    let data = by_file.get(node.path.as_str()).map(|f| f.data.as_slice()).unwrap_or_default();
                    read_page(kind, node, data, &shape, &child_paths, parent_csv.as_deref(), &mut warnings)
                }
            };
            let kept = keep.then(|| (node.path.clone(), (child_paths, parent_csv, page.clone(), warnings.clone())));
            (page, warnings, kept)
        })
        .collect();
    let mut kept: Read = HashMap::new();
    let mut assets = Assets::default();
    for (i, (mut page, read_warnings, keep)) in read.into_iter().enumerate() {
        let node = nodes[i];
        warnings.extend(read_warnings);
        kept.extend(keep);
        page.parent = parent_index[i];
        if node.kind == Some(Kind::Csv) && shape.notion {
            let data = by_file.get(node.path.as_str()).map(|f| f.data.as_slice()).unwrap_or_default();
            if let Some(file) = database_file(node, data, i, &mut assets) {
                page.blocks.insert(0, file);
            }
        } else if node.kind == Some(Kind::Csv) {
            link_rows(&mut page, &children[i], &nodes);
        }
        let mut ctx = Relink { from: &node.path, idx: &idx, children: &children[i], referenced: HashSet::new(), assets: &mut assets };
        for b in &mut page.blocks {
            ctx.block(b);
        }
        let referenced = std::mem::take(&mut ctx.referenced);
        if node.kind.is_none() {
            // A folder without a note: the files in it no note shows.
            let mut here: Vec<&String> = loose.iter().filter(|p| dir_of(p) == node.path).collect();
            here.sort_by_key(|p| (crate::position::name_order(name_of(p)), p.as_str()));
            for path in here {
                let kind = if syntax::is_image_name(path) { BlockType::Image } else { BlockType::File };
                let mut b = NewBlock::new(kind);
                b.props.name = file_name_of(path);
                b.props.asset = assets.add(path.clone());
                page.blocks.push(b);
            }
        }
        // Sub-pages no block shows yet.
        for &c in &children[i] {
            if !referenced.contains(&c) {
                page.blocks.push(NewBlock::new(BlockType::Subpage).with_props(BlockProps::subpage(&format!("{PAGE_REF}{c}"))));
            }
        }
        plan.pages.push(page);
    }
    plan.assets = assets.paths;
    plan.inline_files = assets.inline;

    // An export's daily notes.
    if shape.notes {
        for i in 0..plan.pages.len() {
            let p = &plan.pages[i];
            if p.parent.is_none() && p.title == "Daily notes" && p.icon.as_deref() == Some("📅") && !plan.pages.iter().any(|q| q.daily_root) {
                plan.pages[i].daily_root = true;
                let mut seen = HashSet::new();
                for q in plan.pages.iter_mut().filter(|q| q.parent == Some(i)) {
                    if let Ok(d) = NaiveDate::parse_from_str(&q.title, "%Y-%m-%d")
                        && seen.insert(d)
                    {
                        q.daily_date = Some(d);
                    }
                }
            }
        }
    }

    // Calendar events and their pages.
    for (from, row) in calendar_rows {
        let page = row.link.as_deref().and_then(|l| resolve(&from, l)).and_then(|p| idx.page_by_path.get(&p).copied());
        plan.events.push(ImportedEvent { input: row.input, page });
    }

    // Files nothing uses.
    let used: HashSet<&str> = plan.assets.iter().map(String::as_str).chain(nodes.iter().map(|n| n.path.as_str())).chain(data_paths.iter().map(String::as_str)).collect();
    let unused: Vec<&str> = files.iter().map(|f| f.path.as_str()).filter(|p| !used.contains(p) && ext_of(p) != "ics" && name_of(p) != crate::export::ERRORS_FILE && !(shape.notion && ext_of(p) == "csv")).collect();
    if !unused.is_empty() {
        let names: Vec<&str> = unused.iter().take(3).map(|p| name_of(p)).collect();
        let more = if unused.len() > 3 { format!(" and {} more", unused.len() - 3) } else { String::new() };
        warnings.push(format!("{} no page uses {} left out: {}{more}", plural_count(unused.len(), "file", "files"), if unused.len() == 1 { "was" } else { "were" }, names.join(", ")));
    }

    plan.source = if shape.notes {
        ImportSource::Notes
    } else if shape.notion {
        ImportSource::Notion
    } else if shape.obsidian && obsidian_folder {
        ImportSource::Obsidian
    } else if page_files.is_empty() && ics_files > 0 {
        ImportSource::Calendar
    } else if !page_files.is_empty() && page_files.iter().all(|(_, _, k)| *k == Kind::Csv) {
        ImportSource::Spreadsheet
    } else if !page_files.is_empty() && page_files.iter().all(|(_, _, k)| *k == Kind::Html) {
        ImportSource::Html
    } else if !page_files.is_empty() && page_files.iter().all(|(_, _, k)| *k == Kind::Text) {
        ImportSource::Text
    } else if shape.obsidian {
        ImportSource::Obsidian
    } else {
        ImportSource::Markdown
    };
    let mut seen = HashSet::new();
    plan.warnings = warnings.into_iter().filter(|w| seen.insert(w.clone())).collect();
    (plan, kept)
}

/// The folder a page (by its index in the ordered list) stands for.
fn folder_of_index(folder_of: &HashMap<usize, String>, order: &[usize], i: usize) -> Option<String> {
    folder_of.get(&order[i]).cloned()
}

fn plural(n: usize, one: &'static str, many: &'static str) -> &'static str {
    if n == 1 { one } else { many }
}

fn plural_count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// A page's title, icon and blocks from its file.
fn read_page(kind: Kind, node: &Node, data: &[u8], shape: &Shape, children: &HashSet<String>, columns: Option<&[String]>, warnings: &mut Vec<String>) -> ImportedPage {
    let text = decode_text(data);
    let mut icon = None;
    let mut props: Properties = Vec::new();
    let (title, blocks) = match kind {
        Kind::Markdown => {
            let (front, rest) = syntax::front_matter(&text);
            let (heading, mut body) = title_and_body(rest);
            let mut title = heading.clone();
            for (k, v) in front {
                match k.to_lowercase().as_str() {
                    "title" if !v.is_empty() => title = Some(v),
                    "icon" | "emoji" => icon = icon.or_else(|| only_emoji(&v)),
                    "aliases" | "alias" | "cssclasses" | "cssclass" | "publish" | "position" => {}
                    _ if !v.is_empty() => props.push((k, v)),
                    _ => {}
                }
            }
            // Obsidian names notes by their file; a different first heading stays in the body.
            if shape.vault && heading.as_ref().is_some_and(|h| !h.eq_ignore_ascii_case(&node.name) && !split_icon(h).1.eq_ignore_ascii_case(&node.name)) && title == heading {
                title = None;
                body = rest;
            }
            if let Some(columns) = columns {
                let (row, rest) = syntax::notion_properties(body, columns);
                props.extend(row);
                body = rest;
            }
            let body = strip_subpage_list(body, &node.path, children);
            let body = syntax::rewrite(&body, shape.obsidian);
            (title, parse::markdown_to_blocks(&body))
        }
        Kind::Html => {
            let page = html::html_to_page(&text);
            icon = page.icon;
            (page.title, page.blocks)
        }
        Kind::Text => (None, text_blocks(&text)),
        // A Notion database is a spreadsheet file instead (see `database_file`).
        Kind::Csv if shape.notion => (None, Vec::new()),
        Kind::Csv => match table::read_csv(&text, ext_of(&node.path) == "tsv") {
            Some(t) => {
                if t.dropped_rows > 0 {
                    warnings.push(format!("“{}” has more than {} rows; the first {} were imported", node.name, table::MAX_ROWS, table::MAX_ROWS));
                }
                (None, vec![csv_block(&t, &node.path)])
            }
            None => (None, Vec::new()),
        },
    };
    let (split, mut title) = match title {
        Some(t) => split_icon(&t),
        None => (None, node.name.clone()),
    };
    icon = icon.or(split);
    if title == "Untitled" || title == crate::export::UNTITLED {
        title.clear();
    }
    let mut blocks = blocks;
    if !props.is_empty() {
        let mut table = NewBlock::table(props.len(), 2);
        table.props.header = false;
        table.rows = props.iter().map(|(k, v)| vec![RichText::styled(k, Marks::bold()), RichText::plain(v)]).collect();
        blocks.insert(0, table);
    }
    ImportedPage { parent: None, title: title.chars().take(500).collect(), icon, blocks, path: node.path.clone(), daily_root: false, daily_date: None }
}

/// Plain text: a paragraph per run of lines, lines kept as line breaks.
fn text_blocks(text: &str) -> Vec<NewBlock> {
    let text = text.replace("\r\n", "\n");
    text.split("\n\n").map(|p| p.trim_matches('\n').trim_end()).filter(|p| !p.trim().is_empty()).map(|p| NewBlock::paragraph(RichText::plain(p))).collect()
}

/// `Name (path.md), Other (path2.md)`: the names and targets of a Notion cell that links to
/// pages (relations, and a database's title column); `None` for other text.
fn linked_names(text: &str) -> Option<Vec<(&str, &str)>> {
    text.split(", ")
        .map(|p| {
            let p = p.trim();
            let open = p.rfind(" (")?;
            let target = p[open + 2..].strip_suffix(')')?;
            (target.ends_with(".md") || target.ends_with(".csv")).then_some((&p[..open], target))
        })
        .collect()
}

/// A Notion database as a spreadsheet file, with every row; cells that link to pages keep
/// just the names. Its rows' pages are the database page's sub-pages.
fn database_file(node: &Node, data: &[u8], index: usize, assets: &mut Assets) -> Option<NewBlock> {
    let t = table::read_csv_all(&decode_text(data), ext_of(&node.path) == "tsv")?;
    let plain = |row: &Vec<String>| -> Vec<String> { row.iter().map(|c| linked_names(c).map_or_else(|| c.clone(), |names| names.iter().map(|n| n.0).collect::<Vec<_>>().join(", "))).collect() };
    let rows: Vec<Vec<String>> = t.rows.iter().map(plain).collect();
    let name = format!("{}.xlsx", if node.name.trim().is_empty() { "Database" } else { node.name.trim() });
    // A folder each: two databases may share a name.
    let path = format!("inline/database-{}/{}", index + 1, name.replace('/', "-"));
    assets.inline.push(ImportFile { path: path.clone(), data: xlsx::write(&node.name, &plain(&t.header), &rows) });
    let asset = assets.add(path);
    Some(NewBlock::new(BlockType::File).with_props(BlockProps { asset, name, ..Default::default() }))
}

/// A table with a header row.
fn csv_block(t: &table::CsvTable, path: &str) -> NewBlock {
    let mut block = NewBlock::table(t.rows.len() + 1, t.header.len());
    let cell = |text: &str| -> RichText {
        match linked_names(text) {
            Some(linked) if !linked.is_empty() => {
                let mut rich = RichText::new();
                for (k, l) in linked.into_iter().enumerate() {
                    if k > 0 {
                        rich.push_str(", ", Marks::default());
                    }
                    rich.push_str(l.0, Marks { link: Some(l.1.to_owned()), ..Default::default() });
                }
                rich
            }
            _ => RichText::plain(text),
        }
    };
    block.rows = std::iter::once(&t.header).chain(&t.rows).map(|r| r.iter().map(|c| cell(c)).collect()).collect();
    let _ = path;
    block
}

/// A database's first column names its rows: those cells link to the row pages.
fn link_rows(page: &mut ImportedPage, children: &[usize], nodes: &[&Node]) {
    let Some(table) = page.blocks.iter_mut().find(|b| b.kind == BlockType::Table) else { return };
    let mut free: Vec<usize> = children.to_vec();
    for row in table.rows.iter_mut().skip(1) {
        let Some(cell) = row.first_mut() else { continue };
        if cell.segments().any(|s| s.marks.link.is_some()) {
            continue;
        }
        let title = cell.as_str().trim().to_owned();
        if let Some(k) = free.iter().position(|c| nodes[*c].name == title) {
            let c = free.remove(k);
            *cell = RichText::styled(&title, Marks { page: Some(format!("{PAGE_REF}{c}")), ..Default::default() });
        }
    }
}

// ---------------------------------------------------------------------------
// Links
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Index {
    /// Archive path of a page's file (or folder) → page.
    page_by_path: HashMap<String, usize>,
    /// Lowercase name → the first page with it.
    page_by_name: HashMap<String, usize>,
    /// Lowercase path without extension, and each tail of it after a `/` → the first page with
    /// it, for `[[Folder/Note]]` and `[[Note]]`.
    page_paths: HashMap<String, usize>,
    page_by_notion: HashMap<String, usize>,
    files: HashSet<String>,
    /// Lowercase file name → the shortest path with it.
    file_by_name: HashMap<String, String>,
}

enum Target {
    Page(usize),
    File(String),
}

impl Index {
    fn target(&self, from: &str, href: &str) -> Option<Target> {
        if let Some(name) = href.strip_prefix(WIKILINK) {
            let name = percent_decode(name);
            let lower = name.to_lowercase();
            let lower = lower.strip_suffix(".md").unwrap_or(&lower);
            if let Some(p) = self.page_paths.get(lower) {
                return Some(Target::Page(*p));
            }
            let last = lower.rsplit('/').next().unwrap_or(lower);
            if let Some(p) = self.page_by_name.get(last) {
                return Some(Target::Page(*p));
            }
            if let Some(path) = resolve(from, &name).filter(|p| self.files.contains(p)) {
                return Some(Target::File(path));
            }
            return self.file_by_name.get(&name.rsplit('/').next().unwrap_or(&name).to_lowercase()).map(|p| Target::File(p.clone()));
        }
        if href.contains("notion.so/") || href.contains("notion.site/") {
            let path = href.split(['?', '#']).next().unwrap_or(href);
            let tail = path.rsplit('/').next().unwrap_or(path);
            let id: String = tail.chars().rev().filter(|c| *c != '-').take(32).collect::<Vec<_>>().into_iter().rev().collect();
            return self.page_by_notion.get(&id).map(|p| Target::Page(*p));
        }
        let path = resolve(from, href)?;
        if let Some(p) = self.page_by_path.get(&path) {
            return Some(Target::Page(*p));
        }
        if self.files.contains(&path) {
            return Some(Target::File(path));
        }
        // Notion's links are not always relative to the file they are in; its ids are unique.
        let name = name_of(&path);
        notion_id(stem_of(name).strip_suffix("_all").unwrap_or(stem_of(name))).and_then(|id| self.page_by_notion.get(id)).map(|p| Target::Page(*p))
    }
}

#[derive(Default)]
struct Assets {
    paths: Vec<String>,
    /// `paths`, to look up (thousands of attachments).
    known: HashSet<String>,
    inline: Vec<ImportFile>,
}

impl Assets {
    fn add(&mut self, path: String) -> String {
        if self.known.insert(path.clone()) {
            self.paths.push(path.clone());
        }
        format!("{ASSET_REF}{path}")
    }

    /// A `data:image/png;base64,…` URL as a file.
    fn add_data_url(&mut self, url: &str) -> Option<String> {
        let (meta, payload) = url.strip_prefix("data:")?.split_once(',')?;
        let mime = meta.split(';').next().unwrap_or("");
        let ext = match mime {
            "image/png" => "png",
            "image/jpeg" | "image/jpg" => "jpg",
            "image/gif" => "gif",
            "image/webp" => "webp",
            "image/svg+xml" => "svg",
            _ => return None,
        };
        let data = if meta.ends_with(";base64") { base64::engine::general_purpose::STANDARD.decode(payload.trim()).ok()? } else { percent_decode(payload).into_bytes() };
        let path = format!("inline/image-{}.{ext}", self.inline.len() + 1);
        self.inline.push(ImportFile { path: path.clone(), data });
        Some(self.add(path))
    }
}

struct Relink<'a> {
    from: &'a str,
    idx: &'a Index,
    children: &'a [usize],
    /// Children shown by a sub-page block (or a link in a table of them).
    referenced: HashSet<usize>,
    assets: &'a mut Assets,
}

impl Relink<'_> {
    fn block(&mut self, b: &mut NewBlock) {
        // Images and files inside the import.
        if matches!(b.kind, BlockType::Image | BlockType::File) && !b.props.url.is_empty() {
            if b.props.url.starts_with("data:") {
                if let Some(r) = self.assets.add_data_url(&b.props.url) {
                    b.props.asset = r;
                    b.props.url.clear();
                }
            } else if let Some(Target::File(path)) = self.idx.target(self.from, &b.props.url) {
                if b.props.name.is_empty() {
                    b.props.name = file_name_of(&path);
                }
                b.props.asset = self.assets.add(path);
                b.props.url.clear();
            }
        }
        if b.kind == BlockType::Paragraph && b.text.segments().any(|s| s.marks.link.is_some()) {
            let segs: Vec<_> = b.text.segments().filter(|s| !s.text.trim().is_empty()).map(|s| (s.text.trim().to_owned(), s.marks.clone())).collect();
            let link = segs.first().and_then(|(_, m)| m.link.clone());
            if !segs.is_empty()
                && let Some(href) = link
                && segs.iter().all(|(_, m)| m.link.as_deref() == Some(href.as_str()))
            {
                match self.idx.target(self.from, &href) {
                    // A paragraph that is just a link to a sub-page: a sub-page block.
                    Some(Target::Page(p)) if self.children.contains(&p) && !self.referenced.contains(&p) => {
                        self.referenced.insert(p);
                        *b = NewBlock::new(BlockType::Subpage).with_props(BlockProps::subpage(&format!("{PAGE_REF}{p}")));
                        return;
                    }
                    // Just a link to a file: a file block (an image when it is one).
                    Some(Target::File(path)) if kind_of(&path).is_none() => {
                        let label: String = segs.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>().join(" ");
                        let kind = if syntax::is_image_name(&path) { BlockType::Image } else { BlockType::File };
                        let name = if kind == BlockType::File { label } else { String::new() };
                        let props = BlockProps { name, asset: self.assets.add(path), ..Default::default() };
                        *b = NewBlock::new(kind).with_props(props).with_children(std::mem::take(&mut b.children));
                        return;
                    }
                    _ => {}
                }
            }
        }
        let table = b.kind == BlockType::Table;
        if let Some(text) = self.text(&b.text, false) {
            b.text = text;
        }
        for row in &mut b.rows {
            for cell in row {
                if let Some(text) = self.text(cell, table) {
                    *cell = text;
                }
            }
        }
        for c in &mut b.children {
            self.block(c);
        }
    }

    /// Links to pages of the import become page links; wikilinks to nothing become text.
    /// `None` when nothing changes (most text links nowhere: nothing to copy).
    fn text(&mut self, text: &RichText, in_table: bool) -> Option<RichText> {
        if !text.segments().any(|s| s.marks.link.is_some() || (in_table && s.marks.page.is_some())) {
            return None;
        }
        let mut changed = false;
        let segs: Vec<(String, Marks)> = text
            .segments()
            .map(|s| {
                let mut m = s.marks.clone();
                if in_table
                    && let Some(p) = m.page.as_deref().and_then(|p| p.strip_prefix(PAGE_REF)).and_then(|p| p.parse::<usize>().ok())
                    && self.children.contains(&p)
                {
                    self.referenced.insert(p);
                }
                if let Some(href) = &s.marks.link {
                    match self.idx.target(self.from, href) {
                        Some(Target::Page(p)) => {
                            m.link = None;
                            m.page = Some(format!("{PAGE_REF}{p}"));
                            if in_table && self.children.contains(&p) {
                                self.referenced.insert(p);
                            }
                            changed = true;
                        }
                        Some(Target::File(_)) | None if href.starts_with(WIKILINK) => {
                            m.link = None;
                            changed = true;
                        }
                        Some(Target::File(_)) | None if !href.contains(':') && (href.ends_with(".md") || href.ends_with(".csv") || href.ends_with(".html")) => {
                            // A link to a page that isn't part of the import.
                            m.link = None;
                            changed = true;
                        }
                        _ => {}
                    }
                }
                (s.text.to_owned(), m)
            })
            .collect();
        changed.then(|| RichText::from_segments(segs))
    }
}

#[cfg(test)]
mod tests;
