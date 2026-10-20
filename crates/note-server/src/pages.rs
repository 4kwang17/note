//! The page tree: listing, creating, renaming, moving, trash and favorites.

use std::collections::HashMap;

use axum::extract::{Path, State};
use axum::{Json, Router, routing};
use note_core::api::{Access, CreatePage, Crumb, Id, MovePage, Page, PageDetail, PageLink, PageTree, RestorePage, SetFavorite, Topic, UpdatePage};
use note_core::position::{key_between, key_between_lenient};
use rusqlite::{Connection, Transaction, params};

use crate::AppState;
use crate::access::{self, PAGE_COLS, load_page, page_access, require_edit, require_full, require_view};
use crate::auth::AuthUser;
use crate::db::{self, id_str, optional};
use crate::docs;
use crate::error::{ApiResult, AppError};
use crate::search;
use crate::workspaces::{require_member, role_of};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/workspaces/{id}/pages", routing::get(tree))
        .route("/api/workspaces/{id}/links", routing::get(links))
        .route("/api/pages", routing::post(create))
        .route("/api/pages/{id}", routing::get(detail).patch(update).delete(delete_forever))
        .route("/api/pages/{id}/move", routing::post(move_page))
        .route("/api/pages/{id}/trash", routing::post(trash))
        .route("/api/pages/{id}/restore", routing::post(restore))
        .route("/api/pages/{id}/favorite", routing::put(favorite))
        .route("/api/pages/{id}/backlinks", routing::get(backlinks))
}

pub const MAX_TITLE: usize = 500;

fn check_title(title: &str) -> ApiResult<String> {
    let t = title.replace(['\n', '\r'], " ");
    if t.chars().count() > MAX_TITLE {
        return Err(AppError::bad_request("That title is too long"));
    }
    Ok(t)
}

fn check_icon(icon: Option<&str>) -> ApiResult<Option<String>> {
    match icon.map(str::trim).filter(|i| !i.is_empty()) {
        None => Ok(None),
        Some(i) if note_core::icons::is_valid_page_icon(i) => Ok(Some(i.to_owned())),
        Some(_) => Err(AppError::bad_request("Invalid icon")),
    }
}

/// Notifies everyone who may see the workspace's tree.
pub async fn notify_pages(st: &AppState, workspace: Id) {
    if let Ok(users) = st.db.run(move |c| access::audience(c, workspace)).await {
        st.hub.notify(users, Topic::Pages { workspace });
    }
}

/// The last live sibling's position, for appending.
fn last_position(conn: &Connection, workspace: Id, parent: Option<Id>) -> ApiResult<Option<String>> {
    let sql = match parent {
        Some(_) => "SELECT max(position) FROM pages WHERE parent_id = ?1 AND deleted_at IS NULL",
        None => "SELECT max(position) FROM pages WHERE workspace_id = ?1 AND parent_id IS NULL AND deleted_at IS NULL",
    };
    let key = parent.unwrap_or(workspace);
    Ok(conn.query_row(sql, [id_str(key)], |r| r.get(0))?)
}

/// The first live sibling's position, for prepending.
pub fn first_position(conn: &Connection, workspace: Id, parent: Option<Id>) -> ApiResult<Option<String>> {
    let sql = match parent {
        Some(_) => "SELECT min(position) FROM pages WHERE parent_id = ?1 AND deleted_at IS NULL",
        None => "SELECT min(position) FROM pages WHERE workspace_id = ?1 AND parent_id IS NULL AND deleted_at IS NULL",
    };
    let key = parent.unwrap_or(workspace);
    Ok(conn.query_row(sql, [id_str(key)], |r| r.get(0))?)
}

/// Inserts a page row with a fresh body and search entry.
#[allow(clippy::too_many_arguments)]
pub fn insert_page(
    tx: &Transaction,
    id: Id,
    workspace: Id,
    parent: Option<Id>,
    title: &str,
    icon: Option<&str>,
    position: &str,
    user: Id,
    body: Option<&[u8]>,
) -> ApiResult<()> {
    let now = db::now_ts();
    tx.execute(
        "INSERT INTO pages (id, workspace_id, parent_id, title, icon, position, created_by, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![id_str(id), id_str(workspace), parent.map(id_str), title, icon, position, id_str(user), now, now],
    )?;
    let state = match body {
        Some(b) => b.to_vec(),
        None => docs::initial_state(),
    };
    docs::store_state(tx, id, &state)?;
    search::index_page(tx, id, title, "")?;
    Ok(())
}

/// Who may create a page under `parent` (or at the top level).
fn check_create(conn: &Connection, user: &AuthUser, workspace: Id, parent: Option<Id>) -> ApiResult<()> {
    match parent {
        None => {
            let role = require_member(conn, workspace, user.id)?;
            if !role.can_edit() {
                return Err(AppError::no_permission());
            }
        }
        Some(p) => {
            require_edit(conn, user.id, &user.email, p)?;
            let (ws, deleted): (Id, Option<String>) =
                conn.query_row("SELECT workspace_id, deleted_at FROM pages WHERE id = ?", [id_str(p)], |r| Ok((db::get_id(r, "workspace_id")?, r.get(1)?)))?;
            if ws != workspace {
                return Err(AppError::bad_request("The parent page is in another workspace"));
            }
            if deleted.is_some() {
                return Err(AppError::bad_request("The parent page is in the trash"));
            }
        }
    }
    Ok(())
}

async fn tree(State(st): State<AppState>, user: AuthUser, Path(workspace): Path<Id>) -> ApiResult<Json<PageTree>> {
    let tree = st
        .db
        .run(move |c| {
            require_member(c, workspace, user.id)?;
            let pages = access::visible_pages(c, user.id, &user.email, workspace)?;
            let shares = access::relevant_shares(c, &user.email, &pages)?;
            let visible: std::collections::HashSet<Id> = pages.iter().map(|p| p.id).collect();
            let mut stmt = c.prepare("SELECT page_id FROM favorites WHERE user_id = ? ORDER BY created_at, rowid")?;
            let favorites: Vec<Id> = stmt
                .query_map([id_str(user.id)], |r| db::get_id(r, "page_id"))?
                .collect::<Result<Vec<_>, _>>()?
                .into_iter()
                .filter(|id| visible.contains(id))
                .collect();
            let mut sharer_names = HashMap::new();
            for s in shares.iter().filter(|s| s.email == user.email) {
                if let Some(by) = s.created_by
                    && !sharer_names.contains_key(&by)
                    && let Some(name) = optional(c.query_row("SELECT name, email FROM users WHERE id = ?", [id_str(by)], |r| {
                        let (n, e): (String, String) = (r.get(0)?, r.get(1)?);
                        Ok(if n.trim().is_empty() { e } else { n })
                    }))?
                {
                    sharer_names.insert(by, name);
                }
            }
            Ok(PageTree { pages, shares, favorites, sharer_names })
        })
        .await?;
    Ok(Json(tree))
}

async fn create(State(st): State<AppState>, user: AuthUser, Json(req): Json<CreatePage>) -> ApiResult<Json<Page>> {
    let title = check_title(&req.title)?;
    let icon = check_icon(req.icon.as_deref())?;
    if let Some(pos) = &req.position
        && key_between(Some(pos), None).is_err()
    {
        return Err(AppError::bad_request("Invalid position"));
    }
    let id = req.id.unwrap_or_else(Id::new_v4);
    let workspace = req.workspace_id;
    let parent = req.parent_id;
    let u = user.clone();
    let page = st
        .db
        .write(move |tx| {
            check_create(tx, &u, workspace, parent)?;
            let exists: i64 = tx.query_row("SELECT count(*) FROM pages WHERE id = ?", [id_str(id)], |r| r.get(0))?;
            if exists > 0 {
                return Err(AppError::conflict("A page with this id already exists"));
            }
            let position = match req.position {
                Some(p) => p,
                None => key_between_lenient(last_position(tx, workspace, parent)?.as_deref(), None),
            };
            insert_page(tx, id, workspace, parent, &title, icon.as_deref(), &position, u.id, None)?;
            load_page(tx, u.id, &u.email, id)
        })
        .await?;
    if req.add_block
        && let Some(parent) = parent
    {
        docs::add_subpage_block(&st, parent, id).await?;
    }
    notify_pages(&st, workspace).await;
    Ok(Json(page))
}

async fn detail(State(st): State<AppState>, user: AuthUser, Path(id): Path<Id>) -> ApiResult<Json<PageDetail>> {
    let detail = st
        .db
        .run(move |c| {
            let page = load_page(c, user.id, &user.email, id)?;
            // Ancestors the caller can see, root first.
            let nodes = access::chain(c, id)?;
            let mut ancestors = Vec::new();
            let mut cur = nodes.get(&id).and_then(|n| n.parent_id);
            let mut guard = 0;
            while let Some(pid) = cur {
                guard += 1;
                if guard > 1000 || page_access(c, user.id, &user.email, pid)?.is_none() {
                    break;
                }
                let crumb = c.query_row("SELECT id, title, icon FROM pages WHERE id = ?", [id_str(pid)], |r| {
                    Ok(Crumb { id: db::get_id(r, "id")?, title: r.get("title")?, icon: r.get("icon")? })
                })?;
                ancestors.push(crumb);
                cur = nodes.get(&pid).and_then(|n| n.parent_id);
            }
            ancestors.reverse();
            let workspace_role = role_of(c, page.workspace_id, user.id)?;
            Ok(PageDetail { page, ancestors, workspace_role })
        })
        .await?;
    Ok(Json(detail))
}

async fn update(State(st): State<AppState>, user: AuthUser, Path(id): Path<Id>, Json(req): Json<UpdatePage>) -> ApiResult<Json<Page>> {
    let title = req.title.as_deref().map(check_title).transpose()?;
    let icon = req.icon.as_ref().map(|i| check_icon(i.as_deref())).transpose()?;
    let page = st
        .db
        .write(move |tx| {
            require_edit(tx, user.id, &user.email, id)?;
            let now = db::now_ts();
            if let Some(title) = &title {
                tx.execute("UPDATE pages SET title = ?, updated_at = ? WHERE id = ?", params![title, now, id_str(id)])?;
                search::index_title(tx, id, title)?;
            }
            if let Some(icon) = icon {
                tx.execute("UPDATE pages SET icon = ?, updated_at = ? WHERE id = ?", params![icon, now, id_str(id)])?;
            }
            load_page(tx, user.id, &user.email, id)
        })
        .await?;
    notify_pages(&st, page.workspace_id).await;
    Ok(Json(page))
}

/// Where a page may move: editors stay inside the page shared with them,
/// owners move freely within the workspace, nobody makes a cycle.
fn check_move(tx: &Transaction, user: &AuthUser, id: Id, new_parent: Option<Id>, position_changed: bool) -> ApiResult<(Id, Option<Id>)> {
    let access = require_edit(tx, user.id, &user.email, id)?;
    let (workspace, old_parent): (Id, Option<Id>) = tx.query_row("SELECT workspace_id, parent_id FROM pages WHERE id = ?", [id_str(id)], |r| {
        Ok((db::get_id(r, "workspace_id")?, db::get_opt_id(r, "parent_id")?))
    })?;
    let moved = old_parent != new_parent;
    let denied = || AppError::forbidden("You can't move this page there");
    if access != Access::Full {
        let root = access::shared_root_of(tx, &user.email, id)?;
        if moved {
            let Some(target) = new_parent else { return Err(denied()) };
            if root.is_none()
                || root == Some(id)
                || access::shared_root_of(tx, &user.email, target)? != root
                || page_access(tx, user.id, &user.email, target)? == Some(Access::Full)
            {
                return Err(denied());
            }
        }
        if position_changed && (root.is_none() || root == Some(id)) {
            return Err(denied());
        }
    }
    match new_parent {
        Some(target) => {
            if target == id || access::subtree_ids(tx, id)?.contains(&target) {
                return Err(AppError::bad_request("A page can't move into itself"));
            }
            if page_access(tx, user.id, &user.email, target)?.is_none_or(|a| !a.can_edit()) {
                return Err(denied());
            }
            let (ws, deleted): (Id, Option<String>) =
                tx.query_row("SELECT workspace_id, deleted_at FROM pages WHERE id = ?", [id_str(target)], |r| Ok((db::get_id(r, "workspace_id")?, r.get(1)?)))?;
            if ws != workspace {
                return Err(AppError::bad_request("Pages can't move to another workspace"));
            }
            if deleted.is_some() {
                return Err(AppError::bad_request("That page is in the trash"));
            }
        }
        None if moved && !role_of(tx, workspace, user.id)?.is_some_and(|r| r.can_edit()) => return Err(denied()),
        None => {}
    }
    Ok((workspace, old_parent))
}

async fn move_page(State(st): State<AppState>, user: AuthUser, Path(id): Path<Id>, Json(req): Json<MovePage>) -> ApiResult<Json<Page>> {
    if key_between(Some(&req.position), None).is_err() {
        return Err(AppError::bad_request("Invalid position"));
    }
    let new_parent = req.parent_id;
    let (page, old_parent) = st
        .db
        .write(move |tx| {
            let current: String = tx.query_row("SELECT position FROM pages WHERE id = ?", [id_str(id)], |r| r.get(0)).map_err(|_| AppError::not_found("Page not found"))?;
            let (_, old_parent) = check_move(tx, &user, id, new_parent, current != req.position)?;
            tx.execute(
                "UPDATE pages SET parent_id = ?, position = ?, updated_at = ? WHERE id = ?",
                params![new_parent.map(id_str), req.position, db::now_ts(), id_str(id)],
            )?;
            Ok((load_page(tx, user.id, &user.email, id)?, old_parent))
        })
        .await?;
    if old_parent != new_parent {
        if let Some(old) = old_parent {
            docs::remove_subpage_block(&st, old, id).await?;
        }
        if let Some(new) = new_parent {
            docs::add_subpage_block(&st, new, id).await?;
        }
        // Access follows the new chain.
        let ids = st.db.run(move |c| access::subtree_ids(c, id)).await?;
        st.docs.recheck_pages(&st, &ids.into_iter().collect()).await;
    }
    notify_pages(&st, page.workspace_id).await;
    Ok(Json(page))
}

async fn trash(State(st): State<AppState>, user: AuthUser, Path(id): Path<Id>) -> ApiResult<Json<()>> {
    let (workspace, parent) = st
        .db
        .write(move |tx| {
            let access = require_edit(tx, user.id, &user.email, id)?;
            let subtree = access::subtree_ids(tx, id)?;
            // A page shared with this editor directly (or one they reach only through the
            // workspace) is its owner's to trash, also when it sits inside this one.
            if access != Access::Full {
                for page in &subtree {
                    if access::page_access(tx, user.id, &user.email, *page)? != Some(Access::Full)
                        && access::shared_root_of(tx, &user.email, *page)?.is_none_or(|root| root == *page)
                    {
                        return Err(AppError::forbidden("Only the owner can move this page to the trash"));
                    }
                }
            }
            let (ws, parent): (Id, Option<Id>) =
                tx.query_row("SELECT workspace_id, parent_id FROM pages WHERE id = ?", [id_str(id)], |r| Ok((db::get_id(r, "workspace_id")?, db::get_opt_id(r, "parent_id")?)))?;
            let now = db::now_ts();
            for page in subtree {
                tx.execute("UPDATE pages SET deleted_at = ? WHERE id = ? AND deleted_at IS NULL", params![now, id_str(page)])?;
            }
            Ok((ws, parent))
        })
        .await?;
    if let Some(parent) = parent {
        docs::remove_subpage_block(&st, parent, id).await?;
    }
    notify_pages(&st, workspace).await;
    Ok(Json(()))
}

async fn restore(State(st): State<AppState>, user: AuthUser, Path(id): Path<Id>, Json(opts): Json<Option<RestorePage>>) -> ApiResult<Json<Page>> {
    let keep_parent_body = opts.unwrap_or_default().keep_parent_body;
    let (page, parent, separately) = st
        .db
        .write(move |tx| {
            let access = require_edit(tx, user.id, &user.email, id)?;
            // As with the trash: the page shared with an editor is its owner's to restore.
            if access != Access::Full && access::shared_root_of(tx, &user.email, id)? == Some(id) {
                return Err(AppError::forbidden("Only the owner can restore this page"));
            }
            let (ws, parent): (Id, Option<Id>) =
                tx.query_row("SELECT workspace_id, parent_id FROM pages WHERE id = ?", [id_str(id)], |r| Ok((db::get_id(r, "workspace_id")?, db::get_opt_id(r, "parent_id")?)))?;
            let parent_trashed = match parent {
                Some(p) => tx.query_row("SELECT deleted_at IS NOT NULL FROM pages WHERE id = ?", [id_str(p)], |r| r.get::<_, bool>(0))?,
                None => false,
            };
            // A page whose parent is still in the trash goes to the top level, but only for
            // someone who may put it there.
            if parent_trashed && !(access == Access::Full && role_of(tx, ws, user.id)?.is_some_and(|r| r.can_edit())) {
                return Err(AppError::bad_request("Restore the parent page first"));
            }
            let subtree = access::subtree_ids(tx, id)?;
            // Sub-pages trashed on their own before (their blocks left their parents then).
            let trashed_at: Option<String> = tx.query_row("SELECT deleted_at FROM pages WHERE id = ?", [id_str(id)], |r| r.get(0))?;
            let mut separately = Vec::new();
            for page in subtree.iter().filter(|p| **p != id) {
                let (at, parent): (Option<String>, Option<Id>) =
                    tx.query_row("SELECT deleted_at, parent_id FROM pages WHERE id = ?", [id_str(*page)], |r| Ok((r.get(0)?, db::get_opt_id(r, "parent_id")?)))?;
                if let Some(parent) = parent
                    && at.is_some()
                    && at != trashed_at
                {
                    separately.push((parent, *page));
                }
            }
            for page in &subtree {
                // Restoring never collides with the same person's live daily note or root.
                tx.execute(
                    "UPDATE pages SET daily_date = NULL WHERE id = ? AND deleted_at IS NOT NULL AND daily_date IS NOT NULL AND EXISTS (
                       SELECT 1 FROM pages live WHERE live.workspace_id = pages.workspace_id AND live.created_by IS pages.created_by
                       AND live.daily_date = pages.daily_date AND live.deleted_at IS NULL)",
                    [id_str(*page)],
                )?;
                tx.execute(
                    "UPDATE pages SET daily_root = 0 WHERE id = ? AND deleted_at IS NOT NULL AND daily_root = 1 AND EXISTS (
                       SELECT 1 FROM pages live WHERE live.workspace_id = pages.workspace_id AND live.created_by IS pages.created_by
                       AND live.daily_root = 1 AND live.deleted_at IS NULL)",
                    [id_str(*page)],
                )?;
                tx.execute("UPDATE pages SET deleted_at = NULL WHERE id = ?", [id_str(*page)])?;
            }
            let parent = if parent_trashed {
                let pos = key_between_lenient(last_position(tx, ws, None)?.as_deref(), None);
                tx.execute("UPDATE pages SET parent_id = NULL, position = ? WHERE id = ?", params![pos, id_str(id)])?;
                None
            } else {
                parent
            };
            Ok((load_page(tx, user.id, &user.email, id)?, parent, separately))
        })
        .await?;
    if let Some(parent) = parent.filter(|_| !keep_parent_body) {
        docs::add_subpage_block(&st, parent, id).await?;
    }
    for (parent, child) in separately {
        docs::add_subpage_block(&st, parent, child).await?;
    }
    notify_pages(&st, page.workspace_id).await;
    Ok(Json(page))
}

async fn delete_forever(State(st): State<AppState>, user: AuthUser, Path(id): Path<Id>) -> ApiResult<Json<()>> {
    let (workspace, ids, files) = st
        .db
        .write(move |tx| {
            require_full(tx, user.id, &user.email, id)?;
            let (ws, deleted): (Id, Option<String>) =
                tx.query_row("SELECT workspace_id, deleted_at FROM pages WHERE id = ?", [id_str(id)], |r| Ok((db::get_id(r, "workspace_id")?, r.get(1)?)))?;
            if deleted.is_none() {
                return Err(AppError::bad_request("Move the page to the trash first"));
            }
            let ids = access::subtree_ids(tx, id)?;
            let mut files = Vec::new();
            for page in &ids {
                let mut stmt = tx.prepare("SELECT path FROM assets WHERE page_id = ?")?;
                let paths: Vec<String> = stmt.query_map([id_str(*page)], |r| r.get(0))?.collect::<Result<_, _>>()?;
                files.extend(paths);
                tx.execute("DELETE FROM assets WHERE page_id = ?", [id_str(*page)])?;
                search::remove_page(tx, *page)?;
            }
            tx.execute("DELETE FROM pages WHERE id = ?", [id_str(id)])?;
            Ok((ws, ids, files))
        })
        .await?;
    for page in ids {
        st.docs.close(page, "This page was deleted");
    }
    crate::assets::remove_files(&st, files).await;
    notify_pages(&st, workspace).await;
    Ok(Json(()))
}

async fn favorite(State(st): State<AppState>, user: AuthUser, Path(id): Path<Id>, Json(req): Json<SetFavorite>) -> ApiResult<Json<()>> {
    let uid = user.id;
    st.db
        .write(move |tx| {
            require_view(tx, user.id, &user.email, id)?;
            if req.favorite {
                tx.execute(
                    "INSERT OR IGNORE INTO favorites (user_id, page_id, created_at) VALUES (?, ?, ?)",
                    params![id_str(user.id), id_str(id), db::now_ts()],
                )?;
            } else {
                tx.execute("DELETE FROM favorites WHERE user_id = ? AND page_id = ?", params![id_str(user.id), id_str(id)])?;
            }
            Ok(())
        })
        .await?;
    st.hub.notify([uid], Topic::Favorites);
    Ok(Json(()))
}

async fn backlinks(State(st): State<AppState>, user: AuthUser, Path(id): Path<Id>) -> ApiResult<Json<Vec<Crumb>>> {
    let list = st
        .db
        .run(move |c| {
            require_view(c, user.id, &user.email, id)?;
            let mut stmt = c.prepare(
                "SELECT p.id, p.title, p.icon FROM page_links l JOIN pages p ON p.id = l.source_id
                 WHERE l.target_id = ? AND p.deleted_at IS NULL ORDER BY lower(p.title), p.id",
            )?;
            let rows: Vec<Crumb> = stmt
                .query_map([id_str(id)], |r| Ok(Crumb { id: db::get_id(r, "id")?, title: r.get("title")?, icon: r.get("icon")? }))?
                .collect::<Result<_, _>>()?;
            let mut out = Vec::new();
            for crumb in rows {
                if page_access(c, user.id, &user.email, crumb.id)?.is_some() {
                    out.push(crumb);
                }
            }
            Ok(out)
        })
        .await?;
    Ok(Json(list))
}

/// `[[links]]` between pages the caller can see (for the graph).
async fn links(State(st): State<AppState>, user: AuthUser, Path(workspace): Path<Id>) -> ApiResult<Json<Vec<PageLink>>> {
    let list = st
        .db
        .run(move |c| {
            require_member(c, workspace, user.id)?;
            // Live pages the caller sees here (shared ones from elsewhere included), and the
            // links between them, looked up by source (the table's key).
            let live: Vec<Id> = access::visible_pages(c, user.id, &user.email, workspace)?.into_iter().filter(|p| p.deleted_at.is_none()).map(|p| p.id).collect();
            let visible: std::collections::HashSet<Id> = live.iter().copied().collect();
            let mut stmt = c.prepare_cached("SELECT target_id FROM page_links WHERE source_id = ?")?;
            let mut links = Vec::new();
            for source in live {
                for target in stmt.query_map([id_str(source)], |r| db::get_id(r, "target_id"))? {
                    let target = target?;
                    if visible.contains(&target) {
                        links.push(PageLink { source, target });
                    }
                }
            }
            Ok(links)
        })
        .await?;
    Ok(Json(list))
}

/// A page row as the caller sees it (used by other modules after their own checks).
pub fn page_row(conn: &Connection, id: Id, access: Access) -> ApiResult<Page> {
    Ok(conn.query_row(&format!("SELECT {PAGE_COLS} FROM pages WHERE id = ?"), [id_str(id)], |r| access::page_from_row(r, access))?)
}
