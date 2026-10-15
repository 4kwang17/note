//! Where each page's Markdown file goes in an export.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use super::ExportPage;
use super::safe_name::{dedupe_name, safe_name};
use crate::api::{ExportScope, Id};

/// Title shown for a page without one.
pub const UNTITLED: &str = "Untitled";

/// Root folder of the uploaded files; no page may take its name.
const ASSETS_DIR: &str = "assets";

/// A page's Markdown file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedFile {
    pub page_id: Id,
    /// POSIX path relative to the root of the export.
    pub path: String,
    /// Included children in position order.
    pub children: Vec<PlannedChild>,
}

/// An included child of a [`PlannedFile`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedChild {
    pub page_id: Id,
    /// The title, or [`UNTITLED`].
    pub title: String,
    pub path: String,
}

/// Byte order of positions (the database's `collate "C"`), then ids.
fn by_position(a: &ExportPage, b: &ExportPage) -> Ordering {
    a.position.cmp(&b.position).then_with(|| a.id.cmp(&b.id))
}

/// A page's file name, reserved in its folder.
struct Placed {
    path: String,
    /// The folder its children go in.
    folder: String,
    has_children: bool,
    /// The file name without `.md`, which is also the name of its folder.
    base: String,
}

fn place(
    page: &ExportPage,
    dir: &str,
    taken: &mut HashSet<String>,
    children_of: &HashMap<Id, Vec<&ExportPage>>,
    seen: &HashSet<Id>,
) -> Placed {
    let base = dedupe_name(&safe_name(page.display_title()), taken);
    let has_children = children_of
        .get(&page.id)
        .is_some_and(|kids| kids.iter().any(|c| !seen.contains(&c.id)));
    let folder = if has_children {
        format!("{dir}{base}/")
    } else {
        dir.to_owned()
    };
    Placed {
        path: format!("{folder}{base}.md"),
        folder,
        has_children,
        base,
    }
}

/// Decides where each page's Markdown file goes: the roots in order, each followed by its
/// descendants depth-first in position order. A page with included children becomes
/// `Name/Name.md` with the children inside `Name/`; a leaf is `Name.md`. Names come from
/// [`safe_name`], and folder and file names share one namespace per folder (deduplicated
/// with [`dedupe_name`]); `assets` is reserved at the root. A [`ExportScope::Page`] export
/// leaves children out. Each page appears at most once, even in a parent cycle.
pub fn plan_layout(pages: &[ExportPage], root_ids: &[Id], mode: ExportScope) -> Vec<PlannedFile> {
    plan(pages, root_ids, mode, &[])
}

/// [`plan_layout`] with more (lowercase) names reserved at the root.
pub(super) fn plan(
    pages: &[ExportPage],
    root_ids: &[Id],
    mode: ExportScope,
    reserved: &[&str],
) -> Vec<PlannedFile> {
    let by_id: HashMap<Id, &ExportPage> = pages.iter().map(|p| (p.id, p)).collect();
    let mut children_of: HashMap<Id, Vec<&ExportPage>> = HashMap::new();
    if mode != ExportScope::Page {
        for p in pages {
            if let Some(parent) = p.parent_id {
                children_of.entry(parent).or_default().push(p);
            }
        }
        for list in children_of.values_mut() {
            list.sort_by(|a, b| by_position(a, b));
        }
    }

    let mut out: Vec<PlannedFile> = Vec::new();
    let mut seen = HashSet::new();
    let mut root_taken: HashSet<String> = [ASSETS_DIR]
        .iter()
        .chain(reserved)
        .map(|name| name.to_string())
        .collect();
    for id in root_ids {
        let Some(&root) = by_id.get(id) else { continue };
        if !seen.insert(root.id) {
            continue;
        }
        let placed = place(root, "", &mut root_taken, &children_of, &seen);
        let mut stack = vec![(root, placed)];
        while let Some((page, placed)) = stack.pop() {
            let entry = out.len();
            out.push(PlannedFile {
                page_id: page.id,
                path: placed.path,
                children: Vec::new(),
            });
            if !placed.has_children {
                continue;
            }
            // The parent's own file lives in this folder, so its name is already taken.
            let mut taken = HashSet::from([placed.base.to_lowercase()]);
            let kids: Vec<&ExportPage> = children_of
                .get(&page.id)
                .into_iter()
                .flatten()
                .copied()
                .filter(|c| !seen.contains(&c.id))
                .collect();
            // Mark siblings seen before descending so a cycle cannot pull one back in.
            seen.extend(kids.iter().map(|kid| kid.id));
            let kids: Vec<(&ExportPage, Placed)> = kids
                .into_iter()
                .map(|kid| {
                    (
                        kid,
                        place(kid, &placed.folder, &mut taken, &children_of, &seen),
                    )
                })
                .collect();
            out[entry].children = kids
                .iter()
                .map(|(kid, p)| PlannedChild {
                    page_id: kid.id,
                    title: kid.display_title().to_owned(),
                    path: p.path.clone(),
                })
                .collect();
            // Reversed so the first child is visited next.
            stack.extend(kids.into_iter().rev());
        }
    }
    out
}

/// POSIX relative path from one file to another, both relative to the root of the export.
pub fn relative_path(from_file: &str, to_file: &str) -> String {
    let from: Vec<&str> = from_file.split('/').collect();
    let from = &from[..from.len() - 1];
    let to: Vec<&str> = to_file.split('/').collect();
    let common = from
        .iter()
        .zip(&to[..to.len() - 1])
        .take_while(|(a, b)| a == b)
        .count();
    let mut parts = vec![".."; from.len() - common];
    parts.extend_from_slice(&to[common..]);
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u128) -> Id {
        Id::from_u128(n)
    }

    fn page(n: u128, parent: Option<u128>, title: &str, position: &str) -> ExportPage {
        ExportPage {
            id: id(n),
            parent_id: parent.map(id),
            title: title.into(),
            icon: None,
            position: position.into(),
        }
    }

    fn paths(pages: &[ExportPage], roots: &[u128], mode: ExportScope) -> Vec<String> {
        let roots: Vec<Id> = roots.iter().map(|n| id(*n)).collect();
        plan_layout(pages, &roots, mode)
            .into_iter()
            .map(|f| f.path)
            .collect()
    }

    #[test]
    fn tree_with_child_and_grandchild() {
        let pages = [
            page(1, None, "Root", "r"),
            page(2, Some(1), "Child", "c"),
            page(3, Some(2), "Grand", "g"),
        ];
        assert_eq!(
            paths(&pages, &[1], ExportScope::Tree),
            ["Root/Root.md", "Root/Child/Child.md", "Root/Child/Grand.md"]
        );
    }

    #[test]
    fn leaf_child_lives_in_the_parent_folder() {
        let pages = [page(1, None, "Root", "r"), page(2, Some(1), "Leaf", "l")];
        assert_eq!(
            paths(&pages, &[1], ExportScope::Tree),
            ["Root/Root.md", "Root/Leaf.md"]
        );
    }

    #[test]
    fn leaf_root_is_a_plain_file() {
        assert_eq!(
            paths(&[page(1, None, "Solo", "r")], &[1], ExportScope::Tree),
            ["Solo.md"]
        );
    }

    #[test]
    fn dedupes_siblings_case_insensitively() {
        let pages = [page(1, None, "Notes", "a"), page(2, None, "notes", "b")];
        assert_eq!(
            paths(&pages, &[1, 2], ExportScope::Workspace),
            ["Notes.md", "notes (2).md"]
        );
    }

    #[test]
    fn dedupes_a_leaf_against_a_sibling_folder() {
        let pages = [
            page(1, None, "Root", "r"),
            page(2, Some(1), "X", "a"),
            page(3, Some(2), "Inner", "fc"),
            page(4, Some(1), "X", "b"),
        ];
        assert_eq!(
            paths(&pages, &[1], ExportScope::Tree),
            [
                "Root/Root.md",
                "Root/X/X.md",
                "Root/X/Inner.md",
                "Root/X (2).md"
            ]
        );
    }

    #[test]
    fn a_child_cannot_take_its_parents_file_name() {
        let pages = [
            page(1, None, "Root", "r"),
            page(2, Some(1), "Root", "a"),
            page(3, Some(1), "root", "b"),
        ];
        let plan = plan_layout(&pages, &[id(1)], ExportScope::Tree);
        let paths: Vec<&str> = plan.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            ["Root/Root.md", "Root/Root (2).md", "Root/root (3).md"]
        );
        assert_eq!(
            paths
                .iter()
                .map(|p| p.to_lowercase())
                .collect::<HashSet<_>>()
                .len(),
            3
        );
        let children: Vec<&str> = plan[0].children.iter().map(|c| c.path.as_str()).collect();
        assert_eq!(children, ["Root/Root (2).md", "Root/root (3).md"]);
    }

    #[test]
    fn reserves_the_assets_folder_at_the_root() {
        let pages = [
            page(1, None, "assets", "a"),
            page(2, Some(1), "Kid", "c"),
            page(3, None, "Assets", "b"),
        ];
        assert_eq!(
            paths(&pages, &[1, 3], ExportScope::Workspace),
            [
                "assets (2)/assets (2).md",
                "assets (2)/Kid.md",
                "Assets (3).md"
            ]
        );
    }

    #[test]
    fn reserves_extra_root_names() {
        let pages = [
            page(1, None, "Calendar", "a"),
            page(2, Some(1), "Calendar", "b"),
            page(3, None, "health", "c"),
        ];
        let plan = plan(
            &pages,
            &[id(1), id(3)],
            ExportScope::Workspace,
            &["calendar", "health"],
        );
        let paths: Vec<&str> = plan.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "Calendar (2)/Calendar (2).md",
                "Calendar (2)/Calendar.md",
                "health (2).md"
            ]
        );
    }

    #[test]
    fn strips_forbidden_characters_from_titles() {
        assert_eq!(
            paths(&[page(1, None, "a/b", "a")], &[1], ExportScope::Page),
            ["ab.md"]
        );
    }

    #[test]
    fn untitled_for_an_empty_title() {
        assert_eq!(
            paths(&[page(1, None, "", "a")], &[1], ExportScope::Page),
            ["Untitled.md"]
        );
    }

    #[test]
    fn workspace_lists_all_roots_at_the_root() {
        let pages = [
            page(1, None, "Alpha", "1"),
            page(2, None, "Beta", "2"),
            page(3, Some(2), "Gamma", "c"),
        ];
        assert_eq!(
            paths(&pages, &[1, 2], ExportScope::Workspace),
            ["Alpha.md", "Beta/Beta.md", "Beta/Gamma.md"]
        );
    }

    #[test]
    fn page_mode_ignores_children() {
        let pages = [page(1, None, "Root", "r"), page(2, Some(1), "Child", "c")];
        assert_eq!(
            plan_layout(&pages, &[id(1)], ExportScope::Page),
            [PlannedFile {
                page_id: id(1),
                path: "Root.md".into(),
                children: vec![]
            }]
        );
    }

    #[test]
    fn orders_children_by_position_bytes() {
        let pages = [
            page(1, None, "Root", "r"),
            page(2, Some(1), "Second", "b"),
            page(3, Some(1), "First", "B"),
            page(4, Some(1), "Third", "c"),
        ];
        let plan = plan_layout(&pages, &[id(1)], ExportScope::Tree);
        let child = |n, title: &str, path: &str| PlannedChild {
            page_id: id(n),
            title: title.into(),
            path: path.into(),
        };
        assert_eq!(
            plan[0].children,
            [
                child(3, "First", "Root/First.md"),
                child(2, "Second", "Root/Second.md"),
                child(4, "Third", "Root/Third.md")
            ]
        );
    }

    #[test]
    fn equal_positions_fall_back_to_ids() {
        let pages = [
            page(1, None, "Root", "r"),
            page(3, Some(1), "B", "a"),
            page(2, Some(1), "A", "a"),
        ];
        assert_eq!(
            paths(&pages, &[1], ExportScope::Tree),
            ["Root/Root.md", "Root/A.md", "Root/B.md"]
        );
    }

    #[test]
    fn survives_a_parent_cycle() {
        let pages = [page(1, Some(2), "A", "a"), page(2, Some(1), "B", "b")];
        assert_eq!(paths(&pages, &[1], ExportScope::Tree), ["A/A.md", "A/B.md"]);
    }

    #[test]
    fn skips_unknown_and_repeated_roots() {
        let pages = [page(1, None, "Root", "r"), page(2, Some(1), "Child", "c")];
        assert_eq!(
            paths(&pages, &[9, 1, 2, 1], ExportScope::Workspace),
            ["Root/Root.md", "Root/Child.md"]
        );
    }

    #[test]
    fn deep_trees_do_not_recurse() {
        let pages: Vec<ExportPage> = (1..=5000)
            .map(|n| page(n, (n > 1).then(|| n - 1), &n.to_string(), "a"))
            .collect();
        let plan = plan_layout(&pages, &[id(1)], ExportScope::Tree);
        assert_eq!(plan.len(), 5000);
        assert_eq!(
            plan[4999].path,
            format!(
                "{}5000.md",
                (1..5000).map(|n| format!("{n}/")).collect::<String>()
            )
        );
    }

    #[test]
    fn relative_paths() {
        assert_eq!(
            relative_path("A/B/B.md", "assets/x.png"),
            "../../assets/x.png"
        );
        assert_eq!(relative_path("Title.md", "assets/x.png"), "assets/x.png");
        assert_eq!(
            relative_path("Root/Root.md", "Root/Child/Child.md"),
            "Child/Child.md"
        );
        assert_eq!(
            relative_path("Root/Child/Child.md", "Root/Leaf.md"),
            "../Leaf.md"
        );
    }
}
