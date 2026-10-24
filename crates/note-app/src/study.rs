//! The study site, read by Notes itself: its lessons (`content/` of
//! [`crate::open_with::study_site_dir`]) become pages with the study import's own planner
//! ([`note_core::import::study`]), kept in memory and drawn by the Study view
//! ([`crate::ui::study`]) like any page, read-only, with no web view and no server. Its slide
//! pictures are read from disk when shown; its inline SVG diagrams are drawn once, on load.
//! What was read and answered is kept in `study-progress.json` in the Notes data folder.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use note_core::api::{Access, Id, Page};
use note_core::doc::{BlockType, NewBlock};
use note_core::import::{ASSET_REF, ImportFile, PAGE_REF};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// A quiz at or above this share right marks its sub-topic mastered (as on the site).
pub const MASTERED: f32 = 0.8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Hub,
    Unit,
    Lecture,
    Topic,
}

/// A page of the site.
#[derive(Clone, Debug)]
pub struct StudyPage {
    pub id: Id,
    pub parent: Option<usize>,
    pub level: Level,
    pub title: String,
    pub icon: Option<String>,
    /// Where it was read from, inside the site (stable: progress is kept by it).
    pub path: String,
    pub blocks: Vec<NewBlock>,
    /// Its quiz questions' sources, in order.
    pub questions: Vec<String>,
    /// All its text, lower case, for search.
    pub text: String,
}

/// A defined term: a Definition box of a sub-topic.
#[derive(Clone, Debug, PartialEq)]
pub struct Term {
    pub term: String,
    pub meaning: String,
    pub topic: usize,
}

/// A picture the lessons show.
#[derive(Clone)]
enum Picture {
    File(PathBuf),
    Drawn(Arc<[u8]>),
}

/// The site as read.
pub struct Site {
    pub dir: PathBuf,
    pub pages: Vec<StudyPage>,
    pub terms: Vec<Term>,
    /// Each page as the editor's sub-page blocks look it up.
    pub page_map: HashMap<Id, Page>,
    pictures: HashMap<String, Picture>,
}

/// A stable page id for a path of the site.
fn id_of(path: &str) -> Id {
    let hash = Sha256::digest(format!("study:{path}").as_bytes());
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&hash[..16]);
    Id::from_bytes(bytes)
}

/// All the text of blocks (and the blocks inside them).
fn text_of(blocks: &[NewBlock], out: &mut String) {
    for b in blocks {
        out.push_str(b.text.as_str());
        out.push('\n');
        text_of(&b.children, out);
    }
}

impl Site {
    /// Reads the site in `dir` (slow: run it off the UI thread).
    pub fn load(dir: &Path) -> Result<Site, String> {
        use note_core::import::study::{DIAGRAM, SLIDES_DIR};
        let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "study-site".into());
        let root = format!("{name}/");
        let mut fonts = resvg::usvg::fontdb::Database::new();
        fonts.load_font_data(crate::theme::GEIST.to_vec());
        fonts.load_system_fonts();
        let fonts = Arc::new(fonts);
        let mut files = Vec::new();
        let mut pictures = HashMap::new();
        for (rel, path) in crate::ui::import::files_under(&dir.join("content")).into_iter().filter(|(rel, _)| rel.ends_with(".md")) {
            let text = std::fs::read_to_string(&path).map_err(|e| format!("Couldn't read {}: {e}", path.display()))?;
            let stem = rel.strip_suffix(".md").unwrap_or(&rel).to_owned();
            let text = crate::ui::import::draw_diagrams(&text, |k, svg| {
                let png = crate::ui::import::draw_svg(svg, &fonts)?;
                let name = format!("diagrams/{stem}-{}.png", k + 1);
                pictures.insert(format!("{ASSET_REF}{root}{name}"), Picture::Drawn(png.into()));
                Some(format!("{DIAGRAM}{name}"))
            });
            files.push(ImportFile { path: format!("{root}content/{rel}"), data: text.into_bytes() });
        }
        if files.is_empty() {
            return Err(format!("There are no lessons in {}.", dir.join("content").display()));
        }
        // Drawn diagrams and the slides are there for the planner by name; slides are read
        // when shown.
        for key in pictures.keys() {
            files.push(ImportFile { path: key.trim_start_matches(ASSET_REF).to_owned(), data: Vec::new() });
        }
        for (rel, path) in crate::ui::import::files_under(&dir.join(SLIDES_DIR)) {
            let name = format!("{root}{SLIDES_DIR}/{rel}");
            pictures.insert(format!("{ASSET_REF}{name}"), Picture::File(path));
            files.push(ImportFile { path: name, data: Vec::new() });
        }
        let refs: Vec<&ImportFile> = files.iter().collect();
        let plan = note_core::import::study::plan(&refs, &root);
        Ok(Site::from_plan(dir, plan.pages, pictures))
    }

    fn from_plan(dir: &Path, planned: Vec<note_core::import::ImportedPage>, pictures: HashMap<String, Picture>) -> Site {
        let ids: Vec<Id> = planned.iter().map(|p| id_of(&p.path)).collect();
        let mut pages: Vec<StudyPage> = Vec::with_capacity(planned.len());
        for p in planned {
            let level = match p.parent {
                None => Level::Hub,
                Some(parent) => match pages[parent].level {
                    Level::Hub => Level::Unit,
                    Level::Unit => Level::Lecture,
                    _ => Level::Topic,
                },
            };
            let mut blocks = p.blocks;
            point_subpages(&mut blocks, &ids);
            let questions = blocks.iter().filter(|b| b.kind == BlockType::Quiz).map(|b| b.text.as_str().to_owned()).collect();
            let mut text = p.title.clone();
            text.push('\n');
            text_of(&blocks, &mut text);
            pages.push(StudyPage { id: id_of(&p.path), parent: p.parent, level, title: p.title, icon: p.icon, path: p.path, blocks, questions, text: text.to_lowercase() });
        }
        let terms = pages.iter().enumerate().filter(|(_, p)| p.level == Level::Topic).flat_map(|(i, p)| definitions(&p.blocks).into_iter().map(move |(term, meaning)| Term { term, meaning, topic: i })).collect();
        let now = chrono::Utc::now();
        let page_map = pages
            .iter()
            .map(|p| {
                let parent_id = p.parent.map(|i| pages[i].id);
                let page = Page { id: p.id, workspace_id: Id::nil(), parent_id, title: p.title.clone(), icon: p.icon.clone(), position: String::new(), created_by: None, created_at: now, updated_at: now, deleted_at: None, daily_date: None, daily_root: false, access: Access::View };
                (p.id, page)
            })
            .collect();
        Site { dir: dir.to_owned(), pages, terms, page_map, pictures }
    }

    pub fn index_of(&self, id: Id) -> Option<usize> {
        self.pages.iter().position(|p| p.id == id)
    }

    /// The pages under `i`, in order.
    pub fn children(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        self.pages.iter().enumerate().filter(move |(_, p)| p.parent == Some(i)).map(|(k, _)| k)
    }

    /// The sub-topics under `i` (itself, for a sub-topic).
    pub fn topics_under(&self, i: usize) -> Vec<usize> {
        if self.pages[i].level == Level::Topic {
            return vec![i];
        }
        self.children(i).flat_map(|c| self.topics_under(c)).collect()
    }

    /// The unit `i` is in (itself, for a unit).
    pub fn unit_of(&self, i: usize) -> Option<usize> {
        let mut at = i;
        loop {
            match self.pages[at].level {
                Level::Unit => return Some(at),
                Level::Hub => return None,
                _ => at = self.pages[at].parent?,
            }
        }
    }

    /// `i` and the pages above it, from the top.
    pub fn trail(&self, i: usize) -> Vec<usize> {
        let mut out = vec![i];
        while let Some(parent) = self.pages[*out.last().expect("one")].parent {
            out.push(parent);
        }
        out.reverse();
        out
    }

    /// The sub-topic before or after `i`, across lectures and units.
    pub fn step(&self, i: usize, forward: bool) -> Option<usize> {
        let all: Vec<usize> = self.topics_under(0);
        let at = all.iter().position(|&t| t == i)?;
        if forward { all.get(at + 1).copied() } else { at.checked_sub(1).map(|k| all[k]) }
    }

    /// A picture's bytes, read now (for an asset key of a lesson's picture block).
    pub fn picture(&self, key: &str) -> Option<Arc<[u8]>> {
        match self.pictures.get(key)? {
            Picture::Drawn(png) => Some(png.clone()),
            Picture::File(path) => std::fs::read(path).ok().map(Into::into),
        }
    }

    /// Sub-topics whose title or text holds every word of `query`: titles first.
    pub fn search(&self, query: &str) -> Vec<usize> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        if words.is_empty() {
            return Vec::new();
        }
        let mut hits: Vec<(bool, usize)> = self
            .pages
            .iter()
            .enumerate()
            .filter(|(_, p)| p.level == Level::Topic && words.iter().all(|w| p.text.contains(w.as_str())))
            .map(|(i, p)| {
                let title = p.title.to_lowercase();
                (!words.iter().all(|w| title.contains(w.as_str())), i)
            })
            .collect();
        hits.sort();
        hits.into_iter().map(|(_, i)| i).collect()
    }
}

/// Sub-page blocks of the plan point at pages by index: point them at the pages' ids.
fn point_subpages(blocks: &mut [NewBlock], ids: &[Id]) {
    for b in blocks {
        if b.kind == BlockType::Subpage
            && let Some(i) = b.props.page.strip_prefix(PAGE_REF).and_then(|i| i.parse::<usize>().ok())
            && let Some(id) = ids.get(i)
        {
            b.props.page = id.to_string();
        }
        point_subpages(&mut b.children, ids);
    }
}

/// The Definition boxes of a lesson: (term, what it means). The planner writes each as a
/// callout whose text starts `DEFINITION  Term`, its meaning on the lines after.
pub fn definitions(blocks: &[NewBlock]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for b in blocks {
        if b.kind == BlockType::Callout
            && let Some(rest) = b.text.as_str().strip_prefix("DEFINITION")
        {
            let (head, meaning) = rest.split_once('\n').unwrap_or((rest, ""));
            let term = head.trim();
            if !term.is_empty() {
                out.push((term.to_owned(), meaning.trim().to_owned()));
            }
        }
        out.extend(definitions(&b.children));
    }
    out
}

/// What was read and answered, kept on this computer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Progress {
    /// Sub-topics marked read, by path.
    pub read: BTreeSet<String>,
    /// The last answer to each question (`<topic path>#<n>`): right or not.
    pub answers: BTreeMap<String, bool>,
    /// Flashcards marked known, by term.
    pub known: BTreeSet<String>,
    /// The sub-topic open last.
    pub last: Option<String>,
}

/// Counts for a page and what's under it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tally {
    pub topics: usize,
    pub read: usize,
    pub mastered: usize,
    pub questions: usize,
    pub answered: usize,
    pub right: usize,
}

pub fn question_key(topic: &StudyPage, n: usize) -> String {
    format!("{}#{n}", topic.path)
}

impl Progress {
    fn path() -> PathBuf {
        crate::prefs::home().join("study-progress.json")
    }

    pub fn load() -> Progress {
        std::fs::read_to_string(Progress::path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn save(&self) {
        let path = Progress::path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, text);
        }
    }

    /// Right answers out of the sub-topic's questions.
    pub fn score(&self, topic: &StudyPage) -> (usize, usize) {
        let right = (0..topic.questions.len()).filter(|&n| self.answers.get(&question_key(topic, n)) == Some(&true)).count();
        (right, topic.questions.len())
    }

    pub fn mastered(&self, topic: &StudyPage) -> bool {
        let (right, all) = self.score(topic);
        all > 0 && right as f32 >= MASTERED * all as f32
    }

    pub fn tally(&self, site: &Site, i: usize) -> Tally {
        let mut t = Tally::default();
        for k in site.topics_under(i) {
            let p = &site.pages[k];
            t.topics += 1;
            t.read += usize::from(self.read.contains(&p.path));
            t.mastered += usize::from(self.mastered(p));
            t.questions += p.questions.len();
            for n in 0..p.questions.len() {
                if let Some(right) = self.answers.get(&question_key(p, n)) {
                    t.answered += 1;
                    t.right += usize::from(*right);
                }
            }
        }
        t
    }

    /// Questions last answered wrong, under page `i`: (topic, question number).
    pub fn missed(&self, site: &Site, i: usize) -> Vec<(usize, usize)> {
        site.topics_under(i).into_iter().flat_map(|k| (0..site.pages[k].questions.len()).filter(move |&n| self.answers.get(&question_key(&site.pages[k], n)) == Some(&false)).map(move |n| (k, n))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small site on disk: one unit, one lecture, two sub-topics.
    pub fn site_on_disk(dir: &Path) -> PathBuf {
        let site = dir.join("study-site");
        let write = |rel: &str, data: &str| {
            let p = site.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, data).unwrap();
        };
        write("content/os/_unit.md", "---\ntitle: Operating Systems\ntagline: Processes and memory\norder: 1\n---\nHow an OS shares the machine.\n");
        write("content/os/01-processes/_lecture.md", "---\ntitle: Processes\nlabel: Week 1\nsummary: What a process is.\n---\nThe first lecture.\n");
        write(
            "content/os/01-processes/01-states.md",
            "---\ntitle: Process states\n---\nA process waits a lot before scheduling.\n\n:::definition Ready state\nWaiting only for the CPU.\n:::\n\n<svg viewBox=\"0 0 100 40\" aria-label=\"Two boxes\"><rect x=\"5\" y=\"5\" width=\"40\" height=\"30\" fill=\"none\" stroke=\"currentColor\"/></svg>\n\n## Key takeaways\n\n- Ready waits for the CPU.\n\n## Quiz\n\n### Q1 [tf]\nA ready process waits for I/O.\n\nanswer: false\n\nExplanation: It waits for the CPU.\n\n### Q2 [mcq]\nWhich state runs?\n\n- [x] Running\n- [ ] Ready\n\nExplanation: Running runs.\n",
        );
        write("content/os/01-processes/02-scheduling.md", "---\ntitle: Scheduling\n---\nThe scheduler picks a ready process.\n\n## Quiz\n\n### Q1 [tf]\nThe scheduler picks a ready process.\n\nanswer: true\n\nExplanation: Yes.\n");
        site
    }

    #[test]
    fn reads_the_site_into_pages_with_progress() {
        let tmp = tempfile::tempdir().unwrap();
        let site = Site::load(&site_on_disk(tmp.path())).unwrap();
        let levels: Vec<Level> = site.pages.iter().map(|p| p.level).collect();
        assert_eq!(levels, [Level::Hub, Level::Unit, Level::Lecture, Level::Topic, Level::Topic]);
        let states = 3;
        assert_eq!(site.pages[states].title, "Process states");
        assert_eq!(site.pages[states].questions.len(), 2);
        assert_eq!(site.trail(states), [0, 1, 2, 3]);
        assert_eq!(site.unit_of(states), Some(1));
        assert_eq!((site.step(states, true), site.step(states, false), site.step(4, true)), (Some(4), None, None));
        assert_eq!(site.terms, [Term { term: "Ready state".into(), meaning: "Waiting only for the CPU.".into(), topic: states }]);
        assert_eq!(site.search("scheduling"), [4, 3], "the title match first, then the text");
        assert_eq!(site.search("cpu ready"), [3]);
        // Sub-page blocks point at the pages; the diagram was drawn.
        let lecture_links: Vec<String> = site.pages[2].blocks.iter().filter(|b| b.kind == BlockType::Subpage).map(|b| b.props.page.clone()).collect();
        assert_eq!(lecture_links, [site.pages[3].id.to_string(), site.pages[4].id.to_string()]);
        let diagram = site.pages[states].blocks.iter().find(|b| b.kind == BlockType::Image).expect("the diagram");
        assert!(site.picture(&diagram.props.asset).is_some_and(|png| png.starts_with(b"\x89PNG")));
        assert_eq!(site.page_map.len(), 5);

        let mut progress = Progress::default();
        progress.answers.insert(question_key(&site.pages[states], 0), true);
        assert!(!progress.mastered(&site.pages[states]), "1 of 2");
        progress.answers.insert(question_key(&site.pages[states], 1), true);
        progress.answers.insert(question_key(&site.pages[4], 0), false);
        progress.read.insert(site.pages[states].path.clone());
        assert!(progress.mastered(&site.pages[states]));
        assert_eq!(progress.tally(&site, 1), Tally { topics: 2, read: 1, mastered: 1, questions: 3, answered: 3, right: 2 });
        assert_eq!(progress.missed(&site, 0), [(4, 0)]);
    }
}
