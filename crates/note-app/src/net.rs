//! Talking to the server without blocking the UI.
//!
//! Requests run on a background tokio runtime. Each finishes by sending a closure back to
//! the UI thread, which runs it against the app state on the next frame (and asks egui to
//! repaint). The live WebSocket reconnects by itself and reports its status the same way.

use std::future::Future;
use std::pin::Pin;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use note_core::api::{ApiError, ClientMsg, ServerMsg};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

use crate::app::State;

/// Work to run on the UI thread.
pub type Job = Box<dyn FnOnce(&mut State) + Send>;

/// A failed request: HTTP status (0 when the server couldn't be reached) and a message
/// to show.
#[derive(Clone, Debug)]
pub struct ApiErr {
    pub status: u16,
    pub message: String,
}

impl std::fmt::Display for ApiErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

pub type ApiResult<T> = Result<T, ApiErr>;

/// Client for one server, with the session token: over HTTP, or handed straight to a server
/// kept inside the app (a vault), with no network involved.
#[derive(Clone)]
pub struct Api {
    client: reqwest::Client,
    base: Arc<RwLock<String>>,
    token: Arc<RwLock<Option<String>>>,
    embedded: Arc<RwLock<Option<Arc<note_server::embedded::Embedded>>>>,
}

/// What a request carries.
enum Payload {
    None,
    Json(Vec<u8>),
    Form(Vec<Field>),
}

/// A multipart field: name, file name, type, contents.
type Field = (String, Option<String>, Option<String>, Vec<u8>);

/// A server's answer, however it came.
struct Reply {
    status: u16,
    disposition: Option<String>,
    body: Vec<u8>,
}

impl Api {
    pub fn new() -> Api {
        let client = reqwest::Client::builder().timeout(Duration::from_secs(60)).build().expect("http client");
        Api { client, base: Arc::new(RwLock::new(String::new())), token: Arc::new(RwLock::new(None)), embedded: Arc::new(RwLock::new(None)) }
    }

    /// Talks to a server over HTTP from now on.
    pub fn set_base(&self, base: &str) {
        *self.embedded.write().expect("api") = None;
        *self.base.write().expect("api") = base.trim_end_matches('/').to_owned();
    }

    /// The server's address; empty for a server inside the app.
    pub fn base(&self) -> String {
        self.base.read().expect("api").clone()
    }

    /// Talks to a server inside the app from now on.
    pub fn set_embedded(&self, server: Arc<note_server::embedded::Embedded>) {
        self.base.write().expect("api").clear();
        *self.embedded.write().expect("api") = Some(server);
    }

    pub fn embedded(&self) -> Option<Arc<note_server::embedded::Embedded>> {
        self.embedded.read().expect("api").clone()
    }

    pub fn set_token(&self, token: Option<String>) {
        *self.token.write().expect("api") = token;
    }

    pub fn token(&self) -> Option<String> {
        self.token.read().expect("api").clone()
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base())
    }

    async fn call(&self, method: reqwest::Method, path: &str, payload: Payload, timeout: Duration) -> ApiResult<Reply> {
        if let Some(server) = self.embedded() {
            let mut headers = Vec::new();
            if let Some(t) = self.token() {
                headers.push(("authorization", format!("Bearer {t}")));
            }
            let body = match payload {
                Payload::None => Vec::new(),
                Payload::Json(body) => {
                    headers.push(("content-type", "application/json".into()));
                    body
                }
                Payload::Form(fields) => {
                    let boundary = format!("notes-{}", uuid::Uuid::new_v4().simple());
                    headers.push(("content-type", format!("multipart/form-data; boundary={boundary}")));
                    multipart_body(&boundary, fields)
                }
            };
            let reply = server.request(method.as_str(), path, &headers, body).await;
            return Ok(Reply { status: reply.status, disposition: reply.header("content-disposition").map(str::to_owned), body: reply.body });
        }
        let mut req = self.client.request(method, self.url(path)).timeout(timeout);
        if let Some(t) = self.token() {
            req = req.bearer_auth(t);
        }
        req = match payload {
            Payload::None => req,
            Payload::Json(body) => req.header(reqwest::header::CONTENT_TYPE, "application/json").body(body),
            Payload::Form(fields) => {
                let mut form = reqwest::multipart::Form::new();
                for (name, file_name, mime, data) in fields {
                    let mut part = reqwest::multipart::Part::bytes(data);
                    if let Some(f) = file_name {
                        part = part.file_name(f);
                    }
                    if let Some(m) = mime {
                        part = part.mime_str(&m).map_err(|e| ApiErr { status: 0, message: e.to_string() })?;
                    }
                    form = form.part(name, part);
                }
                req.multipart(form)
            }
        };
        let res = req.send().await.map_err(|e| ApiErr {
            status: 0,
            message: if e.is_timeout() { "The server took too long to answer".into() } else { "Can't reach the server".into() },
        })?;
        let status = res.status().as_u16();
        let disposition = res.headers().get(reqwest::header::CONTENT_DISPOSITION).and_then(|v| v.to_str().ok()).map(str::to_owned);
        let body = res.bytes().await.map_err(|e| ApiErr { status: 0, message: e.to_string() })?.to_vec();
        Ok(Reply { status, disposition, body })
    }

    fn json<B: Serialize + ?Sized>(body: &B) -> ApiResult<Payload> {
        serde_json::to_vec(body).map(Payload::Json).map_err(|e| ApiErr { status: 0, message: e.to_string() })
    }

    fn failed(reply: &Reply) -> ApiErr {
        let message = match serde_json::from_slice::<ApiError>(&reply.body) {
            Ok(e) => e.error,
            Err(_) => format!("The server answered {}", reqwest::StatusCode::from_u16(reply.status).map(|s| s.to_string()).unwrap_or_else(|_| reply.status.to_string())),
        };
        ApiErr { status: reply.status, message }
    }

    fn finish<T: DeserializeOwned>(reply: ApiResult<Reply>) -> ApiResult<T> {
        let reply = reply?;
        if (200..300).contains(&reply.status) {
            return serde_json::from_slice::<T>(&reply.body).map_err(|e| ApiErr { status: reply.status, message: format!("Unexpected answer from the server ({e})") });
        }
        Err(Self::failed(&reply))
    }

    const TIMEOUT: Duration = Duration::from_secs(60);

    pub async fn get<T: DeserializeOwned>(&self, path: &str) -> ApiResult<T> {
        Self::finish(self.call(reqwest::Method::GET, path, Payload::None, Self::TIMEOUT).await)
    }

    pub async fn post<B: Serialize + ?Sized, T: DeserializeOwned>(&self, path: &str, body: &B) -> ApiResult<T> {
        Self::finish(self.call(reqwest::Method::POST, path, Self::json(body)?, Self::TIMEOUT).await)
    }

    pub async fn put<B: Serialize + ?Sized, T: DeserializeOwned>(&self, path: &str, body: &B) -> ApiResult<T> {
        Self::finish(self.call(reqwest::Method::PUT, path, Self::json(body)?, Self::TIMEOUT).await)
    }

    pub async fn patch<B: Serialize + ?Sized, T: DeserializeOwned>(&self, path: &str, body: &B) -> ApiResult<T> {
        Self::finish(self.call(reqwest::Method::PATCH, path, Self::json(body)?, Self::TIMEOUT).await)
    }

    pub async fn delete<T: DeserializeOwned>(&self, path: &str) -> ApiResult<T> {
        Self::finish(self.call(reqwest::Method::DELETE, path, Payload::None, Self::TIMEOUT).await)
    }

    /// Uploads a file as multipart field `file`.
    pub async fn upload<T: DeserializeOwned>(&self, path: &str, file_name: &str, mime: &str, data: Vec<u8>) -> ApiResult<T> {
        self.send_file(reqwest::Method::POST, path, file_name, mime, data).await
    }

    /// New contents for a stored file, the same way.
    pub async fn replace<T: DeserializeOwned>(&self, path: &str, file_name: &str, mime: &str, data: Vec<u8>) -> ApiResult<T> {
        self.send_file(reqwest::Method::PUT, path, file_name, mime, data).await
    }

    async fn send_file<T: DeserializeOwned>(&self, method: reqwest::Method, path: &str, file_name: &str, mime: &str, data: Vec<u8>) -> ApiResult<T> {
        let form = Payload::Form(vec![("file".into(), Some(file_name.to_owned()), Some(mime.to_owned()), data)]);
        Self::finish(self.call(method, path, form, Self::TIMEOUT).await)
    }

    /// Imports files (named by their paths) into a workspace; big uploads get ten minutes.
    pub async fn import(&self, workspace: note_core::api::Id, files: Vec<(String, Vec<u8>)>, options: &note_core::api::ImportOptions) -> ApiResult<note_core::api::ImportResult> {
        let options = serde_json::to_string(options).map_err(|e| ApiErr { status: 0, message: e.to_string() })?;
        let mut fields = vec![("options".to_owned(), None, None, options.into_bytes())];
        fields.extend(files.into_iter().map(|(name, data)| ("file".to_owned(), Some(name), None, data)));
        Self::finish(self.call(reqwest::Method::POST, &format!("/api/workspaces/{workspace}/import"), Payload::Form(fields), Duration::from_secs(600)).await)
    }

    /// Downloads raw bytes and the file name from `Content-Disposition`, if any.
    pub async fn download(&self, path: &str) -> ApiResult<(Vec<u8>, Option<String>)> {
        let reply = self.call(reqwest::Method::GET, path, Payload::None, Self::TIMEOUT).await?;
        if !(200..300).contains(&reply.status) {
            return Err(Self::failed(&reply));
        }
        let name = reply.disposition.as_deref().and_then(file_name_from_disposition);
        Ok((reply.body, name))
    }

    /// The WebSocket URL of the live channel.
    pub fn ws_url(&self) -> String {
        let base = self.base();
        let base = base.replacen("https://", "wss://", 1).replacen("http://", "ws://", 1);
        format!("{base}/api/ws")
    }
}

impl Default for Api {
    fn default() -> Self {
        Api::new()
    }
}

/// The UTF-8 `filename*` of a `Content-Disposition` header, else the plain `filename`.
pub fn file_name_from_disposition(v: &str) -> Option<String> {
    if let Some(i) = v.find("filename*=UTF-8''") {
        let enc = v[i + "filename*=UTF-8''".len()..].split(';').next()?.trim();
        let mut bytes = Vec::new();
        let raw = enc.as_bytes();
        let mut k = 0;
        while k < raw.len() {
            if raw[k] == b'%'
                && k + 2 < raw.len()
                && let Ok(b) = u8::from_str_radix(&enc[k + 1..k + 3], 16)
            {
                bytes.push(b);
                k += 3;
                continue;
            }
            bytes.push(raw[k]);
            k += 1;
        }
        return String::from_utf8(bytes).ok();
    }
    let i = v.find("filename=\"")?;
    let rest = &v[i + 10..];
    Some(rest[..rest.find('"')?].to_owned())
}

/// A `multipart/form-data` body of `fields` (name, file name, type, contents).
fn multipart_body(boundary: &str, fields: Vec<Field>) -> Vec<u8> {
    let quoted = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"").replace(['\r', '\n'], " ");
    let mut body = Vec::new();
    for (name, file_name, mime, data) in fields {
        body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"", quoted(&name)).as_bytes());
        if let Some(f) = file_name {
            body.extend_from_slice(format!("; filename=\"{}\"", quoted(&f)).as_bytes());
        }
        body.extend_from_slice(b"\r\n");
        if let Some(m) = mime {
            body.extend_from_slice(format!("Content-Type: {m}\r\n").as_bytes());
        }
        body.extend_from_slice(b"\r\n");
        body.extend_from_slice(&data);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    body
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveStatus {
    Connecting,
    Connected,
    Offline,
}

/// How many threads background work gets: every core but one, which the window keeps, so
/// reading a large vault uses the whole computer without the window stalling.
pub fn workers() -> usize {
    std::thread::available_parallelism().map_or(2, std::num::NonZero::get).saturating_sub(1).max(1)
}

/// Sizes the pool that reads and writes vaults and plans imports (rayon's, which would
/// otherwise take every core) to [`workers`]. Called once, before any of that runs.
pub fn size_work_pool() {
    let _ = rayon::ThreadPoolBuilder::new().num_threads(workers()).thread_name(|i| format!("notes-work-{i}")).build_global();
}

/// The background runtime and the queue back to the UI.
pub struct Net {
    pub rt: Arc<Runtime>,
    pub api: Api,
    tx: Sender<Job>,
    rx: Receiver<Job>,
    pub ctx: egui::Context,
    live_tx: Option<UnboundedSender<ClientMsg>>,
    live_task: Option<tokio::task::JoinHandle<()>>,
    /// Requests that must reach the server in the order they were made, run one by one.
    in_order: UnboundedSender<Pin<Box<dyn Future<Output = ()> + Send>>>,
}

impl Net {
    pub fn new(ctx: egui::Context) -> Net {
        // Requests mostly wait; the heavy work (reading a vault) goes to the blocking and rayon pools.
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(workers().clamp(2, 8)).enable_all().thread_name("notes-net").build().expect("tokio runtime");
        let (tx, rx) = channel();
        let (in_order, mut queue) = unbounded_channel::<Pin<Box<dyn Future<Output = ()> + Send>>>();
        rt.spawn(async move {
            while let Some(request) = queue.recv().await {
                request.await;
            }
        });
        Net { rt: Arc::new(rt), api: Api::new(), tx, rx, ctx, live_tx: None, live_task: None, in_order }
    }

    /// A sender other code can post UI work through.
    pub fn poster(&self) -> Poster {
        Poster { tx: self.tx.clone(), ctx: self.ctx.clone() }
    }

    /// Runs `fut` in the background, then `then` on the UI thread with its output.
    pub fn spawn<T, F, C>(&self, fut: F, then: C)
    where
        T: Send + 'static,
        F: Future<Output = T> + Send + 'static,
        C: FnOnce(&mut State, T) + Send + 'static,
    {
        let poster = self.poster();
        self.rt.spawn(async move {
            let out = fut.await;
            poster.post(move |st| then(st, out));
        });
    }

    /// Like [`Net::spawn`], but after every earlier `spawn_in_order` request has finished:
    /// changes to pages reach the server in the order they were made (a quick "restore"
    /// can't overtake the "trash" before it, nor a rename the page's creation).
    pub fn spawn_in_order<T, F, C>(&self, fut: F, then: C)
    where
        T: Send + 'static,
        F: Future<Output = T> + Send + 'static,
        C: FnOnce(&mut State, T) + Send + 'static,
    {
        let poster = self.poster();
        let _ = self.in_order.send(Box::pin(async move {
            let out = fut.await;
            poster.post(move |st| then(st, out));
        }));
    }

    /// Jobs waiting for the UI thread.
    pub fn drain(&self) -> Vec<Job> {
        self.rx.try_iter().collect()
    }

    /// Sends a message on the live channel (dropped while disconnected; page bodies
    /// resync on reconnect).
    pub fn send(&self, msg: ClientMsg) {
        if let Some(tx) = &self.live_tx {
            let _ = tx.send(msg);
        }
    }

    /// (Re)starts the live channel for the current server and token.
    pub fn connect_live(&mut self) {
        self.disconnect_live();
        let (tx, mut rx) = unbounded_channel::<ClientMsg>();
        self.live_tx = Some(tx);
        let api = self.api.clone();
        let poster = self.poster();
        if let Some(server) = api.embedded() {
            self.live_task = Some(self.rt.spawn(async move {
                let Some(token) = api.token() else { return };
                let Some((to_server, mut from_server)) = server.live(&token).await else {
                    poster.post(super::app::State::on_session_expired);
                    return;
                };
                poster.post(|st| st.on_live_status(LiveStatus::Connected));
                loop {
                    tokio::select! {
                        out = rx.recv() => {
                            let Some(msg) = out else { return };
                            if to_server.send(msg).is_err() { break; }
                        }
                        incoming = from_server.recv() => match incoming {
                            Some(msg) => poster.post(move |st| st.on_server(msg)),
                            None => break,
                        }
                    }
                }
                // The server inside the app stopped (the vault is closing).
                poster.post(|st| st.on_live_status(LiveStatus::Offline));
            }));
            return;
        }
        let task = self.rt.spawn(async move {
            let mut backoff = 1u64;
            loop {
                poster.post(|st| st.on_live_status(LiveStatus::Connecting));
                let Some(token) = api.token() else { return };
                let Ok(mut req) = api.ws_url().into_client_request() else { return };
                if let Ok(v) = format!("Bearer {token}").parse() {
                    req.headers_mut().insert("Authorization", v);
                }
                match tokio_tungstenite::connect_async(req).await {
                    Ok((socket, _)) => {
                        backoff = 1;
                        let (mut sink, mut stream) = socket.split();
                        // Updates queued while offline would reach the server before the pages
                        // are subscribed again; the resync on `Synced` covers them instead.
                        while rx.try_recv().is_ok() {}
                        poster.post(|st| st.on_live_status(LiveStatus::Connected));
                        let mut ping = tokio::time::interval(Duration::from_secs(20));
                        loop {
                            tokio::select! {
                                out = rx.recv() => {
                                    let Some(msg) = out else { return };
                                    let Ok(text) = serde_json::to_string(&msg) else { continue };
                                    if sink.send(Message::Text(text.into())).await.is_err() { break; }
                                }
                                incoming = stream.next() => {
                                    match incoming {
                                        Some(Ok(Message::Text(text))) => {
                                            if let Ok(msg) = serde_json::from_str::<ServerMsg>(&text) {
                                                poster.post(move |st| st.on_server(msg));
                                            }
                                        }
                                        Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                                        _ => {}
                                    }
                                }
                                _ = ping.tick() => {
                                    let Ok(text) = serde_json::to_string(&ClientMsg::Ping) else { continue };
                                    if sink.send(Message::Text(text.into())).await.is_err() { break; }
                                }
                            }
                        }
                    }
                    Err(e) => {
                        let unauthorized = matches!(&e, tokio_tungstenite::tungstenite::Error::Http(r) if r.status() == 401);
                        if unauthorized {
                            poster.post(super::app::State::on_session_expired);
                            return;
                        }
                    }
                }
                poster.post(|st| st.on_live_status(LiveStatus::Offline));
                // Messages sent while offline are stale once we're back.
                while rx.try_recv().is_ok() {}
                tokio::time::sleep(Duration::from_secs(backoff)).await;
                backoff = (backoff * 2).min(10);
            }
        });
        self.live_task = Some(task);
    }

    pub fn disconnect_live(&mut self) {
        if let Some(task) = self.live_task.take() {
            task.abort();
        }
        self.live_tx = None;
    }

    pub fn ctx(&self) -> &egui::Context {
        &self.ctx
    }
}

/// Posts work to the UI thread from anywhere.
#[derive(Clone)]
pub struct Poster {
    tx: Sender<Job>,
    pub ctx: egui::Context,
}

impl Poster {
    pub fn post(&self, job: impl FnOnce(&mut State) + Send + 'static) {
        let _ = self.tx.send(Box::new(job));
        self.ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disposition_names() {
        assert_eq!(file_name_from_disposition("attachment; filename=\"a.md\"; filename*=UTF-8''%EC%9D%BC%EA%B8%B0.md").as_deref(), Some("일기.md"));
        assert_eq!(file_name_from_disposition("attachment; filename=\"a b.zip\"").as_deref(), Some("a b.zip"));
    }
}
