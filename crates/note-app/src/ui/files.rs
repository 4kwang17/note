//! The computer's files: a tree under the home folder in the sidebar (`~`, and the folders of
//! files opened from elsewhere), and the file picked in it shown in the main view by the reader
//! (`crate::reader`, `Route::File`). Files come here from the tree, "Open a file…" (⌘O), and
//! the command line (a file manager's "Open with"). It only reads: files open in the computer's
//! own app from here (programs never do); a vault's Markdown files open as their pages. Text and
//! code files (and Markdown, from its page view) are edited here like in a code editor: ⌘S
//! saves them as they were written (encoding, line breaks, permissions), unsaved changes stay
//! while other files are shown, and quitting asks about them. Open folders are read again when
//! they change, and the file shown when it changes on disk (unless it has unsaved changes).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use egui::text::{LayoutJob, TextFormat};
use egui::{Align, Align2, Color32, CornerRadius, Frame, Key, Layout, Margin, Modifiers, Rect, RichText, Role, ScrollArea, Sense, Stroke, TextureHandle, TextureOptions, Ui, WidgetInfo, pos2, vec2};
use egui_material_icons::MaterialIcon;
use egui_material_icons::icons::*;

use crate::app::State;
use crate::net::Poster;
use crate::reader::{self, Kind, Loaded, Part, Run, Slide, pdf, sheet};
use crate::theme::{Palette, bold, font, mono};
use crate::ui::code_edit::{self, Indent};
use crate::ui::highlight::{self, Highlight};
use crate::ui::widgets::{self, TOP_BAR};

/// How often open folders and the file shown are checked for changes.
const RECHECK: Duration = Duration::from_secs(2);
/// Most entries of one folder listed (the rest are counted).
const MAX_LISTED: usize = 2_000;
const ROW: f32 = 26.0;
/// Widest a document's text runs.
const COLUMN: f32 = 760.0;
/// The editor's text size.
const EDITOR_SIZE: f32 = 13.0;
/// Largest text file edited here (larger ones are only shown, a line at a time).
const MAX_EDIT: usize = 1024 * 1024;
/// Longest line of a file too large to edit shown whole.
const MAX_LINE: usize = 4_000;

/// A folder's entries, as last read.
struct Listing {
    entries: Vec<Entry>,
    /// Entries left out past [`MAX_LISTED`].
    more: usize,
    error: Option<String>,
    modified: Option<SystemTime>,
}

#[derive(Clone)]
struct Entry {
    path: PathBuf,
    name: String,
    dir: bool,
    hidden: bool,
}

pub struct Browser {
    /// The tops of the tree: the home folder, then folders of files opened from elsewhere.
    pub roots: Vec<PathBuf>,
    /// The file shown (while the route is `Route::File`).
    pub open: Option<PathBuf>,
    /// Open folders (kept in the preferences).
    pub expanded: HashSet<PathBuf>,
    listings: HashMap<PathBuf, Listing>,
    pub show_hidden: bool,
    pub view: View,
    generation: u64,
    stamp: Option<(SystemTime, u64)>,
    checked: Instant,
    /// A row to scroll the tree to, once (a file or folder opened from outside).
    reveal: Option<PathBuf>,
    /// The open folders changed: the preferences need them.
    changed: bool,
    /// A file or folder being dragged from the tree, to copy into a page (`drag_ui`).
    pub dragging: Option<PathBuf>,
    /// Text files with unsaved changes, other than the one shown.
    drafts: HashMap<PathBuf, Box<TextView>>,
    /// Asking about unsaved changes before quitting.
    pub quit_prompt: bool,
    /// Quitting was agreed to: the window may close.
    quitting: bool,
}

pub enum View {
    Nothing,
    Loading,
    Shown(Box<Shown>),
}

/// A loaded file, with what showing it keeps: textures, the page, the sheet.
pub enum Shown {
    Pdf(PdfView),
    Doc { parts: Vec<Part>, pictures: Pictures },
    Deck { slides: Vec<Slide>, pictures: Pictures },
    Book { book: sheet::Book, sheet: usize },
    /// Text, code and Markdown, editable.
    Text(Box<TextView>),
    Picture { image: Option<egui::ColorImage>, texture: Option<TextureHandle>, size: [usize; 2] },
    /// Nothing to show but a word about it.
    Note { icon: MaterialIcon, text: String, can_open: bool },
}

/// A document's pictures: decoded, then made textures when first shown.
pub struct Pictures {
    images: Vec<Option<egui::ColorImage>>,
    textures: Vec<Option<TextureHandle>>,
}

impl Pictures {
    fn new(images: Vec<Option<egui::ColorImage>>) -> Pictures {
        let textures = vec![None; images.len()];
        Pictures { images, textures }
    }

    fn texture(&mut self, ctx: &egui::Context, i: usize) -> Option<&TextureHandle> {
        if self.textures.get(i)?.is_none() {
            let image = self.images.get_mut(i)?.take()?;
            self.textures[i] = Some(ctx.load_texture(format!("file-picture-{i}"), image, TextureOptions::LINEAR));
        }
        self.textures[i].as_ref()
    }
}

/// State for the inline Find & Replace bar (⌘F / ⌥⌘F).
#[derive(Default)]
pub struct FindBar {
    pub open: bool,
    pub replace_open: bool,
    pub query: String,
    pub replacement: String,
    pub case_sensitive: bool,
    /// Byte ranges of every match in the file's text.
    pub matches: Vec<(usize, usize)>,
    /// Index of the active match in `matches`.
    pub active: usize,
    pub focus_query: bool,
    cache_key: (u64, String, bool),
}

impl FindBar {
    fn sync(&mut self, text: &str) {
        let h = text_hash(text);
        if self.cache_key.0 == h && self.cache_key.1 == self.query && self.cache_key.2 == self.case_sensitive {
            return;
        }
        self.matches = code_edit::find_matches(text, &self.query, self.case_sensitive);
        if self.matches.is_empty() {
            self.active = 0;
        } else {
            self.active = self.active.min(self.matches.len() - 1);
        }
        self.cache_key = (h, self.query.clone(), self.case_sensitive);
    }

    fn step(&mut self, delta: isize) -> Option<(usize, usize)> {
        let n = self.matches.len();
        if n == 0 {
            return None;
        }
        self.active = ((self.active as isize + delta).rem_euclid(n as isize)) as usize;
        self.matches.get(self.active).copied()
    }
}

fn text_hash(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// Extension or filename (for dotfiles and extensionless files like `.bashrc`, `Makefile`).
fn ext_of(path: &Path) -> String {
    match path.extension() {
        Some(e) => e.to_string_lossy().to_lowercase(),
        None => path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
    }
}

fn text_editor_id(path: Option<&Path>) -> egui::Id {
    egui::Id::unique(("file-text", path))
}

/// A text file shown in the editor (Markdown as a page until edited).
pub struct TextView {
    /// The text as edited here, with `\n` line breaks.
    pub text: String,
    /// The text as read or last saved.
    saved: String,
    /// How the file was written (its `text` is left empty).
    format: reader::TextFile,
    /// File extension or name, for indentation and line-comment rules.
    ext: String,
    /// Detected indentation (spaces or tabs).
    pub indent: Indent,
    /// Word wrap in the code editor (⌥Z).
    pub wrap: bool,
    /// Why it can't be edited here, when it can't.
    pub read_only: Option<String>,
    /// Its colours as code, when its kind has them (`highlight.rs`).
    highlight: Option<Highlight>,
    /// The lines of a file too large to edit (then `text` is empty).
    lines: Option<Vec<String>>,
    /// A Markdown file's page view, shown while not `editing` (or beside the editor in `split`).
    page: Option<(Vec<Part>, Pictures)>,
    /// Hash of `text` last rendered into `page`.
    page_hash: u64,
    pub editing: bool,
    /// Live Markdown preview beside the source editor (when `editing` a Markdown file).
    pub split: bool,
    /// Inline Find & Replace bar (⌘F).
    pub find: FindBar,
    /// Scroll the primary cursor into view after a programmatic edit or match jump.
    scroll_to_cursor: bool,
    /// The file changed on disk while this had unsaved changes.
    pub changed_on_disk: bool,
    /// The file's size and time as read or saved.
    stamp: Option<(SystemTime, u64)>,
}

impl TextView {
    fn new(file: reader::TextFile, cut: bool, path: &Path, page: Option<(Vec<Part>, Vec<Option<egui::ColorImage>>)>, highlight: Option<Highlight>) -> TextView {
        let read_only = if cut {
            Some(format!("Only the first {} MB is shown, so it can't be edited here.", reader::MAX_TEXT / (1024 * 1024)))
        } else if file.text.len() > MAX_EDIT {
            Some(format!("Files over {} MB are only shown here.", MAX_EDIT / (1024 * 1024)))
        } else if std::fs::OpenOptions::new().append(true).open(path).is_err() {
            Some("You can't change this file (it's read-only).".to_owned())
        } else {
            None
        };
        let page = page.map(|(parts, pictures)| (parts, Pictures::new(pictures)));
        let mut file = file;
        let text = std::mem::take(&mut file.text);
        let ext = ext_of(path);
        let indent = Indent::detect(&text, &ext);
        let (text, lines) = if cut || text.len() > MAX_EDIT { (String::new(), Some(text.lines().map(str::to_owned).collect())) } else { (text, None) };
        let highlight = highlight.filter(|_| lines.is_none());
        // An empty Markdown file opens straight into the editor so the user can type right away.
        let editing = page.is_some() && text.is_empty() && read_only.is_none();
        let page_hash = text_hash(&text);
        TextView { saved: text.clone(), text, format: file, ext, indent, wrap: false, read_only, highlight, lines, page, page_hash, editing, split: false, find: FindBar::default(), scroll_to_cursor: false, changed_on_disk: false, stamp: stamp(path) }
    }

    /// It has changes that aren't saved.
    pub fn dirty(&self) -> bool {
        self.text != self.saved
    }

    /// Writes the text to `path` as the file was written: same encoding (UTF-8 when it can't
    /// hold the text; returns true then), line breaks and permissions, through a file beside it
    /// moved over it (in place when the folder can't take one). A link is followed.
    fn save(&mut self, path: &Path) -> std::io::Result<bool> {
        let (data, as_utf8) = self.format.encode(&self.text);
        let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let partial = target.with_file_name(format!(".{name}.notes-saving"));
        let replaced = std::fs::write(&partial, &data).and_then(|()| {
            if let Ok(meta) = std::fs::metadata(&target) {
                std::fs::set_permissions(&partial, meta.permissions())?;
            }
            std::fs::rename(&partial, &target)
        });
        if replaced.is_err() {
            let _ = std::fs::remove_file(&partial);
            std::fs::write(&target, &data)?;
        }
        if as_utf8 {
            self.format.encoding = reader::Encoding::Utf8 { bom: false };
        }
        self.saved.clone_from(&self.text);
        self.changed_on_disk = false;
        self.stamp = stamp(path);
        Ok(as_utf8)
    }
}

pub struct PdfView {
    doc: pdf::Document,
    /// Pages drawn, at the scale they were drawn.
    textures: HashMap<usize, (f32, TextureHandle)>,
    failed: HashSet<usize>,
    /// 1 fits the page to the window's width.
    pub zoom: f32,
    sent: Vec<(usize, f32)>,
    /// The page in the middle of the view.
    pub page: usize,
    jump: Option<usize>,
}

impl PdfView {
    /// How many pages have pictures now.
    pub fn pages_drawn(&self) -> usize {
        self.textures.len()
    }
}

impl Shown {
    fn new(loaded: Loaded, can_open: bool, path: &Path, highlight: Option<Highlight>) -> Shown {
        let note = |icon, text: &str| Shown::Note { icon, text: text.to_owned(), can_open };
        match loaded {
            Loaded::Pdf(doc) => Shown::Pdf(PdfView { doc, textures: HashMap::new(), failed: HashSet::new(), zoom: 1.0, sent: Vec::new(), page: 0, jump: None }),
            Loaded::Doc { parts, pictures } if parts.is_empty() => {
                drop(pictures);
                note(ICON_DESCRIPTION, "This document has no text.")
            }
            Loaded::Doc { parts, pictures } => Shown::Doc { parts, pictures: Pictures::new(pictures) },
            Loaded::Deck { slides, .. } if slides.is_empty() => note(ICON_SLIDESHOW, "This slide deck has no slides."),
            Loaded::Deck { slides, pictures } => Shown::Deck { slides, pictures: Pictures::new(pictures) },
            Loaded::Book(book) => Shown::Book { book, sheet: 0 },
            Loaded::Text { file, cut } => Shown::Text(Box::new(TextView::new(file, cut, path, None, highlight))),
            Loaded::Markdown { parts, pictures, file, cut } => Shown::Text(Box::new(TextView::new(file, cut, path, Some((parts, pictures)), highlight))),
            Loaded::Picture(image, size) => Shown::Picture { image: Some(image), texture: None, size },
            Loaded::Media => note(ICON_MOVIE, "Notes doesn't play video or sound. Open it in the app for it."),
            Loaded::Program => Shown::Note { icon: ICON_TERMINAL, text: "This is a program. Notes doesn't open programs.".into(), can_open: false },
            Loaded::Unknown => note(ICON_DRAFT, "Notes can't show this kind of file."),
            Loaded::Empty => note(ICON_DRAFT, "This file is empty."),
            Loaded::Failed(e) => note(ICON_ERROR, &e),
        }
    }
}

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// Names in the order people expect: numbers by value ("2" before "10"), case aside.
fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let mut n = String::new();
                while let Some(c) = x.peek().copied().filter(char::is_ascii_digit) {
                    n.push(c);
                    x.next();
                }
                let mut m = String::new();
                while let Some(d) = y.peek().copied().filter(char::is_ascii_digit) {
                    m.push(d);
                    y.next();
                }
                let (n, m) = (n.trim_start_matches('0'), m.trim_start_matches('0'));
                let order = n.len().cmp(&m.len()).then_with(|| n.cmp(m));
                if order.is_ne() {
                    return order;
                }
            }
            (Some(c), Some(d)) => {
                let order = c.to_lowercase().cmp(d.to_lowercase());
                if order.is_ne() {
                    return order;
                }
                x.next();
                y.next();
            }
        }
    }
}

fn read_listing(dir: &Path) -> Listing {
    let modified = std::fs::metadata(dir).and_then(|m| m.modified()).ok();
    let read = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(e) => {
            let error = if e.kind() == std::io::ErrorKind::PermissionDenied { "You don't have permission to open this folder.".to_owned() } else { format!("Couldn't open this folder: {e}") };
            return Listing { entries: Vec::new(), more: 0, error: Some(error), modified };
        }
    };
    let mut entries: Vec<Entry> = read
        .flatten()
        .map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let path = e.path();
            // A link to a folder is a folder (shown, not followed into by itself).
            let dir = e.file_type().is_ok_and(|t| t.is_dir() || (t.is_symlink() && path.is_dir()));
            Entry { hidden: name.starts_with('.'), name, path, dir }
        })
        .collect();
    entries.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| natural_cmp(&a.name, &b.name)));
    let more = entries.len().saturating_sub(MAX_LISTED);
    entries.truncate(MAX_LISTED);
    Listing { entries, more, error: None, modified }
}

/// The top of the tree: the home folder (`NOTES_FILES_HOME` names another, for tests).
pub fn home() -> PathBuf {
    if let Some(dir) = std::env::var_os("NOTES_FILES_HOME") {
        let dir = PathBuf::from(dir);
        let _ = std::fs::create_dir_all(&dir);
        return dir;
    }
    directories::UserDirs::new().map(|d| d.home_dir().to_path_buf()).unwrap_or_else(|| PathBuf::from("/"))
}

impl Browser {
    /// The tree under the home folder, its folders open as they were left.
    pub fn new(expanded: &HashSet<PathBuf>, show_hidden: bool) -> Browser {
        let home = home();
        // Home starts folded; the folders in it open as they were left.
        let mut expanded: HashSet<PathBuf> = expanded.iter().filter(|d| d.is_dir()).cloned().collect();
        expanded.remove(&home);
        Browser { roots: vec![home], open: None, expanded, listings: HashMap::new(), show_hidden, view: View::Nothing, generation: 0, stamp: None, checked: Instant::now(), reveal: None, changed: false, dragging: None, drafts: HashMap::new(), quit_prompt: false, quitting: false }
    }

    /// The root `path` is under, adding its folder (a file's, or itself) as one when none is.
    fn root_of(&mut self, path: &Path) -> PathBuf {
        if let Some(root) = self.roots.iter().find(|r| path.starts_with(r)) {
            return root.clone();
        }
        let root = if path.is_dir() { path.to_path_buf() } else { path.parent().map_or_else(|| path.to_path_buf(), Path::to_path_buf) };
        self.roots.push(root.clone());
        root
    }

    /// Opens the folders down to `path` (and `path` itself, a folder), without scrolling.
    pub fn unfold(&mut self, path: &Path) {
        let root = self.root_of(path);
        let mut dir = if path.is_dir() { Some(path) } else { path.parent() };
        while let Some(d) = dir.filter(|d| d.starts_with(&root)) {
            self.changed |= self.expanded.insert(d.to_path_buf());
            dir = d.parent();
        }
    }

    /// Opens the folders down to `path` and scrolls the tree to it.
    pub fn reveal(&mut self, path: &Path) {
        self.unfold(path);
        self.reveal = Some(path.to_path_buf());
    }

    /// Opens or closes a folder of the tree.
    fn toggle(&mut self, dir: &Path) {
        if !self.expanded.remove(dir) {
            self.expanded.insert(dir.to_path_buf());
        }
        self.changed = true;
    }

    /// Whether the open folders changed since last asked (to keep them in the preferences).
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// Shows `path` in the main view (reading it in the background), and in the tree.
    pub fn show(&mut self, path: PathBuf, ctx: &egui::Context, poster: Poster) {
        if self.open.as_ref() == Some(&path) && !matches!(self.view, View::Nothing) {
            return;
        }
        self.keep_draft();
        self.unfold(&path);
        // Its unsaved changes, if it has any, rather than the file.
        if let Some(draft) = self.drafts.remove(&path) {
            self.generation += 1;
            self.stamp = draft.stamp;
            self.open = Some(path);
            self.view = View::Shown(Box::new(Shown::Text(draft)));
            return;
        }
        self.open = Some(path);
        self.view = View::Loading;
        self.load(ctx, poster);
    }

    /// The text being edited, when a text file is shown.
    pub fn text_mut(&mut self) -> Option<&mut TextView> {
        match &mut self.view {
            View::Shown(shown) => match shown.as_mut() {
                Shown::Text(text) => Some(text),
                _ => None,
            },
            _ => None,
        }
    }

    /// Keeps the shown file's unsaved changes as a draft (another file or view is coming).
    fn keep_draft(&mut self) {
        let Some(path) = self.open.clone() else { return };
        if !self.text_mut().is_some_and(|t| t.dirty()) {
            return;
        }
        if let View::Shown(shown) = std::mem::replace(&mut self.view, View::Nothing)
            && let Shown::Text(text) = *shown
        {
            self.drafts.insert(path, text);
        }
    }

    /// Whether `path` has changes that aren't saved.
    pub fn unsaved(&self, path: &Path) -> bool {
        self.drafts.contains_key(path) || (self.open.as_deref() == Some(path) && matches!(&self.view, View::Shown(s) if matches!(s.as_ref(), Shown::Text(t) if t.dirty())))
    }

    /// The files with changes that aren't saved, the shown one first.
    pub fn unsaved_files(&self) -> Vec<PathBuf> {
        let shown = self.open.clone().filter(|p| self.unsaved(p));
        let mut others: Vec<PathBuf> = self.drafts.keys().cloned().collect();
        others.sort();
        shown.into_iter().chain(others).collect()
    }

    /// Reads the open file again, in the background.
    pub fn load(&mut self, ctx: &egui::Context, poster: Poster) {
        self.generation += 1;
        let Some(path) = self.open.clone() else {
            self.view = View::Nothing;
            return;
        };
        self.stamp = stamp(&path);
        // The view shown stays while a changed file is read again.
        if !matches!(self.view, View::Shown(_)) {
            self.view = View::Loading;
        }
        let (generation, ctx) = (self.generation, ctx.clone());
        let max_side = ctx.input(|i| i.max_texture_side).clamp(1024, 8192);
        let dark = ctx.global_style().visuals.dark_mode;
        std::thread::Builder::new()
            .name("reader".into())
            .spawn(move || {
                let can_open = !reader::is_runnable(&path);
                let loaded = reader::load(&path, max_side, &ctx);
                // Code is coloured here, so a large file opens without a pause.
                let highlight = match &loaded {
                    Loaded::Text { file, cut: false } | Loaded::Markdown { file, cut: false, .. } if file.text.len() <= MAX_EDIT => {
                        let extension = ext_of(&path);
                        Highlight::new(&extension, dark).map(|mut h| {
                            h.job(&file.text, &mono(EDITOR_SIZE));
                            h
                        })
                    }
                    _ => None,
                };
                poster.post(move |st| {
                    let b = &mut st.files;
                    if b.generation != generation {
                        return;
                    }
                    let mut shown = Shown::new(loaded, can_open, &path, highlight);
                    // Read again after a change: a PDF keeps its zoom, Markdown its source/split view.
                    if let (View::Shown(old), Shown::Pdf(new)) = (&b.view, &mut shown)
                        && let Shown::Pdf(old) = old.as_ref()
                    {
                        new.zoom = old.zoom;
                    }
                    if let (View::Shown(old), Shown::Text(new)) = (&b.view, &mut shown)
                        && let Shown::Text(old) = old.as_ref()
                    {
                        new.editing = old.editing;
                        new.split = old.split;
                        new.wrap = old.wrap;
                    }
                    // Typed into while it was read again: the editor asks instead.
                    if let Some(text) = b.text_mut().filter(|t| t.dirty()) {
                        text.changed_on_disk = true;
                        return;
                    }
                    b.view = View::Shown(Box::new(shown));
                });
            })
            .ok();
    }

    /// Stops showing a file (another view took the main area): its pictures go.
    pub fn close(&mut self) {
        self.keep_draft();
        self.generation += 1;
        self.open = None;
        self.view = View::Nothing;
    }

    fn listing(&mut self, dir: &Path) -> &Listing {
        if !self.listings.contains_key(dir) {
            self.listings.insert(dir.to_path_buf(), read_listing(dir));
        }
        &self.listings[dir]
    }

    /// Reads open folders that changed, and the file shown when it did.
    pub fn recheck(&mut self, ctx: &egui::Context, poster: Poster) {
        if self.checked.elapsed() < RECHECK {
            return;
        }
        self.checked = Instant::now();
        let changed: Vec<PathBuf> = self.listings.iter().filter(|(dir, l)| self.expanded.contains(*dir) && std::fs::metadata(dir).and_then(|m| m.modified()).ok() != l.modified).map(|(d, _)| d.clone()).collect();
        for dir in changed {
            self.listings.insert(dir.clone(), read_listing(&dir));
        }
        // Folders closed are read afresh when opened again.
        self.listings.retain(|dir, _| self.expanded.contains(dir));
        if let Some(path) = &self.open
            && stamp(path) != self.stamp
        {
            // Unsaved changes aren't read over: the editor asks.
            let now = stamp(path);
            if let Some(text) = self.text_mut().filter(|t| t.dirty()) {
                text.changed_on_disk = true;
                text.stamp = now;
                self.stamp = now;
            } else {
                self.load(ctx, poster);
            }
        }
    }

    /// The files shown in the tree, in order (for ↑ and ↓).
    fn visible_files(&mut self) -> Vec<PathBuf> {
        // Depth first, as the tree is drawn.
        fn walk(b: &mut Browser, dir: &Path, out: &mut Vec<PathBuf>) {
            let entries = b.listing(dir).entries.clone();
            let hidden = b.show_hidden;
            for e in entries.iter().filter(|e| hidden || !e.hidden) {
                if !e.dir {
                    out.push(e.path.clone());
                } else if b.expanded.contains(&e.path) {
                    walk(b, &e.path, out);
                }
            }
        }
        let mut out = Vec::new();
        for root in self.roots.clone() {
            if self.expanded.contains(&root) {
                walk(self, &root, &mut out);
            }
        }
        out
    }
}

/// ⌘S saves the text file shown; ⌘F / ⌥⌘F opens Find & Replace; ⌘G / ⇧⌘G steps matches;
/// ⌥Z toggles word wrap; ⌘E toggles Markdown edit/preview; ↑ and ↓ step through the files
/// in the tree (while a file is shown and nothing else has the keyboard); ⌃H toggles hidden files.
pub fn keys(ui: &mut Ui, st: &mut State) {
    if matches!(st.route, crate::app::Route::File(_)) {
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S)) {
            save(st);
        }
        let open = st.files.open.clone();
        let editor_id = text_editor_id(open.as_deref());
        let (replace_cmd, find_cmd, prev_match, next_match, wrap_cmd, md_toggle, esc_find) = ui.input_mut(|i| {
            let has_text = st.files.text_mut().is_some_and(|t| t.lines.is_none());
            let find_open = st.files.text_mut().is_some_and(|t| t.find.open);
            let has_query = st.files.text_mut().is_some_and(|t| !t.find.query.is_empty());
            let has_md = st.files.text_mut().is_some_and(|t| t.page.is_some());
            // Most specific modifiers first (`consume_key` uses `matches_logically`, which ignores extra Shift/Alt).
            (
                has_text && (i.consume_key(Modifiers::COMMAND | Modifiers::ALT, Key::F) || (!cfg!(target_os = "macos") && i.consume_key(Modifiers::COMMAND, Key::H))),
                has_text && i.consume_key(Modifiers::COMMAND, Key::F),
                has_query && (i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::G) || i.consume_key(Modifiers::SHIFT, Key::F3)),
                has_query && (i.consume_key(Modifiers::COMMAND, Key::G) || i.consume_key(Modifiers::NONE, Key::F3)),
                has_text && i.consume_key(Modifiers::ALT, Key::Z),
                has_md && i.consume_key(Modifiers::COMMAND, Key::E),
                find_open && i.consume_key(Modifiers::NONE, Key::Escape),
            )
        });
        if find_cmd || replace_cmd {
            open_find(ui.ctx(), st, editor_id, replace_cmd);
        } else if next_match || prev_match {
            if let Some(text) = st.files.text_mut() {
                text.find.sync(&text.text);
                if let Some((start, end)) = text.find.step(if next_match { 1 } else { -1 }) {
                    select_byte_range(ui.ctx(), editor_id, &text.text, start, end);
                    text.scroll_to_cursor = true;
                }
            }
        } else if wrap_cmd {
            if let Some(text) = st.files.text_mut() {
                text.wrap = !text.wrap;
            }
        } else if md_toggle {
            let dir = open.as_deref().and_then(Path::parent).map(Path::to_path_buf);
            if let Some(text) = st.files.text_mut() {
                text.editing = !text.editing;
                if !text.editing && text.page.is_some() {
                    refresh_markdown(text, dir.as_deref());
                }
            }
        } else if esc_find
            && let Some(text) = st.files.text_mut()
        {
            text.find.open = false;
            ui.memory_mut(|m| m.request_focus(editor_id));
        }
    }
    if ui.memory(|m| m.focused().is_some()) {
        return;
    }
    if ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::H)) {
        st.files.show_hidden = !st.files.show_hidden;
        st.prefs.files_hidden = st.files.show_hidden;
        st.prefs.save();
    }
    if !matches!(st.route, crate::app::Route::File(_)) {
        return;
    }
    let step = ui.input_mut(|i| if i.consume_key(Modifiers::NONE, Key::ArrowDown) { 1 } else if i.consume_key(Modifiers::NONE, Key::ArrowUp) { -1 } else { 0 });
    if step == 0 {
        return;
    }
    let b = &mut st.files;
    let files = b.visible_files();
    let at = b.open.as_ref().and_then(|o| files.iter().position(|f| f == o));
    let next = match at {
        Some(i) => i.checked_add_signed(step).filter(|n| *n < files.len()),
        None => (!files.is_empty()).then_some(0),
    };
    if let Some(n) = next {
        b.reveal = Some(files[n].clone());
        st.open_file(files[n].clone());
    }
}

/// A file or folder dragged from the tree: its name follows the pointer, and let go it's
/// copied into the page under the pointer (`sidebar` marks the page rows and the Notes heading
/// it's over; on the open page, below the block under the pointer, which a line shows). Let go
/// anywhere else, nothing happens.
pub fn drag_ui(ui: &mut Ui, st: &mut State, sidebar_right: f32) {
    let Some(path) = st.files.dragging.clone() else { return };
    let p = st.palette;
    let Some(pos) = ui.ctx().pointer_latest_pos() else { return };
    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    // Over the open page (one files can be added to): below the block under the pointer.
    let page = match st.route {
        crate::app::Route::Page(id) if pos.x > sidebar_right && st.access(id).is_some_and(|a| a.can_edit()) => Some(id),
        _ => None,
    };
    let rows = page.and(st.editor.as_ref()).map(|e| e.row_rects.clone()).unwrap_or_default();
    let under = rows.iter().find(|(_, r)| pos.y >= r.top() && pos.y < r.bottom()).or(rows.last()).cloned();
    let layer = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("file-drag")));
    if let (Some(_), Some((_, r))) = (page, &under) {
        layer.hline(r.x_range(), r.bottom() + 1.0, Stroke::new(2.0, p.accent));
    }
    let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
    let icon = if path.is_dir() { ICON_FOLDER } else { kind_icon(Kind::of(&name)) };
    let text = layer.layout_no_wrap(format!("{}  {}", icon.codepoint, crate::editor::view::truncate(&name, 40)), font(13.0), p.text);
    let rect = Rect::from_min_size(pos + vec2(14.0, 10.0), text.size() + vec2(16.0, 10.0));
    layer.rect_filled(rect, CornerRadius::same(6), p.bg);
    layer.rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    layer.galley(rect.min + vec2(8.0, 5.0), text, p.text);
    if ui.input(|i| i.pointer.primary_down()) {
        return;
    }
    st.files.dragging = None;
    let (target, to_top) = (st.ui.sidebar.file_target, st.ui.sidebar.file_to_top);
    if let Some(id) = target {
        st.copy_to_page(id, vec![path], None);
    } else if to_top {
        st.copy_to_new_page(path);
    } else if let Some(id) = page {
        st.copy_to_page(id, vec![path], under.map(|(block, _)| block));
    }
}

/// "Open a file…": a file of this computer (from the folder of the one shown, or home).
pub fn pick_file(st: &mut State) {
    let start = st.files.open.as_ref().and_then(|f| f.parent().map(Path::to_path_buf)).unwrap_or_else(home);
    if let Some(path) = rfd::FileDialog::new().set_title("Open a file").set_directory(start).pick_file() {
        st.open_path(path);
    }
}

/// The Files heading's menu.
pub fn menu(ui: &mut Ui, st: &mut State) {
    if ui.button("Open a file…  ⌘O").clicked() {
        ui.close();
        pick_file(st);
    }
    let mut hidden = st.files.show_hidden;
    if ui.checkbox(&mut hidden, "Show hidden files  ⌃H").changed() {
        st.files.show_hidden = hidden;
        st.prefs.files_hidden = hidden;
        st.prefs.save();
    }
}

/// The tree of the computer's files: the home folder (and folders opened from elsewhere).
pub fn tree_ui(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    let open_file = matches!(st.route, crate::app::Route::File(_));
    // The open page, when files can be copied into it.
    let page = match st.route {
        crate::app::Route::Page(id) if st.access(id).is_some_and(|a| a.can_edit()) => Some((id, st.page_title(id))),
        _ => None,
    };
    let can_create = st.can_edit_workspace();
    let ctx = TreeCtx { open_file, page: page.as_ref().map(|(_, t)| t.clone()), can_create };
    let mut out = TreeOut::default();
    let b = &mut st.files;
    for (i, root) in b.roots.clone().into_iter().enumerate() {
        let open = b.expanded.contains(&root);
        let (icon, name) = if i == 0 { (ICON_HOME, "Home".to_owned()) } else { (if open { ICON_FOLDER_OPEN } else { ICON_FOLDER }, root.display().to_string()) };
        let resp = row(ui, &p, icon, &name, false, 0.0).on_hover_text(root.display().to_string());
        if resp.clicked() {
            b.toggle(&root);
        }
        if b.expanded.contains(&root) {
            tree(ui, b, &p, &root, 1, &ctx, &mut out);
        }
    }
    if let Some(path) = out.drag {
        st.files.dragging = Some(path);
    }
    if let Some(path) = out.external {
        st.open_externally(path);
    }
    match (out.copy, page) {
        (Some((path, true)), Some((id, _))) => st.copy_to_page(id, vec![path], None),
        (Some((path, false)), _) => st.copy_to_new_page(path),
        _ => {}
    }
    if let Some(path) = out.picked {
        st.open_file(path);
    }
    if st.files.take_changed() {
        st.prefs.files_expanded = st.files.expanded.clone();
        st.prefs.save();
    }
}

/// A row in the tree or the sidebar: an icon and a name.
fn row(ui: &mut Ui, p: &Palette, icon: MaterialIcon, label: &str, active: bool, indent: f32) -> egui::Response {
    // Dragged onto a page, a file or folder is copied into it.
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click_and_drag());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    if active {
        ui.painter().rect_filled(rect, CornerRadius::same(5), p.selected);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(5), p.hover);
    }
    let x = rect.left() + indent;
    ui.painter().text(pos2(x + 12.0, rect.center().y), Align2::CENTER_CENTER, icon.codepoint, egui::FontId::new(17.0, icon.font_family()), p.muted);
    let painter = ui.painter().with_clip_rect(rect.shrink2(vec2(4.0, 0.0)));
    painter.text(pos2(x + 26.0, rect.center().y), Align2::LEFT_CENTER, label, font(13.5), if active { p.text } else { p.text.gamma_multiply(0.9) });
    resp
}

pub fn kind_icon(kind: Kind) -> MaterialIcon {
    match kind {
        Kind::Pdf => ICON_PICTURE_AS_PDF,
        Kind::Word | Kind::Rtf => ICON_DESCRIPTION,
        Kind::Sheet | Kind::Csv => ICON_TABLE_CHART,
        Kind::Deck => ICON_SLIDESHOW,
        Kind::Markdown => ICON_ARTICLE,
        Kind::Text => ICON_SUBJECT,
        Kind::Image | Kind::Svg => ICON_IMAGE,
        Kind::Video => ICON_MOVIE,
        Kind::Audio => ICON_MUSIC_NOTE,
        Kind::Program => ICON_TERMINAL,
        Kind::Other => ICON_DRAFT,
    }
}

/// What the tree is drawn with.
struct TreeCtx {
    /// A file is shown in the main view (its row is marked).
    open_file: bool,
    /// The open page's title, when files can be copied into it.
    page: Option<String>,
    /// New pages can be made.
    can_create: bool,
}

/// What was asked of the tree.
#[derive(Default)]
struct TreeOut {
    picked: Option<PathBuf>,
    external: Option<PathBuf>,
    /// A drag started on this.
    drag: Option<PathBuf>,
    /// Copied into the open page (true) or a new one.
    copy: Option<(PathBuf, bool)>,
}

fn tree(ui: &mut Ui, b: &mut Browser, p: &Palette, dir: &Path, depth: usize, ctx: &TreeCtx, out: &mut TreeOut) {
    let listing = b.listing(dir);
    let (entries, more, error) = (listing.entries.clone(), listing.more, listing.error.clone());
    let indent = depth as f32 * 14.0;
    if let Some(e) = error {
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.add_space(indent + 26.0);
            ui.label(RichText::new(e).size(12.0).color(p.muted));
        });
        return;
    }
    let shown: Vec<&Entry> = entries.iter().filter(|e| b.show_hidden || !e.hidden).collect();
    if shown.is_empty() {
        ui.horizontal(|ui| {
            ui.add_space(indent + 26.0);
            ui.label(RichText::new("Empty").size(12.0).color(p.faint));
        });
    }
    for e in shown {
        let resp = if e.dir {
            let open = b.expanded.contains(&e.path);
            row(ui, p, if open { ICON_FOLDER_OPEN } else { ICON_FOLDER }, &e.name, false, indent)
        } else {
            let active = ctx.open_file && b.open.as_ref() == Some(&e.path);
            row(ui, p, kind_icon(Kind::of(&e.name)), &e.name, active, indent)
        };
        if b.reveal.as_ref() == Some(&e.path) {
            resp.scroll_to_me(Some(Align::Center));
            b.reveal = None;
        }
        if !e.dir && b.unsaved(&e.path) {
            ui.painter().circle_filled(pos2(resp.rect.right() - 12.0, resp.rect.center().y), 3.5, p.text);
            resp.clone().on_hover_text("Changes not saved");
        }
        if resp.drag_started() {
            out.drag = Some(e.path.clone());
        }
        let resp = resp.on_hover_text(&e.name);
        let path = e.path.clone();
        // Into the notes: the open page, or a new one (notes, tables and folders are imported).
        let copy_items = |ui: &mut Ui, out: &mut TreeOut| {
            if let Some(title) = &ctx.page
                && ui.button(format!("Copy to \u{201c}{}\u{201d}", crate::editor::view::truncate(if title.is_empty() { "Untitled" } else { title }, 24))).clicked()
            {
                out.copy = Some((path.clone(), true));
                ui.close();
            }
            if ctx.can_create && ui.button(if crate::ui::import::importable(&path) { "Import into Notes…" } else { "Copy to a new page" }).clicked() {
                out.copy = Some((path.clone(), false));
                ui.close();
            }
        };
        if e.dir {
            if resp.clicked() {
                b.toggle(&e.path);
            }
            resp.context_menu(|ui| copy_items(ui, out));
            if b.expanded.contains(&e.path) {
                tree(ui, b, p, &e.path, depth + 1, ctx, out);
            }
            continue;
        }
        if resp.clicked() {
            out.picked = Some(e.path.clone());
        }
        resp.context_menu(|ui| {
            copy_items(ui, out);
            if ctx.page.is_some() || ctx.can_create {
                ui.separator();
            }
            if !reader::is_runnable(&path) && ui.button("Open in its app").clicked() {
                out.external = Some(path.clone());
                ui.close();
            }
            if ui.button(format!("Show in {}", crate::ui::sidebar::file_manager())).clicked() {
                crate::ui::sidebar::reveal(path.parent().unwrap_or(&path));
                ui.close();
            }
            if ui.button("Copy path").clicked() {
                ui.ctx().copy_text(path.display().to_string());
                ui.close();
            }
        });
    }
    if more > 0 {
        ui.horizontal(|ui| {
            ui.add_space(indent + 26.0);
            ui.label(RichText::new(format!("…and {more} more")).size(12.0).color(p.faint));
        });
    }
}

/// The file shown, read by the reader, under a bar with its name.
pub fn main(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    let p = &p;
    let open = st.files.open.clone();
    let mut actions: Vec<Action> = Vec::new();
    top_bar(ui, st, p, open.as_deref(), &mut actions);
    let b = &mut st.files;
    match &mut b.view {
        View::Nothing => {
            centered(ui, p, ICON_FOLDER_OPEN, "Pick a file under Files, on the left, to read it here.", None);
        }
        View::Loading => {
            ui.vertical_centered(|ui| {
                ui.add_space((ui.available_height() / 2.0 - 30.0).max(0.0));
                ui.spinner();
            });
        }
        View::Shown(shown) => match shown.as_mut() {
            Shown::Pdf(v) => pdf_ui(ui, v, p, open.as_deref()),
            Shown::Doc { parts, pictures } => {
                ScrollArea::vertical().auto_shrink([false, false]).id_salt(("doc", open.as_deref())).show(ui, |ui| column(ui, |ui, width| parts_ui(ui, parts, pictures, p, width)));
            }
            Shown::Deck { slides, pictures } => deck_ui(ui, slides, pictures, p, open.as_deref()),
            Shown::Book { book, sheet } => book_ui(ui, book, sheet, p, open.as_deref()),
            Shown::Text(text) => text_ui(ui, text, p, open.as_deref(), &mut actions),
            Shown::Picture { image, texture, size } => picture_ui(ui, image, texture, *size, p),
            Shown::Note { icon, text, can_open } => {
                let button = (*can_open && open.is_some()).then_some("Open in its app");
                if centered(ui, p, *icon, text, button) {
                    actions.push(Action::OpenExternally);
                }
            }
        },
    }
    for action in actions {
        match action {
            Action::OpenExternally => {
                if let Some(path) = open.clone() {
                    st.open_externally(path);
                }
            }
            Action::CopyToNewPage => {
                if let Some(path) = open.clone() {
                    st.copy_to_new_page(path);
                }
            }
            Action::Save => save(st),
            Action::Reload => {
                // The file as it is on disk now; the changes made here go.
                if let Some(text) = st.files.text_mut() {
                    text.saved.clone_from(&text.text);
                }
                let (ctx, poster) = (ui.ctx().clone(), st.net.poster());
                st.files.load(&ctx, poster);
            }
            Action::KeepMine => {
                if let Some(text) = st.files.text_mut() {
                    text.changed_on_disk = false;
                }
            }
            Action::Edit(editing) => {
                let dir = open.as_deref().and_then(Path::parent).map(Path::to_path_buf);
                if let Some(text) = st.files.text_mut() {
                    text.editing = editing;
                    // Back to the page view: drawn from the text as edited.
                    if !editing && text.page.is_some() {
                        refresh_markdown(text, dir.as_deref());
                    }
                }
            }
            Action::Split => {
                let dir = open.as_deref().and_then(Path::parent).map(Path::to_path_buf);
                if let Some(text) = st.files.text_mut() {
                    text.split = !text.split;
                    if text.split && text.page.is_some() {
                        refresh_markdown(text, dir.as_deref());
                    }
                }
            }
            Action::Find => {
                let editor_id = text_editor_id(open.as_deref());
                open_find(ui.ctx(), st, editor_id, false);
            }
        }
    }
}

enum Action {
    OpenExternally,
    CopyToNewPage,
    Save,
    /// Read the file again over unsaved changes.
    Reload,
    /// Keep the unsaved changes over the file changed on disk.
    KeepMine,
    /// A Markdown file's source (true) or its page view.
    Edit(bool),
    /// Toggle live Markdown preview beside the source editor.
    Split,
    /// Open the inline Find bar.
    Find,
}

fn refresh_markdown(text: &mut TextView, dir: Option<&Path>) {
    let h = text_hash(&text.text);
    if text.page_hash != h {
        let (parts, pictures) = reader::markdown_parts(&text.text, dir);
        text.page = Some((parts, Pictures::new(pictures)));
        text.page_hash = h;
    }
}

fn open_find(ctx: &egui::Context, st: &mut State, editor_id: egui::Id, replace: bool) {
    let Some(text) = st.files.text_mut().filter(|t| t.lines.is_none()) else { return };
    if text.page.is_some() && !text.editing {
        text.editing = true;
    }
    if let Some(sel) = selected_singleline(ctx, editor_id, &text.text) {
        text.find.query = sel;
    }
    text.find.open = true;
    if replace && text.read_only.is_none() {
        text.find.replace_open = true;
    }
    text.find.focus_query = true;
    text.find.sync(&text.text);
}

fn selected_singleline(ctx: &egui::Context, editor_id: egui::Id, text: &str) -> Option<String> {
    let range = egui::text_edit::TextEditState::load(ctx, editor_id)?.cursor.char_range()?;
    if range.is_empty() {
        return None;
    }
    let slice = range.slice_str(text);
    (!slice.is_empty() && !slice.contains('\n') && slice.chars().count() <= 120).then(|| slice.to_owned())
}

fn select_byte_range(ctx: &egui::Context, editor_id: egui::Id, text: &str, start: usize, end: usize) {
    let mut state = egui::text_edit::TextEditState::load(ctx, editor_id).unwrap_or_default();
    let (a, b) = (code_edit::char_of_byte(text, start), code_edit::char_of_byte(text, end));
    state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(a), egui::text::CCursor::new(b))));
    state.store(ctx, editor_id);
}

/// Applies a programmatic edit to `text` and pushes an undo boundary into egui's `TextEditState`
/// so ⌘Z / ⇧⌘Z undoes it cleanly.
fn apply_edit(ctx: &egui::Context, editor_id: egui::Id, text: &mut String, op: impl FnOnce(&mut String, usize, usize) -> (usize, usize)) -> bool {
    let mut state = egui::text_edit::TextEditState::load(ctx, editor_id).unwrap_or_default();
    let cur = state.cursor.char_range().unwrap_or_else(|| egui::text::CCursorRange::one(egui::text::CCursor::new(text.chars().count())));
    let before = (cur, text.clone());
    let (np, ns) = op(text, cur.primary.index.0, cur.secondary.index.0);
    let new_range = egui::text::CCursorRange { primary: egui::text::CCursor::new(np), secondary: egui::text::CCursor::new(ns), h_pos: None };
    if *text == before.1 && new_range == cur {
        return false;
    }
    let mut undoer = state.undoer();
    let now = ctx.input(|i| i.time);
    undoer.add_undo(&before);
    let after = (new_range, text.clone());
    undoer.feed_state(now, &after);
    undoer.add_undo(&after);
    state.set_undoer(undoer);
    state.cursor.set_char_range(Some(new_range));
    state.store(ctx, editor_id);
    true
}

/// Saves the shown text file (⌘S).
pub fn save(st: &mut State) {
    let Some(path) = st.files.open.clone() else { return };
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let Some(text) = st.files.text_mut().filter(|t| t.read_only.is_none() && t.dirty()) else { return };
    match text.save(&path) {
        Ok(as_utf8) => {
            st.files.stamp = text.stamp;
            if as_utf8 {
                st.toast(format!("Saved {name} as UTF-8: its old encoding can't hold all of its text."));
            }
        }
        Err(e) => st.error(format!("Couldn't save {name}: {}", reader::io_message(&e))),
    }
}

/// Saves every file with unsaved changes; whether all were saved.
fn save_all(st: &mut State) -> bool {
    save(st);
    let mut failed = HashMap::new();
    for (path, mut draft) in std::mem::take(&mut st.files.drafts) {
        if let Err(e) = draft.save(&path) {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            st.error(format!("Couldn't save {name}: {}", reader::io_message(&e)));
            failed.insert(path, draft);
        }
    }
    st.files.drafts = failed;
    st.files.unsaved_files().is_empty()
}

/// Closing the window while files have unsaved changes asks first: save them, or not, or stay.
pub fn quit_guard(ui: &mut Ui, st: &mut State) {
    if !st.files.quitting && ui.input(|i| i.viewport().close_requested()) && !st.files.unsaved_files().is_empty() {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::CancelClose);
        st.files.quit_prompt = true;
    }
    if !st.files.quit_prompt {
        return;
    }
    let files = st.files.unsaved_files();
    if files.is_empty() {
        st.files.quit_prompt = false;
        return;
    }
    let p = st.palette;
    let names: Vec<String> = files.iter().take(5).map(|f| f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).collect();
    let more = if files.len() > 5 { format!(" and {} more", files.len() - 5) } else { String::new() };
    let mut choice: Option<u8> = None;
    let modal = egui::Modal::new(egui::Id::unique("unsaved-quit")).frame(widgets::dialog_frame(ui)).show(ui.ctx(), |ui| {
        ui.set_width(400.0);
        ui.label(RichText::new("Save your changes?").font(bold(16.0)));
        ui.add_space(4.0);
        let what = if files.len() == 1 { format!("{} has changes that aren't saved.", names[0]) } else { format!("{}{more} have changes that aren't saved.", names.join(", ")) };
        ui.label(RichText::new(what).color(p.muted));
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if ui.button("Quit without saving").clicked() {
                choice = Some(1);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(egui::Button::new(RichText::new("Save and quit").color(Color32::WHITE)).fill(p.accent)).clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
                    choice = Some(2);
                }
                if ui.button("Cancel").clicked() {
                    choice = Some(0);
                }
            });
        });
    });
    if modal.should_close() && choice.is_none() {
        choice = Some(0);
    }
    let quit = match choice {
        Some(1) => true,
        Some(2) => save_all(st),
        Some(_) => {
            st.files.quit_prompt = false;
            false
        }
        None => false,
    };
    if quit {
        st.files.quit_prompt = false;
        st.files.quitting = true;
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

/// The bar above the file: its name, kind, size and date; the page and zoom of a PDF; opening
/// it in its app.
fn top_bar(ui: &mut Ui, st: &mut State, p: &Palette, open: Option<&Path>, actions: &mut Vec<Action>) {
    let top = ui.cursor().top();
    widgets::top_bar(ui, st, |bar, st| file_bar(bar, st, p, open, actions));
    ui.painter().hline(ui.max_rect().x_range(), top + TOP_BAR - 0.5, Stroke::new(1.0, p.border));
}

fn file_bar(bar: &mut Ui, st: &mut State, p: &Palette, open: Option<&Path>, actions: &mut Vec<Action>) {
    bar.spacing_mut().item_spacing.x = 6.0;
    let Some(path) = open else { return };
    let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
    let kind = Kind::of(&name);
    let meta = std::fs::metadata(path).ok();
    let mut about = vec![kind.label().to_owned()];
    if let Some(m) = &meta {
        about.push(reader::size_label(m.len()));
        if let Ok(t) = m.modified() {
            about.push(chrono::DateTime::<chrono::Local>::from(t).format("%Y-%m-%d %H:%M").to_string());
        }
    }
    let can_create = st.can_edit_workspace();
    let shown = if let View::Shown(s) = &mut st.files.view { Some(s.as_mut()) } else { None };
    if let Some(Shown::Picture { size, .. }) = &shown {
        about.push(format!("{} × {}", size[0], size[1]));
    }
    if let Some(Shown::Text(t)) = &shown {
        if let Some(h) = &t.highlight {
            about[0] = h.name().to_owned();
        }
        if t.lines.is_none() && (t.page.is_none() || t.editing) {
            let editor_id = text_editor_id(open);
            if let Some(cr) = egui::text_edit::TextEditState::load(bar.ctx(), editor_id).and_then(|s| s.cursor.char_range()) {
                let (ln, col) = code_edit::line_col(&t.text, cr.primary.index.0);
                about.push(format!("Ln {ln}, Col {col}"));
            }
            about.push(if t.format.crlf { "CRLF".into() } else { "LF".into() });
            about.push(t.format.encoding.label().into());
        }
    }
    // The name and what it is get what the buttons on the right leave, shortened to fit.
    let right_end = egui::Id::unique("file-bar-right");
    let room = widgets::left_room(bar, right_end);
    bar.allocate_ui_with_layout(vec2(room, TOP_BAR), Layout::left_to_right(Align::Center), |bar| {
        bar.set_clip_rect(bar.max_rect().intersect(bar.clip_rect()));
        bar.label(RichText::new(kind_icon(kind).codepoint).size(18.0).color(p.muted));
        bar.add(egui::Label::new(RichText::new(&name).font(bold(15.0)).color(p.text)).truncate()).on_hover_text(path.display().to_string());
        bar.add(egui::Label::new(RichText::new(about.join(" · ")).size(12.0).color(p.muted)).truncate());
    });
    let runnable = reader::is_runnable(path);
    // A text file: unsaved changes, whether it can be edited, whether Find works, and Markdown mode.
    let text = match &shown {
        Some(Shown::Text(t)) => Some((t.dirty(), t.read_only.is_none(), t.lines.is_none(), t.page.is_some().then_some((t.editing, t.split)))),
        _ => None,
    };
    let right = bar.with_layout(Layout::right_to_left(Align::Center), |bar| {
        bar.spacing_mut().item_spacing.x = 2.0;
        if labeled(widgets::icon_button(bar, ICON_FOLDER_OPEN, "Show in file manager", p), "Show in file manager").clicked() {
            crate::ui::sidebar::reveal(path.parent().unwrap_or(path));
        }
        if !runnable && labeled(widgets::icon_button(bar, ICON_OPEN_IN_NEW, "Open in its app", p), "Open in its app").clicked() {
            actions.push(Action::OpenExternally);
        }
        if can_create && labeled(widgets::icon_button(bar, ICON_NOTE_ADD, "Copy to a new page", p), "Copy to a new page").clicked() {
            actions.push(Action::CopyToNewPage);
        }
        if let Some((dirty, editable, searchable, markdown)) = text {
            if searchable && labeled(widgets::icon_button(bar, ICON_SEARCH, "Find  ⌘F", p), "Find").clicked() {
                actions.push(Action::Find);
            }
            bar.add_space(6.0);
            if editable && bar.add_enabled(dirty, egui::Button::new(RichText::new("Save").size(12.5))).on_hover_text(bar.ctx().format_shortcut(&egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::S))).clicked() {
                actions.push(Action::Save);
            }
            if let Some((editing, split)) = markdown {
                let (label, about) = if editing { ("Preview", "See it as a page  ⌘E") } else { ("Edit", "Edit its Markdown  ⌘E") };
                if bar.add(egui::Button::new(RichText::new(label).size(12.5))).on_hover_text(about).clicked() {
                    actions.push(Action::Edit(!editing));
                }
                if editing && bar.add(egui::Button::new(RichText::new("Split").size(12.5)).selected(split)).on_hover_text("Live preview beside the Markdown").clicked() {
                    actions.push(Action::Split);
                }
            }
            if dirty {
                bar.add_space(6.0);
                bar.label(RichText::new("● Not saved").size(12.0).color(p.muted));
            }
        }
        if let Some(Shown::Pdf(v)) = shown {
            bar.add_space(8.0);
            if widgets::icon_button(bar, ICON_ADD, "Zoom in", p).clicked() {
                v.zoom = (v.zoom * 1.25).min(5.0);
            }
            let label = bar.add(egui::Label::new(RichText::new(format!("{:.0}%", v.zoom * 100.0)).size(12.5).color(p.muted)).sense(Sense::click())).on_hover_text("Fit to the window");
            if label.clicked() {
                v.zoom = 1.0;
            }
            if widgets::icon_button(bar, ICON_REMOVE, "Zoom out", p).clicked() {
                v.zoom = (v.zoom / 1.25).max(0.2);
            }
            bar.add_space(8.0);
            let n = v.doc.sizes.len();
            if widgets::icon_button(bar, ICON_CHEVRON_RIGHT, "Next page", p).clicked() && v.page + 1 < n {
                v.jump = Some(v.page + 1);
            }
            bar.label(RichText::new(format!("Page {} of {n}", v.page + 1)).size(12.5).color(p.muted));
            if widgets::icon_button(bar, ICON_CHEVRON_LEFT, "Previous page", p).clicked() && v.page > 0 {
                v.jump = Some(v.page - 1);
            }
        }
    });
    widgets::measured_right(bar, right_end, right.response.rect.width());
}

/// An icon button named for screen readers (and tests).
fn labeled(resp: egui::Response, label: &str) -> egui::Response {
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    resp
}

/// An icon and a line in the middle of the view, with a button when `button` names one;
/// returns whether it was clicked.
fn centered(ui: &mut Ui, p: &Palette, icon: MaterialIcon, text: &str, button: Option<&str>) -> bool {
    let mut clicked = false;
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() / 2.0 - 70.0).max(20.0));
        ui.label(RichText::new(icon.codepoint).size(40.0).color(p.faint));
        ui.add_space(8.0);
        ui.set_max_width(440.0);
        ui.label(RichText::new(text).size(14.0).color(p.muted));
        if let Some(label) = button {
            ui.add_space(12.0);
            clicked = ui.button(label).clicked();
        }
    });
    clicked
}

/// A centred column for reading, at most [`COLUMN`] wide.
fn column(ui: &mut Ui, add: impl FnOnce(&mut Ui, f32)) {
    let width = (ui.available_width() - 64.0).clamp(200.0, COLUMN);
    ui.horizontal(|ui| {
        ui.add_space(((ui.available_width() - width) / 2.0).max(16.0));
        ui.vertical(|ui| {
            ui.set_width(width);
            ui.add_space(24.0);
            add(ui, width);
            ui.add_space(48.0);
        });
    });
}

fn job(runs: &[Run], size: f32, heading: bool, p: &Palette, width: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    for r in runs {
        let font_id = if r.code { mono(size * 0.92) } else if r.bold || heading { bold(size) } else { font(size) };
        let format = TextFormat {
            font_id,
            color: p.text,
            italics: r.italic,
            underline: if r.underline { Stroke::new(1.0, p.text) } else { Stroke::NONE },
            strikethrough: if r.strike { Stroke::new(1.0, p.text) } else { Stroke::NONE },
            background: if r.code { p.code_bg } else { Color32::TRANSPARENT },
            line_height: Some(size * 1.5),
            ..Default::default()
        };
        job.append(&r.text, 0.0, format);
    }
    job
}

fn parts_ui(ui: &mut Ui, parts: &[Part], pictures: &mut Pictures, p: &Palette, width: f32) {
    let ctx = ui.ctx().clone();
    for part in parts {
        match part {
            Part::Heading(level, runs) => {
                let size = match level {
                    1 => 26.0,
                    2 => 21.0,
                    3 => 18.0,
                    _ => 16.0,
                };
                ui.add_space(if *level == 1 { 10.0 } else { 8.0 });
                ui.label(job(runs, size, true, p, width));
                ui.add_space(4.0);
            }
            Part::Para { runs, indent, marker, quote } => {
                let left = f32::from(*indent) * 22.0;
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(left);
                    if *quote {
                        let (rect, _) = ui.allocate_exact_size(vec2(14.0, 22.0), Sense::hover());
                        ui.painter().vline(rect.left() + 2.0, rect.y_range(), Stroke::new(3.0, p.border));
                    }
                    if let Some(m) = marker {
                        let (rect, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                        ui.painter().text(pos2(rect.right() - 6.0, rect.top() + 11.0), Align2::RIGHT_CENTER, m, font(15.0), p.muted);
                    }
                    let w = (width - left - if marker.is_some() { 22.0 } else { 0.0 } - if *quote { 14.0 } else { 0.0 }).max(80.0);
                    if runs.is_empty() {
                        ui.add_space(8.0);
                    } else {
                        // A label in a row doesn't wrap unless told to (it ran off the column).
                        ui.add(egui::Label::new(job(runs, 15.0, false, p, w)).wrap());
                    }
                });
                ui.add_space(4.0);
            }
            Part::Code(text) => {
                Frame::new().fill(p.code_bg).corner_radius(CornerRadius::same(6)).inner_margin(Margin::same(10)).show(ui, |ui| {
                    ui.set_width(width - 20.0);
                    ui.label(RichText::new(text).font(mono(13.0)).color(p.code_text));
                });
                ui.add_space(6.0);
            }
            Part::Table(rows) => {
                // Columns share the width, each at least wide enough for a word or two.
                let columns = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
                let cell = ((width - 24.0) / columns as f32 - 16.0).clamp(72.0, 320.0);
                ScrollArea::horizontal().id_salt(("table", rows.len(), rows.first().map(|r| r.join("|")))).show(ui, |ui| {
                    Frame::new().stroke(Stroke::new(1.0, p.border)).corner_radius(CornerRadius::same(6)).inner_margin(Margin::symmetric(10, 8)).show(ui, |ui| {
                        egui::Grid::new(ui.next_auto_id()).striped(true).spacing(vec2(16.0, 6.0)).min_col_width(cell.min(72.0)).max_col_width(cell).show(ui, |ui| {
                            for (r, cells) in rows.iter().enumerate() {
                                for c in cells {
                                    let text = RichText::new(c).size(14.0).color(p.text);
                                    ui.add(egui::Label::new(if r == 0 { text.strong() } else { text }).wrap_mode(egui::TextWrapMode::Wrap));
                                }
                                ui.end_row();
                            }
                        });
                    });
                });
                ui.add_space(8.0);
            }
            Part::Picture(i) => {
                if let Some(texture) = pictures.texture(&ctx, *i) {
                    let size = texture.size_vec2() / ctx.pixels_per_point().max(1.0);
                    let scale = (width / size.x).min(1.0);
                    ui.add(egui::Image::new((texture.id(), size * scale)));
                    ui.add_space(6.0);
                }
            }
            Part::Rule => {
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);
            }
        }
    }
}

fn deck_ui(ui: &mut Ui, slides: &[Slide], pictures: &mut Pictures, p: &Palette, path: Option<&Path>) {
    ScrollArea::vertical().auto_shrink([false, false]).id_salt(("deck", path)).show(ui, |ui| {
        column(ui, |ui, width| {
            for (n, slide) in slides.iter().enumerate() {
                Frame::new().stroke(Stroke::new(1.0, p.border)).corner_radius(CornerRadius::same(10)).inner_margin(Margin::same(20)).show(ui, |ui| {
                    ui.set_width(width - 40.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("Slide {}", n + 1)).size(12.0).color(p.faint));
                        if slide.hidden {
                            ui.label(RichText::new("· hidden").size(12.0).color(p.faint));
                        }
                    });
                    if !slide.title.is_empty() {
                        ui.add_space(2.0);
                        ui.label(job(&[Run::plain(slide.title.clone())], 21.0, true, p, width - 40.0));
                    }
                    ui.add_space(6.0);
                    parts_ui(ui, &slide.parts, pictures, p, width - 40.0);
                    if !slide.notes.is_empty() {
                        ui.add_space(6.0);
                        Frame::new().fill(p.code_bg).corner_radius(CornerRadius::same(6)).inner_margin(Margin::same(10)).show(ui, |ui| {
                            ui.set_width(width - 60.0);
                            ui.label(RichText::new("Notes").size(12.0).strong().color(p.muted));
                            for line in &slide.notes {
                                ui.label(RichText::new(line).size(13.5).color(p.muted));
                            }
                        });
                    }
                });
                ui.add_space(14.0);
            }
        });
    });
}

fn book_ui(ui: &mut Ui, book: &sheet::Book, current: &mut usize, p: &Palette, path: Option<&Path>) {
    use egui_extras::{Column, TableBuilder};
    *current = (*current).min(book.sheets.len().saturating_sub(1));
    if book.sheets.len() > 1 {
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.add_space(12.0);
            for (i, s) in book.sheets.iter().enumerate() {
                if ui.selectable_label(*current == i, &s.name).clicked() {
                    *current = i;
                }
            }
        });
        ui.add_space(4.0);
    }
    let Some(sheet) = book.sheets.get(*current) else { return };
    if sheet.cut {
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            ui.label(RichText::new(format!("Showing the first {} rows and {} columns.", sheet::MAX_ROWS, sheet::MAX_COLUMNS)).size(12.0).color(p.muted));
        });
    }
    if sheet.rows.is_empty() {
        centered(ui, p, ICON_TABLE_CHART, "This sheet is empty.", None);
        return;
    }
    let (row0, col0) = sheet.origin;
    let cols = sheet.columns.max(1);
    ScrollArea::horizontal().auto_shrink([false, false]).id_salt(("sheet-h", path, *current)).show(ui, |ui| {
        TableBuilder::new(ui)
            .id_salt(("sheet", path, *current))
            .striped(true)
            .resizable(true)
            // As tall as its rows, so the columns' lines end at the last one.
            .auto_shrink([false, true])
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(Column::exact(52.0))
            .columns(Column::initial(120.0).at_least(36.0).clip(true), cols)
            .header(24.0, |mut header| {
                header.col(|_| {});
                for c in 0..cols {
                    header.col(|ui| {
                        ui.label(RichText::new(sheet::column_name(col0 + c)).size(12.0).color(p.muted));
                    });
                }
            })
            .body(|body| {
                body.rows(24.0, sheet.rows.len(), |mut row| {
                    let r = row.index();
                    row.col(|ui| {
                        ui.label(RichText::new((row0 + r + 1).to_string()).size(12.0).color(p.faint));
                    });
                    let cells = &sheet.rows[r];
                    for c in 0..cols {
                        row.col(|ui| {
                            if let Some(text) = cells.get(c).filter(|t| !t.is_empty()) {
                                let line = text.lines().next().unwrap_or_default();
                                ui.add(egui::Label::new(RichText::new(line).size(13.5).color(p.text)).truncate()).on_hover_text(text);
                            }
                        });
                    }
                });
            });
    });
}

/// A text file: a Markdown file's page view, or the code editor (pinned line numbers, active line
/// highlight, incremental syntax highlighting, multi-line indent, auto-indent, comments, Find &
/// Replace, and optional split preview for Markdown).
fn text_ui(ui: &mut Ui, text: &mut TextView, p: &Palette, path: Option<&Path>, actions: &mut Vec<Action>) {
    let note = |ui: &mut Ui, icon: MaterialIcon, words: &str| {
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            ui.label(icon.rich_text().size(15.0).color(p.muted));
            ui.label(RichText::new(words).size(12.5).color(p.muted));
        });
    };
    if text.changed_on_disk {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            ui.label(ICON_ERROR.rich_text().size(16.0).color(p.danger));
            ui.label(RichText::new("This file changed on disk while you were editing it.").size(12.5).color(p.text));
            if ui.button("Reload").on_hover_text("Read it again; your changes here go").clicked() {
                actions.push(Action::Reload);
            }
            if ui.button("Keep mine").on_hover_text("Keep your changes; saving writes them over it").clicked() {
                actions.push(Action::KeepMine);
            }
        });
    }
    if let Some(why) = &text.read_only {
        ui.add_space(6.0);
        note(ui, ICON_LOCK, why);
    }
    if let Some((parts, pictures)) = text.page.as_mut().filter(|_| !text.editing) {
        if parts.is_empty() {
            centered(ui, p, ICON_ARTICLE, "This Markdown file is empty.", None);
            return;
        }
        ScrollArea::vertical().auto_shrink([false, false]).id_salt(("doc", path)).show(ui, |ui| column(ui, |ui, width| parts_ui(ui, parts, pictures, p, width)));
        return;
    }
    if let Some(lines) = &text.lines {
        big_text_ui(ui, lines, p, path);
        return;
    }
    let editor_id = text_editor_id(path);
    if text.find.open {
        find_bar_ui(ui, text, p, editor_id);
    }
    if text.page.is_some() && text.split {
        let dir = path.and_then(Path::parent);
        refresh_markdown(text, dir);
        let avail = ui.available_rect_before_wrap();
        let half = ((avail.width() - 1.0) / 2.0).max(160.0);
        ui.allocate_rect(avail, Sense::hover());
        let left_rect = Rect::from_min_size(avail.min, vec2(half, avail.height()));
        let right_rect = Rect::from_min_max(pos2(left_rect.right() + 1.0, avail.top()), avail.max);
        let mut left = ui.new_child(egui::UiBuilder::new().max_rect(left_rect).layout(Layout::top_down(Align::Min)));
        code_editor_ui(&mut left, text, p, path, editor_id);
        ui.painter().vline(left_rect.right() + 0.5, avail.y_range(), Stroke::new(1.0, p.border));
        let mut right = ui.new_child(egui::UiBuilder::new().max_rect(right_rect).layout(Layout::top_down(Align::Min)));
        if let Some((parts, pictures)) = text.page.as_mut() {
            if parts.is_empty() {
                centered(&mut right, p, ICON_ARTICLE, "Preview appears as you type.", None);
            } else {
                ScrollArea::vertical().auto_shrink([false, false]).id_salt(("doc-split", path)).show(&mut right, |ui| column(ui, |ui, width| parts_ui(ui, parts, pictures, p, width)));
            }
        }
    } else {
        code_editor_ui(ui, text, p, path, editor_id);
    }
}

/// Compact inline Find & Replace bar (shown only when opened with ⌘F / ⌥⌘F).
fn find_bar_ui(ui: &mut Ui, text: &mut TextView, p: &Palette, editor_id: egui::Id) {
    let editable = text.read_only.is_none();
    text.find.sync(&text.text);
    let mut step = 0isize;
    let mut do_replace = false;
    let mut do_replace_all = false;
    let mut close = false;
    Frame::new().fill(p.sidebar).inner_margin(Margin::symmetric(12, 6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if editable {
                let icon = if text.find.replace_open { ICON_EXPAND_MORE } else { ICON_CHEVRON_RIGHT };
                if labeled(widgets::icon_button(ui, icon, "Toggle replace", p), "Toggle replace").clicked() {
                    text.find.replace_open = !text.find.replace_open;
                }
            }
            let query_resp = ui.add(egui::TextEdit::singleline(&mut text.find.query).id_salt("file-find-query").hint_text("Find…").desired_width(220.0));
            query_resp.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Find"));
            if std::mem::take(&mut text.find.focus_query) {
                query_resp.request_focus();
            }
            if query_resp.changed() {
                text.find.sync(&text.text);
                if let Some(&(start, end)) = text.find.matches.first() {
                    text.find.active = 0;
                    select_byte_range(ui.ctx(), editor_id, &text.text, start, end);
                    text.scroll_to_cursor = true;
                }
            }
            if query_resp.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::Enter)) {
                step = -1;
            } else if (query_resp.has_focus() || query_resp.lost_focus()) && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                step = 1;
                query_resp.request_focus();
            }
            let count = if text.find.query.is_empty() {
                String::new()
            } else if text.find.matches.is_empty() {
                "No matches".into()
            } else {
                format!("{} of {}", text.find.active + 1, text.find.matches.len())
            };
            if !count.is_empty() {
                ui.label(RichText::new(count).size(12.0).color(p.muted));
            }
            if ui.add(egui::Button::new(RichText::new("Aa").font(mono(12.0))).selected(text.find.case_sensitive)).on_hover_text("Match case").clicked() {
                text.find.case_sensitive = !text.find.case_sensitive;
                text.find.sync(&text.text);
            }
            if labeled(widgets::icon_button(ui, ICON_CHEVRON_LEFT, "Previous match  ⇧⌘G", p), "Previous match").clicked() {
                step = -1;
            }
            if labeled(widgets::icon_button(ui, ICON_CHEVRON_RIGHT, "Next match  ⌘G", p), "Next match").clicked() {
                step = 1;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if labeled(widgets::icon_button(ui, ICON_CLOSE, "Close find  Esc", p), "Close find").clicked() {
                    close = true;
                }
            });
        });
        if editable && text.find.replace_open {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.add_space(30.0);
                let rep = ui.add(egui::TextEdit::singleline(&mut text.find.replacement).id_salt("file-find-replace").hint_text("Replace with…").desired_width(220.0));
                rep.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Replace with"));
                let has = !text.find.matches.is_empty();
                if ui.add_enabled(has, egui::Button::new(RichText::new("Replace").size(12.5))).clicked() {
                    do_replace = true;
                }
                if ui.add_enabled(has, egui::Button::new(RichText::new("Replace all").size(12.5))).clicked() {
                    do_replace_all = true;
                }
            });
        }
    });
    let y = ui.min_rect().bottom();
    ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, p.border));
    if close {
        text.find.open = false;
        ui.memory_mut(|m| m.request_focus(editor_id));
        return;
    }
    if step != 0 {
        text.find.sync(&text.text);
        if let Some((start, end)) = text.find.step(step) {
            select_byte_range(ui.ctx(), editor_id, &text.text, start, end);
            text.scroll_to_cursor = true;
        }
    }
    if do_replace && editable && let Some(&(start, end)) = text.find.matches.get(text.find.active) {
        let rep = text.find.replacement.clone();
        apply_edit(ui.ctx(), editor_id, &mut text.text, |buf, _, _| {
            buf.replace_range(start..end, &rep);
            let caret = code_edit::char_of_byte(buf, start + rep.len());
            (caret, caret)
        });
        text.find.sync(&text.text);
        if let Some(&(s, e)) = text.find.matches.get(text.find.active) {
            select_byte_range(ui.ctx(), editor_id, &text.text, s, e);
        }
        text.scroll_to_cursor = true;
    }
    if do_replace_all && editable && !text.find.query.is_empty() {
        let (q, rep, cs) = (text.find.query.clone(), text.find.replacement.clone(), text.find.case_sensitive);
        apply_edit(ui.ctx(), editor_id, &mut text.text, |buf, p, s| {
            code_edit::replace_all(buf, &q, &rep, cs);
            let len = buf.chars().count();
            (p.min(len), s.min(len))
        });
        text.find.sync(&text.text);
    }
}

/// Code-editor key commands handled before egui's `TextEdit` sees them: multi-line Tab / ⇧Tab,
/// auto-indent Enter (with bracket splitting), ⌘/ line comments, and ⌥↑ / ⌥↓ moving lines.
fn editor_keys(ui: &mut Ui, text: &mut TextView, editor_id: egui::Id) {
    if text.read_only.is_some() || !ui.memory(|m| m.has_focus(editor_id)) {
        return;
    }
    // Never intercept keys while an IME (Korean/Japanese/Chinese) is composing.
    if ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Ime(_)))) {
        return;
    }
    let (stab, tab, enter, comment, move_up, move_down) = ui.input_mut(|i| {
        // Check Shift+Tab before plain Tab (`consume_key` ignores extra Shift via `matches_logically`).
        (
            i.consume_key(Modifiers::SHIFT, Key::Tab),
            i.consume_key(Modifiers::NONE, Key::Tab),
            i.consume_key(Modifiers::NONE, Key::Enter),
            i.consume_key(Modifiers::COMMAND, Key::Slash),
            i.consume_key(Modifiers::ALT, Key::ArrowUp),
            i.consume_key(Modifiers::ALT, Key::ArrowDown),
        )
    });
    let indent = text.indent;
    let is_code = text.highlight.is_some() && text.page.is_none();
    let changed = if tab {
        apply_edit(ui.ctx(), editor_id, &mut text.text, |buf, p, s| code_edit::tab_indent(buf, p, s, indent))
    } else if stab {
        apply_edit(ui.ctx(), editor_id, &mut text.text, |buf, p, s| code_edit::shift_tab_outdent(buf, p, s, indent))
    } else if enter {
        apply_edit(ui.ctx(), editor_id, &mut text.text, |buf, p, s| code_edit::enter_auto_indent(buf, p, s, indent, is_code))
    } else if comment {
        match code_edit::comment_prefix(&text.ext) {
            Some(prefix) => apply_edit(ui.ctx(), editor_id, &mut text.text, |buf, p, s| code_edit::toggle_line_comment(buf, p, s, prefix)),
            None => false,
        }
    } else if move_up || move_down {
        apply_edit(ui.ctx(), editor_id, &mut text.text, |buf, p, s| code_edit::move_lines(buf, p, s, move_down))
    } else {
        false
    };
    if changed {
        text.scroll_to_cursor = true;
    }
}

/// The code editor itself: pinned line-number gutter, active line highlight, syntax colouring,
/// match highlights, and optional word wrap.
fn code_editor_ui(ui: &mut Ui, text: &mut TextView, p: &Palette, path: Option<&Path>, editor_id: egui::Id) {
    editor_keys(ui, text, editor_id);
    if text.find.open && !text.find.query.is_empty() {
        text.find.sync(&text.text);
    }
    let lines = text.text.split('\n').count().max(1);
    let digits = lines.to_string().len().max(2);
    let font = mono(EDITOR_SIZE);
    let char_w = ui.fonts_mut(|f| f.glyph_width(&font, '0')).max(7.5);
    let gutter_w = (digits as f32 * char_w + 22.0).max(40.0);
    let wrap = text.wrap;
    let editable = text.read_only.is_none();
    let find_matches = if text.find.open && !text.find.query.is_empty() { text.find.matches.clone() } else { Vec::new() };
    let find_active = (!find_matches.is_empty()).then_some(text.find.active);
    let (match_bg, active_match_bg) = p.find_colors();
    let highlight = &mut text.highlight;
    if let Some(h) = highlight.as_mut() {
        h.set_dark(ui.visuals().dark_mode);
    }
    let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, wrap_width: f32| {
        let max_w = if wrap { wrap_width.max(120.0) } else { f32::INFINITY };
        let mut job = match highlight.as_mut() {
            Some(h) => h.job_wrapped(buf.as_str(), &font, max_w),
            None => egui::text::LayoutJob::simple(buf.as_str().to_owned(), font.clone(), ui.visuals().text_color(), max_w),
        };
        if !find_matches.is_empty() {
            highlight::highlight_matches(&mut job, &find_matches, find_active, match_bg, active_match_bg);
        }
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let active_line = egui::text_edit::TextEditState::load(ui.ctx(), editor_id)
        .filter(|_| ui.memory(|m| m.has_focus(editor_id)))
        .and_then(|s| s.cursor.char_range())
        .map(|cr| code_edit::line_col(&text.text, cr.primary.index.0).0);

    ScrollArea::vertical().auto_shrink([false, false]).id_salt(("text-v", path)).show(ui, |ui| {
        ui.add_space(6.0);
        let clip = ui.clip_rect();
        let avail_w = ui.available_width();
        let mut draw_info: Option<(std::sync::Arc<egui::Galley>, egui::Pos2, Rect)> = None;
        let mut gutter_x = 0.0;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let (gutter_top, _) = ui.allocate_exact_size(vec2(gutter_w, 1.0), Sense::hover());
            gutter_x = gutter_top.right();
            let code_w = (avail_w - gutter_w - 14.0).max(160.0);
            let mut show_edit = |ui: &mut Ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let bg_slot = ui.painter().add(egui::Shape::Noop);
                    ui.add_space(10.0);
                    // Read-only: still selectable, to copy from.
                    let mut shown = text.text.as_str();
                    let buffer: &mut dyn egui::TextBuffer = if editable { &mut text.text } else { &mut shown };
                    let out = egui::TextEdit::multiline(buffer)
                        .id(editor_id)
                        .code_editor()
                        .font(mono(EDITOR_SIZE))
                        .frame(Frame::NONE)
                        .margin(Margin::ZERO)
                        .desired_width(if wrap { code_w } else { f32::INFINITY })
                        .desired_rows(lines.max(30))
                        .layouter(&mut layouter)
                        .show(ui);
                    out.response.widget_info(|| WidgetInfo::labeled(Role::TextInput, editable, "File text"));
                    if let Some(cr) = out.cursor_range {
                        let row_rect = out.galley.pos_from_cursor(cr.primary).translate(out.galley_pos.to_vec2());
                        if out.response.has_focus() {
                            let line_bg = Rect::from_min_max(pos2(out.response.rect.left() - 10.0, row_rect.top()), pos2(out.response.rect.right().max(ui.max_rect().right()), row_rect.bottom()));
                            ui.painter().set(bg_slot, egui::Shape::rect_filled(line_bg, 0.0, p.hover));
                        }
                        if std::mem::take(&mut text.scroll_to_cursor) {
                            ui.scroll_to_rect(row_rect.expand2(vec2(24.0, 28.0)), None);
                        }
                    }
                    draw_info = Some((out.galley, out.galley_pos, out.response.rect));
                });
            };
            if wrap {
                ui.vertical(|ui| {
                    ui.set_width(code_w + 10.0);
                    show_edit(ui);
                });
            } else {
                ScrollArea::horizontal().auto_shrink([false, false]).id_salt(("text-h", path)).show(ui, show_edit);
            }
        });
        if let Some((galley, galley_pos, ed_rect)) = draw_info {
            let top = ed_rect.top().min(clip.top());
            let bottom = ed_rect.bottom().max(clip.bottom());
            ui.painter().vline(gutter_x, top..=bottom, Stroke::new(1.0, p.border));
            let mut ln = 1usize;
            let mut is_first = true;
            for row in &galley.rows {
                if is_first {
                    let r = row.rect().translate(galley_pos.to_vec2());
                    if r.bottom() >= clip.top() && r.top() <= clip.bottom() {
                        let color = if active_line == Some(ln) { p.text } else { p.faint };
                        ui.painter().text(pos2(gutter_x - 10.0, r.top()), Align2::RIGHT_TOP, ln.to_string(), font.clone(), color);
                    }
                }
                is_first = row.ends_with_newline;
                if is_first {
                    ln += 1;
                }
            }
        }
        ui.add_space(40.0);
    });
}

/// A file too large to edit: its lines, drawn as they scroll into view.
fn big_text_ui(ui: &mut Ui, lines: &[String], p: &Palette, path: Option<&Path>) {
    let digits = lines.len().to_string().len();
    let height = ui.text_style_height(&egui::TextStyle::Monospace).max(16.0) + 2.0;
    ScrollArea::both().auto_shrink([false, false]).id_salt(("text", path)).show_rows(ui, height, lines.len(), |ui, range| {
        ui.add_space(8.0);
        for i in range {
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                ui.label(RichText::new(format!("{:>digits$}", i + 1)).font(mono(12.5)).color(p.faint));
                ui.add_space(10.0);
                let line = &lines[i];
                let shown = if line.len() > MAX_LINE { format!("{}…", &line[..line.floor_char_boundary(MAX_LINE)]) } else { line.replace('\t', "    ") };
                ui.add(egui::Label::new(RichText::new(shown).font(mono(13.0)).color(p.text)).extend());
            });
        }
    });
}

fn picture_ui(ui: &mut Ui, image: &mut Option<egui::ColorImage>, texture: &mut Option<TextureHandle>, size: [usize; 2], p: &Palette) {
    if texture.is_none()
        && let Some(image) = image.take()
    {
        *texture = Some(ui.ctx().load_texture("file-picture", image, TextureOptions::LINEAR));
    }
    let Some(texture) = texture else {
        centered(ui, p, ICON_IMAGE, "Notes couldn't show this picture.", None);
        return;
    };
    let area = ui.available_rect_before_wrap().shrink(24.0);
    let ppp = ui.ctx().pixels_per_point().max(1.0);
    // Its own size on screen, made smaller to fit (never larger).
    let natural = vec2(size[0] as f32, size[1] as f32) / ppp;
    let scale = (area.width() / natural.x).min(area.height() / natural.y).min(1.0);
    let shown = natural * scale;
    let rect = Rect::from_center_size(area.center(), shown);
    ui.painter().rect_filled(rect.expand(1.0), 0.0, p.border);
    // A checkerboard behind transparent pictures would be nicer; a plain card will do.
    ui.painter().rect_filled(rect, 0.0, if p.dark { Color32::from_gray(40) } else { Color32::WHITE });
    egui::Image::new((texture.id(), shown)).paint_at(ui, rect);
    ui.allocate_rect(ui.available_rect_before_wrap(), Sense::hover());
}

fn pdf_ui(ui: &mut Ui, v: &mut PdfView, p: &Palette, path: Option<&Path>) {
    let ctx = ui.ctx().clone();
    for d in v.doc.take_drawn() {
        match d.image {
            Some(image) => {
                v.failed.remove(&d.page);
                v.textures.insert(d.page, (d.scale, ctx.load_texture(format!("pdf-page-{}", d.page), image, TextureOptions::LINEAR)));
            }
            None => {
                v.failed.insert(d.page);
            }
        }
    }
    let sizes = &v.doc.sizes;
    let widest = sizes.iter().map(|s| s[0]).fold(1.0_f32, f32::max);
    let avail = ui.available_width();
    // Points of the page → points on screen: the widest page fits the window at zoom 1.
    let s = ((avail - 48.0).clamp(160.0, 900.0) / widest) * v.zoom;
    let ppp = ctx.pixels_per_point();
    let max_side = ctx.input(|i| i.max_texture_side) as f32;
    const GAP: f32 = 14.0;
    let mut tops = Vec::with_capacity(sizes.len());
    let mut y = GAP;
    for size in sizes {
        tops.push(y);
        y += size[1] * s + GAP;
    }
    let total = vec2((widest * s + 48.0).max(avail), y);
    let mut area = ScrollArea::both().auto_shrink([false, false]).id_salt(("pdf-pages", path));
    if let Some(page) = v.jump.take() {
        area = area.vertical_scroll_offset(tops.get(page).copied().unwrap_or(0.0) - GAP);
    }
    let mut want: Vec<(usize, f32)> = Vec::new();
    let mut nearby: Vec<usize> = Vec::new();
    // White pages on a grey desk, or they'd melt into a light window.
    if !p.dark {
        // Up to the bar's line, over the spacing below it.
        let mut desk = ui.available_rect_before_wrap();
        desk.min.y -= ui.spacing().item_spacing.y;
        ui.painter().rect_filled(desk, 0.0, p.code_bg);
    }
    area.show_viewport(ui, |ui, viewport| {
        ui.set_min_size(total);
        let origin = ui.min_rect().min;
        let middle = viewport.center().y;
        for (i, size) in sizes.iter().enumerate() {
            let shown = vec2(size[0] * s, size[1] * s);
            let local = Rect::from_min_size(pos2((total.x - shown.x) / 2.0, tops[i]), shown);
            if local.top() <= middle && middle <= local.bottom() + GAP {
                v.page = i;
            }
            // Pages on screen, and a screen's worth either side, are drawn.
            let near = local.bottom() >= viewport.top() - viewport.height() && local.top() <= viewport.bottom() + viewport.height();
            if !near {
                continue;
            }
            nearby.push(i);
            let rect = local.translate(origin.to_vec2());
            let on_screen = local.intersects(viewport);
            ui.painter().rect_filled(rect.translate(vec2(0.0, 2.0)).expand(1.0), CornerRadius::same(2), Color32::from_black_alpha(if p.dark { 90 } else { 28 }));
            ui.painter().rect_filled(rect, 0.0, Color32::WHITE);
            let scale = (s * ppp).min(max_side / size[0].max(size[1])).max(0.05);
            match v.textures.get(&i) {
                Some((drawn, texture)) => {
                    egui::Image::new((texture.id(), shown)).paint_at(ui, rect);
                    if (drawn - scale).abs() / scale > 0.15 {
                        want.push((i, scale));
                    }
                }
                None if v.failed.contains(&i) => {
                    ui.painter().text(rect.center(), Align2::CENTER_CENTER, "This page couldn't be drawn.", font(13.0), Color32::from_gray(120));
                }
                None => {
                    if on_screen {
                        ui.painter().text(rect.center(), Align2::CENTER_CENTER, format!("Page {}", i + 1), font(13.0), Color32::from_gray(160));
                    }
                    want.push((i, scale));
                }
            }
        }
    });
    // Pages on screen first, then the ones beside them.
    want.sort_by_key(|(i, _)| i.abs_diff(v.page));
    if want != v.sent {
        v.doc.want(want.clone());
        v.sent = want;
    }
    // Pictures of pages far away go.
    v.textures.retain(|i, _| nearby.contains(i) || i.abs_diff(v.page) <= 4);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_in_natural_order() {
        let mut names = vec!["file10.txt", "File2.txt", "file1.txt", "b", "A", "file02.txt"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(names, vec!["A", "b", "file1.txt", "File2.txt", "file02.txt", "file10.txt"]);
    }

    #[test]
    fn folders_first_and_hidden_marked() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("zeta")).unwrap();
        std::fs::write(dir.path().join("alpha.txt"), "").unwrap();
        std::fs::write(dir.path().join(".secret"), "").unwrap();
        let listing = read_listing(dir.path());
        let names: Vec<(&str, bool, bool)> = listing.entries.iter().map(|e| (e.name.as_str(), e.dir, e.hidden)).collect();
        assert_eq!(names, vec![("zeta", true, false), (".secret", false, true), ("alpha.txt", false, false)]);
        let gone = read_listing(&dir.path().join("nope"));
        assert!(gone.error.is_some() && gone.entries.is_empty());
    }

    #[test]
    fn files_unfold_under_their_root_or_their_own() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let file = home.join("Documents/Reports/q3.pdf");
        let usb = dir.path().join("usb");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::create_dir_all(&usb).unwrap();
        std::fs::write(&file, "x").unwrap();
        std::fs::write(usb.join("photo.png"), "x").unwrap();
        let mut b = Browser::new(&HashSet::new(), false);
        b.roots = vec![home.clone()];
        b.expanded = [home.clone()].into();
        b.reveal(&file);
        assert!(b.expanded.contains(&home.join("Documents")) && b.expanded.contains(&home.join("Documents/Reports")));
        assert_eq!(b.reveal.as_deref(), Some(file.as_path()), "scrolled to");
        assert!(b.take_changed() && !b.take_changed(), "the open folders are kept once");
        // Outside the home folder: its folder is a root of its own.
        b.unfold(&usb.join("photo.png"));
        assert_eq!(b.roots, vec![home.clone(), usb.clone()]);
        assert!(b.expanded.contains(&usb));
        // Folders open as they were left, those still there.
        let b = Browser::new(&[home.join("Documents"), dir.path().join("gone")].into(), true);
        assert!(b.expanded.contains(&home.join("Documents")) && !b.expanded.contains(&dir.path().join("gone")) && b.show_hidden);
    }
}
