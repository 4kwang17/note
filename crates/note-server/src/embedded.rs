//! The server kept inside the app, without a socket: no port is opened, requests are handed
//! straight to the router and the live channel runs over in-memory channels. The app keeps a
//! vault this way, so it works on a computer with no network at all.

use std::sync::Mutex;

use axum::Router;
use axum::body::Body;
use note_core::api::{ClientMsg, ServerMsg};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tower::ServiceExt;

use crate::auth::{token_hash, user_for_token};
use crate::{AppState, Config, docs, router, vault};

type Stopper = (oneshot::Sender<()>, JoinHandle<()>);

/// An answer to [`Embedded::request`].
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// A server running inside the app.
pub struct Embedded {
    pub state: AppState,
    router: Router,
    saver: Mutex<Option<Stopper>>,
    syncer: Mutex<Option<Stopper>>,
}

/// Opens the data directory (reading in the vault, if any, when the cache is new: one it
/// knows answers at once and is read in the background) and starts the background work,
/// without listening anywhere.
pub async fn start(config: Config) -> anyhow::Result<Embedded> {
    let state = AppState::open(config)?;
    vault::open(&state).await?;
    let (stop_saver, saver_stop) = oneshot::channel::<()>();
    let saver = docs::spawn_saver(state.clone(), saver_stop);
    let (stop_syncer, syncer_stop) = oneshot::channel::<()>();
    let syncer = vault::spawn(state.clone(), syncer_stop).map(|task| (stop_syncer, task));
    let router = router(state.clone());
    Ok(Embedded { state, router, saver: Mutex::new(Some((stop_saver, saver))), syncer: Mutex::new(syncer) })
}

impl Embedded {
    /// Runs one request, as if it came over HTTP (`path` with its query).
    pub async fn request(&self, method: &str, path: &str, headers: &[(&str, String)], body: Vec<u8>) -> Reply {
        let mut req = axum::http::Request::builder().method(method).uri(path);
        for (name, value) in headers {
            req = req.header(*name, value);
        }
        let req = match req.body(Body::from(body)) {
            Ok(req) => req,
            Err(e) => return Reply { status: 400, headers: Vec::new(), body: serde_json::to_vec(&note_core::api::ApiError { error: e.to_string() }).unwrap_or_default() },
        };
        let res = match self.router.clone().oneshot(req).await {
            Ok(res) => res,
            Err(never) => match never {},
        };
        let status = res.status().as_u16();
        let headers = res.headers().iter().filter_map(|(n, v)| Some((n.as_str().to_owned(), v.to_str().ok()?.to_owned()))).collect();
        let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.map(|b| b.to_vec()).unwrap_or_default();
        Reply { status, headers, body }
    }

    /// Opens a live channel for the session `token`, as `/api/ws` does: messages to the
    /// server go in the sender, its own come out of the receiver. `None` when the token
    /// isn't a session. The channel ends when the sender is dropped.
    pub async fn live(&self, token: &str) -> Option<(UnboundedSender<ClientMsg>, UnboundedReceiver<ServerMsg>)> {
        let session = token_hash(token);
        let token = token.to_owned();
        let user = self.state.db.run(move |c| user_for_token(c, &token)).await.ok()??;
        let (to_server, messages) = unbounded_channel::<ClientMsg>();
        let (tx, from_server) = unbounded_channel::<ServerMsg>();
        tokio::spawn(crate::ws::channel(self.state.clone(), user, session, tx, messages));
        Some((to_server, from_server))
    }

    /// Ends live channels, saves open pages and writes the vault. Later calls do nothing.
    pub async fn stop(&self) {
        self.state.hub.close_all();
        let saver = self.saver.lock().expect("embedded").take();
        if let Some((tx, saver)) = saver {
            let _ = tx.send(());
            let _ = saver.await;
        }
        let syncer = self.syncer.lock().expect("embedded").take();
        if let Some((tx, syncer)) = syncer {
            let _ = tx.send(());
            let _ = syncer.await;
        }
    }
}
