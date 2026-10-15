//! Calendar events and daily notes (spec: calendar, graph and health §3.1, §4.1).

use axum::extract::{Path, Query, State};
use axum::{Json, Router, routing};
use chrono::NaiveDate;
use note_core::api::{CalendarEvent, DailyNote, EventColor, EventInput, EventRange, Id, OpenDailyNote, Topic};
use note_core::position::key_between_lenient;
use rusqlite::{Connection, Transaction, params};

use crate::AppState;
use crate::auth::AuthUser;
use crate::db::{self, date_str, id_str, optional};
use crate::docs;
use crate::error::{ApiResult, AppError};
use crate::pages::{first_position, insert_page, notify_pages};
use crate::workspaces::{member_ids, require_editor, require_member, role_of};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/workspaces/{id}/events", routing::get(list).post(create))
        .route("/api/events/{id}", routing::patch(update).delete(delete))
        .route("/api/workspaces/{id}/daily-notes", routing::post(open_daily_note))
}

const EVENT_COLS: &str = "id, workspace_id, title, all_day, starts_at, ends_at, start_date, end_date, page_id, color, created_by";

fn event_from_row(r: &rusqlite::Row) -> rusqlite::Result<CalendarEvent> {
    let color: String = r.get("color")?;
    Ok(CalendarEvent {
        id: db::get_id(r, "id")?,
        workspace_id: db::get_id(r, "workspace_id")?,
        title: r.get("title")?,
        all_day: r.get::<_, i64>("all_day")? != 0,
        starts_at: db::get_opt_ts(r, "starts_at")?,
        ends_at: db::get_opt_ts(r, "ends_at")?,
        start_date: db::get_opt_date(r, "start_date")?,
        end_date: db::get_opt_date(r, "end_date")?,
        page_id: db::get_opt_id(r, "page_id")?,
        color: EventColor::parse(&color).unwrap_or_default(),
        created_by: db::get_opt_id(r, "created_by")?,
    })
}

/// Every event of a workspace (for the export).
pub fn all_events(conn: &Connection, workspace: Id) -> ApiResult<Vec<CalendarEvent>> {
    let mut stmt = conn.prepare(&format!("SELECT {EVENT_COLS} FROM calendar_events WHERE workspace_id = ?"))?;
    let rows = stmt.query_map([id_str(workspace)], event_from_row)?.collect::<Result<_, _>>()?;
    Ok(rows)
}

fn validate(input: &EventInput) -> ApiResult<EventInput> {
    note_core::calendar::validate_event(input).map_err(AppError::bad_request)
}

/// A linked page must be in the same workspace.
fn check_page(conn: &Connection, workspace: Id, page: Option<Id>) -> ApiResult<()> {
    if let Some(page) = page {
        let ok: i64 = conn.query_row(
            "SELECT count(*) FROM pages WHERE id = ? AND workspace_id = ?",
            params![id_str(page), id_str(workspace)],
            |r| r.get(0),
        )?;
        if ok == 0 {
            return Err(AppError::bad_request("The linked page isn't in this workspace"));
        }
    }
    Ok(())
}

async fn notify(st: &AppState, workspace: Id) {
    if let Ok(users) = st.db.run(move |c| member_ids(c, workspace)).await {
        st.hub.notify(users, Topic::Calendar { workspace });
    }
}

async fn list(State(st): State<AppState>, user: AuthUser, Path(workspace): Path<Id>, Query(range): Query<EventRange>) -> ApiResult<Json<Vec<CalendarEvent>>> {
    let events = st
        .db
        .run(move |c| {
            require_member(c, workspace, user.id)?;
            let mut stmt = c.prepare(&format!(
                "SELECT {EVENT_COLS} FROM calendar_events WHERE workspace_id = ?1 AND (
                   (all_day = 0 AND starts_at < ?2 AND ends_at >= ?3)
                   OR (all_day = 1 AND start_date <= ?4 AND end_date >= ?5))
                 ORDER BY coalesce(starts_at, start_date), title"
            ))?;
            let rows = stmt
                .query_map(
                    params![id_str(workspace), db::ts(range.to), db::ts(range.from), date_str(range.last_day), date_str(range.first_day)],
                    event_from_row,
                )?
                .collect::<Result<_, _>>()?;
            Ok(rows)
        })
        .await?;
    Ok(Json(events))
}

fn write_columns(tx: &Transaction, id: Id, e: &EventInput) -> ApiResult<()> {
    tx.execute(
        "UPDATE calendar_events SET title = ?, all_day = ?, starts_at = ?, ends_at = ?, start_date = ?, end_date = ?, page_id = ?, color = ?, updated_at = ?
         WHERE id = ?",
        params![
            e.title,
            e.all_day as i64,
            e.starts_at.map(db::ts),
            e.ends_at.map(db::ts),
            e.start_date.map(date_str),
            e.end_date.map(date_str),
            e.page_id.map(id_str),
            e.color.as_str(),
            db::now_ts(),
            id_str(id)
        ],
    )?;
    Ok(())
}

async fn create(State(st): State<AppState>, user: AuthUser, Path(workspace): Path<Id>, Json(input): Json<EventInput>) -> ApiResult<Json<CalendarEvent>> {
    let input = validate(&input)?;
    let event = st
        .db
        .write(move |tx| {
            require_editor(tx, workspace, user.id)?;
            check_page(tx, workspace, input.page_id)?;
            let id = Id::new_v4();
            let now = db::now_ts();
            tx.execute(
                "INSERT INTO calendar_events (id, workspace_id, title, all_day, color, created_by, created_at, updated_at, start_date, end_date)
                 VALUES (?, ?, ?, 1, 'default', ?, ?, ?, '1970-01-01', '1970-01-01')",
                params![id_str(id), id_str(workspace), input.title, id_str(user.id), now, now],
            )?;
            write_columns(tx, id, &input)?;
            Ok(tx.query_row(&format!("SELECT {EVENT_COLS} FROM calendar_events WHERE id = ?"), [id_str(id)], event_from_row)?)
        })
        .await?;
    notify(&st, workspace).await;
    Ok(Json(event))
}

fn event_workspace(conn: &Connection, id: Id) -> ApiResult<Id> {
    optional(conn.query_row("SELECT workspace_id FROM calendar_events WHERE id = ?", [id_str(id)], |r| db::get_id(r, "workspace_id")))?
        .ok_or_else(|| AppError::not_found("Event not found"))
}

async fn update(State(st): State<AppState>, user: AuthUser, Path(id): Path<Id>, Json(input): Json<EventInput>) -> ApiResult<Json<CalendarEvent>> {
    let input = validate(&input)?;
    let event = st
        .db
        .write(move |tx| {
            let workspace = event_workspace(tx, id)?;
            require_editor(tx, workspace, user.id)?;
            check_page(tx, workspace, input.page_id)?;
            write_columns(tx, id, &input)?;
            Ok(tx.query_row(&format!("SELECT {EVENT_COLS} FROM calendar_events WHERE id = ?"), [id_str(id)], event_from_row)?)
        })
        .await?;
    notify(&st, event.workspace_id).await;
    Ok(Json(event))
}

async fn delete(State(st): State<AppState>, user: AuthUser, Path(id): Path<Id>) -> ApiResult<Json<()>> {
    let workspace = st
        .db
        .write(move |tx| {
            let workspace = event_workspace(tx, id)?;
            require_editor(tx, workspace, user.id)?;
            tx.execute("DELETE FROM calendar_events WHERE id = ?", [id_str(id)])?;
            Ok(workspace)
        })
        .await?;
    notify(&st, workspace).await;
    Ok(Json(()))
}

fn find_note(conn: &Connection, workspace: Id, user: Id, date: NaiveDate) -> ApiResult<Option<Id>> {
    optional(conn.query_row(
        "SELECT id FROM pages WHERE workspace_id = ? AND created_by = ? AND daily_date = ? AND deleted_at IS NULL",
        params![id_str(workspace), id_str(user), date_str(date)],
        |r| db::get_id(r, "id"),
    ))
}

/// The caller's "Daily notes" page in this workspace, created at the end of the top level.
fn ensure_root(tx: &Transaction, workspace: Id, user: Id) -> ApiResult<(Id, bool)> {
    let existing = optional(tx.query_row(
        "SELECT id FROM pages WHERE workspace_id = ? AND created_by = ? AND daily_root = 1 AND deleted_at IS NULL",
        params![id_str(workspace), id_str(user)],
        |r| db::get_id(r, "id"),
    ))?;
    if let Some(id) = existing {
        return Ok((id, false));
    }
    let last: Option<String> = tx.query_row(
        "SELECT max(position) FROM pages WHERE workspace_id = ? AND parent_id IS NULL AND deleted_at IS NULL",
        [id_str(workspace)],
        |r| r.get(0),
    )?;
    let id = Id::new_v4();
    insert_page(tx, id, workspace, None, "Daily notes", Some("📅"), &key_between_lenient(last.as_deref(), None), user, None)?;
    tx.execute("UPDATE pages SET daily_root = 1 WHERE id = ?", [id_str(id)])?;
    Ok((id, true))
}

/// The daily note for a date, created on first use (editors only) as the newest child of
/// the caller's "Daily notes" page. Daily notes are per person.
async fn open_daily_note(State(st): State<AppState>, user: AuthUser, Path(workspace): Path<Id>, Json(req): Json<OpenDailyNote>) -> ApiResult<Json<DailyNote>> {
    let date = req.date;
    let (note, created, root) = st
        .db
        .write(move |tx| {
            let role = role_of(tx, workspace, user.id)?.ok_or_else(|| AppError::not_found("Workspace not found"))?;
            if let Some(id) = find_note(tx, workspace, user.id, date)? {
                return Ok((id, false, None));
            }
            if !role.can_edit() {
                return Err(AppError::not_found("No daily note for this day"));
            }
            let (root, _) = ensure_root(tx, workspace, user.id)?;
            let first = first_position(tx, workspace, Some(root))?;
            let id = Id::new_v4();
            insert_page(tx, id, workspace, Some(root), &date_str(date), None, &key_between_lenient(None, first.as_deref()), user.id, None)?;
            tx.execute("UPDATE pages SET daily_date = ? WHERE id = ?", params![date_str(date), id_str(id)])?;
            Ok((id, true, Some(root)))
        })
        .await?;
    if let Some(root) = root {
        docs::add_subpage_block_first(&st, root, note).await?;
        notify_pages(&st, workspace).await;
    }
    Ok(Json(DailyNote { page_id: note, created }))
}
