//! `POST /api/workspaces/{id}/import`: notes from other apps and from exports (see
//! `note_core::import`). The multipart body holds one or more `file` fields (a `.zip`, loose
//! files, or a folder's files named by their paths) and an optional `options` field
//! ([`ImportOptions`] as JSON).

use std::collections::{HashMap, HashSet};

use axum::extract::{DefaultBodyLimit, Multipart, Path, Query, State};
use axum::{Json, Router, routing};
use note_core::api::{Id, ImportOptions, ImportResult, Topic};
use note_core::doc::{BlockDoc, BlockType, NewBlock, Placement, ROOT, extract};
use note_core::import::archive::{ArchiveError, MAX_ARCHIVE, unpack};
use note_core::import::{ASSET_REF, ImportFile, ImportPlan, PAGE_REF, PlanOptions, asset_file_name, plan_import};
use note_core::position::keys_between;
use rusqlite::params;
use serde::Deserialize;
use yrs::{Doc, ReadTxn, StateVector, Transact};

use crate::AppState;
use crate::access::require_edit;
use crate::assets::{remove_files, sniff_image, validate_upload};
use crate::auth::AuthUser;
use crate::db::{self, id_str};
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
            m.page = pages.get(i).map(std::string::ToString::to_string);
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
        out.props.page = pages.get(i).map(std::string::ToString::to_string).unwrap_or_default();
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
    let too_large = || AppError::too_large("The import is larger than 1 GB");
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
    let (files, plan) = tokio::task::spawn_blocking(move || -> ApiResult<(Vec<ImportFile>, ImportPlan)> {
        let files = unpack(uploads).map_err(|e| match e {
            ArchiveError::TooLarge(m) => AppError::too_large(m),
            ArchiveError::Unreadable(m) => AppError::bad_request(m),
        })?;
        let plan = plan_import(&files, &PlanOptions { now: chrono::Utc::now(), vault: false });
        Ok((files, plan))
    })
    .await??;
    if plan.is_empty() {
        return Err(AppError::bad_request("Nothing to import: no notes or tables were found"));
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
        let rel = crate::vault::upload_path(&st, workspace, page, id, &file_name).await;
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

    // Everything in one transaction.
    let n_pages = plan.pages.len();
    let n_files = stored.len();
    let ids = page_ids.clone();
    let uid = user.id;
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
            for (id, page, rel, name, mime, size) in &stored {
                tx.execute(
                    "INSERT INTO assets (id, workspace_id, page_id, path, file_name, mime, size, uploaded_by, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
                    params![id_str(*id), id_str(workspace), id_str(*page), rel, name, mime, *size as i64, id_str(uid), db::now_ts()],
                )?;
            }
            let id_set: HashSet<String> = ids.iter().map(std::string::ToString::to_string).collect();
            for (i, (_, _, links)) in bodies.iter().enumerate() {
                for target in links {
                    if id_set.contains(target) && *target != ids[i].to_string() {
                        tx.execute("INSERT OR IGNORE INTO page_links (workspace_id, source_id, target_id) VALUES (?, ?, ?)", params![id_str(workspace), id_str(ids[i]), target])?;
                    }
                }
            }
            Ok(())
        })
        .await;
    if let Err(e) = saved {
        remove_files(&st, written).await;
        return Err(e);
    }
    // Under an existing page: show the new top pages in its body.
    if let Some(p) = parent {
        for id in &tops {
            crate::docs::add_subpage_block(&st, p, *id).await?;
        }
    }
    if n_pages > 0 {
        notify_pages(&st, workspace).await;
    }
    if n_pages > 1
        && let Ok(users) = st.db.run(move |c| member_ids(c, workspace)).await
    {
        st.hub.notify(users, Topic::Links { workspace });
    }
    Ok(Json(ImportResult { pages: n_pages, files: n_files, first: tops.first().copied(), warnings }))
}
