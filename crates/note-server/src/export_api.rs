//! `GET /api/export`: a page, a page with its sub-pages, or a whole workspace as Markdown
//! (a `.zip` with an `assets/` folder whenever there is more than one file).

use std::collections::{HashMap, HashSet};
use std::io::Write as _;

use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::{HeaderValue, header};
use axum::response::Response;
use axum::{Router, routing};
use note_core::api::{ExportScope, Id, Page};
use note_core::doc::{Block, BlockDoc};
use note_core::export::{ExportExtras, ExportInput, ExportOutput, ExportPage, ExportSource, build_export};
use r2d2::PooledConnection;
use r2d2_sqlite::SqliteConnectionManager;
use serde::Deserialize;
use yrs::Transact;

use crate::AppState;
use crate::access::{self, load_page};
use crate::auth::AuthUser;
use crate::db::{id_str, optional};
use crate::docs::doc_from_state;
use crate::error::{ApiResult, AppError};
use crate::workspaces::require_member;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/export", routing::get(export))
}

/// An `attachment` (or `inline`) header with an ASCII fallback plus the RFC 5987 UTF-8 name.
pub fn content_disposition(kind: &str, file_name: &str) -> String {
    let fallback: String = file_name.chars().map(|c| if (' '..='~').contains(&c) && c != '"' && c != '\\' { c } else { '_' }).collect();
    let mut encoded = String::new();
    for b in file_name.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~".contains(&b) {
            encoded.push(b as char);
        } else {
            encoded.push_str(&format!("%{b:02X}"));
        }
    }
    format!("{kind}; filename=\"{fallback}\"; filename*=UTF-8''{encoded}")
}

#[derive(Deserialize)]
struct ExportQuery {
    scope: ExportScope,
    page: Option<Id>,
    workspace: Option<Id>,
}

struct Source {
    conn: PooledConnection<SqliteConnectionManager>,
    states: HashMap<Id, Vec<u8>>,
    exported: HashSet<Id>,
    assets_dir: std::path::PathBuf,
    /// A vault's files are its one user's, whichever page they were first linked from.
    vault: bool,
}

impl ExportSource for Source {
    fn blocks(&self, page: Id) -> Result<Vec<Block>, String> {
        let state = self.states.get(&page).ok_or("the page body is missing")?;
        let doc = doc_from_state(Some(state));
        Ok(BlockDoc::new(&doc).read(&doc.transact()).blocks)
    }

    fn asset(&self, asset_id: &str) -> Option<(String, Vec<u8>)> {
        let row: Option<(Option<String>, String, String)> = optional(self.conn.query_row(
            "SELECT page_id, path, file_name FROM assets WHERE id = ?",
            [asset_id.to_lowercase()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        ))
        .ok()
        .flatten();
        let (page, path, name) = row?;
        // Only files of pages in this export: a body can't pull in someone else's file.
        let allowed = self.vault || page.is_some_and(|p| self.exported.contains(&crate::db::parse_id(&p)));
        if !allowed || path.split('/').any(|part| part == "..") {
            return None;
        }
        let data = std::fs::read(self.assets_dir.join(path)).ok()?;
        Some((name, data))
    }
}

fn to_export_page(p: &Page) -> ExportPage {
    ExportPage { id: p.id, parent_id: p.parent_id, title: p.title.clone(), icon: p.icon.clone(), position: p.position.clone() }
}

fn zip(files: Vec<note_core::export::ArchiveFile>) -> ApiResult<Vec<u8>> {
    let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for f in files {
        out.start_file(f.path, opts).map_err(AppError::internal)?;
        out.write_all(&f.data)?;
    }
    Ok(out.finish().map_err(AppError::internal)?.into_inner())
}

async fn export(State(st): State<AppState>, user: AuthUser, Query(q): Query<ExportQuery>) -> ApiResult<Response> {
    // 1. What to export (as the caller sees it).
    let u = user.clone();
    let (pages, roots, workspace, archive_name) = st
        .db
        .run(move |c| match q.scope {
            ExportScope::Page | ExportScope::Tree => {
                let id = q.page.ok_or_else(|| AppError::bad_request("Which page?"))?;
                let page = load_page(c, u.id, &u.email, id)?;
                if !page.is_live() {
                    return Err(AppError::bad_request("This page is in the trash"));
                }
                let mut pages = vec![page.clone()];
                if q.scope == ExportScope::Tree {
                    let visible = access::visible_pages(c, u.id, &u.email, page.workspace_id)?;
                    let subtree: HashSet<Id> = access::subtree_ids(c, id)?.into_iter().collect();
                    pages.extend(visible.into_iter().filter(|p| p.id != id && subtree.contains(&p.id) && p.is_live()));
                }
                let name = page.display_title().to_owned();
                Ok((pages, vec![id], page.workspace_id, name))
            }
            ExportScope::Workspace => {
                let ws = q.workspace.ok_or_else(|| AppError::bad_request("Which workspace?"))?;
                require_member(c, ws, u.id)?;
                let mut pages: Vec<Page> = access::visible_pages(c, u.id, &u.email, ws)?.into_iter().filter(|p| p.workspace_id == ws && p.is_live()).collect();
                pages.sort_by(note_core::tree::compare_pages);
                let ids: HashSet<Id> = pages.iter().map(|p| p.id).collect();
                let roots = pages.iter().filter(|p| p.parent_id.is_none_or(|parent| !ids.contains(&parent))).map(|p| p.id).collect();
                let name: String = c.query_row("SELECT name FROM workspaces WHERE id = ?", [id_str(ws)], |r| r.get(0))?;
                Ok((pages, roots, ws, name))
            }
        })
        .await?;

    // 2. Current bodies (open pages from memory).
    let mut states = HashMap::new();
    for p in &pages {
        if let Some(state) = st.docs.read_state(&st, p.id).await? {
            states.insert(p.id, state);
        }
    }

    // 3. Build the files off the async runtime.
    let scope = q.scope;
    let conn = st.db.conn()?;
    let assets_dir = st.config.assets_dir();
    let vault = st.config.vault.is_some();
    let output = tokio::task::spawn_blocking(move || -> ApiResult<ExportOutput> {
        let extras = if scope == ExportScope::Workspace {
            let events = crate::calendar::all_events(&conn, workspace)?;
            let entries = crate::health::all_entries(&conn, workspace)?;
            let mut stmt = conn.prepare("SELECT u.id, u.name, u.email FROM workspace_members m JOIN users u ON u.id = m.user_id WHERE m.workspace_id = ?")?;
            let names: HashMap<Id, String> = stmt
                .query_map([id_str(workspace)], |r| {
                    let (name, email): (String, String) = (r.get(1)?, r.get(2)?);
                    Ok((crate::db::get_id(r, "id")?, if name.trim().is_empty() { email } else { name }))
                })?
                .collect::<Result<_, _>>()?;
            drop(stmt);
            Some(ExportExtras { events, health: Some((entries, names)) })
        } else {
            None
        };
        let input = ExportInput { pages: pages.iter().map(to_export_page).collect(), root_ids: roots, mode: scope, archive_name, extras };
        let source = Source { exported: pages.iter().map(|p| p.id).collect(), conn, states, assets_dir, vault };
        build_export(&input, &source).map_err(|e| AppError::new(axum::http::StatusCode::BAD_GATEWAY, e.to_string()))
    })
    .await??;

    let (body, mime, file_name) = match output {
        ExportOutput::Markdown { file_name, content } => (content.into_bytes(), "text/markdown; charset=utf-8", file_name),
        ExportOutput::Archive { file_name, files } => (zip(files)?, "application/zip", file_name),
    };
    let mut res = Response::new(Body::from(body));
    let headers = res.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    if let Ok(v) = HeaderValue::from_str(&content_disposition("attachment", &file_name)) {
        headers.insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disposition() {
        assert_eq!(content_disposition("attachment", "a b.md"), "attachment; filename=\"a b.md\"; filename*=UTF-8''a%20b.md");
        assert_eq!(content_disposition("attachment", "일기.md"), "attachment; filename=\"__.md\"; filename*=UTF-8''%EC%9D%BC%EA%B8%B0.md");
    }
}
