//! Who may see and change which page (personal-note's RLS `page_access`, in Rust).
//!
//! A page is private to whoever created it or one of its ancestors (`full`); others get
//! `edit` / `view` through a share on the page or an ancestor, keyed by email. Creator-less
//! pages belong to the workspace owners. The rules themselves live in `note_core::tree`;
//! this module loads the rows they need.

use std::collections::{HashMap, HashSet};

use note_core::api::{Access, Id, Page, PageShare, ShareRole};
use note_core::tree::{AccessNode, access_map, access_of, shared_root};
use rusqlite::{Connection, params_from_iter};

use crate::db::{self, id_str, placeholders};
use crate::error::{ApiResult, AppError};
use crate::workspaces;

const NODE_COLS: &str = "id, workspace_id, parent_id, created_by";

fn node_from_row(r: &rusqlite::Row) -> rusqlite::Result<AccessNode> {
    Ok(AccessNode {
        id: db::get_id(r, "id")?,
        workspace_id: db::get_id(r, "workspace_id")?,
        parent_id: db::get_opt_id(r, "parent_id")?,
        created_by: db::get_opt_id(r, "created_by")?,
    })
}

/// The page and its ancestors.
pub fn chain(conn: &Connection, page: Id) -> ApiResult<HashMap<Id, AccessNode>> {
    let mut stmt = conn.prepare(&format!(
        "WITH RECURSIVE chain (id, depth) AS (
           SELECT id, 1 FROM pages WHERE id = ?
           UNION SELECT p.parent_id, c.depth + 1 FROM pages p JOIN chain c ON p.id = c.id
           WHERE p.parent_id IS NOT NULL AND c.depth < 1000
         )
         SELECT {NODE_COLS} FROM pages WHERE id IN (SELECT id FROM chain)"
    ))?;
    let nodes = stmt.query_map([id_str(page)], node_from_row)?.map(|n| n.map(|n| (n.id, n))).collect::<Result<_, _>>()?;
    Ok(nodes)
}

/// The caller's shares among `pages`.
fn my_shares(conn: &Connection, email: &str, pages: &[Id]) -> ApiResult<HashMap<Id, ShareRole>> {
    if pages.is_empty() {
        return Ok(HashMap::new());
    }
    let sql = format!("SELECT page_id, role FROM page_shares WHERE email = ? AND page_id IN ({})", placeholders(pages.len()));
    let mut stmt = conn.prepare(&sql)?;
    let values: Vec<String> = std::iter::once(email.to_owned()).chain(pages.iter().map(|p| id_str(*p))).collect();
    let rows = stmt
        .query_map(params_from_iter(values), |r| {
            let role: String = r.get(1)?;
            Ok((db::get_id(r, "page_id")?, ShareRole::parse(&role).unwrap_or(ShareRole::Viewer)))
        })?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

/// Workspaces the user owns.
pub fn owned_workspaces(conn: &Connection, user: Id) -> ApiResult<HashSet<Id>> {
    let mut stmt = conn.prepare("SELECT workspace_id FROM workspace_members WHERE user_id = ? AND role = 'owner'")?;
    let set = stmt.query_map([id_str(user)], |r| db::get_id(r, "workspace_id"))?.collect::<Result<_, _>>()?;
    Ok(set)
}

/// The user's access to one page (`None`: no access, or no such page).
pub fn page_access(conn: &Connection, user: Id, email: &str, page: Id) -> ApiResult<Option<Access>> {
    let nodes = chain(conn, page)?;
    if !nodes.contains_key(&page) {
        return Ok(None);
    }
    let ids: Vec<Id> = nodes.keys().copied().collect();
    let shares = my_shares(conn, email, &ids)?;
    let owned = owned_workspaces(conn, user)?;
    Ok(access_of(page, &nodes, &shares, user, &|ws| owned.contains(&ws)))
}

/// Access the request needs, as errors: unknown and invisible pages are 404.
pub fn require_view(conn: &Connection, user: Id, email: &str, page: Id) -> ApiResult<Access> {
    page_access(conn, user, email, page)?.ok_or_else(|| AppError::not_found("Page not found"))
}

pub fn require_edit(conn: &Connection, user: Id, email: &str, page: Id) -> ApiResult<Access> {
    let access = require_view(conn, user, email, page)?;
    if !access.can_edit() {
        return Err(AppError::no_permission());
    }
    Ok(access)
}

pub fn require_full(conn: &Connection, user: Id, email: &str, page: Id) -> ApiResult<()> {
    if require_view(conn, user, email, page)? != Access::Full {
        return Err(AppError::forbidden("Only the page's owner can do that"));
    }
    Ok(())
}

/// The nearest page on `page`'s chain shared with `email` (the page an invitee was given).
pub fn shared_root_of(conn: &Connection, email: &str, page: Id) -> ApiResult<Option<Id>> {
    let nodes = chain(conn, page)?;
    let ids: Vec<Id> = nodes.keys().copied().collect();
    let shared: HashSet<Id> = my_shares(conn, email, &ids)?.into_keys().collect();
    Ok(shared_root(page, &nodes, &shared))
}

pub const PAGE_COLS: &str = "id, workspace_id, parent_id, title, icon, position, created_by, created_at, updated_at, deleted_at, daily_date, daily_root";

pub fn page_from_row(r: &rusqlite::Row, access: Access) -> rusqlite::Result<Page> {
    Ok(Page {
        id: db::get_id(r, "id")?,
        workspace_id: db::get_id(r, "workspace_id")?,
        parent_id: db::get_opt_id(r, "parent_id")?,
        title: r.get("title")?,
        icon: r.get("icon")?,
        position: r.get("position")?,
        created_by: db::get_opt_id(r, "created_by")?,
        created_at: db::get_ts(r, "created_at")?,
        updated_at: db::get_ts(r, "updated_at")?,
        deleted_at: db::get_opt_ts(r, "deleted_at")?,
        daily_date: db::get_opt_date(r, "daily_date")?,
        daily_root: r.get::<_, i64>("daily_root")? != 0,
        access,
    })
}

/// Loads one page with the caller's access, or 404.
pub fn load_page(conn: &Connection, user: Id, email: &str, page: Id) -> ApiResult<Page> {
    let access = require_view(conn, user, email, page)?;
    Ok(conn.query_row(&format!("SELECT {PAGE_COLS} FROM pages WHERE id = ?"), [id_str(page)], |r| page_from_row(r, access))?)
}

/// What a workspace's sidebar shows: its pages the user can see, and every page shared
/// with the user (with its sub-pages) from other workspaces.
pub fn visible_pages(conn: &Connection, user: Id, email: &str, workspace: Id) -> ApiResult<Vec<Page>> {
    // Workspaces holding pages shared with me.
    let mut stmt = conn.prepare("SELECT DISTINCT p.workspace_id FROM page_shares s JOIN pages p ON p.id = s.page_id WHERE s.email = ?")?;
    let mut workspaces: Vec<Id> = stmt.query_map([email], |r| db::get_id(r, "workspace_id"))?.collect::<Result<_, _>>()?;
    workspaces.retain(|w| *w != workspace);
    workspaces.insert(0, workspace);

    let sql = format!("SELECT {PAGE_COLS} FROM pages WHERE workspace_id IN ({})", placeholders(workspaces.len()));
    let mut stmt = conn.prepare(&sql)?;
    let rows: Vec<Page> = stmt
        .query_map(params_from_iter(workspaces.iter().map(|w| id_str(*w))), |r| page_from_row(r, Access::View))?
        .collect::<Result<_, _>>()?;
    let nodes: HashMap<Id, AccessNode> = rows
        .iter()
        .map(|p| (p.id, AccessNode { id: p.id, workspace_id: p.workspace_id, parent_id: p.parent_id, created_by: p.created_by }))
        .collect();
    let ids: Vec<Id> = nodes.keys().copied().collect();
    let shares = my_shares(conn, email, &ids)?;
    let owned = owned_workspaces(conn, user)?;
    let access = access_map(&nodes, &shares, user, &|ws| owned.contains(&ws));
    let shared_ids: HashSet<Id> = shares.keys().copied().collect();

    Ok(rows
        .into_iter()
        .filter_map(|mut p| {
            let a = *access.get(&p.id)?;
            // From other workspaces, only shared subtrees (not my own pages there).
            if p.workspace_id != workspace && shared_root(p.id, &nodes, &shared_ids).is_none() {
                return None;
            }
            p.access = a;
            Some(p)
        })
        .collect())
}

/// Shares the sidebar needs: those for the user's email, and those on pages they own.
pub fn relevant_shares(conn: &Connection, email: &str, pages: &[Page]) -> ApiResult<Vec<PageShare>> {
    let owned: Vec<Id> = pages.iter().filter(|p| p.access == Access::Full).map(|p| p.id).collect();
    let visible: HashSet<Id> = pages.iter().map(|p| p.id).collect();
    let mut out: Vec<PageShare> = Vec::new();
    let mut push = |s: PageShare| {
        if visible.contains(&s.page_id) && !out.contains(&s) {
            out.push(s);
        }
    };
    let row = |r: &rusqlite::Row| -> rusqlite::Result<PageShare> {
        let role: String = r.get("role")?;
        Ok(PageShare {
            page_id: db::get_id(r, "page_id")?,
            email: r.get("email")?,
            role: ShareRole::parse(&role).unwrap_or(ShareRole::Viewer),
            created_by: db::get_opt_id(r, "created_by")?,
        })
    };
    let mut stmt = conn.prepare("SELECT page_id, email, role, created_by FROM page_shares WHERE email = ?")?;
    for s in stmt.query_map([email], row)? {
        push(s?);
    }
    for chunk in owned.chunks(500) {
        let sql = format!("SELECT page_id, email, role, created_by FROM page_shares WHERE page_id IN ({})", placeholders(chunk.len()));
        let mut stmt = conn.prepare(&sql)?;
        for s in stmt.query_map(params_from_iter(chunk.iter().map(|p| id_str(*p))), row)? {
            push(s?);
        }
    }
    Ok(out)
}

/// Everyone who may care about changes to a workspace's pages: its members and the
/// people pages of it are shared with.
pub fn audience(conn: &Connection, workspace: Id) -> ApiResult<Vec<Id>> {
    let mut users: HashSet<Id> = workspaces::member_ids(conn, workspace)?.into_iter().collect();
    let mut stmt = conn.prepare(
        "SELECT DISTINCT u.id FROM page_shares s JOIN pages p ON p.id = s.page_id JOIN users u ON u.email = s.email
         WHERE p.workspace_id = ?",
    )?;
    for id in stmt.query_map([id_str(workspace)], |r| db::get_id(r, "id"))? {
        users.insert(id?);
    }
    Ok(users.into_iter().collect())
}

/// The page and everything under it.
pub fn subtree_ids(conn: &Connection, page: Id) -> ApiResult<Vec<Id>> {
    let mut stmt = conn.prepare(
        "WITH RECURSIVE tree (id) AS (
           SELECT id FROM pages WHERE id = ?
           UNION SELECT p.id FROM pages p JOIN tree t ON p.parent_id = t.id
         ) SELECT id FROM tree",
    )?;
    let ids = stmt.query_map([id_str(page)], |r| db::get_id(r, "id"))?.collect::<Result<_, _>>()?;
    Ok(ids)
}
