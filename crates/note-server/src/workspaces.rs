//! Workspaces, members and invite links.

use axum::extract::{Path, State};
use axum::{Json, Router, routing};
use base64::Engine as _;
use chrono::Duration;
use note_core::api::{CreateInvite, CreateWorkspace, Id, Invite, InvitePreview, InviteStatus, Member, Role, Topic, UpdateMember, UpdateWorkspace, Workspace};
use rusqlite::{Connection, Transaction, params};

use crate::AppState;
use crate::auth::{AuthUser, normalize_email, user_from_row};
use crate::db::{self, id_str, optional};
use crate::error::{ApiResult, AppError};
use crate::seed;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/workspaces", routing::get(list).post(create))
        .route("/api/workspaces/{id}", routing::patch(update).delete(delete))
        .route("/api/workspaces/{id}/members", routing::get(members))
        .route("/api/workspaces/{id}/members/{user}", routing::patch(update_member).delete(remove_member))
        .route("/api/workspaces/{id}/invites", routing::get(list_invites).post(create_invite))
        .route("/api/workspaces/{id}/invites/{invite}", routing::delete(revoke_invite))
        .route("/api/invites/{token}", routing::get(preview_invite))
        .route("/api/invites/{token}/accept", routing::post(accept_invite))
}

/// How long an invite link works.
const INVITE_DAYS: i64 = 7;

pub fn role_of(conn: &Connection, workspace: Id, user: Id) -> ApiResult<Option<Role>> {
    let role: Option<String> = optional(conn.query_row(
        "SELECT role FROM workspace_members WHERE workspace_id = ? AND user_id = ?",
        params![id_str(workspace), id_str(user)],
        |r| r.get(0),
    ))?;
    Ok(role.and_then(|r| Role::parse(&r)))
}

/// The caller's role, or 404 for non-members (who must not learn the workspace exists).
pub fn require_member(conn: &Connection, workspace: Id, user: Id) -> ApiResult<Role> {
    role_of(conn, workspace, user)?.ok_or_else(|| AppError::not_found("Workspace not found"))
}

pub fn require_editor(conn: &Connection, workspace: Id, user: Id) -> ApiResult<Role> {
    let role = require_member(conn, workspace, user)?;
    if !role.can_edit() {
        return Err(AppError::no_permission());
    }
    Ok(role)
}

pub fn require_owner(conn: &Connection, workspace: Id, user: Id) -> ApiResult<()> {
    if require_member(conn, workspace, user)? != Role::Owner {
        return Err(AppError::forbidden("Only workspace owners can do that"));
    }
    Ok(())
}

pub fn member_ids(conn: &Connection, workspace: Id) -> ApiResult<Vec<Id>> {
    let mut stmt = conn.prepare("SELECT user_id FROM workspace_members WHERE workspace_id = ?")?;
    let ids = stmt.query_map([id_str(workspace)], |r| db::get_id(r, "user_id"))?.collect::<Result<_, _>>()?;
    Ok(ids)
}

/// Everyone who shares a workspace with `user`.
pub fn peers_of(conn: &Connection, user: Id) -> ApiResult<Vec<Id>> {
    let mut stmt = conn.prepare(
        "SELECT DISTINCT m.user_id FROM workspace_members m
         JOIN workspace_members me ON me.workspace_id = m.workspace_id
         WHERE me.user_id = ? AND m.user_id <> ?",
    )?;
    let ids = stmt.query_map(params![id_str(user), id_str(user)], |r| db::get_id(r, "user_id"))?.collect::<Result<_, _>>()?;
    Ok(ids)
}

pub fn list_for_user(conn: &Connection, user: Id) -> ApiResult<Vec<Workspace>> {
    let mut stmt = conn.prepare(
        "SELECT w.id, w.name, w.icon, m.role FROM workspaces w
         JOIN workspace_members m ON m.workspace_id = w.id
         WHERE m.user_id = ? ORDER BY w.created_at, w.id",
    )?;
    let list = stmt
        .query_map([id_str(user)], |r| {
            let role: String = r.get("role")?;
            Ok(Workspace { id: db::get_id(r, "id")?, name: r.get("name")?, icon: r.get("icon")?, role: Role::parse(&role).unwrap_or(Role::Viewer) })
        })?
        .collect::<Result<_, _>>()?;
    Ok(list)
}

fn load_workspace(conn: &Connection, id: Id, user: Id) -> ApiResult<Workspace> {
    list_for_user(conn, user)?.into_iter().find(|w| w.id == id).ok_or_else(|| AppError::not_found("Workspace not found"))
}

fn check_name(name: &str) -> ApiResult<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(AppError::bad_request("Workspace name is required"));
    }
    if name.chars().count() > 100 {
        return Err(AppError::bad_request("Workspace name is too long"));
    }
    Ok(name.to_owned())
}

fn check_icon(icon: Option<&str>) -> ApiResult<Option<String>> {
    match icon.map(str::trim).filter(|i| !i.is_empty()) {
        Some(i) if i.chars().count() > 64 => Err(AppError::bad_request("Invalid icon")),
        other => Ok(other.map(str::to_owned)),
    }
}

/// Creates a workspace owned by `user`, with the default foods. A personal workspace (made
/// at sign-up) also gets a getting-started page.
pub fn create_workspace(tx: &Transaction, user: Id, name: &str, icon: Option<&str>, personal: bool) -> ApiResult<Id> {
    let id = Id::new_v4();
    let now = db::now_ts();
    tx.execute(
        "INSERT INTO workspaces (id, name, icon, created_by, created_at) VALUES (?, ?, ?, ?, ?)",
        params![id_str(id), name, icon, id_str(user), now],
    )?;
    tx.execute(
        "INSERT INTO workspace_members (workspace_id, user_id, role, created_at) VALUES (?, ?, 'owner', ?)",
        params![id_str(id), id_str(user), now],
    )?;
    seed::seed_workspace(tx, id, user, personal)?;
    Ok(id)
}

async fn list(State(st): State<AppState>, user: AuthUser) -> ApiResult<Json<Vec<Workspace>>> {
    Ok(Json(st.db.run(move |c| list_for_user(c, user.id)).await?))
}

async fn create(State(st): State<AppState>, user: AuthUser, Json(req): Json<CreateWorkspace>) -> ApiResult<Json<Workspace>> {
    let name = check_name(&req.name)?;
    let icon = check_icon(req.icon.as_deref())?;
    let ws = st
        .db
        .write(move |tx| {
            let id = create_workspace(tx, user.id, &name, icon.as_deref(), false)?;
            load_workspace(tx, id, user.id)
        })
        .await?;
    st.hub.notify([user.id], Topic::Workspaces);
    Ok(Json(ws))
}

async fn update(State(st): State<AppState>, user: AuthUser, Path(id): Path<Id>, Json(req): Json<UpdateWorkspace>) -> ApiResult<Json<Workspace>> {
    let name = req.name.as_deref().map(check_name).transpose()?;
    let icon = req.icon.as_ref().map(|i| check_icon(i.as_deref())).transpose()?;
    let (ws, members) = st
        .db
        .write(move |tx| {
            require_owner(tx, id, user.id)?;
            if let Some(name) = name {
                tx.execute("UPDATE workspaces SET name = ? WHERE id = ?", params![name, id_str(id)])?;
            }
            if let Some(icon) = icon {
                tx.execute("UPDATE workspaces SET icon = ? WHERE id = ?", params![icon, id_str(id)])?;
            }
            Ok((load_workspace(tx, id, user.id)?, member_ids(tx, id)?))
        })
        .await?;
    st.hub.notify(members, Topic::Workspaces);
    Ok(Json(ws))
}

async fn delete(State(st): State<AppState>, user: AuthUser, Path(id): Path<Id>) -> ApiResult<Json<()>> {
    let (members, files, pages) = st
        .db
        .write(move |tx| {
            require_owner(tx, id, user.id)?;
            let members = member_ids(tx, id)?;
            let mut stmt = tx.prepare("SELECT path FROM assets WHERE workspace_id = ?")?;
            let files: Vec<String> = stmt.query_map([id_str(id)], |r| r.get(0))?.collect::<Result<_, _>>()?;
            let mut stmt = tx.prepare("SELECT id FROM pages WHERE workspace_id = ?")?;
            let pages: Vec<Id> = stmt.query_map([id_str(id)], |r| db::get_id(r, "id"))?.collect::<Result<_, _>>()?;
            // The search index has no foreign keys: its copy of the text goes by hand.
            for page in &pages {
                crate::search::remove_page(tx, *page)?;
            }
            tx.execute("DELETE FROM workspaces WHERE id = ?", [id_str(id)])?;
            Ok((members, files, pages))
        })
        .await?;
    for page in pages {
        st.docs.close(page, "This page was deleted");
    }
    crate::assets::remove_files(&st, files).await;
    st.hub.notify(members, Topic::Workspaces);
    Ok(Json(()))
}

async fn members(State(st): State<AppState>, user: AuthUser, Path(id): Path<Id>) -> ApiResult<Json<Vec<Member>>> {
    let list = st
        .db
        .run(move |c| {
            require_member(c, id, user.id)?;
            let mut stmt = c.prepare(
                "SELECT u.id, u.email, u.name, u.avatar, m.role, m.created_at FROM workspace_members m
                 JOIN users u ON u.id = m.user_id WHERE m.workspace_id = ?
                 ORDER BY CASE m.role WHEN 'owner' THEN 0 WHEN 'editor' THEN 1 ELSE 2 END, lower(u.name), u.email",
            )?;
            let rows = stmt
                .query_map([id_str(id)], |r| {
                    let role: String = r.get("role")?;
                    Ok(Member { user: user_from_row(r)?, role: Role::parse(&role).unwrap_or(Role::Viewer), joined_at: db::get_ts(r, "created_at")? })
                })?
                .collect::<Result<_, _>>()?;
            Ok(rows)
        })
        .await?;
    Ok(Json(list))
}

/// Refuses to leave a workspace without an owner.
fn ensure_other_owner(tx: &Transaction, workspace: Id, leaving: Id) -> ApiResult<()> {
    let others: i64 = tx.query_row(
        "SELECT count(*) FROM workspace_members WHERE workspace_id = ? AND role = 'owner' AND user_id <> ?",
        params![id_str(workspace), id_str(leaving)],
        |r| r.get(0),
    )?;
    if others == 0 {
        return Err(AppError::bad_request("A workspace must keep at least one owner"));
    }
    Ok(())
}

async fn update_member(State(st): State<AppState>, user: AuthUser, Path((id, member)): Path<(Id, Id)>, Json(req): Json<UpdateMember>) -> ApiResult<Json<()>> {
    let members = st
        .db
        .write(move |tx| {
            require_owner(tx, id, user.id)?;
            let current = role_of(tx, id, member)?.ok_or_else(|| AppError::not_found("Member not found"))?;
            if current == Role::Owner && req.role != Role::Owner {
                ensure_other_owner(tx, id, member)?;
            }
            tx.execute(
                "UPDATE workspace_members SET role = ? WHERE workspace_id = ? AND user_id = ?",
                params![req.role.as_str(), id_str(id), id_str(member)],
            )?;
            member_ids(tx, id)
        })
        .await?;
    st.hub.notify(members.iter().copied(), Topic::Members { workspace: id });
    st.hub.notify([member], Topic::Workspaces);
    // Owners own the creator-less pages: their open pages re-check access.
    st.docs.recheck_user(&st, member).await;
    Ok(Json(()))
}

async fn remove_member(State(st): State<AppState>, user: AuthUser, Path((id, member)): Path<(Id, Id)>) -> ApiResult<Json<()>> {
    let members = st
        .db
        .write(move |tx| {
            let my_role = require_member(tx, id, user.id)?;
            if member != user.id && my_role != Role::Owner {
                return Err(AppError::forbidden("Only workspace owners can remove members"));
            }
            let role = role_of(tx, id, member)?.ok_or_else(|| AppError::not_found("Member not found"))?;
            if role == Role::Owner {
                ensure_other_owner(tx, id, member)?;
            }
            tx.execute("DELETE FROM workspace_members WHERE workspace_id = ? AND user_id = ?", params![id_str(id), id_str(member)])?;
            member_ids(tx, id)
        })
        .await?;
    st.hub.notify(members.iter().copied(), Topic::Members { workspace: id });
    st.hub.notify([member], Topic::Workspaces);
    // Their open pages of this workspace re-check access.
    st.docs.recheck_user(&st, member).await;
    Ok(Json(()))
}

fn invite_from_row(r: &rusqlite::Row) -> rusqlite::Result<Invite> {
    let role: String = r.get("role")?;
    Ok(Invite {
        id: db::get_id(r, "id")?,
        token: r.get("token")?,
        role: Role::parse(&role).unwrap_or(Role::Viewer),
        email: r.get("email")?,
        created_at: db::get_ts(r, "created_at")?,
        expires_at: db::get_ts(r, "expires_at")?,
        accepted_at: db::get_opt_ts(r, "accepted_at")?,
        revoked_at: db::get_opt_ts(r, "revoked_at")?,
    })
}

async fn list_invites(State(st): State<AppState>, user: AuthUser, Path(id): Path<Id>) -> ApiResult<Json<Vec<Invite>>> {
    let list = st
        .db
        .run(move |c| {
            require_owner(c, id, user.id)?;
            let mut stmt = c.prepare("SELECT * FROM workspace_invites WHERE workspace_id = ? ORDER BY created_at DESC")?;
            let rows = stmt.query_map([id_str(id)], invite_from_row)?.collect::<Result<_, _>>()?;
            Ok(rows)
        })
        .await?;
    Ok(Json(list))
}

async fn create_invite(State(st): State<AppState>, user: AuthUser, Path(id): Path<Id>, Json(req): Json<CreateInvite>) -> ApiResult<Json<Invite>> {
    if req.role == Role::Owner {
        return Err(AppError::bad_request("Invites are for editors or viewers"));
    }
    let email = req.email.as_deref().map(str::trim).filter(|e| !e.is_empty()).map(normalize_email).transpose()?;
    let (invite, members) = st
        .db
        .write(move |tx| {
            require_owner(tx, id, user.id)?;
            let invite_id = Id::new_v4();
            let token = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>());
            let now = db::now();
            tx.execute(
                "INSERT INTO workspace_invites (id, workspace_id, token, role, email, created_by, expires_at, created_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    id_str(invite_id),
                    id_str(id),
                    token,
                    req.role.as_str(),
                    email,
                    id_str(user.id),
                    db::ts(now + Duration::days(INVITE_DAYS)),
                    db::ts(now)
                ],
            )?;
            Ok((tx.query_row("SELECT * FROM workspace_invites WHERE id = ?", [id_str(invite_id)], invite_from_row)?, member_ids(tx, id)?))
        })
        .await?;
    // Every owner's invite list (as when revoking).
    st.hub.notify(members, Topic::Invites { workspace: id });
    Ok(Json(invite))
}

async fn revoke_invite(State(st): State<AppState>, user: AuthUser, Path((id, invite)): Path<(Id, Id)>) -> ApiResult<Json<()>> {
    let owners = st
        .db
        .write(move |tx| {
            require_owner(tx, id, user.id)?;
            tx.execute(
                "UPDATE workspace_invites SET revoked_at = ? WHERE id = ? AND workspace_id = ? AND revoked_at IS NULL",
                params![db::now_ts(), id_str(invite), id_str(id)],
            )?;
            member_ids(tx, id)
        })
        .await?;
    st.hub.notify(owners, Topic::Invites { workspace: id });
    Ok(Json(()))
}

struct InviteRow {
    id: Id,
    workspace_id: Id,
    role: Role,
    email: Option<String>,
    status: InviteStatus,
}

fn find_invite(conn: &Connection, token: &str) -> ApiResult<InviteRow> {
    optional(conn.query_row("SELECT * FROM workspace_invites WHERE token = ?", [token], |r| {
        let inv = invite_from_row(r)?;
        let status = if inv.revoked_at.is_some() {
            InviteStatus::Revoked
        } else if inv.accepted_at.is_some() {
            InviteStatus::Accepted
        } else if inv.expires_at <= db::now() {
            InviteStatus::Expired
        } else {
            InviteStatus::Ok
        };
        Ok(InviteRow { id: inv.id, workspace_id: db::get_id(r, "workspace_id")?, role: inv.role, email: inv.email, status })
    }))?
    .ok_or_else(|| AppError::not_found("This invite link isn't valid"))
}

/// Whether `token` is a usable invite for `email` (it lets them sign up where sign-up is
/// otherwise closed).
pub fn invite_admits(conn: &Connection, token: &str, email: &str) -> ApiResult<bool> {
    Ok(match find_invite(conn, token) {
        Ok(inv) => inv.status == InviteStatus::Ok && inv.email.as_deref().is_none_or(|e| e == email),
        Err(_) => false,
    })
}

/// Lets someone see which workspace a link is for before signing in.
async fn preview_invite(State(st): State<AppState>, Path(token): Path<String>) -> ApiResult<Json<InvitePreview>> {
    let preview = st
        .db
        .run(move |c| {
            let inv = find_invite(c, &token)?;
            let (name, icon): (String, Option<String>) =
                c.query_row("SELECT name, icon FROM workspaces WHERE id = ?", [id_str(inv.workspace_id)], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(InvitePreview { workspace_name: name, workspace_icon: icon, role: inv.role, status: inv.status })
        })
        .await?;
    Ok(Json(preview))
}

async fn accept_invite(State(st): State<AppState>, user: AuthUser, Path(token): Path<String>) -> ApiResult<Json<Workspace>> {
    let (ws, members) = st
        .db
        .write(move |tx| {
            let inv = find_invite(tx, &token)?;
            match inv.status {
                InviteStatus::Ok => {}
                InviteStatus::Revoked => return Err(AppError::bad_request("This invite was revoked")),
                InviteStatus::Accepted => return Err(AppError::bad_request("This invite was already used")),
                InviteStatus::Expired => return Err(AppError::bad_request("This invite has expired")),
            }
            if let Some(email) = &inv.email
                && *email != user.email
            {
                return Err(AppError::forbidden(format!("This invite is for {email}")));
            }
            match role_of(tx, inv.workspace_id, user.id)? {
                None => {
                    tx.execute(
                        "INSERT INTO workspace_members (workspace_id, user_id, role, created_at) VALUES (?, ?, ?, ?)",
                        params![id_str(inv.workspace_id), id_str(user.id), inv.role.as_str(), db::now_ts()],
                    )?;
                }
                // Keep the higher role: an invite only ever upgrades.
                Some(Role::Viewer) if inv.role == Role::Editor => {
                    tx.execute(
                        "UPDATE workspace_members SET role = 'editor' WHERE workspace_id = ? AND user_id = ?",
                        params![id_str(inv.workspace_id), id_str(user.id)],
                    )?;
                }
                Some(_) => {}
            }
            tx.execute(
                "UPDATE workspace_invites SET accepted_by = ?, accepted_at = ? WHERE id = ?",
                params![id_str(user.id), db::now_ts(), id_str(inv.id)],
            )?;
            Ok((load_workspace(tx, inv.workspace_id, user.id)?, member_ids(tx, inv.workspace_id)?))
        })
        .await?;
    st.hub.notify(members.iter().copied(), Topic::Members { workspace: ws.id });
    st.hub.notify(members.iter().copied(), Topic::Invites { workspace: ws.id });
    st.hub.notify([user.id], Topic::Workspaces);
    Ok(Json(ws))
}
