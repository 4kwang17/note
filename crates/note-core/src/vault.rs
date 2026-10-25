//! A workspace kept as a folder of Markdown files: a vault, as in Obsidian.
//!
//! Each page is `Title.md`; its sub-pages sit in the folder `Title/` beside it. A page with
//! sub-pages and no text of its own may be just the folder. Uploads go to `assets/`, the
//! calendar to `Calendar.md` and the health logs to `Health/`, as an export writes them.
//! `.gallery/` holds the vault's pictures and videos for the app's Gallery, not pages.
//! The files are what counts: other apps may change them, and the app reads them back
//! (with [`crate::import::plan_import`] in vault mode).
//!
//! Markdown can't hold all of a page (text colours, underline, toggles…), so `.notes/`
//! keeps a sidecar per page ([`PageMeta`]) with its id, icon, order and exact blocks. When
//! a file changes elsewhere, the blocks whose Markdown didn't change keep their exact form
//! ([`merge`]). Pages moved to the trash go to `.trash/`.

use std::collections::{HashMap, HashSet, VecDeque};

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::api::{CalendarEvent, Food, HealthEntry, Id};
use crate::doc::markdown::blocks_to_markdown;
use crate::doc::{Block, BlockProps, BlockType, NewBlock};
use crate::export::{UNTITLED, dedupe_name, safe_name};
use crate::rich::{Marks, RichText};

/// The app's own files inside a vault.
pub const META_DIR: &str = ".notes";
/// Pages in the trash, as Obsidian keeps its own.
pub const TRASH_DIR: &str = ".trash";
/// Files uploaded in the app.
pub const ASSETS_DIR: &str = "assets";
/// The health logs, as an export writes them.
pub const HEALTH_DIR: &str = "Health";
/// The pictures and videos the app's Gallery shows: hidden like the app's other folders, so
/// it's never read into the workspace and no page's file (never named with a leading dot)
/// can take its name.
pub const GALLERY_DIR: &str = ".gallery";
pub const CALENDAR_META: &str = ".notes/calendar.json";
pub const HEALTH_META: &str = ".notes/health.json";
pub const FOODS_META: &str = ".notes/foods.json";
pub const VAULT_META: &str = ".notes/vault.json";

/// Names a page can't take at the root (compared ignoring case): the uploads, the
/// calendar and the health logs.
const RESERVED: [&str; 3] = ["assets", "calendar", "health"];

/// A page's file: `{base}.md`, or `{base}/{name}.md` when it sits `inside` its folder.
pub fn file_of(base: &str, inside: bool) -> String {
    if inside { format!("{base}/{}.md", name_of(base)) } else { format!("{base}.md") }
}

/// A page file's base path (see [`TreePage::base`]) and whether it sits inside its folder.
pub fn base_of_file(path: &str) -> (String, bool) {
    let stem = path.strip_suffix(".md").or_else(|| path.strip_suffix(".MD")).unwrap_or(path);
    let dir = dir_of(stem);
    if !dir.is_empty() && name_of(dir) == name_of(stem) { (dir.to_owned(), true) } else { (stem.to_owned(), false) }
}

/// A page's sidecar.
pub fn page_meta_path(id: Id) -> String {
    format!("{META_DIR}/pages/{id}.json")
}

/// A fingerprint of file contents (64-bit FNV-1a, in hex), to notice changes.
pub fn hash(data: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in data {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

// ---------------------------------------------------------------------------
// Where pages go
// ---------------------------------------------------------------------------

/// A page as [`layout`] sees it.
#[derive(Clone, Debug)]
pub struct TreePage<'a> {
    pub id: Id,
    pub parent: Option<Id>,
    pub title: &'a str,
    pub position: &'a str,
    /// Where it is now: its path without `.md` (`Trips/Japan`).
    pub base: Option<&'a str>,
}

fn dir_of(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..i])
}

fn name_of(path: &str) -> &str {
    path.rfind('/').map_or(path, |i| &path[i + 1..])
}

/// Whether a file name (without `.md`) still fits a title: its safe name, or that with a
/// ` (2)`-style suffix that told it apart from a sibling.
fn stem_fits(stem: &str, title: &str) -> bool {
    let want = safe_name(if title.is_empty() { UNTITLED } else { title });
    if stem == want {
        return true;
    }
    stem.strip_prefix(want.as_str())
        .and_then(|rest| rest.strip_prefix(" ("))
        .and_then(|rest| rest.strip_suffix(')'))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Where each page goes, as a path without `.md` (`Trips/Japan`: the file `Trips/Japan.md`,
/// the sub-pages in `Trips/Japan/`). A page stays where it is while its file name fits its
/// title and its folder its parent; otherwise it gets the [`safe_name`] of its title, told
/// apart from its siblings ignoring case. Pages whose parent isn't listed go at the root.
pub fn layout(pages: &[TreePage]) -> HashMap<Id, String> {
    let ids: HashSet<Id> = pages.iter().map(|p| p.id).collect();
    let mut children: HashMap<Option<Id>, Vec<&TreePage>> = HashMap::new();
    for p in pages {
        let parent = p.parent.filter(|q| ids.contains(q) && *q != p.id);
        children.entry(parent).or_default().push(p);
    }
    for list in children.values_mut() {
        list.sort_by(|a, b| a.position.cmp(b.position).then_with(|| a.id.cmp(&b.id)));
    }
    let mut out = HashMap::new();
    let mut queue: VecDeque<(Option<Id>, String)> = VecDeque::from([(None, String::new())]);
    let mut seen: HashSet<Option<Id>> = HashSet::new();
    while let Some((parent, dir)) = queue.pop_front() {
        if !seen.insert(parent) {
            continue;
        }
        let Some(list) = children.get(&parent) else { continue };
        let mut taken: HashSet<String> = HashSet::new();
        if dir.is_empty() {
            taken.extend(RESERVED.iter().map(|s| s.to_string()));
        }
        let mut placed: Vec<(Id, String)> = Vec::new();
        // Pages that can stay first, so a new page never takes their name.
        let mut rest = Vec::new();
        for p in list {
            let stays = p.base.filter(|b| dir_of(b) == dir.trim_end_matches('/') && stem_fits(name_of(b), p.title) && !taken.contains(&name_of(b).to_lowercase()));
            match stays {
                Some(b) => {
                    taken.insert(name_of(b).to_lowercase());
                    placed.push((p.id, b.to_owned()));
                }
                None => rest.push(p),
            }
        }
        for p in rest {
            let stem = dedupe_name(&safe_name(if p.title.is_empty() { UNTITLED } else { p.title }), &mut taken);
            placed.push((p.id, format!("{dir}{stem}")));
        }
        for (id, base) in placed {
            queue.push_back((Some(id), format!("{base}/")));
            out.insert(id, base);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Sidecars
// ---------------------------------------------------------------------------

/// A run of text and its marks, as a sidecar stores it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub text: String,
    #[serde(flatten)]
    pub marks: Marks,
}

fn runs(text: &RichText) -> Vec<Run> {
    text.segments().map(|s| Run { text: s.text.to_owned(), marks: s.marks.clone() }).collect()
}

fn rich(runs: &[Run]) -> RichText {
    RichText::from_segments(runs.iter().map(|r| (r.text.as_str(), r.marks.clone())))
}

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

/// A block exactly as the editor has it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedBlock {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: BlockType,
    #[serde(default, skip_serializing_if = "is_default")]
    pub props: BlockProps,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub text: Vec<Run>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<Vec<Vec<Run>>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<SavedBlock>,
}

impl From<&Block> for SavedBlock {
    fn from(b: &Block) -> Self {
        SavedBlock {
            id: b.id.clone(),
            kind: b.kind,
            props: b.props.clone(),
            text: runs(&b.text),
            rows: b.rows.iter().map(|r| r.iter().map(runs).collect()).collect(),
            children: b.children.iter().map(SavedBlock::from).collect(),
        }
    }
}

impl SavedBlock {
    pub fn to_block(&self) -> Block {
        Block {
            id: self.id.clone(),
            kind: self.kind,
            props: self.props.clone(),
            text: rich(&self.text),
            rows: self.rows.iter().map(|r| r.iter().map(|c| rich(c)).collect()).collect(),
            children: self.children.iter().map(SavedBlock::to_block).collect(),
        }
    }
}

/// A block to insert again as it was, with its id.
pub fn restore_block(b: &Block) -> NewBlock {
    NewBlock {
        id: (!b.id.is_empty()).then(|| b.id.clone()),
        kind: b.kind,
        props: b.props.clone(),
        text: b.text.clone(),
        rows: b.rows.clone(),
        children: b.children.iter().map(restore_block).collect(),
    }
}

/// What `.notes/pages/{id}.json` keeps of a page.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PageMeta {
    pub id: Id,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default)]
    pub position: String,
    /// The parent when the page went to the trash, to restore it there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<Id>,
    /// Its path without `.md` (`Trips/Japan`).
    pub base: String,
    /// Whether the page has a file; without one it is just the folder of its sub-pages.
    #[serde(default)]
    pub has_file: bool,
    /// The file is inside the page's folder (`Japan/Japan.md`) instead of beside it.
    #[serde(default, skip_serializing_if = "is_default")]
    pub inside: bool,
    /// In the trash: the file is in `.trash/` as `base`'s name.
    #[serde(default, skip_serializing_if = "is_default")]
    pub trashed: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub daily_root: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daily_date: Option<NaiveDate>,
    /// [`hash`] of the file as last written or read.
    #[serde(default)]
    pub file_hash: String,
    /// [`hash`] of the Markdown the blocks render to; the file is rewritten only once the
    /// page renders to something else, so text written elsewhere stays as it was.
    #[serde(default)]
    pub rendered_hash: String,
    #[serde(default)]
    pub blocks: Vec<SavedBlock>,
}

/// The calendar or health logs as last synced with their Markdown.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DataMeta<T> {
    #[serde(default)]
    pub file_hash: String,
    #[serde(default)]
    pub rendered_hash: String,
    #[serde(default = "Vec::new")]
    pub items: Vec<T>,
}

impl<T> Default for DataMeta<T> {
    fn default() -> Self {
        DataMeta { file_hash: String::new(), rendered_hash: String::new(), items: Vec::new() }
    }
}

pub type CalendarMeta = DataMeta<CalendarEvent>;
pub type HealthMeta = DataMeta<HealthEntry>;
pub type FoodsMeta = DataMeta<Food>;

/// The workspace's own settings.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VaultMeta {
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub favorites: Vec<Id>,
}

// ---------------------------------------------------------------------------
// Changes made elsewhere
// ---------------------------------------------------------------------------

fn to_block(b: &NewBlock) -> Block {
    Block { id: b.id.clone().unwrap_or_default(), kind: b.kind, props: b.props.clone(), text: b.text.clone(), rows: b.rows.clone(), children: b.children.iter().map(to_block).collect() }
}

/// The Markdown of one block and its children, which identifies it across a round trip.
pub fn fingerprint(b: &Block) -> String {
    blocks_to_markdown(std::slice::from_ref(b))
}

/// A top-level block after [`merge`].
#[derive(Clone, Debug, PartialEq)]
pub enum Merged {
    /// The old block with this id, as it was.
    Keep(String),
    New(Box<NewBlock>),
}

/// The new blocks read from a changed file, with each one whose Markdown is unchanged
/// replaced by the old block it came from (which keeps what Markdown can't hold).
pub fn merge(old: &[Block], new: Vec<NewBlock>) -> Vec<Merged> {
    let mut by_print: HashMap<String, VecDeque<&Block>> = HashMap::new();
    for b in old {
        by_print.entry(fingerprint(b)).or_default().push_back(b);
    }
    new.into_iter()
        .map(|nb| match by_print.get_mut(&fingerprint(&to_block(&nb))).and_then(VecDeque::pop_front) {
            Some(b) => Merged::Keep(b.id.clone()),
            None => Merged::New(Box::new(nb)),
        })
        .collect()
}

/// For each new item, the old one with the same key (each old item at most once).
pub fn pair<K: Eq + std::hash::Hash>(old: &[K], new: &[K]) -> Vec<Option<usize>> {
    let mut by_key: HashMap<&K, VecDeque<usize>> = HashMap::new();
    for (i, k) in old.iter().enumerate() {
        by_key.entry(k).or_default().push_back(i);
    }
    new.iter().map(|k| by_key.get_mut(k).and_then(VecDeque::pop_front)).collect()
}

/// Whether a body has nothing to write: empty paragraphs and sub-page blocks only (a
/// folder's page).
pub fn is_folder_only(blocks: &[Block]) -> bool {
    blocks.iter().all(|b| (b.kind == BlockType::Paragraph && b.text.is_empty() && b.children.is_empty()) || b.kind == BlockType::Subpage)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::parse::markdown_to_blocks;
    use crate::rich::MarkPatch;

    fn id(n: u128) -> Id {
        Id::from_u128(n)
    }

    fn tp<'a>(n: u128, parent: Option<u128>, title: &'a str, position: &'a str, base: Option<&'a str>) -> TreePage<'a> {
        TreePage { id: id(n), parent: parent.map(id), title, position, base }
    }

    #[test]
    fn layout_names_and_folders() {
        let pages = [
            tp(1, None, "Trips", "a0", None),
            tp(2, Some(1), "Japan", "a0", None),
            tp(3, Some(1), "japan", "a1", None),
            tp(4, None, "Calendar", "a1", None),
            tp(5, None, "a/b: c?", "a2", None),
            tp(6, None, "", "a3", None),
            tp(7, None, "Gallery", "a4", None),
        ];
        let l = layout(&pages);
        assert_eq!(l[&id(1)], "Trips");
        assert_eq!(l[&id(2)], "Trips/Japan");
        assert_eq!(l[&id(3)], "Trips/japan (2)");
        assert_eq!(l[&id(4)], "Calendar (2)", "the calendar's name is taken at the root");
        assert_eq!(l[&id(5)], "ab c");
        assert_eq!(l[&id(6)], "Untitled");
        assert_eq!(l[&id(7)], "Gallery", "the gallery's folder (`.gallery`) doesn't take the name");
    }

    #[test]
    fn layout_keeps_names_that_fit() {
        // A page keeps its file while the name fits, even a suffixed one or one that sorts
        // after a newcomer with the same title.
        let pages = [tp(1, None, "Notes", "a0", None), tp(2, None, "Notes", "a1", Some("Notes")), tp(3, None, "Plan", "a2", Some("Plan (3)"))];
        let l = layout(&pages);
        assert_eq!(l[&id(2)], "Notes");
        assert_eq!(l[&id(1)], "Notes (2)");
        assert_eq!(l[&id(3)], "Plan (3)");
        // Renamed or moved: a new name.
        let pages = [tp(1, None, "Trips", "a0", Some("Trips")), tp(2, None, "Kyoto", "a1", Some("Trips/Kyoto")), tp(3, None, "Osaka trip", "a2", Some("Osaka"))];
        let l = layout(&pages);
        assert_eq!(l[&id(2)], "Kyoto");
        assert_eq!(l[&id(3)], "Osaka trip");
    }

    #[test]
    fn sidecar_blocks_round_trip() {
        let mut text = RichText::plain("red and bold");
        text.format(0..3, &MarkPatch::Color(Some("red".into())));
        text.format(8..12, &MarkPatch::Bold(true));
        let mut b = Block::new(BlockType::Toggle);
        b.id = "b1".into();
        b.text = text;
        let mut child = Block::new(BlockType::Paragraph);
        child.id = "b2".into();
        child.text = RichText::plain("inside");
        b.children.push(child);
        let saved = SavedBlock::from(&b);
        let json = serde_json::to_string(&saved).unwrap();
        assert!(json.contains("\"color\":\"red\"") && json.contains("\"bold\":true"), "{json}");
        let back: SavedBlock = serde_json::from_str(&json).unwrap();
        assert_eq!(back.to_block(), b);
        assert_eq!(restore_block(&b).id.as_deref(), Some("b1"));
    }

    #[test]
    fn merge_keeps_unchanged_blocks() {
        let mut old: Vec<Block> = Vec::new();
        for (i, (kind, text)) in [(BlockType::Paragraph, "Intro"), (BlockType::Toggle, "Details"), (BlockType::Paragraph, "Old ending")].into_iter().enumerate() {
            let mut b = Block::new(kind);
            b.id = format!("b{i}");
            b.text = RichText::plain(text);
            old.push(b);
        }
        // Colour isn't Markdown: the block still matches its plain text.
        old[0].text.format(0..5, &MarkPatch::Color(Some("blue".into())));
        // Elsewhere: a line added at the top, the ending changed. The toggle reads back as
        // the list item it was written as, and stays a toggle.
        let new = markdown_to_blocks("New first line\n\nIntro\n\n- Details\n\nNew ending\n");
        let merged = merge(&old, new);
        assert!(matches!(&merged[0], Merged::New(b) if b.text.as_str() == "New first line"));
        assert_eq!(merged[1], Merged::Keep("b0".into()));
        assert_eq!(merged[2], Merged::Keep("b1".into()));
        assert!(matches!(&merged[3], Merged::New(b) if b.text.as_str() == "New ending"));
        assert_eq!(pair(&["a", "b", "a"], &["a", "a", "c"]), vec![Some(0), Some(2), None]);
    }

    #[test]
    fn files_inside_or_beside_folders() {
        assert_eq!(base_of_file("Trips/Japan.md"), ("Trips/Japan".to_owned(), false));
        assert_eq!(base_of_file("Trips/Japan/Japan.md"), ("Trips/Japan".to_owned(), true));
        assert_eq!(base_of_file("Japan.md"), ("Japan".to_owned(), false));
        assert_eq!(file_of("Trips/Japan", true), "Trips/Japan/Japan.md");
        assert_eq!(file_of("Trips/Japan", false), "Trips/Japan.md");
    }

    #[test]
    fn hashes_and_folders() {
        assert_eq!(hash(b""), "cbf29ce484222325");
        assert_ne!(hash(b"a"), hash(b"b"));
        let mut sub = Block::new(BlockType::Subpage);
        sub.props.page = id(1).to_string();
        assert!(is_folder_only(&[Block::new(BlockType::Paragraph), sub]));
        let mut p = Block::new(BlockType::Paragraph);
        p.text = RichText::plain("x");
        assert!(!is_folder_only(&[p]));
    }
}
