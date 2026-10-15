//! Health logs and the workspace food database (spec: calendar, graph and health §3.3;
//! workout streaks and food database). Everyone in a workspace sees everyone's entries;
//! entries belong to whoever logged them.

use axum::extract::{Path, Query, State};
use axum::{Json, Router, routing};
use chrono::{Duration, NaiveDate};
use note_core::api::{DateRange, Food, FoodInput, FoodUnit, HealthData, HealthEntry, HealthInput, Id, Nutrients, Topic};
use rusqlite::{Connection, params};

use crate::AppState;
use crate::auth::AuthUser;
use crate::db::{self, date_str, id_str, optional};
use crate::error::{ApiResult, AppError};
use crate::workspaces::{member_ids, require_editor, require_member, role_of};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/workspaces/{id}/health", routing::get(list).post(create))
        .route("/api/health/{id}", routing::patch(update).delete(delete))
        .route("/api/workspaces/{id}/workout-days", routing::get(workout_days))
        .route("/api/workspaces/{id}/foods", routing::get(list_foods).post(create_food))
        .route("/api/foods/{id}", routing::patch(update_food).delete(delete_food))
}

const ENTRY_COLS: &str = "id, workspace_id, user_id, date, note, data, created_at";

fn entry_from_row(r: &rusqlite::Row) -> rusqlite::Result<Option<HealthEntry>> {
    let data: String = r.get("data")?;
    let Ok(data) = serde_json::from_str::<HealthData>(&data) else { return Ok(None) };
    Ok(Some(HealthEntry {
        id: db::get_id(r, "id")?,
        workspace_id: db::get_id(r, "workspace_id")?,
        user_id: db::get_id(r, "user_id")?,
        date: db::get_opt_date(r, "date")?.unwrap_or_default(),
        note: r.get("note")?,
        created_at: db::get_ts(r, "created_at")?,
        data,
    }))
}

fn query_entries(conn: &Connection, sql: &str, args: impl rusqlite::Params) -> ApiResult<Vec<HealthEntry>> {
    let mut stmt = conn.prepare(sql)?;
    let rows: Vec<Option<HealthEntry>> = stmt.query_map(args, entry_from_row)?.collect::<Result<_, _>>()?;
    Ok(rows.into_iter().flatten().collect())
}

/// Every entry of a workspace (for the export).
pub fn all_entries(conn: &Connection, workspace: Id) -> ApiResult<Vec<HealthEntry>> {
    query_entries(conn, &format!("SELECT {ENTRY_COLS} FROM health_entries WHERE workspace_id = ? ORDER BY date, created_at"), [id_str(workspace)])
}

fn load_entry(conn: &Connection, id: Id) -> ApiResult<HealthEntry> {
    query_entries(conn, &format!("SELECT {ENTRY_COLS} FROM health_entries WHERE id = ?"), [id_str(id)])?
        .pop()
        .ok_or_else(|| AppError::not_found("Entry not found"))
}

async fn notify(st: &AppState, workspace: Id, topic: Topic) {
    if let Ok(users) = st.db.run(move |c| member_ids(c, workspace)).await {
        st.hub.notify(users, topic);
    }
}

async fn list(State(st): State<AppState>, user: AuthUser, Path(workspace): Path<Id>, Query(range): Query<DateRange>) -> ApiResult<Json<Vec<HealthEntry>>> {
    let entries = st
        .db
        .run(move |c| {
            require_member(c, workspace, user.id)?;
            query_entries(
                c,
                &format!("SELECT {ENTRY_COLS} FROM health_entries WHERE workspace_id = ? AND date >= ? AND date <= ? ORDER BY date, created_at"),
                params![id_str(workspace), date_str(range.from), date_str(range.to)],
            )
        })
        .await?;
    Ok(Json(entries))
}

fn validate(input: &HealthInput) -> ApiResult<HealthInput> {
    note_core::health::validate_input(input).map_err(AppError::bad_request)
}

async fn create(State(st): State<AppState>, user: AuthUser, Path(workspace): Path<Id>, Json(input): Json<HealthInput>) -> ApiResult<Json<HealthEntry>> {
    let input = validate(&input)?;
    let entry = st
        .db
        .write(move |tx| {
            require_editor(tx, workspace, user.id)?;
            let id = Id::new_v4();
            let now = db::now_ts();
            tx.execute(
                "INSERT INTO health_entries (id, workspace_id, user_id, kind, date, note, data, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    id_str(id),
                    id_str(workspace),
                    id_str(user.id),
                    input.data.kind().as_str(),
                    date_str(input.date),
                    input.note,
                    serde_json::to_string(&input.data).map_err(AppError::internal)?,
                    now,
                    now
                ],
            )?;
            load_entry(tx, id)
        })
        .await?;
    notify(&st, workspace, Topic::Health { workspace }).await;
    Ok(Json(entry))
}

async fn update(State(st): State<AppState>, user: AuthUser, Path(id): Path<Id>, Json(input): Json<HealthInput>) -> ApiResult<Json<HealthEntry>> {
    let input = validate(&input)?;
    let entry = st
        .db
        .write(move |tx| {
            let entry = load_entry(tx, id)?;
            require_editor(tx, entry.workspace_id, user.id)?;
            if entry.user_id != user.id {
                return Err(AppError::forbidden("You can only change your own entries"));
            }
            if entry.data.kind() != input.data.kind() {
                return Err(AppError::bad_request("An entry can't change its kind"));
            }
            tx.execute(
                "UPDATE health_entries SET date = ?, note = ?, data = ?, updated_at = ? WHERE id = ?",
                params![date_str(input.date), input.note, serde_json::to_string(&input.data).map_err(AppError::internal)?, db::now_ts(), id_str(id)],
            )?;
            load_entry(tx, id)
        })
        .await?;
    notify(&st, entry.workspace_id, Topic::Health { workspace: entry.workspace_id }).await;
    Ok(Json(entry))
}

async fn delete(State(st): State<AppState>, user: AuthUser, Path(id): Path<Id>) -> ApiResult<Json<()>> {
    let workspace = st
        .db
        .write(move |tx| {
            let entry = load_entry(tx, id)?;
            let role = role_of(tx, entry.workspace_id, user.id)?.ok_or_else(|| AppError::not_found("Entry not found"))?;
            let own = entry.user_id == user.id && role.can_edit();
            if !own && role != note_core::api::Role::Owner {
                return Err(AppError::forbidden("You can only delete your own entries"));
            }
            tx.execute("DELETE FROM health_entries WHERE id = ?", [id_str(id)])?;
            Ok(entry.workspace_id)
        })
        .await?;
    notify(&st, workspace, Topic::Health { workspace }).await;
    Ok(Json(()))
}

/// The caller's own workout dates in the last year (for the streak).
async fn workout_days(State(st): State<AppState>, user: AuthUser, Path(workspace): Path<Id>) -> ApiResult<Json<Vec<NaiveDate>>> {
    let days = st
        .db
        .run(move |c| {
            require_member(c, workspace, user.id)?;
            let since = chrono::Utc::now().date_naive() - Duration::days(400);
            let mut stmt = c.prepare(
                "SELECT DISTINCT date FROM health_entries WHERE workspace_id = ? AND user_id = ? AND kind = 'workout' AND date >= ? ORDER BY date",
            )?;
            let days: Vec<String> = stmt.query_map(params![id_str(workspace), id_str(user.id), date_str(since)], |r| r.get(0))?.collect::<Result<_, _>>()?;
            Ok(days.iter().filter_map(|d| db::parse_date(d)).collect())
        })
        .await?;
    Ok(Json(days))
}

/// Every food of a workspace.
pub fn all_foods(conn: &Connection, workspace: Id) -> ApiResult<Vec<Food>> {
    let mut stmt = conn.prepare(&format!("SELECT {FOOD_COLS} FROM health_foods WHERE workspace_id = ? ORDER BY name, id"))?;
    let rows = stmt.query_map([id_str(workspace)], food_from_row)?.collect::<Result<_, _>>()?;
    Ok(rows)
}

fn food_from_row(r: &rusqlite::Row) -> rusqlite::Result<Food> {
    let unit: String = r.get("unit")?;
    let nutrients: String = r.get("nutrients")?;
    Ok(Food {
        id: db::get_id(r, "id")?,
        workspace_id: db::get_id(r, "workspace_id")?,
        name: r.get("name")?,
        brand: r.get("brand")?,
        unit: FoodUnit::parse(&unit).unwrap_or(FoodUnit::G),
        serving_amount: r.get("serving_amount")?,
        nutrients: serde_json::from_str::<Nutrients>(&nutrients).unwrap_or_default(),
        created_by: db::get_opt_id(r, "created_by")?,
    })
}

const FOOD_COLS: &str = "id, workspace_id, name, brand, unit, serving_amount, nutrients, created_by";

fn load_food(conn: &Connection, id: Id) -> ApiResult<Food> {
    optional(conn.query_row(&format!("SELECT {FOOD_COLS} FROM health_foods WHERE id = ?"), [id_str(id)], food_from_row))?
        .ok_or_else(|| AppError::not_found("Food not found"))
}

fn validate_food(input: &FoodInput) -> ApiResult<FoodInput> {
    note_core::health::validate_food(input).map_err(AppError::bad_request)
}

async fn list_foods(State(st): State<AppState>, user: AuthUser, Path(workspace): Path<Id>) -> ApiResult<Json<Vec<Food>>> {
    let foods = st
        .db
        .run(move |c| {
            require_member(c, workspace, user.id)?;
            let mut stmt = c.prepare(&format!("SELECT {FOOD_COLS} FROM health_foods WHERE workspace_id = ? ORDER BY name"))?;
            let rows = stmt.query_map([id_str(workspace)], food_from_row)?.collect::<Result<_, _>>()?;
            Ok(rows)
        })
        .await?;
    Ok(Json(foods))
}

async fn create_food(State(st): State<AppState>, user: AuthUser, Path(workspace): Path<Id>, Json(input): Json<FoodInput>) -> ApiResult<Json<Food>> {
    let input = validate_food(&input)?;
    let food = st
        .db
        .write(move |tx| {
            require_editor(tx, workspace, user.id)?;
            let id = Id::new_v4();
            let now = db::now_ts();
            tx.execute(
                "INSERT INTO health_foods (id, workspace_id, created_by, name, brand, unit, serving_amount, nutrients, created_at, updated_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    id_str(id),
                    id_str(workspace),
                    id_str(user.id),
                    input.name,
                    input.brand,
                    input.unit.as_str(),
                    input.serving_amount,
                    serde_json::to_string(&input.nutrients).map_err(AppError::internal)?,
                    now,
                    now
                ],
            )?;
            load_food(tx, id)
        })
        .await?;
    notify(&st, workspace, Topic::Foods { workspace }).await;
    Ok(Json(food))
}

async fn update_food(State(st): State<AppState>, user: AuthUser, Path(id): Path<Id>, Json(input): Json<FoodInput>) -> ApiResult<Json<Food>> {
    let input = validate_food(&input)?;
    let food = st
        .db
        .write(move |tx| {
            let food = load_food(tx, id)?;
            require_editor(tx, food.workspace_id, user.id)?;
            tx.execute(
                "UPDATE health_foods SET name = ?, brand = ?, unit = ?, serving_amount = ?, nutrients = ?, updated_at = ? WHERE id = ?",
                params![
                    input.name,
                    input.brand,
                    input.unit.as_str(),
                    input.serving_amount,
                    serde_json::to_string(&input.nutrients).map_err(AppError::internal)?,
                    db::now_ts(),
                    id_str(id)
                ],
            )?;
            load_food(tx, id)
        })
        .await?;
    notify(&st, food.workspace_id, Topic::Foods { workspace: food.workspace_id }).await;
    Ok(Json(food))
}

async fn delete_food(State(st): State<AppState>, user: AuthUser, Path(id): Path<Id>) -> ApiResult<Json<()>> {
    let workspace = st
        .db
        .write(move |tx| {
            let food = load_food(tx, id)?;
            require_editor(tx, food.workspace_id, user.id)?;
            // Meals keep their own copy of the food, so nothing else changes.
            tx.execute("DELETE FROM health_foods WHERE id = ?", [id_str(id)])?;
            Ok(food.workspace_id)
        })
        .await?;
    notify(&st, workspace, Topic::Foods { workspace }).await;
    Ok(Json(()))
}
