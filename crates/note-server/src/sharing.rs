//! Sharing pages by email (spec: page sharing). Shares cover the page's whole subtree,
//! including sub-pages added later, and work before the person has an account.

use std::collections::HashSet;

use axum::extract::{Path, State};
use axum::{Json, Router, routing};
use note_core::api::{Access, Id, InheritedShare, MAX_SHARES_PER_PAGE, ShareEntry, ShareList, SharePage, ShareRole, Topic, User};
use rusqlite::{Connection, params};

use crate::AppState;
use crate::access::{self, require_full, require_view};
use crate::auth::{AuthUser, normalize_email, user_from_row};
use crate::db::{self, id_str, optional};
use crate::error::{ApiResult, AppError};
use crate::pages::notify_pages;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/pages/{id}/shares", routing::get(list).put(share))
        .route("/api/pages/{id}/shares/{email}", routing::delete(unshare))
}

fn user_by_email(conn: &Connection, email: &str) -> ApiResult<Option<User>> {
    optional(conn.query_row("SELECT id, email, name, avatar FROM users WHERE email = ?", [email], user_from_row))
}

fn share_rows(conn: &Connection, page: Id) -> ApiResult<Vec<(String, ShareRole)>> {
    let mut stmt = conn.prepare("SELECT email, role FROM page_shares WHERE page_id = ? ORDER BY created_at, email")?;
    let rows = stmt
        .query_map([id_str(page)], |r| {
            let role: String = r.get(1)?;
            Ok((r.get(0)?, ShareRole::parse(&role).unwrap_or(ShareRole::Viewer)))
        })?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

fn build_list(conn: &Connection, user: &AuthUser, page: Id) -> ApiResult<ShareList> {
    let access = require_view(conn, user.id, &user.email, page)?;
    let nodes = access::chain(conn, page)?;
    // Walk up from the page; the top-most creator owns the tree.
    let mut chain = Vec::new();
    let mut cur = Some(page);
    while let Some(id) = cur {
        let Some(node) = nodes.get(&id) else { break };
        if chain.contains(&id) || chain.len() > 1000 {
            break;
        }
        chain.push(id);
        cur = node.parent_id;
    }
    let owner_id = chain.iter().rev().find_map(|id| nodes.get(id).and_then(|n| n.created_by));
    let owner = match owner_id {
        Some(id) => optional(conn.query_row("SELECT id, email, name, avatar FROM users WHERE id = ?", [id_str(id)], user_from_row))?,
        None => None,
    };

    let mut direct = Vec::new();
    for (email, role) in share_rows(conn, page)? {
        let name = user_by_email(conn, &email)?.map(|u| u.name).filter(|n| !n.trim().is_empty());
        direct.push(ShareEntry { email, role, name });
    }
    let mut inherited = Vec::new();
    for ancestor in chain.iter().skip(1) {
        let title: String = conn.query_row("SELECT title FROM pages WHERE id = ?", [id_str(*ancestor)], |r| r.get(0))?;
        for (email, role) in share_rows(conn, *ancestor)? {
            inherited.push(InheritedShare { page_id: *ancestor, page_title: title.clone(), email, role });
        }
    }
    Ok(ShareList { owner, direct, inherited, can_manage: access == Access::Full })
}

async fn list(State(st): State<AppState>, user: AuthUser, Path(page): Path<Id>) -> ApiResult<Json<ShareList>> {
    Ok(Json(st.db.run(move |c| build_list(c, &user, page)).await?))
}

/// Tells everyone whose view of the page changed, and re-checks open editors.
async fn after_change(st: &AppState, page: Id, email: &str) {
    let email = email.to_owned();
    let Ok((workspace, sharee, subtree)) = st
        .db
        .run(move |c| {
            let ws: Id = c.query_row("SELECT workspace_id FROM pages WHERE id = ?", [id_str(page)], |r| db::get_id(r, "workspace_id"))?;
            let sharee = user_by_email(c, &email)?.map(|u| u.id);
            Ok((ws, sharee, access::subtree_ids(c, page)?))
        })
        .await
    else {
        return;
    };
    if let Ok(users) = st.db.run(move |c| access::audience(c, workspace)).await {
        st.hub.notify(users.iter().copied().chain(sharee), Topic::Shares);
    }
    notify_pages(st, workspace).await;
    st.docs.recheck_pages(st, &subtree.into_iter().collect::<HashSet<_>>()).await;
}

async fn share(State(st): State<AppState>, user: AuthUser, Path(page): Path<Id>, Json(req): Json<SharePage>) -> ApiResult<Json<ShareList>> {
    let email = normalize_email(&req.email)?;
    if email == user.email {
        return Err(AppError::bad_request("You can't share a page with yourself"));
    }
    let e = email.clone();
    let u = user.clone();
    let list = st
        .db
        .write(move |tx| {
            require_full(tx, u.id, &u.email, page)?;
            let exists: i64 = tx.query_row("SELECT count(*) FROM page_shares WHERE page_id = ? AND email = ?", params![id_str(page), e], |r| r.get(0))?;
            if exists == 0 {
                let count: i64 = tx.query_row("SELECT count(*) FROM page_shares WHERE page_id = ?", [id_str(page)], |r| r.get(0))?;
                if count as usize >= MAX_SHARES_PER_PAGE {
                    return Err(AppError::bad_request(format!("This page is shared with the maximum of {MAX_SHARES_PER_PAGE} people")));
                }
                tx.execute(
                    "INSERT INTO page_shares (page_id, email, role, created_by, created_at) VALUES (?, ?, ?, ?, ?)",
                    params![id_str(page), e, req.role.as_str(), id_str(u.id), db::now_ts()],
                )?;
            } else {
                tx.execute("UPDATE page_shares SET role = ? WHERE page_id = ? AND email = ?", params![req.role.as_str(), id_str(page), e])?;
            }
            build_list(tx, &u, page)
        })
        .await?;
    after_change(&st, page, &email).await;
    Ok(Json(list))
}

async fn unshare(State(st): State<AppState>, user: AuthUser, Path((page, email)): Path<(Id, String)>) -> ApiResult<Json<ShareList>> {
    let email = email.trim().to_lowercase();
    let e = email.clone();
    let u = user.clone();
    let list = st
        .db
        .write(move |tx| {
            require_full(tx, u.id, &u.email, page)?;
            tx.execute("DELETE FROM page_shares WHERE page_id = ? AND email = ?", params![id_str(page), e])?;
            build_list(tx, &u, page)
        })
        .await?;
    after_change(&st, page, &email).await;
    Ok(Json(list))
}
