//! Pages to Markdown files. A lone page downloads as `.md`; anything
//! more becomes the files of a zip, which the caller writes.
//!
//! Each page is `Title.md`, or `Title/Title.md` with its included sub-pages inside `Title/`
//! (see [`plan_layout`]). Uploaded files are copied to `assets/`, and links to them, to
//! sub-pages and to other exported pages become relative links. A page that fails to render
//! is left out and reported in [`ERRORS_FILE`]; its sub-pages are still exported. A
//! workspace export adds [`CALENDAR_FILE`] and the health logs under `Health/`.

mod calendar_md;
mod health_md;
mod layout;
pub(crate) mod links;
mod safe_name;

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use thiserror::Error;

use crate::api::{CalendarEvent, ExportScope, HealthEntry, Id};
use crate::doc::Block;
use crate::doc::markdown::blocks_to_markdown;
use crate::icons::emoji_prefix;
use calendar_md::render_calendar_markdown;
use health_md::render_health_markdown;
use links::{
    encode_link_path, escape_label, extract_asset_ids, rewrite_asset_links, rewrite_page_links,
    rewrite_subpage_links,
};

pub use calendar_md::CALENDAR_FILE;
pub use layout::{PlannedChild, PlannedFile, UNTITLED, plan_layout, relative_path};
pub use safe_name::{dedupe_name, safe_name};

/// Lists what a partial export left out, at the root of the archive.
pub const ERRORS_FILE: &str = "_export-errors.txt";

/// Root names taken by the workspace data ([`CALENDAR_FILE`], `Health/`) when it is exported,
/// so no page is written over it.
const EXTRAS_NAMES: [&str; 2] = ["calendar", "health"];

/// A page that may be exported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportPage {
    pub id: Id,
    pub parent_id: Option<Id>,
    pub title: String,
    pub icon: Option<String>,
    /// Order among siblings, compared byte-wise.
    pub position: String,
}

impl ExportPage {
    /// The title, or [`UNTITLED`] when it is empty.
    pub fn display_title(&self) -> &str {
        if self.title.is_empty() {
            UNTITLED
        } else {
            &self.title
        }
    }
}

/// Where the exporter reads page bodies and uploaded files.
pub trait ExportSource {
    /// The page's blocks; an error leaves the page out and is reported in [`ERRORS_FILE`].
    fn blocks(&self, page: Id) -> Result<Vec<Block>, String>;
    /// (file name, bytes) of an uploaded file, None when missing. The id is a UUID as
    /// linked from a page, in either case.
    fn asset(&self, asset_id: &str) -> Option<(String, Vec<u8>)>;
}

/// A workspace's data besides its pages.
#[derive(Clone, Debug, Default)]
pub struct ExportExtras {
    pub events: Vec<CalendarEvent>,
    /// Health entries and the names of the members who logged them.
    pub health: Option<(Vec<HealthEntry>, HashMap<Id, String>)>,
}

#[derive(Clone, Debug)]
pub struct ExportInput {
    /// The pages that may be exported; children whose parent is included follow it unless
    /// `mode` is [`ExportScope::Page`].
    pub pages: Vec<ExportPage>,
    /// Pages at the root of the export, in order.
    pub root_ids: Vec<Id>,
    pub mode: ExportScope,
    /// Workspace name or root page title; names the zip.
    pub archive_name: String,
    /// Workspace exports only.
    pub extras: Option<ExportExtras>,
}

/// A file of the zip, at a POSIX path relative to its root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveFile {
    pub path: String,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExportOutput {
    /// A single page with nothing to attach.
    Markdown { file_name: String, content: String },
    /// The files of the zip `file_name`, in the order to write them.
    Archive {
        file_name: String,
        files: Vec<ArchiveFile>,
    },
}

#[derive(Debug, Error)]
pub enum ExportError {
    /// Not a single page could be exported; one message per failed page.
    #[error("Export failed: {}", .0.first().map_or("no pages to export", String::as_str))]
    AllFailed(Vec<String>),
}

/// Whitespace as JS regexes (`\s`) and `trim` see it: Unicode's, minus U+0085, plus U+FEFF.
fn is_js_space(c: char) -> bool {
    c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}')
}

/// Order of titles and names, close to JS `localeCompare`: case is ignored first, then
/// lowercase sorts before uppercase.
fn collate(a: &str, b: &str) -> Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| b.cmp(a))
}

/// A page's file and its Markdown body, with links not yet resolved.
struct Rendered<'a> {
    file: PlannedFile,
    page: &'a ExportPage,
    body: String,
}

/// The calendar as [`CALENDAR_FILE`] at the root, its events linking to the pages' files.
pub fn calendar_markdown(events: &[CalendarEvent], page_files: &HashMap<Id, String>, pages: &[ExportPage]) -> String {
    let pages: HashMap<Id, &ExportPage> = pages.iter().map(|p| (p.id, p)).collect();
    render_calendar_markdown(events, page_files, &pages)
}

/// The health logs as `Health/Sleep.md`, `Health/Diet.md` and `Health/Workouts.md`: (path,
/// Markdown).
pub fn health_markdown(entries: &[HealthEntry], member_names: &HashMap<Id, String>) -> Vec<(String, String)> {
    render_health_markdown(entries, member_names)
}

/// Resolves the links of a page body rendered by [`blocks_to_markdown`] for its file at
/// `path`: uploads to `asset_paths`, sub-pages and `[[page links]]` to `page_files` (all
/// relative to `path`). Targets missing from the maps stay as text (or as they are).
pub fn resolve_links(markdown: &str, path: &str, page_files: &HashMap<Id, String>, asset_paths: &HashMap<String, String>, pages: &HashMap<Id, &ExportPage>) -> String {
    let body = rewrite_asset_links(markdown, path, asset_paths);
    let (body, _) = rewrite_subpage_links(&body, path, page_files, pages);
    rewrite_page_links(&body, path, page_files, pages)
}

/// Renders the planned pages; one whose blocks fail is reported in `errors` and left out.
fn render_pages<'a>(
    plan: Vec<PlannedFile>,
    pages: &HashMap<Id, &'a ExportPage>,
    source: &dyn ExportSource,
    errors: &mut Vec<String>,
) -> Vec<Rendered<'a>> {
    let mut rendered = Vec::new();
    for file in plan {
        let Some(&page) = pages.get(&file.page_id) else {
            continue;
        };
        match source.blocks(page.id) {
            Ok(blocks) => rendered.push(Rendered {
                body: blocks_to_markdown(&blocks),
                file,
                page,
            }),
            Err(e) => errors.push(format!("Page \"{}\": {e}", page.display_title())),
        }
    }
    rendered
}

/// Fetches the uploads the pages link to, each once, and reports what is missing in
/// `errors` (once per page). Returns the archive path of each fetched id, and the files.
fn fetch_assets(
    rendered: &[Rendered],
    source: &dyn ExportSource,
    errors: &mut Vec<String>,
) -> (HashMap<String, String>, Vec<ArchiveFile>) {
    let ids_by_page: Vec<Vec<String>> = rendered
        .iter()
        .map(|r| extract_asset_ids(&r.body))
        .collect();
    let mut paths = HashMap::new();
    let mut files = Vec::new();
    let mut fetched = HashSet::new();
    for id in ids_by_page.iter().flatten() {
        if !fetched.insert(id) {
            continue;
        }
        if let Some((file_name, data)) = source.asset(id) {
            let path = format!("assets/{id}-{}", safe_name(&file_name));
            paths.insert(id.clone(), path.clone());
            files.push(ArchiveFile { path, data });
        }
    }
    for (r, ids) in rendered.iter().zip(&ids_by_page) {
        for id in ids.iter().filter(|id| !paths.contains_key(*id)) {
            errors.push(format!(
                "Asset {id} on page \"{}\": not found",
                r.page.display_title()
            ));
        }
    }
    (paths, files)
}

/// A page's Markdown file: the icon and title as a heading, the body with its links
/// resolved, and a "Sub-pages" list of the exported children that no sub-page block links.
fn page_markdown(
    r: &Rendered,
    exported: &HashSet<&str>,
    asset_paths: &HashMap<String, String>,
    page_paths: &HashMap<Id, String>,
    pages: &HashMap<Id, &ExportPage>,
) -> String {
    let path = &r.file.path;
    // A child that failed has no file, so it gets no link.
    let children: Vec<&PlannedChild> = r
        .file
        .children
        .iter()
        .filter(|c| exported.contains(c.path.as_str()))
        .collect();
    let child_paths: HashMap<Id, String> = children
        .iter()
        .map(|c| (c.page_id, c.path.clone()))
        .collect();
    let body = rewrite_asset_links(&r.body, path, asset_paths);
    let (body, linked) = rewrite_subpage_links(&body, path, &child_paths, pages);
    let body = rewrite_page_links(&body, path, page_paths, pages);
    let content = format!(
        "# {}{}\n\n{body}",
        emoji_prefix(r.page.icon.as_deref()),
        r.page.display_title()
    );
    let links: Vec<String> = children
        .iter()
        .filter(|c| !linked.contains(&c.page_id))
        .map(|c| {
            format!(
                "- [{}]({})",
                escape_label(&c.title),
                encode_link_path(&relative_path(path, &c.path))
            )
        })
        .collect();
    if links.is_empty() {
        content
    } else {
        format!(
            "{}\n\n## Sub-pages\n\n{}\n",
            content.trim_end_matches(is_js_space),
            links.join("\n")
        )
    }
}

/// Renders the pages and assembles the export.
///
/// Files come in this order: pages (in [`plan_layout`] order), the workspace data, the
/// uploads (`assets/{id}-{name}`) and [`ERRORS_FILE`] when something was left out: a page
/// whose blocks failed, or an upload that is missing (its link is kept). An
/// [`ExportScope::Page`] export of one page with no uploads and no errors is a plain
/// Markdown file. Fails only when no page could be rendered.
pub fn build_export(
    input: &ExportInput,
    source: &dyn ExportSource,
) -> Result<ExportOutput, ExportError> {
    let pages: HashMap<Id, &ExportPage> = input.pages.iter().map(|p| (p.id, p)).collect();
    let reserved: &[&str] = if input.extras.is_some() {
        &EXTRAS_NAMES
    } else {
        &[]
    };
    let plan = layout::plan(&input.pages, &input.root_ids, input.mode, reserved);

    let mut errors = Vec::new();
    let rendered = render_pages(plan, &pages, source, &mut errors);
    if rendered.is_empty() {
        return Err(ExportError::AllFailed(errors));
    }
    let (asset_paths, asset_files) = fetch_assets(&rendered, source, &mut errors);

    let exported: HashSet<&str> = rendered.iter().map(|r| r.file.path.as_str()).collect();
    let page_paths: HashMap<Id, String> = rendered
        .iter()
        .map(|r| (r.page.id, r.file.path.clone()))
        .collect();
    let mut files: Vec<(String, String)> = rendered
        .iter()
        .map(|r| {
            (
                r.file.path.clone(),
                page_markdown(r, &exported, &asset_paths, &page_paths, &pages),
            )
        })
        .collect();
    if let Some(extras) = &input.extras {
        files.push((
            CALENDAR_FILE.to_owned(),
            render_calendar_markdown(&extras.events, &page_paths, &pages),
        ));
        if let Some((entries, member_names)) = &extras.health {
            files.extend(render_health_markdown(entries, member_names));
        }
    }

    let lone_page = input.mode == ExportScope::Page
        && input.root_ids.len() == 1
        && asset_files.is_empty()
        && errors.is_empty();
    if lone_page
        && files.len() == 1
        && let Some(root) = pages.get(&input.root_ids[0])
    {
        let (_, content) = files.swap_remove(0);
        return Ok(ExportOutput::Markdown {
            file_name: format!("{}.md", safe_name(root.display_title())),
            content,
        });
    }

    let mut archive: Vec<ArchiveFile> = files
        .into_iter()
        .map(|(path, content)| ArchiveFile {
            path,
            data: content.into_bytes(),
        })
        .collect();
    archive.extend(asset_files);
    if !errors.is_empty() {
        archive.push(ArchiveFile {
            path: ERRORS_FILE.to_owned(),
            data: format!("{}\n", errors.join("\n")).into_bytes(),
        });
    }
    Ok(ExportOutput::Archive {
        file_name: format!("{}.zip", safe_name(&input.archive_name)),
        files: archive,
    })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::api::{EventColor, HealthData, Intensity, WorkoutData};
    use crate::doc::{BlockProps, BlockType};
    use crate::rich::{MarkPatch, RichText};

    const ID: &str = "123e4567-e89b-12d3-a456-426614174000";
    const ID2: &str = "223e4567-e89b-12d3-a456-426614174001";

    fn id(n: u128) -> Id {
        Id::from_u128(n)
    }

    fn page(n: Id, parent: Option<Id>, title: &str, position: &str) -> ExportPage {
        ExportPage {
            id: n,
            parent_id: parent,
            title: title.into(),
            icon: None,
            position: position.into(),
        }
    }

    fn input(
        pages: Vec<ExportPage>,
        roots: &[Id],
        mode: ExportScope,
        archive_name: &str,
    ) -> ExportInput {
        ExportInput {
            pages,
            root_ids: roots.to_vec(),
            mode,
            archive_name: archive_name.into(),
            extras: None,
        }
    }

    fn paragraph(text: &str) -> Block {
        Block {
            text: RichText::plain(text),
            ..Block::new(BlockType::Paragraph)
        }
    }

    fn image(asset: &str, url: &str, caption: &str) -> Block {
        Block {
            props: BlockProps {
                asset: asset.into(),
                url: url.into(),
                caption: caption.into(),
                ..Default::default()
            },
            ..Block::new(BlockType::Image)
        }
    }

    #[derive(Default)]
    struct Fake {
        bodies: HashMap<Id, Vec<Block>>,
        failing: HashMap<Id, String>,
        assets: HashMap<String, (String, Vec<u8>)>,
        asset_calls: RefCell<Vec<String>>,
    }

    impl Fake {
        fn body(mut self, page: Id, blocks: Vec<Block>) -> Self {
            self.bodies.insert(page, blocks);
            self
        }

        fn failing(mut self, page: Id, message: &str) -> Self {
            self.failing.insert(page, message.into());
            self
        }

        fn asset(mut self, id: &str, file_name: &str, data: &[u8]) -> Self {
            self.assets
                .insert(id.into(), (file_name.into(), data.to_vec()));
            self
        }
    }

    impl ExportSource for Fake {
        fn blocks(&self, page: Id) -> Result<Vec<Block>, String> {
            if let Some(message) = self.failing.get(&page) {
                return Err(message.clone());
            }
            Ok(self
                .bodies
                .get(&page)
                .cloned()
                .unwrap_or_else(|| vec![paragraph("body")]))
        }

        fn asset(&self, asset_id: &str) -> Option<(String, Vec<u8>)> {
            self.asset_calls.borrow_mut().push(asset_id.into());
            self.assets.get(asset_id).cloned()
        }
    }

    fn archive(out: Result<ExportOutput, ExportError>) -> (String, Vec<ArchiveFile>) {
        match out.unwrap() {
            ExportOutput::Archive { file_name, files } => (file_name, files),
            other => panic!("expected an archive, got {other:?}"),
        }
    }

    fn paths(files: &[ArchiveFile]) -> Vec<&str> {
        files.iter().map(|f| f.path.as_str()).collect()
    }

    fn text<'a>(files: &'a [ArchiveFile], path: &str) -> &'a str {
        let file = files
            .iter()
            .find(|f| f.path == path)
            .unwrap_or_else(|| panic!("no {path} in {:?}", paths(files)));
        std::str::from_utf8(&file.data).unwrap()
    }

    #[test]
    fn a_single_page_without_assets_is_markdown() {
        let a = id(1);
        let pages = vec![ExportPage {
            icon: Some("📝".into()),
            ..page(a, None, "Title", "a")
        }];
        let out = build_export(
            &input(pages, &[a], ExportScope::Page, "Title"),
            &Fake::default().body(a, vec![paragraph("Hello")]),
        );
        assert_eq!(
            out.unwrap(),
            ExportOutput::Markdown {
                file_name: "Title.md".into(),
                content: "# 📝 Title\n\nHello\n".into()
            }
        );
    }

    #[test]
    fn an_untitled_page_gets_the_untitled_heading_and_file_name() {
        let a = id(1);
        let out = build_export(
            &input(vec![page(a, None, "", "a")], &[a], ExportScope::Page, "x"),
            &Fake::default().body(a, vec![paragraph("x")]),
        );
        assert_eq!(
            out.unwrap(),
            ExportOutput::Markdown {
                file_name: "Untitled.md".into(),
                content: "# Untitled\n\nx\n".into()
            }
        );
    }

    #[test]
    fn a_single_page_with_an_asset_is_a_zip_with_the_rewritten_link() {
        let a = id(1);
        let source =
            Fake::default()
                .body(a, vec![image(ID, "", "pic")])
                .asset(ID, "pic.png", &[1, 2, 3]);
        let (name, files) = archive(build_export(
            &input(
                vec![page(a, None, "Title", "a")],
                &[a],
                ExportScope::Page,
                "Title",
            ),
            &source,
        ));
        assert_eq!(name, "Title.zip");
        let asset = format!("assets/{ID}-pic.png");
        assert_eq!(paths(&files), ["Title.md", asset.as_str()]);
        assert!(text(&files, "Title.md").contains(&format!("![pic]({asset})")));
        assert_eq!(files[1].data, [1, 2, 3]);
    }

    #[test]
    fn a_tree_parent_ends_with_its_sub_pages_in_position_order() {
        let (r, c1, c2, g) = (id(1), id(2), id(3), id(4));
        let pages = vec![
            page(r, None, "Root", "r"),
            page(c2, Some(r), "Second", "b"),
            page(c1, Some(r), "First", "a"),
            page(g, Some(c1), "Grand", "g"),
        ];
        let source = Fake::default().body(r, vec![paragraph("Root body")]);
        let (name, files) = archive(build_export(
            &input(pages, &[r], ExportScope::Tree, "Root"),
            &source,
        ));
        assert_eq!(name, "Root.zip");
        assert_eq!(
            paths(&files),
            [
                "Root/Root.md",
                "Root/First/First.md",
                "Root/First/Grand.md",
                "Root/Second.md"
            ]
        );
        assert_eq!(
            text(&files, "Root/Root.md"),
            "# Root\n\nRoot body\n\n## Sub-pages\n\n- [First](First/First.md)\n- [Second](Second.md)\n"
        );
        assert!(
            text(&files, "Root/First/First.md").contains("## Sub-pages\n\n- [Grand](Grand.md)")
        );
        assert!(!text(&files, "Root/Second.md").contains("Sub-pages"));
    }

    #[test]
    fn children_sharing_the_parent_title_are_all_kept() {
        let (r, a, b) = (id(1), id(2), id(3));
        let pages = vec![
            page(r, None, "Root", "r"),
            page(a, Some(r), "Root", "a"),
            page(b, Some(r), "root", "b"),
        ];
        let source = Fake::default()
            .body(r, vec![paragraph("P")])
            .body(a, vec![paragraph("child same")])
            .body(b, vec![paragraph("child lower")]);
        let (_, files) = archive(build_export(
            &input(pages, &[r], ExportScope::Tree, "Root"),
            &source,
        ));
        assert_eq!(
            paths(&files),
            ["Root/Root.md", "Root/Root (2).md", "Root/root (3).md"]
        );
        let root = text(&files, "Root/Root.md");
        assert!(root.contains("P"));
        assert!(root.contains("- [Root](Root%20%282%29.md)\n- [root](root%20%283%29.md)"));
        assert!(text(&files, "Root/Root (2).md").contains("child same"));
        assert!(text(&files, "Root/root (3).md").contains("child lower"));
    }

    #[test]
    fn sub_page_links_are_percent_encoded() {
        let (r, c) = (id(1), id(2));
        let pages = vec![page(r, None, "Root", "r"), page(c, Some(r), "My Page", "c")];
        let (_, files) = archive(build_export(
            &input(pages, &[r], ExportScope::Tree, "Root"),
            &Fake::default(),
        ));
        assert!(text(&files, "Root/Root.md").contains("- [My Page](My%20Page.md)"));
    }

    #[test]
    fn sub_page_titles_are_escaped_in_the_list() {
        let (r, c) = (id(1), id(2));
        let pages = vec![
            page(r, None, "Root", "r"),
            page(c, Some(r), "a [b] \\c", "c"),
        ];
        let (_, files) = archive(build_export(
            &input(pages, &[r], ExportScope::Tree, "Root"),
            &Fake::default(),
        ));
        assert!(
            text(&files, "Root/Root.md").ends_with("- [a \\[b\\] \\\\c](a%20%5Bb%5D%20c.md)\n")
        );
    }

    #[test]
    fn page_mode_ignores_children() {
        let (r, c) = (id(1), id(2));
        let pages = vec![page(r, None, "Root", "r"), page(c, Some(r), "Child", "c")];
        let out = build_export(
            &input(pages, &[r], ExportScope::Page, "Root"),
            &Fake::default(),
        )
        .unwrap();
        let ExportOutput::Markdown { content, .. } = out else {
            panic!("expected markdown")
        };
        assert!(!content.contains("Sub-pages"));
    }

    #[test]
    fn a_workspace_zip_is_named_after_the_archive_and_assets_are_depth_aware() {
        let (a, r, c) = (id(1), id(2), id(3));
        let pages = vec![
            page(a, None, "Alpha", "1"),
            page(r, None, "Beta", "2"),
            page(c, Some(r), "Deep", "c"),
        ];
        let source =
            Fake::default()
                .body(c, vec![image(ID, "", "p")])
                .asset(ID, "pic.png", &[1, 2, 3]);
        let (name, files) = archive(build_export(
            &input(pages, &[a, r], ExportScope::Workspace, "My: Workspace"),
            &source,
        ));
        assert_eq!(name, "My Workspace.zip");
        assert!(text(&files, "Beta/Deep.md").contains(&format!("![p](../assets/{ID}-pic.png)")));
        assert!(paths(&files).contains(&"Alpha.md"));
    }

    #[test]
    fn external_image_urls_are_left_alone_and_never_fetched() {
        let a = id(1);
        let source = Fake::default().body(a, vec![image("", "https://example.com/pic.png", "x")]);
        let out = build_export(
            &input(
                vec![page(a, None, "Title", "a")],
                &[a],
                ExportScope::Page,
                "Title",
            ),
            &source,
        )
        .unwrap();
        let ExportOutput::Markdown { content, .. } = out else {
            panic!("expected markdown")
        };
        assert!(content.contains("![x](https://example.com/pic.png)"));
        assert!(source.asset_calls.borrow().is_empty());
    }

    #[test]
    fn a_missing_asset_keeps_its_link_and_is_reported() {
        let a = id(1);
        let source = Fake::default().body(a, vec![image(ID, "", "x")]);
        let (_, files) = archive(build_export(
            &input(
                vec![page(a, None, "Title", "a")],
                &[a],
                ExportScope::Page,
                "Title",
            ),
            &source,
        ));
        assert_eq!(paths(&files), ["Title.md", ERRORS_FILE]);
        assert!(text(&files, "Title.md").contains(&format!("![x](/api/assets/{ID})")));
        assert_eq!(
            text(&files, ERRORS_FILE),
            format!("Asset {ID} on page \"Title\": not found\n")
        );
    }

    #[test]
    fn every_page_referencing_a_missing_asset_is_reported() {
        let (a, b) = (id(1), id(2));
        let pages = vec![page(a, None, "One", "1"), page(b, None, "Two", "2")];
        let source = Fake::default()
            .body(a, vec![image(ID, "", "x")])
            .body(b, vec![image(ID, "", "y")]);
        let (_, files) = archive(build_export(
            &input(pages, &[a, b], ExportScope::Workspace, "W"),
            &source,
        ));
        assert_eq!(
            text(&files, ERRORS_FILE),
            format!(
                "Asset {ID} on page \"One\": not found\nAsset {ID} on page \"Two\": not found\n"
            )
        );
        assert_eq!(*source.asset_calls.borrow(), [ID]);
    }

    #[test]
    fn other_pages_are_exported_when_one_fails() {
        let (r, c1, g, c2) = (id(1), id(2), id(3), id(4));
        let pages = vec![
            page(r, None, "Root", "r"),
            page(c1, Some(r), "Broken", "a"),
            page(g, Some(c1), "Grand", "g"),
            page(c2, Some(r), "Fine", "b"),
        ];
        let source = Fake::default().failing(c1, "boom c1");
        let (_, files) = archive(build_export(
            &input(pages, &[r], ExportScope::Tree, "Root"),
            &source,
        ));
        assert_eq!(
            paths(&files),
            [
                "Root/Root.md",
                "Root/Broken/Grand.md",
                "Root/Fine.md",
                ERRORS_FILE
            ]
        );
        assert_eq!(text(&files, ERRORS_FILE), "Page \"Broken\": boom c1\n");
        // No dangling link to the page that could not be exported.
        assert!(!text(&files, "Root/Root.md").contains("Broken"));
        assert!(text(&files, "Root/Root.md").contains("- [Fine](Fine.md)"));
    }

    #[test]
    fn a_failing_single_page_fails_the_export() {
        let a = id(1);
        let out = build_export(
            &input(vec![page(a, None, "T", "a")], &[a], ExportScope::Page, "T"),
            &Fake::default().failing(a, "boom a"),
        );
        assert!(
            matches!(out, Err(ExportError::AllFailed(errors)) if errors == ["Page \"T\": boom a"])
        );
    }

    #[test]
    fn fails_with_every_message_when_every_page_fails() {
        let (r, c) = (id(1), id(2));
        let pages = vec![page(r, None, "Root", "r"), page(c, Some(r), "Child", "c")];
        let err = build_export(
            &input(pages, &[r], ExportScope::Tree, "Root"),
            &Fake::default().failing(r, "boom r").failing(c, "boom c"),
        )
        .unwrap_err();
        assert_eq!(err.to_string(), "Export failed: Page \"Root\": boom r");
        let ExportError::AllFailed(errors) = err;
        assert_eq!(errors, ["Page \"Root\": boom r", "Page \"Child\": boom c"]);
    }

    #[test]
    fn nothing_to_export_fails() {
        let err = build_export(
            &input(vec![], &[id(1)], ExportScope::Page, "x"),
            &Fake::default(),
        )
        .unwrap_err();
        assert_eq!(err.to_string(), "Export failed: no pages to export");
    }

    #[test]
    fn an_asset_linked_from_two_pages_is_fetched_once() {
        let (a, b) = (id(1), id(2));
        let pages = vec![page(a, None, "One", "1"), page(b, None, "Two", "2")];
        let source = Fake::default()
            .body(a, vec![image(ID, "", "x")])
            .body(
                b,
                vec![
                    image("", &format!("https://site/api/assets/{ID}"), "y"),
                    image(ID2, "", "z"),
                ],
            )
            .asset(ID, "pic.png", &[1, 2, 3])
            .asset(ID2, "doc?.pdf", &[9]);
        let (_, files) = archive(build_export(
            &input(pages, &[a, b], ExportScope::Workspace, "W"),
            &source,
        ));
        assert_eq!(*source.asset_calls.borrow(), [ID, ID2]);
        assert!(text(&files, "Two.md").contains(&format!("![y](assets/{ID}-pic.png)")));
        let (pic, doc) = (
            format!("assets/{ID}-pic.png"),
            format!("assets/{ID2}-doc.pdf"),
        );
        assert_eq!(
            paths(&files),
            ["One.md", "Two.md", pic.as_str(), doc.as_str()]
        );
    }

    #[test]
    fn a_sub_page_block_links_its_child_and_the_list_has_the_others() {
        let (root, inline, listed) = (
            id(1),
            Id::parse_str(ID).unwrap(),
            Id::parse_str(ID2).unwrap(),
        );
        let pages = vec![
            page(root, None, "Root", "r"),
            ExportPage {
                icon: Some("📝".into()),
                ..page(inline, Some(root), "Inline Child", "a0")
            },
            page(listed, Some(root), "Listed Child", "a1"),
        ];
        let subpage = Block {
            props: BlockProps::subpage(ID),
            ..Block::new(BlockType::Subpage)
        };
        let source = Fake::default().body(root, vec![paragraph("Intro"), subpage]);
        let (_, files) = archive(build_export(
            &input(pages, &[root], ExportScope::Tree, "Root"),
            &source,
        ));
        let root = text(&files, "Root/Root.md");
        assert_eq!(
            root,
            "# Root\n\nIntro\n\n[📝 Inline Child](Inline%20Child.md)\n\n## Sub-pages\n\n- [Listed Child](Listed%20Child.md)\n"
        );
    }

    #[test]
    fn page_links_point_at_exported_files() {
        let (team, notes, plans, gone) = (id(1), id(2), id(3), id(4));
        let pages = vec![
            page(team, None, "Team", "a"),
            page(notes, Some(team), "Notes", "a"),
            page(plans, None, "Plans", "b"),
            page(gone, None, "Gone", "c"),
        ];
        let mut text_with_links = RichText::plain("See Plans and Gone");
        text_with_links.format(4..9, &MarkPatch::Page(Some(plans.to_string())));
        text_with_links.format(14..18, &MarkPatch::Page(Some(gone.to_string())));
        let source = Fake::default()
            .body(
                notes,
                vec![Block {
                    text: text_with_links,
                    ..Block::new(BlockType::Paragraph)
                }],
            )
            .failing(gone, "boom");
        let (_, files) = archive(build_export(
            &input(pages, &[team, plans, gone], ExportScope::Workspace, "W"),
            &source,
        ));
        assert_eq!(
            text(&files, "Team/Notes.md"),
            "# Notes\n\nSee [Plans](../Plans.md) and Gone\n"
        );
    }

    fn kickoff(page_id: Option<Id>) -> CalendarEvent {
        CalendarEvent {
            id: id(100),
            workspace_id: id(101),
            title: "Kickoff".into(),
            all_day: true,
            starts_at: None,
            ends_at: None,
            start_date: "2026-10-09".parse().ok(),
            end_date: "2026-10-09".parse().ok(),
            page_id,
            color: EventColor::Default,
            created_by: None,
        }
    }

    #[test]
    fn a_workspace_export_adds_the_calendar_linking_exported_pages() {
        let plan = Id::parse_str(ID).unwrap();
        let mut input = input(
            vec![page(plan, None, "Plan", "a")],
            &[plan],
            ExportScope::Workspace,
            "Space",
        );
        input.extras = Some(ExportExtras {
            events: vec![kickoff(Some(plan))],
            health: None,
        });
        let (_, files) = archive(build_export(&input, &Fake::default()));
        assert_eq!(paths(&files), ["Plan.md", CALENDAR_FILE]);
        assert!(
            text(&files, CALENDAR_FILE)
                .contains("- 2026-10-09 (all day) · **Kickoff** — [Plan](Plan.md)")
        );
    }

    #[test]
    fn workspace_data_comes_after_the_pages_and_before_the_uploads() {
        let a = id(1);
        let workout = HealthEntry {
            id: id(200),
            workspace_id: id(101),
            user_id: id(300),
            date: "2026-10-09".parse().unwrap(),
            note: String::new(),
            created_at: "2026-10-09T08:00:00Z".parse().unwrap(),
            data: HealthData::Workout(WorkoutData {
                activity: "Run".into(),
                duration_sec: 1500,
                distance_km: Some(5.0),
                intensity: Intensity::Medium,
                calories: None,
            }),
        };
        let mut input = input(
            vec![page(a, None, "A", "a")],
            &[a],
            ExportScope::Workspace,
            "Space",
        );
        input.extras = Some(ExportExtras {
            events: vec![],
            health: Some((vec![workout], HashMap::from([(id(300), "Ann".to_owned())]))),
        });
        let source = Fake::default()
            .body(a, vec![image(ID, "", "x")])
            .asset(ID, "x.png", &[1]);
        let (_, files) = archive(build_export(&input, &source));
        let asset = format!("assets/{ID}-x.png");
        assert_eq!(
            paths(&files),
            [
                "A.md",
                CALENDAR_FILE,
                "Health/Sleep.md",
                "Health/Diet.md",
                "Health/Workouts.md",
                asset.as_str()
            ]
        );
        assert!(
            text(&files, "Health/Workouts.md")
                .contains("| 2026-10-09 | Ann | Run | 25:00 | 5 | 5:00 | medium |  |  |")
        );
        assert_eq!(text(&files, CALENDAR_FILE), "# Calendar\n\nNo events.\n");
    }

    #[test]
    fn pages_never_take_the_names_of_workspace_data() {
        let (cal, health, sleep) = (id(1), id(2), id(3));
        let pages = vec![
            page(cal, None, "Calendar", "a"),
            page(health, None, "HEALTH", "b"),
            page(sleep, Some(health), "Sleep", "c"),
        ];
        let mut with_extras = input(pages.clone(), &[cal, health], ExportScope::Workspace, "W");
        with_extras.extras = Some(ExportExtras {
            events: vec![kickoff(Some(cal))],
            health: Some((vec![], HashMap::new())),
        });
        let (_, files) = archive(build_export(&with_extras, &Fake::default()));
        assert_eq!(
            paths(&files),
            [
                "Calendar (2).md",
                "HEALTH (2)/HEALTH (2).md",
                "HEALTH (2)/Sleep.md",
                CALENDAR_FILE,
                "Health/Sleep.md",
                "Health/Diet.md",
                "Health/Workouts.md"
            ]
        );
        assert!(text(&files, CALENDAR_FILE).contains("[Calendar](Calendar%20%282%29.md)"));
        let (_, files) = archive(build_export(
            &input(pages, &[cal, health], ExportScope::Workspace, "W"),
            &Fake::default(),
        ));
        assert_eq!(
            paths(&files),
            ["Calendar.md", "HEALTH/HEALTH.md", "HEALTH/Sleep.md"]
        );
    }
}
