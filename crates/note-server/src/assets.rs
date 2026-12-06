//! Uploaded images and files (stored under `data/assets/`, or in the vault), replacing a
//! file's contents (saved in another app), and profile pictures.

use axum::body::Body;
use axum::extract::multipart::MultipartError;
use axum::extract::{Multipart, Path, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing};
use futures_util::StreamExt;
use note_core::api::{Asset, Id, MAX_UPLOAD_BYTES, User};
use note_core::export::safe_name;
use rusqlite::params;

use crate::AppState;
use crate::access::{require_edit, require_view};
use crate::auth::{AuthUser, load_user};
use crate::db::{self, id_str, optional};
use crate::error::{ApiResult, AppError};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/pages/{id}/assets", routing::post(upload).layer(middleware::from_fn(refuse_oversized)))
        .route("/api/assets/{id}", routing::get(download).put(replace).layer(middleware::from_fn(refuse_oversized)))
        .route("/api/me/avatar", routing::post(upload_avatar).layer(middleware::from_fn(refuse_oversized)))
}

/// Largest request body: a 10 MB file and room for multipart framing.
pub const MAX_UPLOAD_BODY: u64 = MAX_UPLOAD_BYTES + 1024 * 1024;
/// How much of an oversized upload is read (and dropped) before refusing it.
const DRAIN_LIMIT: u64 = 64 * 1024 * 1024;

/// Refuses an upload that says it is over the limit, after reading its body: a server that
/// answers without reading closes the connection on the unread bytes, and the client (on
/// Windows especially) then loses the answer and sees a dropped connection.
async fn refuse_oversized(req: Request, next: Next) -> Response {
    let declared = req.headers().get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
    match declared {
        Some(n) if n > MAX_UPLOAD_BODY => {
            if n <= DRAIN_LIMIT {
                let mut body = req.into_body().into_data_stream();
                while let Some(Ok(_)) = body.next().await {}
            }
            AppError::too_large("File is larger than 10 MB").into_response()
        }
        _ => next.run(req).await,
    }
}

const IMAGE_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];
/// Never stored: they could run as code when opened.
const BLOCKED_EXTENSIONS: [&str; 8] = [".exe", ".bat", ".cmd", ".sh", ".js", ".html", ".htm", ".svg"];

/// The image type of `data` by its magic bytes.
pub fn sniff_image(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some("image/png")
    } else if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if data.starts_with(b"GIF8") {
        Some("image/gif")
    } else if data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// Rejects blocked names (also after sanitising: `evil.html.` → `evil.html`) and SVG.
pub fn validate_upload(name: &str, declared: &str, size: usize) -> ApiResult<()> {
    if size as u64 > MAX_UPLOAD_BYTES {
        return Err(AppError::too_large("File is larger than 10 MB"));
    }
    let names = [name.to_lowercase(), safe_name(name).to_lowercase()];
    let declared = declared.to_lowercase();
    if names.iter().any(|n| BLOCKED_EXTENSIONS.iter().any(|ext| n.ends_with(ext))) || declared == "image/svg+xml" {
        return Err(AppError::bad_request("This file type is not allowed"));
    }
    if declared.starts_with("image/") && !IMAGE_TYPES.contains(&declared.as_str()) {
        return Err(AppError::bad_request("Unsupported image type"));
    }
    Ok(())
}

struct Upload {
    name: String,
    declared: String,
    data: Vec<u8>,
}

/// A request past the body limit is refused like any file over the size limit.
fn multipart_error(e: MultipartError) -> AppError {
    if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
        AppError::too_large("File is larger than 10 MB")
    } else {
        AppError::bad_request(e.to_string())
    }
}

async fn read_file(mut form: Multipart) -> ApiResult<Upload> {
    while let Some(field) = form.next_field().await.map_err(multipart_error)? {
        if field.name() != Some("file") {
            continue;
        }
        let name = field.file_name().unwrap_or("file").to_owned();
        let declared = field.content_type().unwrap_or("application/octet-stream").to_owned();
        let data = field.bytes().await.map_err(multipart_error)?;
        return Ok(Upload { name, declared, data: data.to_vec() });
    }
    Err(AppError::bad_request("No file in the upload"))
}

/// Writes the file and its row; the file is removed again if the row can't be written.
async fn store(st: &AppState, user: Id, workspace: Option<Id>, page: Option<Id>, up: Upload) -> ApiResult<Asset> {
    validate_upload(&up.name, &up.declared, up.data.len())?;
    let mime = sniff_image(&up.data).unwrap_or("application/octet-stream").to_owned();
    let id = Id::new_v4();
    let rel = match (workspace, page) {
        (Some(ws), Some(p)) => crate::vault::upload_path(st, ws, p, id, &up.name).await,
        _ => format!("{}/{id}-{}", st.config.avatar_folder(user), safe_name(&up.name)),
    };
    let path = st.config.assets_dir().join(&rel);
    if let Some(dir) = path.parent() {
        tokio::fs::create_dir_all(dir).await?;
    }
    tokio::fs::write(&path, &up.data).await?;
    let size = up.data.len() as u64;
    let file_name = up.name.clone();
    let mime2 = mime.clone();
    let rel2 = rel.clone();
    let saved = st
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT INTO assets (id, workspace_id, page_id, path, file_name, mime, size, uploaded_by, created_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![id_str(id), workspace.map(id_str), page.map(id_str), rel2, file_name, mime2, size as i64, id_str(user), db::now_ts()],
            )?;
            Ok(())
        })
        .await;
    if let Err(e) = saved {
        let _ = tokio::fs::remove_file(&path).await;
        return Err(e);
    }
    Ok(Asset { id, page_id: page, file_name: up.name, mime, size })
}

async fn upload(State(st): State<AppState>, user: AuthUser, Path(page): Path<Id>, form: Multipart) -> ApiResult<Json<Asset>> {
    let u = user.clone();
    let workspace = st
        .db
        .run(move |c| {
            require_edit(c, u.id, &u.email, page)?;
            Ok(c.query_row("SELECT workspace_id FROM pages WHERE id = ?", [id_str(page)], |r| db::get_id(r, "workspace_id"))?)
        })
        .await?;
    let up = read_file(form).await?;
    Ok(Json(store(&st, user.id, Some(workspace), Some(page), up).await?))
}

async fn upload_avatar(State(st): State<AppState>, user: AuthUser, form: Multipart) -> ApiResult<Json<User>> {
    let up = read_file(form).await?;
    if sniff_image(&up.data).is_none() {
        return Err(AppError::bad_request("Use a PNG, JPEG, GIF or WebP picture"));
    }
    let asset = store(&st, user.id, None, None, up).await?;
    let old = st
        .db
        .write(move |tx| {
            let old: Option<String> = tx.query_row("SELECT avatar FROM users WHERE id = ?", [id_str(user.id)], |r| r.get(0))?;
            tx.execute("UPDATE users SET avatar = ? WHERE id = ?", params![id_str(asset.id), id_str(user.id)])?;
            let mut files = Vec::new();
            if let Some(old) = old {
                if let Some(path) = optional(tx.query_row("SELECT path FROM assets WHERE id = ?", [&old], |r| r.get::<_, String>(0)))? {
                    files.push(path);
                }
                tx.execute("DELETE FROM assets WHERE id = ?", [&old])?;
            }
            Ok((files, load_user(tx, user.id)?))
        })
        .await?;
    remove_files(&st, old.0).await;
    let peers = st.db.run(move |c| crate::workspaces::peers_of(c, user.id)).await?;
    st.hub.notify(peers.into_iter().chain([user.id]), note_core::api::Topic::Profile);
    Ok(Json(old.1))
}

async fn download(State(st): State<AppState>, user: AuthUser, Path(id): Path<Id>) -> ApiResult<Response> {
    let (path, file_name, mime) = st
        .db
        .run(move |c| {
            let row: Option<(Option<Id>, String, String, String)> = optional(c.query_row(
                "SELECT page_id, path, file_name, mime FROM assets WHERE id = ?",
                [id_str(id)],
                |r| Ok((db::get_opt_id(r, "page_id")?, r.get(1)?, r.get(2)?, r.get(3)?)),
            ))?;
            let (page, path, name, mime) = row.ok_or_else(|| AppError::not_found("File not found"))?;
            // Files without a page are profile pictures, which any signed-in user may see.
            if let Some(page) = page {
                require_view(c, user.id, &user.email, page).map_err(|_| AppError::not_found("File not found"))?;
            }
            Ok((path, name, mime))
        })
        .await?;
    let data = tokio::fs::read(st.config.assets_dir().join(&path)).await.map_err(|_| AppError::not_found("File not found"))?;
    let mut res = Response::new(Body::from(data));
    let headers = res.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_str(&mime).unwrap_or(HeaderValue::from_static("application/octet-stream")));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=300"));
    headers.insert("X-Content-Type-Options", HeaderValue::from_static("nosniff"));
    let disposition = crate::export_api::content_disposition(if mime.starts_with("image/") { "inline" } else { "attachment" }, &file_name);
    if let Ok(v) = HeaderValue::from_str(&disposition) {
        headers.insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(res)
}

/// New contents for a page's file, under the same id and name (the app sends a file back
/// after it was saved in another program). Needs edit rights on the page.
async fn replace(State(st): State<AppState>, user: AuthUser, Path(id): Path<Id>, form: Multipart) -> ApiResult<Json<Asset>> {
    let (page, path, file_name) = st
        .db
        .run(move |c| {
            let row: Option<(Option<Id>, Option<Id>, String, String)> = optional(c.query_row(
                "SELECT workspace_id, page_id, path, file_name FROM assets WHERE id = ?",
                [id_str(id)],
                |r| Ok((db::get_opt_id(r, "workspace_id")?, db::get_opt_id(r, "page_id")?, r.get(2)?, r.get(3)?)),
            ))?;
            let (workspace, page, path, name) = row.ok_or_else(|| AppError::not_found("File not found"))?;
            match (workspace, page) {
                (_, Some(page)) => {
                    require_view(c, user.id, &user.email, page).map_err(|_| AppError::not_found("File not found"))?;
                    require_edit(c, user.id, &user.email, page)?;
                }
                // A vault's file no page was tied to yet: the workspace's editors'.
                (Some(ws), None) => match crate::workspaces::role_of(c, ws, user.id)? {
                    Some(role) if role.can_edit() => {}
                    Some(_) => return Err(AppError::forbidden("You can't change this file")),
                    None => return Err(AppError::not_found("File not found")),
                },
                // Profile pictures are changed by uploading a new one.
                (None, None) => return Err(AppError::not_found("File not found")),
            }
            Ok((page, path, name))
        })
        .await?;
    let up = read_file(form).await?;
    validate_upload(&file_name, &up.declared, up.data.len())?;
    if path.split('/').any(|part| part == "..") {
        return Err(AppError::not_found("File not found"));
    }
    let mime = sniff_image(&up.data).unwrap_or("application/octet-stream").to_owned();
    let size = up.data.len() as u64;
    let root = st.config.assets_dir();
    let rel = path.clone();
    // Through a file beside it and a rename: other apps (and downloads) never see half of it.
    tokio::task::spawn_blocking(move || crate::vault::files::write(&root, &rel, &up.data)).await.map_err(|e| AppError::internal(e.to_string()))??;
    let mime2 = mime.clone();
    st.db
        .write(move |tx| {
            tx.execute("UPDATE assets SET mime = ?, size = ? WHERE id = ?", params![mime2, size as i64, id_str(id)])?;
            Ok(())
        })
        .await?;
    Ok(Json(Asset { id, page_id: page, file_name, mime, size }))
}

/// The files of pages deleted for good (after their rows are gone): in a vault they go to
/// `.deleted/` with the notes (files in a page's folder went there with it), elsewhere
/// they are deleted.
pub async fn discard_files(st: &AppState, paths: Vec<String>) {
    if st.config.vault.is_none() {
        return remove_files(st, paths).await;
    }
    let root = st.config.assets_dir();
    let _ = tokio::task::spawn_blocking(move || {
        for rel in paths.iter().filter(|rel| !rel.split('/').any(|part| part == "..") && rel.starts_with(&format!("{}/", note_core::vault::ASSETS_DIR))) {
            let to = crate::vault::files::free_path(&root, &format!("{}/{rel}", note_core::vault::DELETED_DIR));
            if let Err(e) = crate::vault::files::rename(&root, rel, &to) {
                tracing::warn!("could not move {rel}: {e}");
            }
        }
    })
    .await;
}

/// Deletes stored files (after their rows are gone); failures are only logged.
pub async fn remove_files(st: &AppState, paths: Vec<String>) {
    let root = st.config.assets_dir();
    for rel in paths {
        // Stored names never hold a `/`, but `..` inside one (`v1..2.txt`) is just a name.
        if rel.split('/').any(|part| part == "..") || !st.config.owns_file(&rel) {
            continue;
        }
        if let Err(e) = tokio::fs::remove_file(root.join(&rel)).await
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!("could not remove {rel}: {e}");
        }
    }
}
