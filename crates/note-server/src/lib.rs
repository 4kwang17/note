//! Notes server: accounts, workspaces, the page tree, live page bodies (Yjs over a
//! WebSocket), sharing, search, files, export, calendar and health logs — over HTTP JSON,
//! stored in SQLite.
//!
//! The desktop app can also run this server in-process for single-machine use, listening on
//! a port ([`start`]) or, for a vault, without one ([`embedded::start`]).

pub mod access;
pub mod assets;
pub mod auth;
pub mod calendar;
pub mod config;
pub mod db;
pub mod docs;
pub mod embedded;
pub mod error;
pub mod export_api;
pub mod health;
pub mod hosted;
pub mod hub;
pub mod import_api;
pub mod landing;
pub mod pages;
pub mod search;
pub mod seed;
pub mod vault;
pub mod sharing;
pub mod workspaces;
pub mod ws;

use std::net::SocketAddr;
use std::ops::Deref;
use std::sync::Arc;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use tokio::net::TcpListener;
use tower_http::trace::TraceLayer;

pub use config::Config;
use db::Db;
use docs::Docs;
use hub::Hub;

pub struct Inner {
    pub db: Db,
    pub config: Config,
    pub hub: Hub,
    pub docs: Docs,
    /// The folder the workspace is kept in, when the server keeps a vault.
    pub vault: Option<Arc<vault::Vault>>,
}

/// Shared by every request handler.
#[derive(Clone)]
pub struct AppState(Arc<Inner>);

impl Deref for AppState {
    type Target = Inner;

    fn deref(&self) -> &Inner {
        &self.0
    }
}

impl AppState {
    pub fn open(config: Config) -> anyhow::Result<AppState> {
        std::fs::create_dir_all(&config.data_dir)?;
        std::fs::create_dir_all(config.assets_dir())?;
        let db = Db::open(&config.db_path())?;
        // No page is hosted yet: guests left by an app that ended without stopping go.
        let conn = db.conn()?;
        hosted::forget_guests(&conn)?;
        drop(conn);
        let vault = config.vault.clone().map(|root| Arc::new(vault::Vault::new(root)));
        Ok(AppState(Arc::new(Inner { db, config, hub: Hub::default(), docs: Docs::default(), vault })))
    }
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .merge(auth::routes())
        .merge(workspaces::routes())
        .merge(pages::routes())
        .merge(sharing::routes())
        .merge(search::routes())
        .merge(assets::routes())
        .merge(export_api::routes())
        .merge(import_api::routes())
        .merge(calendar::routes())
        .merge(health::routes())
        .merge(vault::routes())
        .merge(ws::routes())
        .merge(landing::routes())
        // Uploads are capped at 10 MB; leave room for multipart framing.
        .layer(DefaultBodyLimit::max(assets::MAX_UPLOAD_BODY as usize))
        .layer(axum::middleware::map_response(json_errors))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

/// Axum's own rejections (unreadable JSON, a bad path or query) come as plain text; the app
/// reads `{"error": …}` like every other error.
async fn json_errors(res: axum::response::Response) -> axum::response::Response {
    use axum::response::IntoResponse;
    let plain = res.headers().get(axum::http::header::CONTENT_TYPE).is_some_and(|v| v.as_bytes().starts_with(b"text/plain"));
    if !(plain && (res.status().is_client_error() || res.status().is_server_error())) {
        return res;
    }
    let (parts, body) = res.into_parts();
    let bytes = axum::body::to_bytes(body, 64 * 1024).await.unwrap_or_default();
    let error = String::from_utf8_lossy(&bytes).trim().to_owned();
    (parts.status, axum::Json(note_core::api::ApiError { error })).into_response()
}

/// A server running in the background.
pub struct Running {
    pub addr: SocketAddr,
    pub state: AppState,
    shutdown: Option<tokio::sync::oneshot::Sender<()>>,
    task: tokio::task::JoinHandle<()>,
    saver: Option<(tokio::sync::oneshot::Sender<()>, tokio::task::JoinHandle<()>)>,
    syncer: Option<(tokio::sync::oneshot::Sender<()>, tokio::task::JoinHandle<()>)>,
}

impl Running {
    /// Saves open pages and stops.
    pub async fn stop(mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        // Live connections are upgraded out of the HTTP server: end them too.
        self.state.hub.close_all();
        let _ = (&mut self.task).await;
        // The saver ends with a last flush of whatever is left.
        if let Some((tx, saver)) = self.saver.take() {
            let _ = tx.send(());
            let _ = saver.await;
        }
        // Then the vault gets what was saved last.
        if let Some((tx, syncer)) = self.syncer.take() {
            let _ = tx.send(());
            let _ = syncer.await;
        }
    }
}

/// Opens the data directory and starts serving on `config.bind` (port 0 picks a free one).
pub async fn start(config: Config) -> anyhow::Result<Running> {
    let state = AppState::open(config)?;
    vault::open(&state).await?;
    let listener = TcpListener::bind(state.config.bind).await?;
    let addr = listener.local_addr()?;
    let (stop_saver, saver_stop) = tokio::sync::oneshot::channel::<()>();
    let saver = docs::spawn_saver(state.clone(), saver_stop);
    let (stop_syncer, syncer_stop) = tokio::sync::oneshot::channel::<()>();
    let syncer = vault::spawn(state.clone(), syncer_stop).map(|task| (stop_syncer, task));
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let app = router(state.clone());
    let task = tokio::spawn(async move {
        let server = axum::serve(listener, app).with_graceful_shutdown(async {
            let _ = rx.await;
        });
        if let Err(e) = server.await {
            tracing::error!("server stopped: {e}");
        }
    });
    tracing::info!("Notes server listening on http://{addr}");
    Ok(Running { addr, state, shutdown: Some(tx), task, saver: Some((stop_saver, saver)), syncer })
}
