//! `POST /api/workspaces/{id}/import`: notes from other apps and from exports (see
//! `note_core::import`). The multipart body holds one or more `file` fields (a `.zip`, loose
//! files, or a folder's files named by their paths) and an optional `options` field
//! ([`ImportOptions`] as JSON).

use std::collections::{HashMap, HashSet};

use axum::extract::{DefaultBodyLimit, Multipart, Path, Query, State};
use axum::{Json, Router, routing};
use note_core::api::{Id, ImportOptions, ImportResult, Topic};
use note_core::doc::{BlockDoc, BlockType, NewBlock, Placement, ROOT, extract};
use note_core::export::safe_name;
use note_core::import::archive::{ArchiveError, MAX_ARCHIVE, unpack};
use note_core::import::{ASSET_REF, ImportFile, ImportPlan, PAGE_REF, PlanOptions, asset_file_name, plan_import};
use note_core::position::keys_between;
use rusqlite::{Transaction, params};
use serde::Deserialize;
use yrs::{Doc, ReadTxn, StateVector, Transact};

use crate::AppState;
use crate::access::require_edit;
use crate::assets::{remove_files, sniff_image, validate_upload};
use crate::auth::AuthUser;
use crate::db::{self, date_str, id_str};
use crate::error::{ApiResult, AppError};
use crate::pages::{insert_page, notify_pages};
use crate::search;
use crate::workspaces::{member_ids, require_editor};

pub fn routes() -> Router<AppState> {
    // Imports may be far larger than other uploads.
    Router::new().route("/api/workspaces/{id}/import", routing::post(import).layer(DefaultBodyLimit::max(MAX_ARCHIVE as usize + 1024 * 1024)))
}

#[derive(Deserialize)]
struct ImportQuery {
    parent: Option<Id>,
}

/// Page-link placeholders (`import-page:N`) to the new pages' ids.
fn relink_pages(text: &note_core::rich::RichText, pages: &[Id]) -> note_core::rich::RichText {
    note_core::rich::RichText::from_segments(text.segments().map(|s| {
        let mut m = s.marks.clone();
        if let Some(i) = m.page.as_deref().and_then(|p| p.strip_prefix(PAGE_REF)).and_then(|i| i.parse::<usize>().ok()) {
            m.page = pages.get(i).map(|id| id.to_string());
        }
        (s.text.to_owned(), m)
    }))
}

/// Replaces import placeholders with real page and asset ids.
pub(crate) fn resolve_block(b: &NewBlock, pages: &[Id], assets: &HashMap<String, Id>) -> NewBlock {
    let mut out = b.clone();
    if let Some(path) = out.props.asset.strip_prefix(ASSET_REF) {
        match assets.get(path) {
            Some(id) => out.props.asset = id.to_string(),
            None => out.props.asset.clear(),
        }
    }
    if let Some(i) = out.props.page.strip_prefix(PAGE_REF).and_then(|i| i.parse::<usize>().ok()) {
        out.props.page = pages.get(i).map(|id| id.to_string()).unwrap_or_default();
    }
    out.text = relink_pages(&b.text, pages);
    out.rows = b.rows.iter().map(|r| r.iter().map(|c| relink_pages(c, pages)).collect()).collect();
    out.children = b.children.iter().map(|c| resolve_block(c, pages, assets)).collect();
    out
}

/// The upload's files and options.
async fn read_form(form: &mut Multipart) -> ApiResult<(Vec<(String, Vec<u8>)>, ImportOptions)> {
    let mut uploads = Vec::new();
    let mut options = ImportOptions::default();
    let mut total = 0u64;
    let too_large = || AppError::too_large("The import is larger than 100 MB");
    while let Some(field) = form.next_field().await.map_err(|e| if e.status() == axum::http::StatusCode::PAYLOAD_TOO_LARGE { too_large() } else { AppError::bad_request(e.body_text()) })? {
        match field.name() {
            Some("file") => {
                let name = field.file_name().unwrap_or("Imported.md").to_owned();
                let data = field.bytes().await.map_err(|e| if e.status() == axum::http::StatusCode::PAYLOAD_TOO_LARGE { too_large() } else { AppError::bad_request(e.body_text()) })?;
                total += data.len() as u64;
                if total > MAX_ARCHIVE {
                    return Err(too_large());
                }
                uploads.push((name, data.to_vec()));
            }
            Some("options") => {
                let text = field.text().await.map_err(|e| AppError::bad_request(e.body_text()))?;
                options = serde_json::from_str(&text).map_err(|e| AppError::bad_request(format!("Unreadable import options: {e}")))?;
            }
            _ => {}
        }
    }
    if uploads.is_empty() {
        return Err(AppError::bad_request("No file in the upload"));
    }
    Ok((uploads, options))
}

/// The member whose health logs become the caller's (see [`ImportOptions::health_member`]).
fn health_member(plan: &ImportPlan, options: &ImportOptions, user: &AuthUser) -> Option<String> {
    let members = plan.health_members();
    match &options.health_member {
        Some(m) if m.is_empty() => None,
        Some(m) => members.iter().any(|(n, _)| n == m).then(|| m.clone()),
        None => {
            let me = [user.display_name().to_lowercase(), user.name.trim().to_lowercase(), user.email.to_lowercase()];
            members.iter().find(|(n, _)| me.contains(&n.trim().to_lowercase())).or(if members.len() == 1 { members.first() } else { None }).map(|(n, _)| n.clone())
        }
    }
}

async fn import(State(st): State<AppState>, user: AuthUser, Path(workspace): Path<Id>, Query(q): Query<ImportQuery>, mut form: Multipart) -> ApiResult<Json<ImportResult>> {
    let (uploads, options) = read_form(&mut form).await?;
    let parent = options.parent.or(q.parent);

    // Who may put pages there.
    let u = user.clone();
    st.db
        .run(move |c| {
            match parent {
                None => {
                    require_editor(c, workspace, u.id)?;
                }
                Some(p) => {
                    require_edit(c, u.id, &u.email, p)?;
                    let ws: Id = c.query_row("SELECT workspace_id FROM pages WHERE id = ? AND deleted_at IS NULL", [id_str(p)], |r| db::get_id(r, "workspace_id"))?;
                    if ws != workspace {
                        return Err(AppError::bad_request("The parent page is in another workspace"));
                    }
                }
            }
            Ok(())
        })
        .await?;

    // Read and plan off the async runtime.
    let zone = options.time_zone.as_deref().and_then(note_core::import::zone);
    let (files, plan) = tokio::task::spawn_blocking(move || -> ApiResult<(Vec<ImportFile>, ImportPlan)> {
        let files = unpack(uploads).map_err(|e| match e {
            ArchiveError::TooLarge(m) => AppError::too_large(m),
            ArchiveError::Unreadable(m) => AppError::bad_request(m),
        })?;
        let plan = plan_import(&files, &PlanOptions { zone, now: chrono::Utc::now(), vault: false });
        Ok((files, plan))
    })
    .await??;
    if plan.is_empty() {
        return Err(AppError::bad_request("Nothing to import: no notes, tables or calendar events were found"));
    }
    let mut warnings = plan.warnings.clone();
    let page_ids: Vec<Id> = plan.pages.iter().map(|_| Id::new_v4()).collect();

    // Files first: each stored under the first page that uses it.
    let mut owner_of: Vec<(String, usize)> = Vec::new();
    for (i, page) in plan.pages.iter().enumerate() {
        fn walk(blocks: &[NewBlock], i: usize, owner: &mut Vec<(String, usize)>) {
            for b in blocks {
                if let Some(path) = b.props.asset.strip_prefix(ASSET_REF)
                    && !owner.iter().any(|(p, _)| p == path)
                {
                    owner.push((path.to_owned(), i));
                }
                walk(&b.children, i, owner);
            }
        }
        walk(&page.blocks, i, &mut owner_of);
    }
    let mut stored: Vec<(Id, Id, String, String, String, u64)> = Vec::new(); // (asset, page, rel path, name, mime, size)
    let mut asset_ids: HashMap<String, Id> = HashMap::new();
    let mut written: Vec<String> = Vec::new();
    let mut refused: Vec<String> = Vec::new();
    for (path, page_index) in &owner_of {
        let Some(data) = plan.file(&files, path) else { continue };
        let file_name = asset_file_name(path);
        if validate_upload(&file_name, "application/octet-stream", data.len()).is_err() {
            refused.push(file_name);
            continue;
        }
        let id = Id::new_v4();
        let page = page_ids[*page_index];
        let rel = format!("{}/{id}-{}", st.config.upload_folder(workspace, page), safe_name(&file_name));
        let abs = st.config.assets_dir().join(&rel);
        if let Some(dir) = abs.parent() {
            tokio::fs::create_dir_all(dir).await?;
        }
        tokio::fs::write(&abs, data).await?;
        written.push(rel.clone());
        let mime = sniff_image(data).map(str::to_owned).unwrap_or_else(|| mime_guess::from_path(&file_name).first_or_octet_stream().essence_str().to_owned());
        stored.push((id, page, rel, file_name, mime, data.len() as u64));
        asset_ids.insert(path.clone(), id);
    }
    if !refused.is_empty() {
        let more = if refused.len() > 3 { format!(" and {} more", refused.len() - 3) } else { String::new() };
        warnings.push(format!("{} over 10 MB or of a blocked type {} left out: {}{more}", if refused.len() == 1 { "1 file".to_owned() } else { format!("{} files", refused.len()) }, if refused.len() == 1 { "was" } else { "were" }, refused.iter().take(3).cloned().collect::<Vec<_>>().join(", ")));
    }

    // Bodies.
    let mut bodies: Vec<(Vec<u8>, String, Vec<String>)> = Vec::new();
    for page in &plan.pages {
        let doc = Doc::new();
        let blocks = BlockDoc::new(&doc);
        {
            let mut txn = doc.transact_mut();
            let resolved: Vec<NewBlock> = page.blocks.iter().map(|b| resolve_block(b, &page_ids, &asset_ids)).filter(|b| b.kind != BlockType::Subpage || !b.props.page.is_empty()).collect();
            if resolved.is_empty() {
                blocks.insert(&mut txn, &NewBlock::new(BlockType::Paragraph), &Placement::End(ROOT.into()));
            } else {
                blocks.insert_many(&mut txn, &resolved, &Placement::End(ROOT.into()));
            }
        }
        let view = blocks.read(&doc.transact());
        let state = doc.transact().encode_state_as_update_v1(&StateVector::default());
        bodies.push((state, extract::plain_text(&view), extract::page_links(&view)));
    }
    let tops: Vec<Id> = plan.pages.iter().enumerate().filter(|(_, p)| p.parent.is_none()).map(|(i, _)| page_ids[i]).collect();

    // Health logs: the chosen member's become the caller's.
    let member = health_member(&plan, &options, &user);
    let others: Vec<String> = plan.health_members().into_iter().map(|(n, _)| n).filter(|n| Some(n) != member.as_ref()).collect();
    if !others.is_empty() {
        warnings.push(format!("Health logs of {} weren't imported: logs can only be imported as your own", others.join(", ")));
    }

    let wanted_health = member.as_ref().map_or(0, |m| plan.health.iter().filter(|r| &r.member == m).count());
    let wanted_events = plan.events.len();

    // Everything in one transaction.
    let n_pages = plan.pages.len();
    let n_files = stored.len();
    let ids = page_ids.clone();
    let uid = user.id;
    let skip_events = options.skip_events;
    let saved = st
        .db
        .write(move |tx| {
            let top_last: Option<String> = match parent {
                Some(p) => tx.query_row("SELECT max(position) FROM pages WHERE parent_id = ? AND deleted_at IS NULL", [id_str(p)], |r| r.get(0))?,
                None => tx.query_row("SELECT max(position) FROM pages WHERE workspace_id = ? AND parent_id IS NULL AND deleted_at IS NULL", [id_str(workspace)], |r| r.get(0))?,
            };
            // Sibling positions, in plan order.
            let mut groups: HashMap<Option<usize>, Vec<usize>> = HashMap::new();
            for (i, page) in plan.pages.iter().enumerate() {
                groups.entry(page.parent).or_default().push(i);
            }
            let mut position = vec![String::new(); plan.pages.len()];
            for (key, members) in &groups {
                let after = if key.is_none() { top_last.as_deref() } else { None };
                for (m, k) in members.iter().zip(keys_between(after, None, members.len())) {
                    position[*m] = k;
                }
            }
            for (i, page) in plan.pages.iter().enumerate() {
                let parent_id = page.parent.map(|p| ids[p]).or(parent);
                let (state, text, _) = &bodies[i];
                let title: String = page.title.chars().take(crate::pages::MAX_TITLE).collect();
                let icon = page.icon.as_deref().filter(|i| note_core::icons::is_valid_page_icon(i));
                insert_page(tx, ids[i], workspace, parent_id, &title, icon, &position[i], uid, Some(state))?;
                tx.execute("UPDATE pages SET content_text = ? WHERE id = ?", params![text, id_str(ids[i])])?;
                search::index_body(tx, ids[i], text)?;
            }
            restore_daily_notes(tx, &plan, &ids, workspace, uid, parent.is_none())?;
            for (id, page, rel, name, mime, size) in &stored {
                tx.execute(
                    "INSERT INTO assets (id, workspace_id, page_id, path, file_name, mime, size, uploaded_by, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
                    params![id_str(*id), id_str(workspace), id_str(*page), rel, name, mime, *size as i64, id_str(uid), db::now_ts()],
                )?;
            }
            let id_set: HashSet<String> = ids.iter().map(|id| id.to_string()).collect();
            for (i, (_, _, links)) in bodies.iter().enumerate() {
                for target in links {
                    if id_set.contains(target) && *target != ids[i].to_string() {
                        tx.execute("INSERT OR IGNORE INTO page_links (workspace_id, source_id, target_id) VALUES (?, ?, ?)", params![id_str(workspace), id_str(ids[i]), target])?;
                    }
                }
            }
            let events = if skip_events { 0 } else { insert_events(tx, &plan, &ids, workspace, uid)? };
            let health = match &member {
                Some(m) => insert_health(tx, &plan, m, workspace, uid)?,
                None => 0,
            };
            Ok((events, health))
        })
        .await;
    let (n_events, n_health) = match saved {
        Ok(counts) => counts,
        Err(e) => {
            remove_files(&st, written).await;
            return Err(e);
        }
    };
    // Under an existing page: show the new top pages in its body.
    if let Some(p) = parent {
        for id in &tops {
            crate::docs::add_subpage_block(&st, p, *id).await?;
        }
    }
    if n_pages > 0 {
        notify_pages(&st, workspace).await;
    }
    if let Ok(users) = st.db.run(move |c| member_ids(c, workspace)).await {
        if n_events > 0 {
            st.hub.notify(users.clone(), Topic::Calendar { workspace });
        }
        if n_health > 0 {
            st.hub.notify(users.clone(), Topic::Health { workspace });
        }
        if n_pages > 1 {
            st.hub.notify(users, Topic::Links { workspace });
        }
    }
    if wanted_events > n_events && !skip_events {
        let same = wanted_events - n_events;
        warnings.push(format!("{same} calendar {} already in the calendar", if same == 1 { "event was" } else { "events were" }));
    }
    if wanted_health > n_health {
        let same = wanted_health - n_health;
        warnings.push(format!("{same} health {} already logged", if same == 1 { "entry was" } else { "entries were" }));
    }
    Ok(Json(ImportResult { pages: n_pages, files: n_files, events: n_events, health: n_health, first: tops.first().copied(), warnings }))
}

/// An export's "Daily notes" page and daily notes become the caller's again, unless the
/// caller already has daily notes here (or the import goes inside a page): then they stay
/// ordinary pages.
fn restore_daily_notes(tx: &Transaction, plan: &ImportPlan, ids: &[Id], workspace: Id, user: Id, at_top: bool) -> ApiResult<()> {
    let Some(root) = plan.pages.iter().position(|p| p.daily_root) else { return Ok(()) };
    let has_root: i64 = tx.query_row(
        "SELECT count(*) FROM pages WHERE workspace_id = ? AND created_by = ? AND daily_root = 1 AND deleted_at IS NULL",
        params![id_str(workspace), id_str(user)],
        |r| r.get(0),
    )?;
    if !at_top || has_root > 0 {
        return Ok(());
    }
    tx.execute("UPDATE pages SET daily_root = 1 WHERE id = ?", [id_str(ids[root])])?;
    for (i, page) in plan.pages.iter().enumerate() {
        if let Some(date) = page.daily_date
            && page.parent == Some(root)
        {
            let taken: i64 = tx.query_row(
                "SELECT count(*) FROM pages WHERE workspace_id = ? AND created_by = ? AND daily_date = ? AND deleted_at IS NULL",
                params![id_str(workspace), id_str(user), date_str(date)],
                |r| r.get(0),
            )?;
            if taken == 0 {
                tx.execute("UPDATE pages SET daily_date = ? WHERE id = ?", params![date_str(date), id_str(ids[i])])?;
            }
        }
    }
    Ok(())
}

/// The plan's events, but none the calendar already has (same title and time). Returns
/// how many were added.
fn insert_events(tx: &Transaction, plan: &ImportPlan, ids: &[Id], workspace: Id, user: Id) -> ApiResult<usize> {
    let mut added = 0;
    let now = db::now_ts();
    for e in &plan.events {
        let Ok(input) = note_core::calendar::validate_event(&e.input) else { continue };
        let (starts, ends) = (input.starts_at.map(db::ts), input.ends_at.map(db::ts));
        let (start_date, end_date) = (input.start_date.map(date_str), input.end_date.map(date_str));
        let exists: i64 = tx.query_row(
            "SELECT count(*) FROM calendar_events WHERE workspace_id = ? AND title = ? AND all_day = ? AND starts_at IS ? AND ends_at IS ? AND start_date IS ? AND end_date IS ?",
            params![id_str(workspace), input.title, input.all_day as i64, starts, ends, start_date, end_date],
            |r| r.get(0),
        )?;
        if exists > 0 {
            continue;
        }
        tx.execute(
            "INSERT INTO calendar_events (id, workspace_id, title, all_day, starts_at, ends_at, start_date, end_date, page_id, color, created_by, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                id_str(Id::new_v4()),
                id_str(workspace),
                input.title,
                input.all_day as i64,
                starts,
                ends,
                start_date,
                end_date,
                e.page.and_then(|p| ids.get(p)).map(|id| id_str(*id)),
                input.color.as_str(),
                id_str(user),
                now,
                now
            ],
        )?;
        added += 1;
    }
    Ok(added)
}

/// The member's health rows as the caller's entries, but none already logged. Returns how
/// many were added.
fn insert_health(tx: &Transaction, plan: &ImportPlan, member: &str, workspace: Id, user: Id) -> ApiResult<usize> {
    let mut added = 0;
    let now = db::now_ts();
    for row in plan.health.iter().filter(|r| r.member == member) {
        let Ok(input) = note_core::health::validate_input(&row.input) else { continue };
        let data = serde_json::to_string(&input.data).map_err(AppError::internal)?;
        let kind = input.data.kind().as_str();
        let mut stmt = tx.prepare_cached("SELECT data FROM health_entries WHERE workspace_id = ? AND user_id = ? AND kind = ? AND date = ? AND note = ?")?;
        let same: Vec<String> = stmt.query_map(params![id_str(workspace), id_str(user), kind, date_str(input.date), input.note], |r| r.get(0))?.collect::<Result<_, _>>()?;
        if same.iter().any(|d| serde_json::from_str::<note_core::api::HealthData>(d).is_ok_and(|d| d == input.data)) {
            continue;
        }
        tx.execute(
            "INSERT INTO health_entries (id, workspace_id, user_id, kind, date, note, data, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![id_str(Id::new_v4()), id_str(workspace), id_str(user), kind, date_str(input.date), input.note, data, now, now],
        )?;
        added += 1;
    }
    Ok(added)
}
