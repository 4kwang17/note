//! The Study view: the study site as Notes' own screens ([`crate::study`]). Its home lists
//! the units with how far you are; units, lectures and sub-topics are drawn by the block editor,
//! read-only, with their quizzes answerable (answers count towards mastery). Beside them:
//! practice quizzes (random, or the questions you missed), flashcards and a glossary of the
//! defined terms, search, a lecture's cheat sheet (its key takeaways) and progress.

use std::sync::Arc;

use egui::{Align, Color32, ComboBox, CornerRadius, Key, Layout, Margin, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui};
use egui_material_icons::icons::*;
use note_core::api::{Access, Id};
use note_core::doc::{BlockProps, BlockType, NewBlock, Placement, ROOT};
use note_core::rich::{Marks, RichText as Rich};

use crate::app::State;
use crate::editor::view::COLUMN;
use crate::editor::{EditorCtx, EditorEvent, PageEditor};
use crate::open_with::study_site_dir;
use crate::study::{Level, Progress, Site, question_key};
use crate::theme::{Palette, bold, font};
use crate::ui::images::{ImageCache, ImageState};
use crate::ui::sidebar::reveal;
use crate::ui::widgets;

/// What the view shows.
#[derive(Clone, Debug, PartialEq)]
pub enum View {
    /// A page of the site: 0 is its home.
    Page(usize),
    /// A practice quiz (its number: each start is a new one).
    Practice(u64),
    Cards,
    Glossary,
    Search,
    /// A lecture's key takeaways.
    Cheatsheet(usize),
    Progress,
}

/// A practice quiz's choices: where from (a page; 0 is everything), only missed questions,
/// and how many.
#[derive(Clone, Debug, PartialEq)]
pub struct PracticeSetup {
    pub scope: usize,
    pub missed: bool,
    pub count: usize,
}

/// Flashcards being gone through: terms (indices into [`Site::terms`]) in their order.
#[derive(Clone, Debug, PartialEq)]
pub struct Cards {
    pub scope: usize,
    pub order: Vec<usize>,
    pub at: usize,
    pub flipped: bool,
}

/// The editor showing a page, practice quiz or cheat sheet, and the progress key of each of
/// its quiz blocks in order.
struct Shown {
    view: View,
    editor: PageEditor,
    keys: Vec<String>,
}

pub struct StudyState {
    pub site: Option<Arc<Site>>,
    loading: bool,
    pub problem: Option<String>,
    pub progress: Option<Progress>,
    pub view: View,
    shown: Option<Shown>,
    images: ImageCache,
    pub query: String,
    pub filter: String,
    pub practice: PracticeSetup,
    pub cards: Option<Cards>,
    confirm_reset: bool,
    /// Scroll back to the top when the view changes.
    to_top: bool,
}

impl Default for StudyState {
    fn default() -> Self {
        StudyState {
            site: None,
            loading: false,
            problem: None,
            progress: None,
            view: View::Page(0),
            shown: None,
            images: ImageCache::default(),
            query: String::new(),
            filter: String::new(),
            practice: PracticeSetup { scope: 0, missed: false, count: 10 },
            cards: None,
            confirm_reset: false,
            to_top: false,
        }
    }
}

impl StudyState {
    /// Shows `view` (from the top).
    pub fn go(&mut self, view: View) {
        if self.view != view {
            self.view = view;
            self.to_top = true;
        }
    }

    /// Reads the site again (after it changed on disk).
    pub fn reload(&mut self) {
        self.site = None;
        self.problem = None;
        self.shown = None;
        self.images.clear();
    }

    pub fn is_loading(&self) -> bool {
        self.loading
    }

    /// The text of the blocks on show (a page, practice quiz or cheat sheet), one per line.
    pub fn shown_text(&self) -> String {
        self.shown.as_ref().map(|s| s.editor.rows.iter().map(|r| r.block.text.as_str()).collect::<Vec<_>>().join("\n")).unwrap_or_default()
    }
}

/// What was read and answered (read from disk the first time).
fn kept(st: &mut State) -> &mut Progress {
    st.ui.study.progress.get_or_insert_with(Progress::load)
}

/// Reads the site in the background the first time the view shows.
fn load(st: &mut State) {
    let w = &mut st.ui.study;
    if w.site.is_some() || w.loading || w.problem.is_some() {
        return;
    }
    let Some(dir) = study_site_dir() else {
        w.problem = Some("Put the study site in WEBPAGE/ in the Notes folder (a folder with its lessons in content/) to study it here.".into());
        return;
    };
    w.loading = true;
    st.net.spawn(async move { tokio::task::spawn_blocking(move || Site::load(&dir)).await.map_err(|e| e.to_string()).and_then(|r| r) }, |st, res| {
        let w = &mut st.ui.study;
        w.loading = false;
        match res {
            Ok(site) => {
                w.site = Some(Arc::new(site));
                w.shown = None;
            }
            Err(e) => w.problem = Some(e),
        }
    });
}

pub fn show(ui: &mut Ui, st: &mut State) {
    load(st);
    let p = st.palette;
    let site = st.ui.study.site.clone();
    top_bar(ui, st, site.as_deref());
    let Some(site) = site else {
        ui.add_space(96.0);
        ui.vertical_centered(|ui| {
            if let Some(problem) = st.ui.study.problem.clone() {
                ui.label(ICON_SCHOOL.rich_text().size(40.0).color(p.faint));
                ui.add_space(6.0);
                ui.label(RichText::new("Nothing to study yet").font(bold(16.0)).color(p.muted));
                ui.label(RichText::new(problem).size(13.0).color(p.muted));
                ui.add_space(8.0);
                if ui.button("Try again").clicked() {
                    st.ui.study.reload();
                }
            } else {
                ui.spinner();
                ui.add_space(6.0);
                ui.label(RichText::new("Reading the study site…").size(13.0).color(p.muted));
            }
        });
        return;
    };
    let view = st.ui.study.view.clone();
    let to_top = std::mem::take(&mut st.ui.study.to_top);
    let mut scroll = ScrollArea::vertical().id_salt("study-scroll").auto_shrink([false, false]);
    if to_top {
        scroll = scroll.vertical_scroll_offset(0.0);
    }
    let mut events = Vec::new();
    scroll.show(ui, |ui| {
        let full = ui.available_width();
        let column = COLUMN.min(full - 96.0).max(320.0);
        let side = ((full - column) / 2.0).max(48.0);
        ui.horizontal(|ui| {
            ui.add_space(side);
            ui.vertical(|ui| {
                ui.set_width(column);
                ui.add_space(40.0);
                match view {
                    View::Page(0) => home(ui, st, &site),
                    View::Page(i) if i < site.pages.len() => {
                        page_head(ui, st, &site, i);
                        events = editor(ui, st, &site, View::Page(i), || page_body(&site, i));
                        page_foot(ui, st, &site, i);
                    }
                    View::Page(_) => st.ui.study.go(View::Page(0)),
                    View::Practice(round) => practice(ui, st, &site, round, &mut events),
                    View::Cards => cards(ui, st, &site),
                    View::Glossary => glossary(ui, st, &site),
                    View::Search => search(ui, st, &site),
                    View::Cheatsheet(lecture) => {
                        heading(ui, &p, &format!("Cheat sheet · {}", site.pages[lecture].title), "The key takeaways of each sub-topic.");
                        events = editor(ui, st, &site, View::Cheatsheet(lecture), || (cheatsheet(&site, lecture), Vec::new()));
                    }
                    View::Progress => progress_view(ui, st, &site),
                }
                ui.add_space(160.0);
            });
        });
    });
    for e in events {
        if let EditorEvent::OpenPage(id) = e
            && let Some(i) = site.index_of(id)
        {
            open(st, &site, i);
        }
    }
    fetch_pictures(st, &site);
}

/// Opens page `i` of the site (a sub-topic becomes the one to continue from).
pub fn open(st: &mut State, site: &Site, i: usize) {
    if site.pages[i].level == Level::Topic {
        let path = site.pages[i].path.clone();
        let progress = kept(st);
        if progress.last.as_ref() != Some(&path) {
            progress.last = Some(path);
            progress.save();
        }
    }
    st.ui.study.go(View::Page(i));
}

fn top_bar(ui: &mut Ui, st: &mut State, site: Option<&Site>) {
    let p = st.palette;
    let view = st.ui.study.view.clone();
    widgets::top_bar(ui, st, |ui, st| {
        ui.label(ICON_SCHOOL.rich_text().size(16.0).color(p.muted));
        ui.add_space(2.0);
        // Where you are: the site's pages above this one.
        let trail = match (site, &view) {
            (Some(site), View::Page(i)) if *i < site.pages.len() => site.trail(*i),
            (Some(site), View::Cheatsheet(i)) => site.trail(*i),
            _ => vec![0],
        };
        for (k, &i) in trail.iter().enumerate() {
            if k > 0 {
                ui.label(RichText::new("/").font(font(13.0)).color(p.faint));
            }
            let title = site.map_or("Study", |s| if i == 0 { "Study" } else { s.pages[i].title.as_str() });
            let last = k + 1 == trail.len() && matches!(view, View::Page(_));
            let text = RichText::new(crate::editor::view::truncate(title, 32)).font(font(13.5)).color(if last { p.text } else { p.muted });
            if ui.add(egui::Label::new(text).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                && let Some(site) = site
            {
                open(st, site, i);
            }
        }
        let extra = match &view {
            View::Practice(_) => Some("Practice"),
            View::Cards => Some("Flashcards"),
            View::Glossary => Some("Glossary"),
            View::Search => Some("Search"),
            View::Cheatsheet(_) => Some("Cheat sheet"),
            View::Progress => Some("Progress"),
            View::Page(_) => None,
        };
        if let Some(extra) = extra {
            ui.label(RichText::new("/").font(font(13.0)).color(p.faint));
            ui.label(RichText::new(extra).font(font(13.5)).color(p.text));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(6.0);
            if let Some(dir) = study_site_dir()
                && widgets::icon_button(ui, ICON_FOLDER_OPEN, "Show the study site in Finder", &p).clicked()
            {
                reveal(&dir);
            }
            if widgets::icon_button(ui, ICON_REFRESH, "Read the study site again", &p).clicked() {
                st.ui.study.reload();
            }
            if site.is_none() {
                return;
            }
            for (icon, tip, to) in [
                (ICON_INSIGHTS, "Progress", View::Progress),
                (ICON_MENU_BOOK, "Glossary", View::Glossary),
                (ICON_STYLE, "Flashcards", View::Cards),
                (ICON_QUIZ, "Practice", View::Practice(0)),
                (ICON_SEARCH, "Search the lessons", View::Search),
            ] {
                if widgets::icon_button(ui, icon, tip, &p).clicked() {
                    st.ui.study.go(to);
                }
            }
        });
    });
}

fn heading(ui: &mut Ui, p: &Palette, title: &str, about: &str) {
    ui.label(RichText::new(title).font(bold(28.0)).color(p.text));
    if !about.is_empty() {
        ui.add_space(2.0);
        ui.label(RichText::new(about).size(14.0).color(p.muted));
    }
    ui.add_space(16.0);
}

fn bar(ui: &mut Ui, p: &Palette, done: usize, all: usize) {
    let share = if all == 0 { 0.0 } else { (done as f32 / all as f32).clamp(0.0, 1.0) };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 6.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(3), p.hover);
    if share > 0.0 {
        let fill = egui::Rect::from_min_size(rect.min, egui::vec2((rect.width() * share).max(6.0), rect.height()));
        ui.painter().rect_filled(fill, CornerRadius::same(3), p.accent);
    }
}

/// "1 question", "2 questions".
fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}

/// "3 of 12 mastered · 5 read · 40 of 52 right".
fn tally_line(t: &crate::study::Tally) -> String {
    let mut out = format!("{} of {} sub-topics mastered · {} read", t.mastered, t.topics, t.read);
    if t.answered > 0 {
        out.push_str(&format!(" · {} of {} answers right", t.right, t.answered));
    }
    out
}

/// The site's home: its units, how far you are in each, and where you left off.
fn home(ui: &mut Ui, st: &mut State, site: &Arc<Site>) {
    let p = st.palette;
    heading(ui, &p, &site.pages[0].title, "Lessons, quizzes and flashcards from the study site, here in Notes.");
    let progress = kept(st).clone();
    if let Some(last) = progress.last.as_ref().and_then(|path| site.pages.iter().position(|q| &q.path == path)) {
        let frame = egui::Frame::new().stroke(Stroke::new(1.0, p.border)).corner_radius(CornerRadius::same(10)).inner_margin(Margin::same(14)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(ICON_PLAY_CIRCLE.rich_text().size(22.0).color(p.accent));
                ui.vertical(|ui| {
                    ui.label(RichText::new("Continue where you left off").size(12.5).color(p.muted));
                    ui.label(RichText::new(&site.pages[last].title).font(bold(15.0)).color(p.text));
                });
            });
        });
        if ui.interact(frame.response.rect, ui.scope_id().with("continue"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            open(st, site, last);
        }
        ui.add_space(12.0);
    }
    for u in site.children(0).collect::<Vec<_>>() {
        let page = &site.pages[u];
        let tally = progress.tally(site, u);
        let tagline = page.blocks.first().map(|b| b.text.as_str().to_owned()).unwrap_or_default();
        let lectures = site.children(u).count();
        let frame = egui::Frame::new().stroke(Stroke::new(1.0, p.border)).corner_radius(CornerRadius::same(10)).inner_margin(Margin::same(16)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(page.icon.clone().unwrap_or_default()).size(26.0));
                ui.vertical(|ui| {
                    ui.label(RichText::new(&page.title).font(bold(17.0)).color(p.text));
                    if !tagline.is_empty() {
                        ui.label(RichText::new(&tagline).size(13.0).color(p.muted));
                    }
                });
            });
            ui.add_space(8.0);
            bar(ui, &p, tally.mastered, tally.topics);
            ui.add_space(2.0);
            let lectures = if lectures == 1 { "1 lecture".to_owned() } else { format!("{lectures} lectures") };
            ui.label(RichText::new(format!("{lectures} · {}", tally_line(&tally))).size(12.0).color(p.faint));
        });
        let resp = ui.interact(frame.response.rect, ui.scope_id().with(("unit", u)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.hovered() {
            ui.painter().rect_stroke(frame.response.rect, CornerRadius::same(10), Stroke::new(1.0, p.accent), egui::StrokeKind::Inside);
        }
        if resp.clicked() {
            open(st, site, u);
        }
        ui.add_space(10.0);
    }
}

/// Above a page's blocks: its title, and for a sub-topic its lecture, score and read mark.
fn page_head(ui: &mut Ui, st: &mut State, site: &Arc<Site>, i: usize) {
    let p = st.palette;
    let page = &site.pages[i];
    ui.horizontal(|ui| {
        if let Some(icon) = &page.icon {
            ui.label(RichText::new(icon).size(30.0));
        }
        ui.label(RichText::new(&page.title).font(bold(30.0)).color(p.text));
    });
    ui.add_space(6.0);
    let progress = kept(st).clone();
    match page.level {
        Level::Topic => {
            let (right, all) = progress.score(page);
            let read = progress.read.contains(&page.path);
            ui.horizontal(|ui| {
                if all > 0 {
                    let mastered = progress.mastered(page);
                    let text = if mastered { format!("Quiz: {right} of {all} right · Mastered") } else { format!("Quiz: {right} of {all} right") };
                    ui.label(RichText::new(text).size(13.0).color(if mastered { p.accent } else { p.muted }));
                    ui.add_space(10.0);
                }
                let label = if read { format!("{}  Read", ICON_CHECK_CIRCLE.codepoint) } else { format!("{}  Mark as read", ICON_CHECK_BOX_OUTLINE_BLANK.codepoint) };
                if ui.add(egui::Button::new(RichText::new(label).size(13.0).color(if read { p.accent } else { p.text })).frame(false)).clicked() {
                    set_read(st, &page.path, !read);
                }
            });
        }
        Level::Unit | Level::Lecture => {
            let tally = progress.tally(site, i);
            bar(ui, &p, tally.mastered, tally.topics);
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(tally_line(&tally)).size(12.5).color(p.muted));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if page.level == Level::Lecture && ui.button(format!("{}  Cheat sheet", ICON_SUMMARIZE.codepoint)).clicked() {
                        st.ui.study.go(View::Cheatsheet(i));
                    }
                    if ui.button(format!("{}  Practice", ICON_QUIZ.codepoint)).clicked() {
                        st.ui.study.practice.scope = i;
                        st.ui.study.go(View::Practice(0));
                    }
                });
            });
        }
        Level::Hub => {}
    }
    ui.add_space(14.0);
}

fn set_read(st: &mut State, path: &str, read: bool) {
    let progress = kept(st);
    let changed = if read { progress.read.insert(path.to_owned()) } else { progress.read.remove(path) };
    if changed {
        progress.save();
    }
}

/// Below a sub-topic: the one before and after.
fn page_foot(ui: &mut Ui, st: &mut State, site: &Arc<Site>, i: usize) {
    if site.pages[i].level != Level::Topic {
        return;
    }
    let p = st.palette;
    ui.add_space(24.0);
    ui.painter().hline(ui.max_rect().x_range(), ui.cursor().top(), Stroke::new(1.0, p.border));
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        if let Some(prev) = site.step(i, false)
            && ui.button(format!("{}  {}", ICON_ARROW_BACK.codepoint, crate::editor::view::truncate(&site.pages[prev].title, 36))).clicked()
        {
            open(st, site, prev);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(next) = site.step(i, true)
                && ui.button(format!("{}  {}", crate::editor::view::truncate(&site.pages[next].title, 36), ICON_ARROW_FORWARD.codepoint)).on_hover_text("Marks this one read").clicked()
            {
                set_read(st, &site.pages[i].path.clone(), true);
                open(st, site, next);
            }
        });
    });
}

/// A page's blocks for the editor, and its questions' progress keys.
fn page_body(site: &Site, i: usize) -> (Vec<NewBlock>, Vec<String>) {
    let page = &site.pages[i];
    // The home lists the units itself; a unit's tagline is under its title.
    let blocks = match page.level {
        Level::Unit => page.blocks.iter().skip(1).cloned().collect(),
        _ => page.blocks.clone(),
    };
    (blocks, (0..page.questions.len()).map(|n| question_key(page, n)).collect())
}

/// A lecture's key takeaways: each sub-topic's title and its takeaways box.
fn cheatsheet(site: &Site, lecture: usize) -> Vec<NewBlock> {
    let mut out = Vec::new();
    for t in site.topics_under(lecture) {
        let page = &site.pages[t];
        out.push(NewBlock::new(BlockType::Heading).with_props(BlockProps::heading(3)).with_text(Rich::plain(&page.title)));
        let takeaways: Vec<NewBlock> = page.blocks.iter().filter(|b| b.kind == BlockType::Callout && b.text.as_str().starts_with("KEY TAKEAWAYS")).cloned().collect();
        if takeaways.is_empty() {
            out.push(NewBlock::paragraph(Rich::styled("No key takeaways in this sub-topic.", Marks { color: Some("gray".into()), ..Default::default() })));
        }
        out.extend(takeaways);
    }
    out
}

/// Draws the editor for `view`, made from `make` the first time; records quiz answers.
fn editor(ui: &mut Ui, st: &mut State, site: &Arc<Site>, view: View, make: impl FnOnce() -> (Vec<NewBlock>, Vec<String>)) -> Vec<EditorEvent> {
    let p = st.palette;
    let mut shown = match st.ui.study.shown.take() {
        Some(s) if s.view == view => s,
        _ => {
            let (blocks, keys) = make();
            let mut editor = PageEditor::new(Id::nil(), Some(Access::View));
            let doc = editor.session.blocks.clone();
            let mut txn = editor.session.txn();
            doc.insert_many(&mut txn, &blocks, &Placement::End(ROOT.into()));
            drop(txn);
            editor.synced = true;
            editor.mark_dirty();
            Shown { view, editor, keys }
        }
    };
    let events = {
        let mut cx = EditorCtx { palette: &p, pages: &site.page_map, images: &mut st.ui.study.images, can_create_pages: false, page_drag: None };
        shown.editor.ui(ui, &mut cx)
    };
    // Answers checked count towards the sub-topic's mastery.
    let checked: Vec<(String, bool)> = shown
        .editor
        .rows
        .iter()
        .filter(|r| r.block.kind == BlockType::Quiz)
        .zip(&shown.keys)
        .filter_map(|(r, key)| shown.editor.quizzes.get(&r.block.id).and_then(|q| q.result()).map(|right| (key.clone(), right)))
        .collect();
    let progress = kept(st);
    let mut changed = false;
    for (key, right) in checked {
        changed |= progress.answers.insert(key, right) != Some(right);
    }
    if changed {
        progress.save();
    }
    st.ui.study.shown = Some(shown);
    events
}

/// The quiz results on show: (checked, right) of `n` questions.
fn checked(st: &State) -> (usize, usize) {
    let Some(shown) = &st.ui.study.shown else { return (0, 0) };
    let results: Vec<bool> = shown.editor.rows.iter().filter(|r| r.block.kind == BlockType::Quiz).filter_map(|r| shown.editor.quizzes.get(&r.block.id).and_then(|q| q.result())).collect();
    (results.len(), results.iter().filter(|r| **r).count())
}

/// A small random number source for shuffling (seeded by the clock).
struct Shuffle(u64);

impl Shuffle {
    fn new(seed: u64) -> Shuffle {
        let clock = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1);
        Shuffle((clock ^ seed.wrapping_mul(0x9E37_79B9_7F4A_7C15)) | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = (self.next() % (i as u64 + 1)) as usize;
            items.swap(i, j);
        }
    }
}

/// The questions of a practice quiz: (sub-topic, question number).
pub fn practice_questions(site: &Site, progress: &Progress, setup: &PracticeSetup, round: u64) -> Vec<(usize, usize)> {
    let mut all: Vec<(usize, usize)> = if setup.missed { progress.missed(site, setup.scope) } else { site.topics_under(setup.scope).into_iter().flat_map(|t| (0..site.pages[t].questions.len()).map(move |n| (t, n))).collect() };
    Shuffle::new(round).shuffle(&mut all);
    all.truncate(setup.count);
    all
}

fn practice(ui: &mut Ui, st: &mut State, site: &Arc<Site>, round: u64, events: &mut Vec<EditorEvent>) {
    let p = st.palette;
    heading(ui, &p, "Practice", "A quiz of questions from across the lessons. Answers count towards each sub-topic's mastery.");
    let mut setup = st.ui.study.practice.clone();
    let scopes: Vec<usize> = std::iter::once(0).chain(site.children(0)).chain(if setup.scope != 0 && site.pages[setup.scope].level != Level::Unit { Some(setup.scope) } else { None }).collect();
    let name = |i: usize| if i == 0 { "All units".to_owned() } else { site.pages[i].title.clone() };
    let mut start = false;
    ui.horizontal(|ui| {
        ComboBox::from_id_salt("practice-scope").selected_text(name(setup.scope)).width(220.0).show_ui(ui, |ui| {
            for s in &scopes {
                ui.selectable_value(&mut setup.scope, *s, name(*s));
            }
        });
        ComboBox::from_id_salt("practice-mode").selected_text(if setup.missed { "Questions I missed" } else { "Random questions" }).width(170.0).show_ui(ui, |ui| {
            ui.selectable_value(&mut setup.missed, false, "Random questions");
            ui.selectable_value(&mut setup.missed, true, "Questions I missed");
        });
        ComboBox::from_id_salt("practice-count").selected_text(format!("{} questions", setup.count)).width(130.0).show_ui(ui, |ui| {
            for n in [5, 10, 20, 40] {
                ui.selectable_value(&mut setup.count, n, format!("{n} questions"));
            }
        });
        start = ui.add(egui::Button::new(RichText::new(if round == 0 { "Start" } else { "New set" }).color(Color32::WHITE)).fill(p.accent)).clicked();
    });
    if setup != st.ui.study.practice {
        st.ui.study.practice = setup.clone();
    }
    ui.add_space(14.0);
    if start {
        st.ui.study.go(View::Practice(round + 1));
        return;
    }
    if round == 0 {
        let missed = kept(st).missed(site, setup.scope).len();
        ui.label(RichText::new(format!("{} you got wrong here last time.", plural(missed, "question", "questions"))).size(13.0).color(p.muted));
        return;
    }
    let questions = practice_questions(site, &kept(st).clone(), &setup, round);
    if questions.is_empty() && st.ui.study.shown.as_ref().is_none_or(|s| s.view != View::Practice(round)) {
        ui.label(RichText::new(if setup.missed { "No missed questions here: well done." } else { "There are no questions here." }).size(14.0).color(p.muted));
        return;
    }
    let (done, right) = checked(st);
    let total = st.ui.study.shown.as_ref().filter(|s| s.view == View::Practice(round)).map_or(questions.len(), |s| s.keys.len());
    ui.label(RichText::new(format!("{done} of {total} checked · {right} right")).font(bold(14.0)).color(p.text));
    ui.add_space(8.0);
    *events = editor(ui, st, site, View::Practice(round), || {
        let mut blocks = Vec::new();
        let mut keys = Vec::new();
        for (t, n) in questions {
            let page = &site.pages[t];
            blocks.push(NewBlock::paragraph(Rich::styled(&page.title, Marks { color: Some("gray".into()), ..Default::default() })));
            blocks.push(NewBlock::new(BlockType::Quiz).with_text(Rich::plain(&page.questions[n])));
            keys.push(question_key(page, n));
        }
        (blocks, keys)
    });
}

/// The terms flashcards go through for `scope` (a unit, or 0 for all).
fn terms_in(site: &Site, scope: usize) -> Vec<usize> {
    (0..site.terms.len()).filter(|&k| scope == 0 || site.unit_of(site.terms[k].topic) == Some(scope)).collect()
}

fn cards(ui: &mut Ui, st: &mut State, site: &Arc<Site>) {
    let p = st.palette;
    heading(ui, &p, "Flashcards", "The terms the lessons define. Click the card or press Space to turn it; → if you knew it, ← if not.");
    let scope = st.ui.study.cards.as_ref().map_or(0, |c| c.scope);
    let mut pick = scope;
    let name = |i: usize| if i == 0 { "All units".to_owned() } else { site.pages[i].title.clone() };
    ComboBox::from_id_salt("cards-scope").selected_text(name(scope)).width(220.0).show_ui(ui, |ui| {
        for s in std::iter::once(0).chain(site.children(0)) {
            ui.selectable_value(&mut pick, s, name(s));
        }
    });
    if st.ui.study.cards.is_none() || pick != scope {
        let mut order = terms_in(site, pick);
        Shuffle::new(order.len() as u64).shuffle(&mut order);
        st.ui.study.cards = Some(Cards { scope: pick, order, at: 0, flipped: false });
    }
    ui.add_space(14.0);
    let known_set = kept(st).known.clone();
    let Some(c) = st.ui.study.cards.clone() else { return };
    if c.order.is_empty() {
        ui.label(RichText::new("No defined terms here.").size(14.0).color(p.muted));
        return;
    }
    let known = c.order.iter().filter(|&&k| known_set.contains(&site.terms[k].term)).count();
    if c.at >= c.order.len() {
        ui.label(RichText::new(format!("Done: you knew {known} of {} terms.", c.order.len())).font(bold(16.0)).color(p.text));
        ui.add_space(8.0);
        if ui.button("Go through them again").clicked() {
            st.ui.study.cards = None;
        }
        return;
    }
    let term = &site.terms[c.order[c.at]];
    ui.label(RichText::new(format!("{} of {} · {known} known", c.at + 1, c.order.len())).size(12.5).color(p.muted));
    ui.add_space(6.0);
    let card = egui::Frame::new().fill(if p.dark { p.sidebar } else { Color32::WHITE }).stroke(Stroke::new(1.0, p.border)).corner_radius(CornerRadius::same(14)).inner_margin(Margin::same(28)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_min_height(200.0);
        ui.vertical_centered(|ui| {
            ui.add_space(30.0);
            if c.flipped {
                ui.label(RichText::new(&term.term).font(bold(14.0)).color(p.muted));
                ui.add_space(8.0);
                ui.label(RichText::new(&term.meaning).size(16.0).color(p.text));
            } else {
                ui.label(RichText::new(&term.term).font(bold(24.0)).color(p.text));
                ui.add_space(8.0);
                ui.label(RichText::new("Click to see what it means").size(12.5).color(p.faint));
            }
        });
    });
    let flip = ui.interact(card.response.rect, ui.scope_id().with("card"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() || ui.input(|i| i.key_pressed(Key::Space));
    ui.add_space(10.0);
    let mut answer = None;
    ui.horizontal(|ui| {
        if ui.button(format!("{}  Still learning", ICON_ARROW_BACK.codepoint)).clicked() {
            answer = Some(false);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button(format!("Got it  {}", ICON_ARROW_FORWARD.codepoint)).clicked() {
                answer = Some(true);
            }
            let topic = &site.pages[term.topic];
            if ui.add(egui::Button::new(RichText::new(format!("From: {}", crate::editor::view::truncate(&topic.title, 30))).size(12.5).color(p.muted)).frame(false)).clicked() {
                open(st, site, term.topic);
            }
        });
    });
    if !ui.memory(|m| m.focused().is_some()) {
        ui.input(|i| {
            if i.key_pressed(Key::ArrowRight) {
                answer = Some(true);
            } else if i.key_pressed(Key::ArrowLeft) {
                answer = Some(false);
            }
        });
    }
    if let Some(c) = &mut st.ui.study.cards {
        if flip {
            c.flipped = !c.flipped;
        }
        if answer.is_some() {
            c.at += 1;
            c.flipped = false;
        }
    }
    if let Some(knew) = answer {
        let name = term.term.clone();
        let progress = kept(st);
        let changed = if knew { progress.known.insert(name) } else { progress.known.remove(&name) };
        if changed {
            progress.save();
        }
    }
}

fn glossary(ui: &mut Ui, st: &mut State, site: &Arc<Site>) {
    let p = st.palette;
    heading(ui, &p, "Glossary", &format!("{} terms the lessons define.", site.terms.len()));
    ui.add(TextEdit::singleline(&mut st.ui.study.filter).hint_text("Filter terms…").desired_width(f32::INFINITY).margin(Margin::symmetric(10, 8)));
    ui.add_space(12.0);
    let filter = st.ui.study.filter.trim().to_lowercase();
    let mut terms: Vec<usize> = (0..site.terms.len()).filter(|&k| filter.is_empty() || site.terms[k].term.to_lowercase().contains(&filter) || site.terms[k].meaning.to_lowercase().contains(&filter)).collect();
    terms.sort_by_key(|&k| site.terms[k].term.to_lowercase());
    if terms.is_empty() {
        ui.label(RichText::new("No terms match.").size(14.0).color(p.muted));
    }
    for k in terms.into_iter().take(400) {
        let term = &site.terms[k];
        ui.label(RichText::new(&term.term).font(bold(15.0)).color(p.text));
        ui.label(RichText::new(&term.meaning).size(14.0).color(p.text));
        let topic = &site.pages[term.topic];
        if ui.add(egui::Label::new(RichText::new(format!("in {}", topic.title)).size(12.5).color(p.link)).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            open(st, site, term.topic);
        }
        ui.add_space(10.0);
    }
}

/// Text around the first place `query`'s first word is in `text`.
fn snippet(text: &str, query: &str) -> String {
    let word = query.split_whitespace().next().unwrap_or_default().to_lowercase();
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = flat.chars().collect();
    let lower: Vec<char> = flat.to_lowercase().chars().collect();
    let w: Vec<char> = word.chars().collect();
    let at = (0..lower.len().saturating_sub(w.len())).find(|&k| lower[k..k + w.len()] == w[..]).unwrap_or(0);
    let start = at.saturating_sub(60);
    let end = (at + 120).min(chars.len());
    let mut out: String = chars[start..end].iter().collect();
    if start > 0 {
        out.insert(0, '…');
    }
    if end < chars.len() {
        out.push('…');
    }
    out
}

fn search(ui: &mut Ui, st: &mut State, site: &Arc<Site>) {
    let p = st.palette;
    heading(ui, &p, "Search", "Every sub-topic whose text holds all the words.");
    let field = ui.add(TextEdit::singleline(&mut st.ui.study.query).hint_text("Search the lessons…").desired_width(f32::INFINITY).margin(Margin::symmetric(10, 8)));
    if !field.has_focus() && ui.memory(|m| m.focused().is_none()) {
        field.request_focus();
    }
    ui.add_space(12.0);
    let query = st.ui.study.query.trim().to_owned();
    if query.is_empty() {
        return;
    }
    let hits = site.search(&query);
    ui.label(RichText::new(format!("{} sub-topics", hits.len())).size(12.5).color(p.muted));
    ui.add_space(6.0);
    for i in hits.into_iter().take(100) {
        let page = &site.pages[i];
        let place: Vec<String> = site.trail(i).into_iter().skip(1).take(2).map(|k| site.pages[k].title.clone()).collect();
        let r = ui.vertical(|ui| {
            ui.label(RichText::new(&page.title).font(bold(15.0)).color(p.link));
            ui.label(RichText::new(place.join(" › ")).size(12.0).color(p.faint));
            ui.label(RichText::new(snippet(&page.text, &query)).size(13.0).color(p.muted));
        });
        if ui.interact(r.response.rect, ui.scope_id().with(("hit", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            open(st, site, i);
        }
        ui.add_space(10.0);
    }
}

fn progress_view(ui: &mut Ui, st: &mut State, site: &Arc<Site>) {
    let p = st.palette;
    heading(ui, &p, "Progress", "Kept on this computer. A sub-topic is mastered at 80% of its quiz right.");
    let progress = kept(st).clone();
    let all = progress.tally(site, 0);
    widgets::card(ui, &p, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("All units").font(bold(15.0)).color(p.text));
        bar(ui, &p, all.mastered, all.topics);
        ui.label(RichText::new(tally_line(&all)).size(12.5).color(p.muted));
        ui.label(RichText::new(plural(progress.known.len(), "flashcard known", "flashcards known")).size(12.5).color(p.muted));
    });
    ui.add_space(12.0);
    for u in site.children(0).collect::<Vec<_>>() {
        let t = progress.tally(site, u);
        ui.horizontal(|ui| {
            ui.label(RichText::new(site.pages[u].icon.clone().unwrap_or_default()).size(18.0));
            if ui.add(egui::Label::new(RichText::new(&site.pages[u].title).font(bold(14.5)).color(p.text)).sense(Sense::click())).clicked() {
                open(st, site, u);
            }
        });
        bar(ui, &p, t.mastered, t.topics);
        ui.label(RichText::new(tally_line(&t)).size(12.5).color(p.muted));
        let missed = progress.missed(site, u).len();
        if missed > 0
            && ui.add(egui::Button::new(RichText::new(format!("Practise {}", plural(missed, "missed question", "missed questions"))).size(12.5).color(p.link)).frame(false)).clicked()
        {
            st.ui.study.practice = PracticeSetup { scope: u, missed: true, count: missed.min(40) };
            st.ui.study.go(View::Practice(1));
        }
        ui.add_space(12.0);
    }
    ui.add_space(12.0);
    if st.ui.study.confirm_reset {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Forget everything read and answered?").size(13.0).color(p.danger));
            if ui.add(egui::Button::new(RichText::new("Reset").color(Color32::WHITE)).fill(p.danger)).clicked() {
                *kept(st) = Progress::default();
                kept(st).save();
                st.ui.study.confirm_reset = false;
                st.ui.study.shown = None;
            }
            if ui.button("Cancel").clicked() {
                st.ui.study.confirm_reset = false;
            }
        });
    } else if ui.button("Reset progress…").clicked() {
        st.ui.study.confirm_reset = true;
    }
}

/// Reads the pictures the editor asked for from the site (slides from disk), off the UI thread.
fn fetch_pictures(st: &mut State, site: &Arc<Site>) {
    for key in st.ui.study.images.take_wanted() {
        let site = site.clone();
        let k = key.clone();
        st.net.spawn(async move { tokio::task::spawn_blocking(move || site.picture(&k)).await.ok().flatten() }, move |st, bytes| {
            st.ui.study.images.set(&key, bytes.map_or(ImageState::Failed, ImageState::Ready));
        });
    }
}
