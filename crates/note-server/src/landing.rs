//! Plain pages for links opened in a browser: invite links and shared-page links point
//! at the server, but they're meant for the Notes app.

use axum::extract::Path;
use axum::response::Html;
use axum::{Router, routing};

use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", routing::get(home))
        .route("/invite/{token}", routing::get(invite))
        .route("/shared/{page}", routing::get(shared))
}

fn escape(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '<' => "&lt;".to_owned(),
            '>' => "&gt;".to_owned(),
            '&' => "&amp;".to_owned(),
            '"' => "&quot;".to_owned(),
            _ => c.to_string(),
        })
        .collect()
}

fn page(title: &str, body: &str) -> Html<String> {
    Html(format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>{title}</title><style>\
         :root{{color-scheme:light dark;--bg:#fff;--fg:#28282a;--muted:#787774;--card:#f7f7f5}}\
         @media (prefers-color-scheme:dark){{:root{{--bg:#191919;--fg:#dededc;--muted:#9b9b9b;--card:#252525}}}}\
         body{{margin:0;background:var(--bg);color:var(--fg);font:16px/1.6 -apple-system,BlinkMacSystemFont,'Apple SD Gothic Neo','Segoe UI',sans-serif}}\
         main{{max-width:520px;margin:12vh auto;padding:0 20px}}h1{{font-size:26px;margin:0 0 8px}}p{{color:var(--muted)}}\
         code{{display:block;background:var(--card);padding:10px 12px;border-radius:8px;word-break:break-all;color:var(--fg)}}\
         </style></head><body><main>{body}</main></body></html>"
    ))
}

async fn home() -> Html<String> {
    page(
        "Notes server",
        "<h1>📝 Notes server</h1><p>This server is running. Open the Notes app, choose <b>Connect to a server</b> and enter this page's address.</p>",
    )
}

async fn invite(Path(token): Path<String>) -> Html<String> {
    let token = escape(&token);
    page(
        "Join a workspace",
        &format!(
            "<h1>📝 You're invited</h1><p>Open the Notes app. If you're new, choose <b>Connect to a server</b> and paste this link; \
             if you're already signed in here, use <b>Join with an invite link</b> in the workspace menu.</p><code>/invite/{token}</code>\
             <p>Copy the full link from your browser's address bar.</p>"
        ),
    )
}

async fn shared(Path(_page): Path<String>) -> Html<String> {
    page(
        "A shared page",
        "<h1>📝 A page was shared with you</h1><p>Open the Notes app and sign in with the email it was shared with. \
         You'll find the page under <b>Shared with me</b> in the sidebar.</p>",
    )
}
