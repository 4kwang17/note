//! The page tree: sibling order, nesting, the trash and drag-and-drop targets, and the sharing
//! rules on top of it.
//!
//! A page belongs to whoever created it or one of its ancestors (to the workspace owners when a
//! page on the way up has no creator). Others edit or view it through a share for their email
//! on the page or an ancestor. The server computes that [`Access`] with [`access_map`] /
//! [`access_of`], mirroring personal-note's SQL `page_access`; the app reads it from
//! [`Page::access`] to build the sidebar sections ([`group_pages`]) and to offer only the moves
//! the server's guard accepts.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use crate::api::{Access, Id, Page, PageShare, PageTree, ShareRole};
use crate::position::key_between_lenient;

/// The most pages of a chain (a page and its ancestors) the rules look at, as in SQL
/// `page_access`. It also ends walks over corrupt cyclic data.
pub const MAX_DEPTH: usize = 1000;

// ---------------------------------------------------------------------------
// Shape
// ---------------------------------------------------------------------------

/// Sibling order: `position`, then `id`, both byte-wise. The database sorts `position` with
/// `collate "C"`; a locale-aware comparison would order keys differently. (An [`Id`]'s byte
/// order is the order of its text.)
pub fn compare_pages(a: &Page, b: &Page) -> Ordering {
    a.position.cmp(&b.position).then_with(|| a.id.cmp(&b.id))
}

/// Live children of `parent` (`None`: the top level), in sibling order.
pub fn live_children(pages: &[Page], parent: Option<Id>) -> Vec<&Page> {
    let mut children: Vec<&Page> = pages
        .iter()
        .filter(|p| p.is_live() && p.parent_id == parent)
        .collect();
    children.sort_by(|a, b| compare_pages(a, b));
    children
}

/// A live page with its live sub-pages, in sibling order.
#[derive(Clone, Debug, PartialEq)]
pub struct TreeNode {
    pub page: Page,
    pub children: Vec<TreeNode>,
}

/// The live pages as a forest. A page whose parent is missing or trashed is a root; pages on a
/// parent cycle (corrupt data) hang under no root and are left out.
pub fn build_tree(pages: &[Page]) -> Vec<TreeNode> {
    forest(pages)
}

fn forest<'a>(pages: impl IntoIterator<Item = &'a Page>) -> Vec<TreeNode> {
    let live: HashMap<Id, &Page> = pages
        .into_iter()
        .filter(|p| p.is_live())
        .map(|p| (p.id, p))
        .collect();
    let mut roots = Vec::new();
    let mut children: HashMap<Id, Vec<&Page>> = HashMap::new();
    for &page in live.values() {
        match page.parent_id.filter(|parent| live.contains_key(parent)) {
            Some(parent) => children.entry(parent).or_default().push(page),
            None => roots.push(page),
        }
    }
    grow(roots, &mut children)
}

fn grow<'a>(mut pages: Vec<&'a Page>, children: &mut HashMap<Id, Vec<&'a Page>>) -> Vec<TreeNode> {
    pages.sort_by(|a, b| compare_pages(a, b));
    pages
        .into_iter()
        .map(|page| {
            let below = children.remove(&page.id).unwrap_or_default();
            TreeNode {
                page: page.clone(),
                children: grow(below, children),
            }
        })
        .collect()
}

/// Trashed pages whose parent is not trashed too (live, missing or none): the entries of the
/// trash, each standing for its trashed subtree. Most recently trashed first.
pub fn trash_roots(pages: &[Page]) -> Vec<Page> {
    trash_roots_of(&pages.iter().collect::<Vec<_>>())
}

fn trash_roots_of(pages: &[&Page]) -> Vec<Page> {
    let by_id: HashMap<Id, &Page> = pages.iter().map(|p| (p.id, *p)).collect();
    let mut roots: Vec<&Page> = pages
        .iter()
        .copied()
        .filter(|p| {
            !p.is_live()
                && p.parent_id
                    .and_then(|parent| by_id.get(&parent))
                    .is_none_or(|parent| parent.is_live())
        })
        .collect();
    roots.sort_by(|a, b| {
        b.deleted_at
            .cmp(&a.deleted_at)
            .then_with(|| a.id.cmp(&b.id))
    });
    roots.into_iter().cloned().collect()
}

/// Every page below `id` (trashed ones included), not `id` itself.
pub fn descendant_ids(pages: &[Page], id: Id) -> HashSet<Id> {
    let mut children: HashMap<Id, Vec<Id>> = HashMap::new();
    for p in pages {
        if let Some(parent) = p.parent_id {
            children.entry(parent).or_default().push(p.id);
        }
    }
    let mut found = HashSet::new();
    let mut stack: Vec<Id> = children.get(&id).cloned().unwrap_or_default();
    while let Some(next) = stack.pop() {
        // The visited check also keeps corrupt cyclic data from looping forever.
        if next == id || !found.insert(next) {
            continue;
        }
        stack.extend(children.get(&next).into_iter().flatten());
    }
    found
}

/// Whether `page` may move under `new_parent` (`None`: the top level) without making a cycle:
/// never into itself or its own subtree. A client-side guard; the server enforces it too.
pub fn can_move(pages: &[Page], page: Id, new_parent: Option<Id>) -> bool {
    if !pages.iter().any(|p| p.id == page) {
        return false;
    }
    let Some(parent) = new_parent else {
        return true;
    };
    parent != page
        && pages.iter().any(|p| p.id == parent)
        && !descendant_ids(pages, page).contains(&parent)
}

/// Where a dragged page goes relative to the page it is dropped on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropPlacement {
    Before,
    After,
    /// As the last child.
    Inside,
}

/// Where page `active` lands when dropped on page `over`: its new parent and position.
///
/// `Inside` makes it `over`'s last child; `Before` / `After` put it among `over`'s siblings,
/// between `over` and its neighbour (`active`'s old place doesn't count). `None` when it can't
/// go there: onto itself, into its own subtree, or pages that aren't known. Corrupt neighbouring
/// keys never fail a drop (see [`key_between_lenient`]).
pub fn compute_drop(
    pages: &[Page],
    active: Id,
    over: Id,
    placement: DropPlacement,
) -> Option<(Option<Id>, String)> {
    if active == over {
        return None;
    }
    let target = pages.iter().find(|p| p.id == over)?;
    let parent = if placement == DropPlacement::Inside {
        Some(over)
    } else {
        target.parent_id
    };
    if !can_move(pages, active, parent) {
        return None;
    }
    let siblings: Vec<&Page> = live_children(pages, parent)
        .into_iter()
        .filter(|p| p.id != active)
        .collect();
    let (prev, next) = match placement {
        DropPlacement::Inside => (siblings.last().map(|p| p.position.as_str()), None),
        DropPlacement::Before | DropPlacement::After => {
            let index = siblings.iter().position(|p| p.id == over)?;
            let key = siblings[index].position.as_str();
            // Concurrent inserts can leave siblings sharing a position, and no key fits between
            // equal keys. Widen the gap past the duplicates: `Before` lands in front of the
            // whole group, `After` behind it.
            if placement == DropPlacement::Before {
                (
                    siblings[..index]
                        .iter()
                        .rev()
                        .map(|p| p.position.as_str())
                        .find(|k| *k < key),
                    Some(key),
                )
            } else {
                (
                    Some(key),
                    siblings[index + 1..]
                        .iter()
                        .map(|p| p.position.as_str())
                        .find(|k| *k > key),
                )
            }
        }
    };
    Some((parent, key_between_lenient(prev, next)))
}

/// A page and its ancestors, nearest first: at most [`MAX_DEPTH`] of them, ending at the top,
/// at a parent `get` doesn't know, or where corrupt data loops back.
fn walk_up<'a, T: 'a>(
    page: Id,
    get: impl Fn(Id) -> Option<&'a T>,
    parent: impl Fn(&T) -> Option<Id>,
) -> impl Iterator<Item = &'a T> {
    let mut seen = HashSet::new();
    let mut next = Some(page);
    std::iter::from_fn(move || {
        let id = next.take()?;
        if seen.len() == MAX_DEPTH || !seen.insert(id) {
            return None;
        }
        let node = get(id)?;
        next = parent(node);
        Some(node)
    })
}

// ---------------------------------------------------------------------------
// Access (server side), as SQL `page_access` and `shared_root`
// ---------------------------------------------------------------------------

/// What the access rules need to know about a page.
#[derive(Clone, Debug)]
pub struct AccessNode {
    pub id: Id,
    pub workspace_id: Id,
    pub parent_id: Option<Id>,
    /// `None` when the creator's account is gone.
    pub created_by: Option<Id>,
}

/// Whether `node` by itself makes `user` an owner of it and its subtree.
fn grants_full(node: &AccessNode, user: Id, owns_workspace: &dyn Fn(Id) -> bool) -> bool {
    match node.created_by {
        Some(creator) => creator == user,
        None => owns_workspace(node.workspace_id),
    }
}

fn share_access(role: ShareRole) -> Access {
    match role {
        ShareRole::Editor => Access::Edit,
        ShareRole::Viewer => Access::View,
    }
}

/// `user`'s access to `page`, as SQL `page_access`.
///
/// Over the chain (the page and its ancestors, at most [`MAX_DEPTH`] of them): `Full` when
/// `user` created any of them, or one has no creator and lies in a workspace `user` owns
/// (`owns_workspace`); else `Edit` or `View` from the strongest of `my_shares` (`user`'s own
/// share per page) on the chain. `None` without access, or when `page` isn't in `nodes`.
pub fn access_of(
    page: Id,
    nodes: &HashMap<Id, AccessNode>,
    my_shares: &HashMap<Id, ShareRole>,
    user: Id,
    owns_workspace: &dyn Fn(Id) -> bool,
) -> Option<Access> {
    let chain: Vec<&AccessNode> = walk_up(page, |id| nodes.get(&id), |n| n.parent_id).collect();
    if chain.iter().any(|n| grants_full(n, user, owns_workspace)) {
        return Some(Access::Full);
    }
    // `Access` orders the strongest first.
    chain
        .iter()
        .filter_map(|n| my_shares.get(&n.id))
        .map(|&role| share_access(role))
        .min()
}

/// [`access_of`] for every page in `nodes`, leaving out those without access. Each page builds
/// on its parent's result, so this takes time linear in the number of pages.
pub fn access_map(
    nodes: &HashMap<Id, AccessNode>,
    my_shares: &HashMap<Id, ShareRole>,
    user: Id,
    owns_workspace: &dyn Fn(Id) -> bool,
) -> HashMap<Id, Access> {
    // Per page, the steps up its chain to the nearest page granting each level (full, an
    // editor share, a viewer share), `usize::MAX` for none. A level holds when that page is
    // within the depth cap, which is exactly `access_of`'s capped walk.
    let climb = |node: &AccessNode, above: [usize; 3]| -> [usize; 3] {
        let role = my_shares.get(&node.id).copied();
        let here = [
            grants_full(node, user, owns_workspace),
            role == Some(ShareRole::Editor),
            role == Some(ShareRole::Viewer),
        ];
        std::array::from_fn(|i| {
            if here[i] {
                0
            } else {
                above[i].saturating_add(1)
            }
        })
    };
    let mut steps: HashMap<Id, [usize; 3]> = HashMap::with_capacity(nodes.len());
    let mut path: Vec<&AccessNode> = Vec::new();
    let mut on_path: HashMap<Id, usize> = HashMap::new();
    for &start in nodes.keys() {
        // Walk up to a page already done, the top, or a page already on this walk.
        let mut above = [usize::MAX; 3];
        let mut next = Some(start);
        while let Some(id) = next {
            if let Some(&done) = steps.get(&id) {
                above = done;
                break;
            }
            let Some(node) = nodes.get(&id) else { break };
            if let Some(&i) = on_path.get(&id) {
                // Corrupt data loops back to `path[i]`. Going round twice settles the loop: the
                // first round carries everything on it to `path[i]`, the second passes that on.
                for _ in 0..2 {
                    for &n in path[i..].iter().rev() {
                        above = climb(n, above);
                        steps.insert(n.id, above);
                    }
                }
                path.truncate(i);
                break;
            }
            on_path.insert(id, path.len());
            path.push(node);
            next = node.parent_id;
        }
        for n in path.drain(..).rev() {
            above = climb(n, above);
            steps.insert(n.id, above);
        }
        on_path.clear();
    }
    // The strongest level whose page lies within the cap.
    let level = |s: [usize; 3]| {
        [Access::Full, Access::Edit, Access::View]
            .into_iter()
            .zip(s)
            .find_map(|(access, d)| (d < MAX_DEPTH).then_some(access))
    };
    steps
        .into_iter()
        .filter_map(|(id, s)| Some((id, level(s)?)))
        .collect()
}

/// The nearest page on `page`'s chain (itself included, at most [`MAX_DEPTH`] pages) in
/// `my_shared_pages`, the pages carrying a share for the caller: the page they were given.
/// As SQL `shared_root`.
pub fn shared_root(
    page: Id,
    nodes: &HashMap<Id, AccessNode>,
    my_shared_pages: &HashSet<Id>,
) -> Option<Id> {
    walk_up(page, |id| nodes.get(&id), |n| n.parent_id)
        .find(|n| my_shared_pages.contains(&n.id))
        .map(|n| n.id)
}

// ---------------------------------------------------------------------------
// Sidebar and drag rules (app side), from each page's `access`
// ---------------------------------------------------------------------------

/// `page` and its ancestors in `pages`, nearest first (at most [`MAX_DEPTH`]).
pub fn chain_of(page: Id, pages: &HashMap<Id, Page>) -> Vec<&Page> {
    walk_up(page, |id| pages.get(&id), |p| p.parent_id).collect()
}

/// [`shared_root`] on the app's side: the nearest page on `page`'s chain (itself included)
/// carrying a share for `my_email`.
pub fn shared_root_of(page: Id, tree: &PageTree, my_email: &str) -> Option<Id> {
    Lookup::new(tree, my_email).shared_root(page)
}

/// A page shared with me, as "Shared with me" lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct SharedRoot {
    pub node: TreeNode,
    /// Name of whoever shared it (or the shared page it sits in) with me, when known.
    pub shared_by: Option<String>,
}

/// The sidebar sections of one workspace (see [`group_pages`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageGroups {
    pub public_roots: Vec<TreeNode>,
    pub private_roots: Vec<TreeNode>,
    pub shared_with_me: Vec<SharedRoot>,
    pub trash: Vec<Page>,
}

/// The sidebar sections for `workspace_id`:
/// - Public: live pages I own here that carry a share, with their subtrees. A shared page
///   inside another Public page stays inside it (it is not listed twice).
/// - Private: the rest of my live tree here, without the Public subtrees.
/// - Shared with me: the topmost live pages I may edit or view, from any workspace, with every
///   sub-page I can see (my own included).
/// - Trash: the trashed pages I own here, as [`trash_roots`].
pub fn group_pages(tree: &PageTree, workspace_id: Id, my_email: &str) -> PageGroups {
    let lookup = Lookup::new(tree, my_email);
    let owned: Vec<&Page> = tree
        .pages
        .iter()
        .filter(|p| p.workspace_id == workspace_id && p.access.owns())
        .collect();
    // Pages I own under a page I merely edit or view live in that shared tree instead.
    let under_shared_page = |p: &Page| {
        lookup
            .chain(p.id)
            .skip(1)
            .any(|a| a.is_live() && !a.access.owns())
    };
    let shared: HashSet<Id> = tree.shares.iter().map(|s| s.page_id).collect();
    let mut public_roots = Vec::new();
    let private_roots = lift(
        forest(owned.iter().copied().filter(|&p| !under_shared_page(p))),
        &shared,
        &mut public_roots,
    );
    let shared_with_me = forest(&tree.pages)
        .into_iter()
        .filter(|n| !n.page.access.owns())
        .map(|node| SharedRoot {
            shared_by: lookup.sharer_of(node.page.id),
            node,
        })
        .collect();
    PageGroups {
        public_roots,
        private_roots,
        shared_with_me,
        trash: trash_roots_of(&owned),
    }
}

/// Moves the subtrees of the pages in `shared` out of `nodes` into `public`.
fn lift(nodes: Vec<TreeNode>, shared: &HashSet<Id>, public: &mut Vec<TreeNode>) -> Vec<TreeNode> {
    let mut kept = Vec::with_capacity(nodes.len());
    for mut node in nodes {
        if shared.contains(&node.page.id) {
            public.push(node);
        } else {
            node.children = lift(std::mem::take(&mut node.children), shared, public);
            kept.push(node);
        }
    }
    kept
}

/// Whether I may move `page` elsewhere. Editors never move the page that was shared with them
/// (it sits among its owner's pages); viewers move nothing.
pub fn can_drag_page(page: Id, tree: &PageTree, my_email: &str) -> bool {
    Lookup::new(tree, my_email).can_drag(page)
}

/// Trashing follows the moving rule: editors can't trash the page they were given.
pub fn can_trash_page(page: Id, tree: &PageTree, my_email: &str) -> bool {
    can_drag_page(page, tree, my_email)
}

/// Whether the server would accept moving `page` under `new_parent` (`None`: the top level).
///
/// Mirrors SQL `pages_guard`, so the app never offers a drop it would refuse. `workspace_id` is
/// the workspace whose sidebar is shown; `can_edit_workspace` whether my role there may create
/// top-level pages.
pub fn can_drop_on_parent(
    page: Id,
    new_parent: Option<Id>,
    tree: &PageTree,
    my_email: &str,
    workspace_id: Id,
    can_edit_workspace: bool,
) -> bool {
    let lookup = Lookup::new(tree, my_email);
    let Some(moved) = lookup.pages.get(&page) else {
        return false;
    };
    if !lookup.can_drag(page) {
        return false;
    }
    let Some(parent_id) = new_parent else {
        // Editors' pages can't leave the shared page; owners need the workspace edit role.
        return moved.access.owns() && can_edit_workspace && moved.workspace_id == workspace_id;
    };
    let Some(parent) = lookup.pages.get(&parent_id) else {
        return false;
    };
    if parent.workspace_id != moved.workspace_id || !parent.access.can_edit() {
        return false;
    }
    if moved.access.owns() {
        return true;
    }
    // An editor stays inside the shared page, and can't put pages under pages they own (that
    // would make the pages theirs).
    let root = lookup.shared_root(page);
    root.is_some() && lookup.shared_root(parent_id) == root && !parent.access.owns()
}

/// The title of the page whose audience will newly see `page` if it moves under `new_parent`.
///
/// That is when a private page of mine is dropped into a subtree other people can see; the
/// title is that of the topmost page above the drop that is shared or was shared with me.
/// `None` for every other move. (No email is needed: each page's `access` already tells which
/// pages were shared with me.)
pub fn move_into_shared_target(
    page: Id,
    new_parent: Option<Id>,
    tree: &PageTree,
    _my_email: &str,
) -> Option<String> {
    let target = new_parent?;
    let pages = index(tree);
    if !pages.get(&page)?.access.owns() {
        return None;
    }
    let shared: HashSet<Id> = tree.shares.iter().map(|s| s.page_id).collect();
    let is_shared = |id: Id| chain_in(&pages, id).any(|p| shared.contains(&p.id));
    if is_shared(page) || !is_shared(target) {
        return None;
    }
    chain_in(&pages, target)
        .filter(|p| shared.contains(&p.id) || !p.access.owns())
        .last()
        .map(|p| p.title.clone())
}

fn index(tree: &PageTree) -> HashMap<Id, &Page> {
    tree.pages.iter().map(|p| (p.id, p)).collect()
}

fn chain_in<'a>(pages: &HashMap<Id, &'a Page>, page: Id) -> impl Iterator<Item = &'a Page> {
    walk_up(page, move |id| pages.get(&id).copied(), |p| p.parent_id)
}

/// A [`PageTree`] indexed for one person.
struct Lookup<'a> {
    tree: &'a PageTree,
    pages: HashMap<Id, &'a Page>,
    /// My share on each page shared with me.
    mine: HashMap<Id, &'a PageShare>,
}

impl<'a> Lookup<'a> {
    fn new(tree: &'a PageTree, my_email: &str) -> Self {
        let me = my_email.to_lowercase();
        let mut mine = HashMap::new();
        for s in tree.shares.iter().filter(|s| s.email.to_lowercase() == me) {
            mine.entry(s.page_id).or_insert(s);
        }
        Lookup {
            tree,
            pages: index(tree),
            mine,
        }
    }

    fn chain(&self, page: Id) -> impl Iterator<Item = &'a Page> {
        chain_in(&self.pages, page)
    }

    fn shared_root(&self, page: Id) -> Option<Id> {
        self.chain(page)
            .find(|p| self.mine.contains_key(&p.id))
            .map(|p| p.id)
    }

    /// Name of whoever shared `page` (or the shared page it sits in) with me.
    fn sharer_of(&self, page: Id) -> Option<String> {
        let share = self.mine.get(&self.shared_root(page)?)?;
        self.tree
            .sharer_names
            .get(&share.created_by?)
            .filter(|name| !name.is_empty())
            .cloned()
    }

    fn can_drag(&self, page: Id) -> bool {
        self.pages.get(&page).is_some_and(|p| p.access.can_edit())
            && self.shared_root(page) != Some(page)
    }
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, TimeZone, Utc};
    use uuid::Uuid;

    use super::DropPlacement::{After, Before, Inside};
    use super::ShareRole::{Editor, Viewer};
    use super::*;

    const ME_EMAIL: &str = "me@example.com";

    /// An id that sorts like `name` (at most 16 bytes) and reads back as it.
    fn id(name: &str) -> Id {
        let mut bytes = [0; 16];
        bytes[..name.len()].copy_from_slice(name.as_bytes());
        Uuid::from_bytes(bytes)
    }

    fn name(id: Id) -> String {
        id.as_bytes()
            .iter()
            .take_while(|&&b| b != 0)
            .map(|&b| char::from(b))
            .collect()
    }

    fn names<'a>(pages: impl IntoIterator<Item = &'a Page>) -> Vec<String> {
        pages.into_iter().map(|p| name(p.id)).collect()
    }

    fn roots(nodes: &[TreeNode]) -> Vec<String> {
        names(nodes.iter().map(|n| &n.page))
    }

    fn day(n: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 1, n, 0, 0, 0).unwrap()
    }

    /// A live top-level page of mine in ws1 at `a0`, titled after its name.
    fn page(name: &str) -> Page {
        Page {
            id: id(name),
            workspace_id: id("ws1"),
            parent_id: None,
            title: name.into(),
            icon: None,
            position: "a0".into(),
            created_by: Some(id("me")),
            created_at: day(1),
            updated_at: day(1),
            deleted_at: None,
            daily_date: None,
            daily_root: false,
            access: Access::Full,
        }
    }

    trait Build {
        fn under(self, parent: &str) -> Self;
        fn at(self, position: &str) -> Self;
        fn by(self, user: &str) -> Self;
        fn creatorless(self) -> Self;
        fn in_ws(self, workspace: &str) -> Self;
        fn titled(self, title: &str) -> Self;
        fn trashed(self, day_of_january: u32) -> Self;
    }

    impl Build for Page {
        fn under(mut self, parent: &str) -> Self {
            self.parent_id = Some(id(parent));
            self
        }

        fn at(mut self, position: &str) -> Self {
            self.position = position.into();
            self
        }

        fn by(mut self, user: &str) -> Self {
            self.created_by = Some(id(user));
            self
        }

        fn creatorless(mut self) -> Self {
            self.created_by = None;
            self
        }

        fn in_ws(mut self, workspace: &str) -> Self {
            self.workspace_id = id(workspace);
            self
        }

        fn titled(mut self, title: &str) -> Self {
            self.title = title.into();
            self
        }

        fn trashed(mut self, day_of_january: u32) -> Self {
            self.deleted_at = Some(day(day_of_january));
            self
        }
    }

    fn share(page: &str, email: &str, role: ShareRole, by: &str) -> PageShare {
        PageShare {
            page_id: id(page),
            email: email.into(),
            role,
            created_by: Some(id(by)),
        }
    }

    fn nodes(pages: &[Page]) -> HashMap<Id, AccessNode> {
        pages
            .iter()
            .map(|p| {
                (
                    p.id,
                    AccessNode {
                        id: p.id,
                        workspace_id: p.workspace_id,
                        parent_id: p.parent_id,
                        created_by: p.created_by,
                    },
                )
            })
            .collect()
    }

    /// My access to `page` by `access_of`, after checking that `access_map` agrees on every page.
    fn access(
        page: &str,
        pages: &[Page],
        shares: &[(&str, ShareRole)],
        owned_workspaces: &[&str],
    ) -> Option<Access> {
        let nodes = nodes(pages);
        let mine: HashMap<Id, ShareRole> = shares.iter().map(|&(p, role)| (id(p), role)).collect();
        let owns = |ws: Id| owned_workspaces.iter().any(|&w| id(w) == ws);
        let all = access_map(&nodes, &mine, id("me"), &owns);
        for &p in nodes.keys() {
            assert_eq!(
                all.get(&p).copied(),
                access_of(p, &nodes, &mine, id("me"), &owns),
                "access_map on {}",
                name(p)
            );
        }
        access_of(id(page), &nodes, &mine, id("me"), &owns)
    }

    /// The tree the server sends me: my access on each page, the pages I can't see left out.
    fn tree_for_me(pages: Vec<Page>, shares: Vec<PageShare>) -> PageTree {
        let mine: HashMap<Id, ShareRole> = shares
            .iter()
            .filter(|s| s.email.eq_ignore_ascii_case(ME_EMAIL))
            .map(|s| (s.page_id, s.role))
            .collect();
        let access = access_map(&nodes(&pages), &mine, id("me"), &|_| false);
        let pages = pages
            .into_iter()
            .filter_map(|p| {
                Some(Page {
                    access: *access.get(&p.id)?,
                    ..p
                })
            })
            .collect();
        PageTree {
            pages,
            shares,
            ..PageTree::default()
        }
    }

    // build_tree, trash_roots, descendant_ids, can_move

    #[test]
    fn build_tree_nests_three_levels() {
        let tree = build_tree(&[page("c").under("b"), page("b").under("a"), page("a")]);
        assert_eq!(roots(&tree), ["a"]);
        assert_eq!(roots(&tree[0].children), ["b"]);
        assert_eq!(roots(&tree[0].children[0].children), ["c"]);
        assert!(tree[0].children[0].children[0].children.is_empty());
    }

    #[test]
    fn build_tree_sorts_siblings_by_position_then_id() {
        let tree = build_tree(&[
            page("z").at("a0"),
            page("m").at("a2"),
            page("b").at("a1"),
            page("a").at("a1"),
        ]);
        assert_eq!(roots(&tree), ["z", "a", "b", "m"]);
    }

    #[test]
    fn build_tree_compares_positions_byte_wise() {
        // Uppercase sorts before lowercase.
        let tree = build_tree(&[page("lower").at("a0"), page("upper").at("Zz")]);
        assert_eq!(roots(&tree), ["upper", "lower"]);
    }

    #[test]
    fn build_tree_leaves_out_trashed_subtrees() {
        let tree = build_tree(&[
            page("a"),
            page("b").under("a").trashed(1),
            page("c").under("b").trashed(1),
        ]);
        assert_eq!(roots(&tree), ["a"]);
        assert!(tree[0].children.is_empty());
    }

    #[test]
    fn build_tree_puts_orphans_at_the_top() {
        let tree = build_tree(&[page("a"), page("o").under("missing").at("a1")]);
        assert_eq!(roots(&tree), ["a", "o"]);
    }

    #[test]
    fn build_tree_leaves_out_parent_cycles() {
        let tree = build_tree(&[
            page("a").under("b"),
            page("b").under("a"),
            page("self").under("self"),
            page("c"),
        ]);
        assert_eq!(roots(&tree), ["c"]);
    }

    #[test]
    fn trash_lists_only_the_top_of_a_trashed_subtree() {
        let trash = trash_roots(&[
            page("live"),
            page("p").trashed(2),
            page("c").under("p").trashed(2),
        ]);
        assert_eq!(names(&trash), ["p"]);
    }

    #[test]
    fn trash_lists_trashed_children_of_live_or_missing_parents_newest_first() {
        let trash = trash_roots(&[
            page("live"),
            page("x").under("live").trashed(1),
            page("y").under("gone").trashed(3),
            page("z").trashed(2),
        ]);
        assert_eq!(names(&trash), ["y", "z", "x"]);
    }

    #[test]
    fn descendants_of_a_deep_chain_leave_out_the_page_itself() {
        let pages = [
            page("a"),
            page("b").under("a"),
            page("c").under("b"),
            page("d").under("c"),
            page("other"),
        ];
        assert_eq!(
            descendant_ids(&pages, id("a")),
            HashSet::from([id("b"), id("c"), id("d")])
        );
        assert!(descendant_ids(&pages, id("d")).is_empty());
    }

    #[test]
    fn descendants_end_on_cyclic_data() {
        let pages = [page("a").under("b"), page("b").under("a")];
        assert_eq!(descendant_ids(&pages, id("a")), HashSet::from([id("b")]));
    }

    #[test]
    fn can_move_refuses_cycles_and_unknown_pages() {
        let pages = [
            page("a"),
            page("b").under("a"),
            page("c").under("b"),
            page("d"),
        ];
        let can = |p: &str, to: Option<&str>| can_move(&pages, id(p), to.map(id));
        assert!(!can("a", Some("a")), "into itself");
        assert!(!can("a", Some("c")), "into a grandchild");
        assert!(can("c", None));
        assert!(can("a", Some("d")));
        assert!(can("c", Some("a")));
        assert!(!can("nope", None));
        assert!(!can("a", Some("nope")));
    }

    // compute_drop

    /// Top level: r1 < r2 < r3 < x (< gone, trashed). r2 has children k1 < k2.
    fn drop_pages() -> Vec<Page> {
        vec![
            page("r1").at("a0"),
            page("r2").at("a1"),
            page("r3").at("a2"),
            page("k1").under("r2").at("a0"),
            page("k2").under("r2").at("a1"),
            page("x").at("a3"),
            page("gone").at("a4").trashed(1),
        ]
    }

    /// a and b collide at a0 (concurrent inserts); d sorts before them, c after.
    fn duplicate_pages() -> Vec<Page> {
        vec![
            page("d").at("Zz"),
            page("a").at("a0"),
            page("b").at("a0"),
            page("c").at("a1"),
        ]
    }

    fn drop_on(
        pages: &[Page],
        active: &str,
        over: &str,
        placement: DropPlacement,
    ) -> Option<(Option<Id>, String)> {
        compute_drop(pages, id(active), id(over), placement)
    }

    fn between(key: &str, low: &str, high: &str) -> bool {
        low < key && key < high
    }

    #[test]
    fn drop_before_the_first_sibling_sorts_first() {
        let (parent, position) = drop_on(&drop_pages(), "x", "r1", Before).unwrap();
        assert_eq!(parent, None);
        assert!(position.as_str() < "a0");
    }

    #[test]
    fn drop_after_a_middle_sibling_lands_before_the_next() {
        let (parent, position) = drop_on(&drop_pages(), "x", "r2", After).unwrap();
        assert_eq!(parent, None);
        assert!(between(&position, "a1", "a2"));
    }

    #[test]
    fn drop_before_or_after_takes_the_target_parent() {
        let (parent, position) = drop_on(&drop_pages(), "x", "k2", Before).unwrap();
        assert_eq!(parent, Some(id("r2")));
        assert!(between(&position, "a0", "a1"));
    }

    #[test]
    fn drop_leaves_the_dragged_page_out_of_the_neighbours() {
        let pages = drop_pages();
        // r1 before r2: r1 is not its own previous neighbour, so the key only has to sort
        // before r2 (it may sort before r1's old key).
        let (_, before) = drop_on(&pages, "r1", "r2", Before).unwrap();
        assert!(before.as_str() < "a1");
        // r3 after r2: the next neighbour is x, not r3 itself.
        let (_, after) = drop_on(&pages, "r3", "r2", After).unwrap();
        assert!(between(&after, "a1", "a3"));
        // r2 before r3: the previous neighbour is r1, not r2 itself.
        let (_, mid) = drop_on(&pages, "r2", "r3", Before).unwrap();
        assert!(between(&mid, "a0", "a2"));
    }

    #[test]
    fn drop_after_either_duplicate_lands_behind_the_group() {
        for over in ["a", "b"] {
            let (_, position) = drop_on(&duplicate_pages(), "c", over, After).unwrap();
            assert!(position.as_str() > "a0", "after {over}");
        }
    }

    #[test]
    fn drop_before_either_duplicate_lands_in_front_of_the_group() {
        for over in ["a", "b"] {
            let (_, position) = drop_on(&duplicate_pages(), "c", over, Before).unwrap();
            assert!(between(&position, "Zz", "a0"), "before {over}");
        }
    }

    #[test]
    fn drop_after_duplicates_stays_below_the_next_distinct_sibling() {
        let mut pages = duplicate_pages();
        pages.push(page("e").at("a3"));
        let (_, position) = drop_on(&pages, "e", "a", After).unwrap();
        assert!(between(&position, "a0", "a1"));
    }

    #[test]
    fn drop_ignores_trashed_siblings() {
        // x is the last live sibling, so the key is unbounded above.
        assert_eq!(
            drop_on(&drop_pages(), "r1", "x", After),
            Some((None, "a4".into()))
        );
    }

    #[test]
    fn drop_inside_goes_after_the_last_child() {
        let (parent, position) = drop_on(&drop_pages(), "x", "r2", Inside).unwrap();
        assert_eq!(parent, Some(id("r2")));
        assert!(position.as_str() > "a1");
    }

    #[test]
    fn drop_inside_a_childless_page_takes_the_first_position() {
        assert_eq!(
            drop_on(&drop_pages(), "x", "r1", Inside),
            Some((Some(id("r1")), "a0".into()))
        );
    }

    #[test]
    fn drop_into_the_own_subtree_is_refused() {
        assert_eq!(drop_on(&drop_pages(), "r2", "k1", Inside), None);
    }

    #[test]
    fn drop_onto_itself_is_refused() {
        assert_eq!(drop_on(&drop_pages(), "r1", "r1", Before), None);
        assert_eq!(drop_on(&drop_pages(), "r1", "r1", Inside), None);
    }

    #[test]
    fn drop_with_unknown_pages_is_refused() {
        assert_eq!(drop_on(&drop_pages(), "nope", "r1", Before), None);
        assert_eq!(drop_on(&drop_pages(), "r1", "nope", Before), None);
    }

    #[test]
    fn drop_survives_corrupt_positions() {
        let pages = [
            page("a").at("a0"),
            page("bad").at("not a key"),
            page("c").at("a1"),
        ];
        let (_, position) = drop_on(&pages, "c", "a", After).unwrap();
        assert!(position.as_str() > "a0");
    }

    // access_of, access_map, shared_root

    #[test]
    fn access_is_full_for_the_creator_of_the_page_or_an_ancestor() {
        let pages = [page("root"), page("child").under("root").by("alex")];
        assert_eq!(access("root", &pages, &[], &[]), Some(Access::Full));
        assert_eq!(access("child", &pages, &[], &[]), Some(Access::Full));
        // Owning beats a share someone else gave me on the page.
        assert_eq!(
            access("child", &pages, &[("child", Viewer)], &[]),
            Some(Access::Full)
        );
    }

    #[test]
    fn access_takes_the_strongest_share_on_the_chain() {
        let pages = [
            page("root").by("alex").in_ws("ws2"),
            page("child").under("root").by("alex").in_ws("ws2"),
        ];
        // An editor share on the root beats my viewer share on the child.
        assert_eq!(
            access("child", &pages, &[("root", Editor), ("child", Viewer)], &[]),
            Some(Access::Edit)
        );
        assert_eq!(
            access("child", &pages, &[("child", Viewer)], &[]),
            Some(Access::View)
        );
        // Shares reach down the tree, not up.
        assert_eq!(access("root", &pages, &[("child", Editor)], &[]), None);
        assert_eq!(access("child", &pages, &[], &[]), None);
    }

    #[test]
    fn access_to_creatorless_pages_goes_to_the_workspace_owners() {
        let pages = [
            page("orphan").creatorless(),
            page("child").under("orphan").by("alex"),
        ];
        assert_eq!(access("orphan", &pages, &[], &["ws1"]), Some(Access::Full));
        assert_eq!(access("child", &pages, &[], &["ws1"]), Some(Access::Full));
        assert_eq!(access("orphan", &pages, &[], &["ws2"]), None);
        assert_eq!(access("orphan", &pages, &[], &[]), None);
    }

    #[test]
    fn access_needs_a_known_page() {
        assert_eq!(access("nope", &[page("a")], &[], &[]), None);
    }

    #[test]
    fn access_survives_parent_cycles() {
        let pages = [
            page("a").under("b").by("alex"),
            page("b").under("a").by("alex"),
            page("c").under("a").by("alex"),
        ];
        assert_eq!(access("a", &pages, &[], &[]), None);
        // A share anywhere on the loop reaches all of it and what hangs below.
        assert_eq!(
            access("a", &pages, &[("b", Viewer)], &[]),
            Some(Access::View)
        );
        assert_eq!(
            access("c", &pages, &[("b", Viewer)], &[]),
            Some(Access::View)
        );
        assert_eq!(
            access("c", &pages, &[("a", Editor), ("b", Viewer)], &[]),
            Some(Access::Edit)
        );
    }

    #[test]
    fn access_stops_at_the_depth_cap() {
        // p0 ← p1 ← … ← p2999: I created p0, and p1500 is shared with me as an editor.
        let at = |i: usize| Uuid::from_u128(i as u128 + 1);
        let count = 3 * MAX_DEPTH;
        let nodes: HashMap<Id, AccessNode> = (0..count)
            .map(|i| {
                let created_by = Some(id(if i == 0 { "me" } else { "alex" }));
                (
                    at(i),
                    AccessNode {
                        id: at(i),
                        workspace_id: id("ws1"),
                        parent_id: i.checked_sub(1).map(at),
                        created_by,
                    },
                )
            })
            .collect();
        let shares = HashMap::from([(at(1500), Editor)]);
        let all = access_map(&nodes, &shares, id("me"), &|_| false);
        for i in 0..count {
            let expected = if i < MAX_DEPTH {
                Some(Access::Full)
            } else if (1500..1500 + MAX_DEPTH).contains(&i) {
                Some(Access::Edit)
            } else {
                None
            };
            assert_eq!(all.get(&at(i)).copied(), expected, "p{i}");
        }
        for i in [
            MAX_DEPTH - 1,
            MAX_DEPTH,
            1499,
            1500,
            1500 + MAX_DEPTH - 1,
            1500 + MAX_DEPTH,
        ] {
            assert_eq!(
                access_of(at(i), &nodes, &shares, id("me"), &|_| false),
                all.get(&at(i)).copied(),
                "p{i}"
            );
        }
        let shared = HashSet::from([at(1500)]);
        assert_eq!(
            shared_root(at(1500 + MAX_DEPTH - 1), &nodes, &shared),
            Some(at(1500))
        );
        assert_eq!(shared_root(at(1500 + MAX_DEPTH), &nodes, &shared), None);
    }

    #[test]
    fn access_map_agrees_with_access_of_on_messy_data() {
        // xorshift64, so every run sees the same pages.
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut roll = move |n: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % n as u64) as usize
        };
        let at = |i: usize| Uuid::from_u128(i as u128 + 1);
        let owns = |ws: Id| ws == id("ws1");
        let mut outcomes = HashSet::new();
        for _ in 0..300 {
            let count = 1 + roll(30);
            let mut nodes = HashMap::new();
            let mut shares = HashMap::new();
            for i in 0..count {
                // No parent, one that isn't there, or any page (so loops too).
                let parent_id = match roll(10) {
                    0 => None,
                    1 => Some(at(count)),
                    _ => Some(at(roll(count))),
                };
                let created_by = match roll(20) {
                    0 => Some(id("me")),
                    1 | 2 => None,
                    _ => Some(id("alex")),
                };
                let workspace_id = id(if roll(2) == 0 { "ws1" } else { "ws2" });
                nodes.insert(
                    at(i),
                    AccessNode {
                        id: at(i),
                        workspace_id,
                        parent_id,
                        created_by,
                    },
                );
                match roll(6) {
                    0 => shares.insert(at(i), Editor),
                    1 => shares.insert(at(i), Viewer),
                    _ => None,
                };
            }
            let all = access_map(&nodes, &shares, id("me"), &owns);
            for &page in nodes.keys() {
                let expected = access_of(page, &nodes, &shares, id("me"), &owns);
                assert_eq!(all.get(&page).copied(), expected);
                outcomes.insert(expected);
            }
        }
        assert_eq!(outcomes.len(), 4, "every outcome came up");
    }

    #[test]
    fn shared_root_is_the_nearest_shared_page_on_the_chain() {
        let pages = [
            page("top").by("alex"),
            page("mid").under("top").by("alex"),
            page("leaf").under("mid"),
        ];
        let nodes = nodes(&pages);
        let shared = HashSet::from([id("top"), id("mid")]);
        assert_eq!(shared_root(id("leaf"), &nodes, &shared), Some(id("mid")));
        assert_eq!(shared_root(id("top"), &nodes, &shared), Some(id("top")));
        assert_eq!(shared_root(id("leaf"), &nodes, &HashSet::new()), None);
        assert_eq!(shared_root(id("nope"), &nodes, &shared), None);
    }

    #[test]
    fn shared_root_survives_parent_cycles() {
        let nodes = nodes(&[page("a").under("b"), page("b").under("a")]);
        assert_eq!(shared_root(id("a"), &nodes, &HashSet::new()), None);
        assert_eq!(
            shared_root(id("a"), &nodes, &HashSet::from([id("b")])),
            Some(id("b"))
        );
    }

    // chain_of, shared_root_of, group_pages

    #[test]
    fn chain_of_walks_up_nearest_first() {
        let pages: HashMap<Id, Page> = [
            page("a"),
            page("b").under("a"),
            page("c").under("b"),
            page("x").under("y"),
            page("y").under("x"),
            page("o").under("gone"),
        ]
        .into_iter()
        .map(|p| (p.id, p))
        .collect();
        assert_eq!(names(chain_of(id("c"), &pages)), ["c", "b", "a"]);
        assert_eq!(names(chain_of(id("x"), &pages)), ["x", "y"]);
        assert_eq!(names(chain_of(id("o"), &pages)), ["o"]);
        assert!(chain_of(id("nope"), &pages).is_empty());
    }

    #[test]
    fn shared_root_of_finds_the_nearest_page_shared_with_me() {
        let pages = vec![
            page("recipes").in_ws("ws2").by("alex"),
            page("mine").in_ws("ws2").under("recipes"),
        ];
        // Emails compare case-insensitively.
        let tree = tree_for_me(
            pages,
            vec![share("recipes", "ME@Example.com", Editor, "alex")],
        );
        assert_eq!(
            shared_root_of(id("mine"), &tree, ME_EMAIL),
            Some(id("recipes"))
        );
        assert_eq!(
            shared_root_of(id("recipes"), &tree, ME_EMAIL),
            Some(id("recipes"))
        );
        // Other people's shares don't count.
        let tree = tree_for_me(
            vec![page("recipes")],
            vec![share("recipes", "bob@example.com", Editor, "me")],
        );
        assert_eq!(shared_root_of(id("recipes"), &tree, ME_EMAIL), None);
    }

    fn group(pages: Vec<Page>, shares: Vec<PageShare>) -> PageGroups {
        group_pages(&tree_for_me(pages, shares), id("ws1"), ME_EMAIL)
    }

    fn shared_roots(groups: &PageGroups) -> Vec<String> {
        names(groups.shared_with_me.iter().map(|s| &s.node.page))
    }

    #[test]
    fn groups_move_my_shared_sub_page_from_private_to_public() {
        let pages = vec![
            page("personal"),
            page("trip").under("personal").at("a0"),
            page("packing").under("trip"),
            page("journal").under("personal").at("a1"),
            page("ideas").at("a1"),
        ];
        let g = group(pages, vec![share("trip", "bob@example.com", Viewer, "me")]);
        assert_eq!(roots(&g.public_roots), ["trip"]);
        assert_eq!(roots(&g.public_roots[0].children), ["packing"]);
        assert_eq!(roots(&g.private_roots), ["personal", "ideas"]);
        assert_eq!(roots(&g.private_roots[0].children), ["journal"]);
    }

    #[test]
    fn groups_keep_a_share_inside_another_public_page_there() {
        let shares = vec![
            share("a", "bob@example.com", Viewer, "me"),
            share("b", "cy@example.com", Viewer, "me"),
        ];
        let g = group(vec![page("a"), page("b").under("a")], shares);
        assert_eq!(roots(&g.public_roots), ["a"]);
        assert_eq!(roots(&g.public_roots[0].children), ["b"]);
        assert!(g.private_roots.is_empty());
    }

    #[test]
    fn groups_list_a_page_shared_with_me_with_its_visible_sub_pages() {
        let pages = vec![
            page("mine"),
            page("recipes").in_ws("ws2").by("alex"),
            page("pasta").in_ws("ws2").by("alex").under("recipes"),
            page("mine-under").in_ws("ws2").under("recipes").at("a1"),
        ];
        let g = group(pages, vec![share("recipes", ME_EMAIL, Editor, "alex")]);
        assert_eq!(shared_roots(&g), ["recipes"]);
        assert_eq!(
            roots(&g.shared_with_me[0].node.children),
            ["pasta", "mine-under"]
        );
        assert_eq!(g.shared_with_me[0].shared_by, None);
        // My own sub-page lives under the shared page, not as a Private root.
        assert_eq!(roots(&g.private_roots), ["mine"]);
    }

    #[test]
    fn groups_name_the_sharer_when_known() {
        let mut tree = tree_for_me(
            vec![page("recipes").in_ws("ws2").by("alex")],
            vec![share("recipes", ME_EMAIL, Viewer, "alex")],
        );
        tree.sharer_names.insert(id("alex"), "Alex".into());
        let g = group_pages(&tree, id("ws1"), ME_EMAIL);
        assert_eq!(g.shared_with_me[0].shared_by.as_deref(), Some("Alex"));
        // An empty name means unknown.
        tree.sharer_names.insert(id("alex"), String::new());
        assert_eq!(
            group_pages(&tree, id("ws1"), ME_EMAIL).shared_with_me[0].shared_by,
            None
        );
    }

    #[test]
    fn groups_leave_trashed_shared_pages_out_of_shared_and_of_my_trash() {
        let pages = vec![
            page("recipes").in_ws("ws2").by("alex").trashed(1),
            page("mine").trashed(2),
        ];
        let g = group(pages, vec![share("recipes", ME_EMAIL, Editor, "alex")]);
        assert!(g.shared_with_me.is_empty());
        assert_eq!(names(&g.trash), ["mine"]);
        assert!(g.private_roots.is_empty());
    }

    #[test]
    fn groups_leave_out_my_pages_in_other_workspaces() {
        let g = group(vec![page("here"), page("there").in_ws("ws2")], vec![]);
        assert_eq!(roots(&g.private_roots), ["here"]);
        assert!(g.public_roots.is_empty());
        assert!(g.shared_with_me.is_empty());
        assert!(g.trash.is_empty());
    }

    #[test]
    fn groups_put_my_page_under_a_shared_page_in_that_tree() {
        let pages = vec![
            page("recipes").in_ws("ws2").by("alex"),
            page("mine").in_ws("ws2").under("recipes"),
        ];
        let g = group(pages, vec![share("recipes", ME_EMAIL, Editor, "alex")]);
        assert_eq!(shared_roots(&g), ["recipes"]);
        assert_eq!(roots(&g.shared_with_me[0].node.children), ["mine"]);
        assert!(g.private_roots.is_empty());
    }

    // Drag rules

    /// Alex's tree (another workspace) shared with me at "shared"; "mine" and "mine2" are mine.
    fn alex_shared(role: ShareRole) -> PageTree {
        let pages = vec![
            page("shared").by("alex").in_ws("ws-alex").titled("Roadmap"),
            page("child").by("alex").in_ws("ws-alex").under("shared"),
            page("other").by("alex").in_ws("ws-alex").under("shared"),
            page("mine").titled(""),
            page("mine2"),
        ];
        tree_for_me(pages, vec![share("shared", ME_EMAIL, role, "alex")])
    }

    fn can_drop(tree: &PageTree, page: &str, parent: Option<&str>) -> bool {
        can_drop_on_parent(id(page), parent.map(id), tree, ME_EMAIL, id("ws1"), true)
    }

    #[test]
    fn owners_drag_and_trash_their_pages() {
        let tree = alex_shared(Editor);
        assert!(can_drag_page(id("mine"), &tree, ME_EMAIL));
        assert!(can_trash_page(id("mine"), &tree, ME_EMAIL));
    }

    #[test]
    fn editors_move_and_trash_sub_pages_but_not_the_page_shared_with_them() {
        let tree = alex_shared(Editor);
        assert!(can_drag_page(id("child"), &tree, ME_EMAIL));
        assert!(can_trash_page(id("child"), &tree, ME_EMAIL));
        assert!(!can_drag_page(id("shared"), &tree, ME_EMAIL));
        assert!(!can_trash_page(id("shared"), &tree, ME_EMAIL));
    }

    #[test]
    fn viewers_neither_drag_nor_trash() {
        let tree = alex_shared(Viewer);
        assert!(!can_drag_page(id("child"), &tree, ME_EMAIL));
        assert!(!can_trash_page(id("child"), &tree, ME_EMAIL));
        assert!(!can_drag_page(id("nope"), &tree, ME_EMAIL));
    }

    #[test]
    fn editors_move_pages_only_within_the_shared_page() {
        let tree = alex_shared(Editor);
        assert!(can_drop(&tree, "child", Some("shared")));
        assert!(can_drop(&tree, "child", Some("other")));
        assert!(!can_drop(&tree, "child", None));
        assert!(!can_drop(&tree, "child", Some("mine")));
    }

    #[test]
    fn editors_cannot_put_pages_under_pages_they_own() {
        let mut tree = alex_shared(Editor);
        tree.pages.push(Page {
            access: Access::Full,
            ..page("my-sub").in_ws("ws-alex").under("shared")
        });
        assert!(!can_drop(&tree, "child", Some("my-sub")));
        // As its owner I may still move my own page around in there.
        assert!(can_drop(&tree, "my-sub", Some("other")));
    }

    #[test]
    fn viewers_drop_nothing() {
        let tree = alex_shared(Viewer);
        assert!(!can_drop(&tree, "child", Some("other")));
        assert!(!can_drop(&tree, "mine", Some("child")));
    }

    #[test]
    fn owners_drop_at_the_top_and_into_pages_they_can_edit() {
        let tree = alex_shared(Editor);
        assert!(can_drop(&tree, "mine", None));
        assert!(can_drop(&tree, "mine", Some("mine2")));
        assert!(!can_drop(&tree, "mine", Some("child")), "another workspace");
        assert!(!can_drop(&tree, "mine", Some("nope")));
    }

    #[test]
    fn the_top_level_needs_the_workspace_edit_role() {
        let tree = alex_shared(Editor);
        assert!(!can_drop_on_parent(
            id("mine"),
            None,
            &tree,
            ME_EMAIL,
            id("ws1"),
            false
        ));
    }

    #[test]
    fn moving_a_private_page_into_a_public_subtree_names_its_top_page() {
        let pages = vec![
            page("pub").titled("Plan"),
            page("pubChild").under("pub"),
            page("priv").titled("Notes"),
            page("privChild").under("priv"),
        ];
        let tree = tree_for_me(pages, vec![share("pub", "sam@example.com", Viewer, "me")]);
        let target = |p: &str, parent: Option<&str>| {
            move_into_shared_target(id(p), parent.map(id), &tree, ME_EMAIL)
        };
        assert_eq!(target("priv", Some("pubChild")).as_deref(), Some("Plan"));
        assert_eq!(target("priv", Some("pub")).as_deref(), Some("Plan"));
        // Not for private targets, the top level, or pages that are already public.
        assert_eq!(target("priv", Some("privChild")), None);
        assert_eq!(target("priv", None), None);
        assert_eq!(target("pubChild", Some("pub")), None);
    }

    #[test]
    fn moving_a_private_page_into_a_page_shared_with_me_names_that_page() {
        let tree = alex_shared(Editor);
        let target = |p: &str, parent: &str| {
            move_into_shared_target(id(p), Some(id(parent)), &tree, ME_EMAIL)
        };
        assert_eq!(target("mine", "child").as_deref(), Some("Roadmap"));
        // Moves inside a shared subtree show it to nobody new.
        assert_eq!(target("child", "other"), None);
    }
}
