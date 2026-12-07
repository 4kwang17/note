//! Search over titles and bodies (`Ctrl+K`).
//!
//! `page_search` is an FTS5 table with the trigram tokenizer: terms of three or more
//! characters use the index (any substring, Korean included); shorter terms fall back to
//! a substring scan. Every term must match, in the title or the body.

use std::collections::HashSet;

use axum::extract::{Path, Query, State};
use axum::{Json, Router, routing};
use note_core::api::{Id, SearchHit, SnippetPart};
use rusqlite::{Connection, params, params_from_iter};
use serde::Deserialize;

use crate::AppState;
use crate::access;
use crate::auth::AuthUser;
use crate::db::{self, id_str};
use crate::error::ApiResult;
use crate::workspaces::require_member;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/workspaces/{id}/search", routing::get(search))
}

const LIMIT: usize = 20;
const SNIPPET_CHARS: usize = 120;

/// The page's row in `page_search` (found through `page_search_rows`, since `page_id` isn't
/// indexed there).
const ROW: &str = "rowid = (SELECT row FROM page_search_rows WHERE page_id = ?)";

pub fn index_page(conn: &Connection, page: Id, title: &str, body: &str) -> ApiResult<()> {
    conn.prepare_cached(&format!("DELETE FROM page_search WHERE {ROW}"))?.execute([id_str(page)])?;
    conn.prepare_cached("INSERT INTO page_search (page_id, title, body) VALUES (?, ?, ?)")?.execute(params![id_str(page), title, body])?;
    conn.prepare_cached("INSERT OR REPLACE INTO page_search_rows (page_id, row) VALUES (?, ?)")?.execute(params![id_str(page), conn.last_insert_rowid()])?;
    Ok(())
}

pub fn index_title(conn: &Connection, page: Id, title: &str) -> ApiResult<()> {
    let n = conn.prepare_cached(&format!("UPDATE page_search SET title = ? WHERE {ROW}"))?.execute(params![title, id_str(page)])?;
    if n == 0 {
        index_page(conn, page, title, "")?;
    }
    Ok(())
}

pub fn index_body(conn: &Connection, page: Id, body: &str) -> ApiResult<()> {
    let n = conn.prepare_cached(&format!("UPDATE page_search SET body = ? WHERE {ROW}"))?.execute(params![body, id_str(page)])?;
    if n == 0 {
        let title: String = conn.query_row("SELECT title FROM pages WHERE id = ?", [id_str(page)], |r| r.get(0)).unwrap_or_default();
        index_page(conn, page, &title, body)?;
    }
    Ok(())
}

pub fn remove_page(conn: &Connection, page: Id) -> ApiResult<()> {
    conn.execute(&format!("DELETE FROM page_search WHERE {ROW}"), [id_str(page)])?;
    conn.execute("DELETE FROM page_search_rows WHERE page_id = ?", [id_str(page)])?;
    Ok(())
}

#[derive(Deserialize)]
struct SearchQuery {
    #[serde(default)]
    q: String,
}

/// Splits the query into terms (quoted phrases stay together).
fn terms(q: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in q.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                if !cur.trim().is_empty() {
                    out.push(cur.trim().to_owned());
                }
                cur.clear();
            }
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_owned());
    }
    out
}

fn like_pattern(term: &str) -> String {
    let escaped = term.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
    format!("%{escaped}%")
}

/// A window of `body` around the first match, with every term marked.
pub fn snippet(body: &str, terms: &[String]) -> Vec<SnippetPart> {
    let lower: Vec<char> = body.to_lowercase().chars().collect();
    let chars: Vec<char> = body.chars().collect();
    // `to_lowercase` can change lengths for a few scripts; fall back to no highlighting then.
    let aligned = lower.len() == chars.len();
    let needles: Vec<Vec<char>> = terms.iter().map(|t| t.to_lowercase().chars().collect()).filter(|t: &Vec<char>| !t.is_empty()).collect();
    let find = |from: usize, needle: &[char]| -> Option<usize> {
        if !aligned || needle.len() > lower.len() {
            return None;
        }
        (from..=lower.len() - needle.len()).find(|&i| lower[i..i + needle.len()] == *needle)
    };
    let first = needles.iter().filter_map(|n| find(0, n)).min();
    let start = match first {
        Some(pos) => pos.saturating_sub(SNIPPET_CHARS / 3),
        None => 0,
    };
    let end = (start + SNIPPET_CHARS).min(chars.len());
    let mut hits = vec![false; chars.len()];
    for n in &needles {
        let mut from = start;
        while let Some(pos) = find(from, n) {
            if pos >= end {
                break;
            }
            for h in hits.iter_mut().skip(pos).take(n.len()) {
                *h = true;
            }
            from = pos + 1;
        }
    }
    let mut parts: Vec<SnippetPart> = Vec::new();
    if start > 0 {
        parts.push(SnippetPart { text: "…".into(), hit: false });
    }
    for i in start..end {
        let c = if chars[i] == '\n' { ' ' } else { chars[i] };
        match parts.last_mut() {
            Some(last) if last.hit == hits[i] && !(i == start && start > 0) => last.text.push(c),
            _ => parts.push(SnippetPart { text: c.to_string(), hit: hits[i] }),
        }
    }
    if end < chars.len() {
        parts.push(SnippetPart { text: "…".into(), hit: false });
    }
    parts
}

pub fn run_search(conn: &Connection, user: &AuthUser, workspace: Id, q: &str) -> ApiResult<Vec<SearchHit>> {
    require_member(conn, workspace, user.id)?;
    let visible: Vec<note_core::api::Page> = access::visible_pages(conn, user.id, &user.email, workspace)?.into_iter().filter(note_core::api::Page::is_live).collect();
    let terms = terms(q);
    if terms.is_empty() {
        // Recently changed pages.
        let mut pages = visible;
        pages.sort_by_key(|p| std::cmp::Reverse(p.updated_at));
        return Ok(pages
            .into_iter()
            .take(LIMIT)
            .map(|p| SearchHit { id: p.id, workspace_id: p.workspace_id, title: p.title, icon: p.icon, snippet: Vec::new() })
            .collect());
    }
    let ids: HashSet<String> = visible.iter().map(|p| id_str(p.id)).collect();
    let ids_json = serde_json::to_string(&ids.iter().collect::<Vec<_>>()).unwrap_or_else(|_| "[]".into());

    let mut sql = String::from("SELECT page_id, title, body FROM page_search WHERE page_id IN (SELECT value FROM json_each(?))");
    let mut values: Vec<String> = vec![ids_json];
    let mut fts_terms = Vec::new();
    for t in &terms {
        if t.chars().count() >= 3 {
            fts_terms.push(format!("\"{}\"", t.replace('"', "\"\"")));
        } else {
            sql.push_str(" AND (title LIKE ? ESCAPE '\\' OR body LIKE ? ESCAPE '\\')");
            values.push(like_pattern(t));
            values.push(like_pattern(t));
        }
    }
    if !fts_terms.is_empty() {
        sql.push_str(" AND page_search MATCH ?");
        values.push(fts_terms.join(" AND "));
        sql.push_str(" ORDER BY bm25(page_search, 0.0, 8.0, 1.0)");
    }
    sql.push_str(" LIMIT 200");
    let mut stmt = conn.prepare(&sql)?;
    let rows: Vec<(String, String, String)> =
        stmt.query_map(params_from_iter(values), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;

    let by_id: std::collections::HashMap<String, &note_core::api::Page> = visible.iter().map(|p| (id_str(p.id), p)).collect();
    let mut hits: Vec<(i32, SearchHit, chrono::DateTime<chrono::Utc>)> = rows
        .into_iter()
        .filter_map(|(id, title, body)| {
            let page = by_id.get(&id)?;
            let lower_title = title.to_lowercase();
            // Title matches first.
            let title_score = terms.iter().filter(|t| lower_title.contains(&t.to_lowercase())).count() as i32;
            Some((title_score, SearchHit { id: page.id, workspace_id: page.workspace_id, title, icon: page.icon.clone(), snippet: snippet(&body, &terms) }, page.updated_at))
        })
        .collect();
    hits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.2.cmp(&a.2)));
    let _ = db::now();
    Ok(hits.into_iter().take(LIMIT).map(|(_, h, _)| h).collect())
}

async fn search(State(st): State<AppState>, user: AuthUser, Path(workspace): Path<Id>, Query(q): Query<SearchQuery>) -> ApiResult<Json<Vec<SearchHit>>> {
    Ok(Json(st.db.run(move |c| run_search(c, &user, workspace, &q.q)).await?))
}
