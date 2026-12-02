//! Helpers for the integration tests: a server per test on a temporary data directory, a
//! small JSON client, sign-up, and a live (WebSocket) client that edits page bodies through
//! local `yrs` documents, as the app does.

#![allow(dead_code)]

use std::collections::VecDeque;
use std::fmt::Debug;
use std::future::Future;
use std::net::SocketAddr;
use std::time::Duration;

use futures_util::stream::SplitSink;
use futures_util::{SinkExt, StreamExt};
use note_core::api::{
    Access, ApiError, AuthResponse, Bytes, ClientMsg, CreateInvite, CreatePage, Id, Invite, Me, MovePage, Page, PageDetail,
    PageTree, Role, SearchHit, ServerMsg, SharePage, ShareList, ShareRole, SignupRequest, Topic, UpdateMember, UpdatePage,
    Workspace,
};
use note_core::doc::{BlockDoc, BlockType, DocView, NewBlock, Placement, ROOT, extract};
use note_core::rich::{Marks, RichText};
use reqwest::Method;
pub use reqwest::StatusCode;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use yrs::updates::decoder::Decode;
use yrs::updates::encoder::Encode;
use yrs::{Doc, ReadTxn, StateVector, Transact, TransactionMut, Update};

pub const PASSWORD: &str = "correct horse battery";
/// Longest wait for something the server does in the background (bodies are saved every
/// second) or for a live message. Generous, as passing waits end as soon as it happens: 5 s timed
/// out with the full suite running beside the app and its voices.
pub const WAIT: Duration = Duration::from_secs(15);
/// How long "nothing arrives" is watched for.
pub const QUIET: Duration = Duration::from_millis(400);

/// A 1×1 PNG.
pub const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00,
    0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78,
    0xda, 0x63, 0x64, 0x60, 0xf8, 0x5f, 0x0f, 0x00, 0x02, 0x87, 0x01, 0x80, 0xeb, 0x47, 0xba, 0x92, 0x00, 0x00, 0x00, 0x00, 0x49,
    0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

pub type ApiResult<T> = Result<T, (StatusCode, String)>;

/// Asserts that a request failed with `status`; returns the error message.
#[track_caller]
pub fn expect_status<T: Debug>(res: ApiResult<T>, status: StatusCode) -> String {
    match res {
        Err((s, message)) if s == status => message,
        other => panic!("expected {status}, got {other:?}"),
    }
}

/// Polls `check` until it returns `Some`, for up to [`WAIT`].
pub async fn eventually<T, F, Fut>(what: &str, mut check: F) -> T
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Option<T>>,
{
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        if let Some(v) = check().await {
            return v;
        }
        assert!(tokio::time::Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn http_client() -> reqwest::Client {
    reqwest::Client::builder().timeout(Duration::from_secs(30)).build().expect("http client")
}

fn config(dir: &std::path::Path, bind: SocketAddr, open_signup: bool) -> note_server::Config {
    note_server::Config { bind, open_signup, name: "Test Notes".into(), ..note_server::Config::new(dir) }
}

// ---------------------------------------------------------------------------
// Server
// ---------------------------------------------------------------------------

/// A server on its own temporary data directory and port.
pub struct Server {
    running: Option<note_server::Running>,
    pub dir: tempfile::TempDir,
    pub addr: SocketAddr,
    pub base: String,
    http: reqwest::Client,
    open_signup: bool,
}

impl Server {
    pub async fn start() -> Server {
        Server::start_with(true).await
    }

    pub async fn start_with(open_signup: bool) -> Server {
        let dir = tempfile::tempdir().expect("temp dir");
        let running = note_server::start(config(dir.path(), SocketAddr::from(([127, 0, 0, 1], 0)), open_signup)).await.expect("server starts");
        let addr = running.addr;
        Server { running: Some(running), dir, addr, base: format!("http://{addr}"), http: http_client(), open_signup }
    }

    pub fn state(&self) -> &note_server::AppState {
        &self.running.as_ref().expect("the server is running").state
    }

    /// A connection to the server's database, set up as the server's own (foreign keys on).
    pub fn db(&self) -> r2d2::PooledConnection<r2d2_sqlite::SqliteConnectionManager> {
        self.state().db.conn().expect("database connection")
    }

    /// Runs one SQL statement on the server's database; returns the changed rows.
    pub fn sql(&self, sql: &str, params: impl rusqlite::Params) -> usize {
        self.db().execute(sql, params).unwrap_or_else(|e| panic!("{sql}: {e}"))
    }

    /// One value from the database.
    pub fn sql_value<T: rusqlite::types::FromSql>(&self, sql: &str, params: impl rusqlite::Params) -> T {
        self.db().query_row(sql, params, |r| r.get(0)).unwrap_or_else(|e| panic!("{sql}: {e}"))
    }

    /// Saves open pages and stops.
    pub async fn stop(&mut self) {
        if let Some(running) = self.running.take() {
            running.stop().await;
        }
    }

    /// Stops and starts again on the same data directory and address.
    pub async fn restart(&mut self) {
        self.stop().await;
        let running = note_server::start(config(self.dir.path(), self.addr, self.open_signup)).await.expect("server restarts");
        self.running = Some(running);
    }

    /// A client without a session.
    pub fn api(&self) -> Api {
        Api { base: self.base.clone(), token: None, http: self.http.clone() }
    }

    pub fn path(&self, rel: &str) -> std::path::PathBuf {
        self.dir.path().join(rel)
    }

    pub async fn signup(&self, email: &str) -> User {
        self.signup_named(email, "").await
    }

    pub async fn signup_named(&self, email: &str, name: &str) -> User {
        let req = SignupRequest { email: email.into(), password: PASSWORD.into(), name: name.into() };
        let res: AuthResponse = self.api().post("/api/auth/signup", &req).await.unwrap_or_else(|e| panic!("sign-up of {email} failed: {e:?}"));
        self.user_for(res).await
    }

    pub async fn login(&self, email: &str, password: &str) -> ApiResult<User> {
        let res: AuthResponse = self.api().post("/api/auth/login", &note_core::api::LoginRequest { email: email.into(), password: password.into() }).await?;
        Ok(self.user_for(res).await)
    }

    async fn user_for(&self, res: AuthResponse) -> User {
        let api = self.api().with_token(&res.token);
        let me: Me = api.get("/api/me").await.expect("me");
        // The personal workspace is the oldest one.
        let ws = me.workspaces.first().expect("a personal workspace").id;
        User { api, user: res.user, token: res.token, ws }
    }

    /// Makes `member` a member of `owner`'s workspace `ws` (through an invite, then a role
    /// change for owners).
    pub async fn add_member(&self, owner: &User, ws: Id, member: &User, role: Role) {
        let invite_role = if role == Role::Viewer { Role::Viewer } else { Role::Editor };
        let invite: Invite = owner.api.post(&format!("/api/workspaces/{ws}/invites"), &CreateInvite { role: invite_role, email: None }).await.expect("invite");
        let _: Workspace = member.api.post(&format!("/api/invites/{}/accept", invite.token), &()).await.expect("accept invite");
        if role == Role::Owner {
            let _: () = owner.api.patch(&format!("/api/workspaces/{ws}/members/{}", member.id()), &UpdateMember { role }).await.expect("promote");
        }
    }

    pub async fn live(&self, user: &User) -> Live {
        Live::connect(&self.base, &user.token).await
    }

    /// A page's current body, as `user` gets it when opening the page.
    pub async fn body(&self, user: &User, page: Id) -> LiveDoc {
        let mut live = self.live(user).await;
        let doc = live.open(page).await.unwrap_or_else(|e| panic!("can't open {page}: {e}"));
        live.close().await;
        doc
    }
}

// ---------------------------------------------------------------------------
// HTTP client
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Api {
    pub base: String,
    pub token: Option<String>,
    http: reqwest::Client,
}

/// A downloaded file.
#[derive(Debug)]
pub struct Download {
    pub bytes: Vec<u8>,
    pub content_type: String,
    pub disposition: String,
    pub headers: reqwest::header::HeaderMap,
}

impl Api {
    /// A client of the server at `base` (`http://127.0.0.1:1234`).
    pub fn new(base: &str) -> Api {
        Api { base: base.to_owned(), token: None, http: http_client() }
    }

    pub fn with_token(&self, token: &str) -> Api {
        Api { token: Some(token.to_owned()), ..self.clone() }
    }

    fn req(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        let req = self.http.request(method, format!("{}{path}", self.base));
        match &self.token {
            Some(t) => req.bearer_auth(t),
            None => req,
        }
    }

    async fn finish<T: DeserializeOwned>(req: reqwest::RequestBuilder) -> ApiResult<T> {
        let res = req.send().await.expect("the server answers");
        let status = res.status();
        let text = res.text().await.expect("a body");
        if status.is_success() {
            return Ok(serde_json::from_str(&text).unwrap_or_else(|e| panic!("unexpected answer ({e}): {text}")));
        }
        let message = serde_json::from_str::<ApiError>(&text).map(|e| e.error).unwrap_or(text);
        Err((status, message))
    }

    pub async fn get<T: DeserializeOwned>(&self, path: &str) -> ApiResult<T> {
        Self::finish(self.req(Method::GET, path)).await
    }

    pub async fn get_query<T: DeserializeOwned>(&self, path: &str, query: &(impl Serialize + ?Sized)) -> ApiResult<T> {
        Self::finish(self.req(Method::GET, path).query(query)).await
    }

    pub async fn post<T: DeserializeOwned>(&self, path: &str, body: &(impl Serialize + ?Sized)) -> ApiResult<T> {
        Self::finish(self.req(Method::POST, path).json(body)).await
    }

    pub async fn put<T: DeserializeOwned>(&self, path: &str, body: &(impl Serialize + ?Sized)) -> ApiResult<T> {
        Self::finish(self.req(Method::PUT, path).json(body)).await
    }

    pub async fn patch<T: DeserializeOwned>(&self, path: &str, body: &(impl Serialize + ?Sized)) -> ApiResult<T> {
        Self::finish(self.req(Method::PATCH, path).json(body)).await
    }

    pub async fn delete<T: DeserializeOwned>(&self, path: &str) -> ApiResult<T> {
        Self::finish(self.req(Method::DELETE, path)).await
    }

    /// Uploads a file as multipart field `file`, as the app does.
    pub async fn upload<T: DeserializeOwned>(&self, path: &str, file_name: &str, mime: &str, data: Vec<u8>) -> ApiResult<T> {
        let part = reqwest::multipart::Part::bytes(data).file_name(file_name.to_owned()).mime_str(mime).expect("mime type");
        Self::finish(self.req(Method::POST, path).multipart(reqwest::multipart::Form::new().part("file", part))).await
    }

    /// New contents for a stored file, as the app sends a file saved in another program.
    pub async fn replace<T: DeserializeOwned>(&self, path: &str, file_name: &str, mime: &str, data: Vec<u8>) -> ApiResult<T> {
        let part = reqwest::multipart::Part::bytes(data).file_name(file_name.to_owned()).mime_str(mime).expect("mime type");
        Self::finish(self.req(Method::PUT, path).multipart(reqwest::multipart::Form::new().part("file", part))).await
    }

    /// An import: each file as a `file` field named by its path, plus the options.
    pub async fn import(&self, ws: Id, files: Vec<(&str, Vec<u8>)>, options: &note_core::api::ImportOptions) -> ApiResult<note_core::api::ImportResult> {
        let mut form = reqwest::multipart::Form::new().text("options", serde_json::to_string(options).expect("options"));
        for (name, data) in files {
            form = form.part("file", reqwest::multipart::Part::bytes(data).file_name(name.to_owned()));
        }
        Self::finish(self.req(Method::POST, &format!("/api/workspaces/{ws}/import")).multipart(form)).await
    }

    /// Raw bytes and headers (files, exports).
    pub async fn download(&self, path: &str) -> ApiResult<Download> {
        self.download_query(path, &[] as &[(&str, &str)]).await
    }

    pub async fn download_query(&self, path: &str, query: &(impl Serialize + ?Sized)) -> ApiResult<Download> {
        let res = self.req(Method::GET, path).query(query).send().await.expect("the server answers");
        let status = res.status();
        let headers = res.headers().clone();
        let bytes = res.bytes().await.expect("a body").to_vec();
        if !status.is_success() {
            let text = String::from_utf8_lossy(&bytes).into_owned();
            let message = serde_json::from_str::<ApiError>(&text).map(|e| e.error).unwrap_or(text);
            return Err((status, message));
        }
        let header = |name: reqwest::header::HeaderName| headers.get(name).and_then(|v| v.to_str().ok()).unwrap_or_default().to_owned();
        Ok(Download {
            content_type: header(reqwest::header::CONTENT_TYPE),
            disposition: header(reqwest::header::CONTENT_DISPOSITION),
            bytes,
            headers,
        })
    }
}

// ---------------------------------------------------------------------------
// Signed-in users
// ---------------------------------------------------------------------------

#[derive(Debug)]
pub struct User {
    pub api: Api,
    pub user: note_core::api::User,
    pub token: String,
    /// The personal workspace made at sign-up.
    pub ws: Id,
}

impl User {
    pub fn id(&self) -> Id {
        self.user.id
    }

    pub fn email(&self) -> &str {
        &self.user.email
    }

    pub async fn try_create_page(&self, ws: Id, parent: Option<Id>, title: &str) -> ApiResult<Page> {
        self.api.post("/api/pages", &CreatePage { workspace_id: ws, parent_id: parent, title: title.into(), ..Default::default() }).await
    }

    pub async fn create_page(&self, ws: Id, parent: Option<Id>, title: &str) -> Page {
        self.try_create_page(ws, parent, title).await.unwrap_or_else(|e| panic!("creating {title:?} failed: {e:?}"))
    }

    /// A top-level page in the personal workspace.
    pub async fn page(&self, title: &str) -> Id {
        self.create_page(self.ws, None, title).await.id
    }

    /// A sub-page (in the parent's workspace).
    pub async fn sub_page(&self, parent: Id, title: &str) -> Id {
        let ws = self.detail(parent).await.expect("parent visible").page.workspace_id;
        self.create_page(ws, Some(parent), title).await.id
    }

    pub async fn try_share(&self, page: Id, email: &str, role: ShareRole) -> ApiResult<ShareList> {
        self.api.put(&format!("/api/pages/{page}/shares"), &SharePage { email: email.into(), role }).await
    }

    pub async fn share(&self, page: Id, email: &str, role: ShareRole) -> ShareList {
        self.try_share(page, email, role).await.unwrap_or_else(|e| panic!("sharing {page} with {email} failed: {e:?}"))
    }

    pub async fn unshare(&self, page: Id, email: &str) -> ApiResult<ShareList> {
        self.api.delete(&format!("/api/pages/{page}/shares/{}", encode(email))).await
    }

    pub async fn shares(&self, page: Id) -> ApiResult<ShareList> {
        self.api.get(&format!("/api/pages/{page}/shares")).await
    }

    pub async fn try_tree(&self, ws: Id) -> ApiResult<PageTree> {
        self.api.get(&format!("/api/workspaces/{ws}/pages")).await
    }

    pub async fn tree(&self, ws: Id) -> PageTree {
        self.try_tree(ws).await.expect("page tree")
    }

    /// Ids of the pages in `ws`'s sidebar for this user.
    pub async fn tree_ids(&self, ws: Id) -> Vec<Id> {
        self.tree(ws).await.pages.iter().map(|p| p.id).collect()
    }

    pub async fn detail(&self, page: Id) -> ApiResult<PageDetail> {
        self.api.get(&format!("/api/pages/{page}")).await
    }

    /// The user's access to a page; `None` when it is invisible (404).
    pub async fn access(&self, page: Id) -> Option<Access> {
        match self.detail(page).await {
            Ok(d) => Some(d.page.access),
            Err((StatusCode::NOT_FOUND, _)) => None,
            Err(e) => panic!("unexpected error: {e:?}"),
        }
    }

    pub async fn rename(&self, page: Id, title: &str) -> ApiResult<Page> {
        self.api.patch(&format!("/api/pages/{page}"), &UpdatePage { title: Some(title.into()), icon: None }).await
    }

    pub async fn move_page(&self, page: Id, parent: Option<Id>, position: &str) -> ApiResult<Page> {
        self.api.post(&format!("/api/pages/{page}/move"), &MovePage { parent_id: parent, position: position.into() }).await
    }

    pub async fn trash(&self, page: Id) -> ApiResult<()> {
        self.api.post(&format!("/api/pages/{page}/trash"), &()).await
    }

    pub async fn restore(&self, page: Id) -> ApiResult<Page> {
        self.api.post(&format!("/api/pages/{page}/restore"), &()).await
    }

    pub async fn delete_forever(&self, page: Id) -> ApiResult<()> {
        self.api.delete(&format!("/api/pages/{page}")).await
    }

    pub async fn favorite(&self, page: Id, favorite: bool) -> ApiResult<()> {
        self.api.put(&format!("/api/pages/{page}/favorite"), &note_core::api::SetFavorite { favorite }).await
    }

    pub async fn search(&self, ws: Id, q: &str) -> ApiResult<Vec<SearchHit>> {
        self.api.get_query(&format!("/api/workspaces/{ws}/search"), &[("q", q)]).await
    }

    /// Ids of the search hits.
    pub async fn search_ids(&self, ws: Id, q: &str) -> Vec<Id> {
        self.search(ws, q).await.expect("search").iter().map(|h| h.id).collect()
    }

    pub async fn backlinks(&self, page: Id) -> ApiResult<Vec<note_core::api::Crumb>> {
        self.api.get(&format!("/api/pages/{page}/backlinks")).await
    }

    pub async fn links(&self, ws: Id) -> ApiResult<Vec<note_core::api::PageLink>> {
        self.api.get(&format!("/api/workspaces/{ws}/links")).await
    }

    pub async fn upload(&self, page: Id, file_name: &str, mime: &str, data: &[u8]) -> ApiResult<note_core::api::Asset> {
        self.api.upload(&format!("/api/pages/{page}/assets"), file_name, mime, data.to_vec()).await
    }

    pub async fn workspace(&self, name: &str) -> Id {
        let ws: Workspace = self.api.post("/api/workspaces", &note_core::api::CreateWorkspace { name: name.into(), icon: None }).await.expect("create workspace");
        ws.id
    }
}

/// Percent-encodes a path segment.
pub fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Live channel
// ---------------------------------------------------------------------------

type WsSink = SplitSink<WebSocketStream<MaybeTlsStream<TcpStream>>, Message>;

/// A connection to `/api/ws`. Messages that a wait didn't ask for are kept for later waits.
pub struct Live {
    sink: WsSink,
    rx: mpsc::UnboundedReceiver<ServerMsg>,
    backlog: VecDeque<ServerMsg>,
    reader: tokio::task::JoinHandle<()>,
    pub connection: u64,
    pub user: Id,
}

impl Live {
    pub async fn connect(base: &str, token: &str) -> Live {
        Live::try_connect(base, Some(token)).await.expect("the live channel connects")
    }

    pub async fn try_connect(base: &str, token: Option<&str>) -> Result<Live, Box<tokio_tungstenite::tungstenite::Error>> {
        let url = format!("{}/api/ws", base.replacen("http://", "ws://", 1));
        let mut req = url.into_client_request()?;
        if let Some(token) = token {
            req.headers_mut().insert("Authorization", format!("Bearer {token}").parse().expect("header"));
        }
        let (socket, _) = tokio_tungstenite::connect_async(req).await?;
        let (sink, mut stream) = socket.split();
        let (tx, rx) = mpsc::unbounded_channel();
        let reader = tokio::spawn(async move {
            while let Some(Ok(msg)) = stream.next().await {
                match msg {
                    Message::Text(text) => match serde_json::from_str::<ServerMsg>(text.as_str()) {
                        Ok(msg) => {
                            if tx.send(msg).is_err() {
                                break;
                            }
                        }
                        Err(e) => eprintln!("unreadable server message ({e}): {}", text.as_str()),
                    },
                    Message::Close(_) => break,
                    _ => {}
                }
            }
        });
        let mut live = Live { sink, rx, backlog: VecDeque::new(), reader, connection: 0, user: Id::nil() };
        let (user, connection) = live
            .wait_for("hello", |m| match m {
                ServerMsg::Hello { user, connection } => Some((*user, *connection)),
                _ => None,
            })
            .await;
        live.user = user;
        live.connection = connection;
        Ok(live)
    }

    pub async fn send(&mut self, msg: &ClientMsg) {
        let text = serde_json::to_string(msg).expect("json");
        self.sink.send(Message::text(text)).await.expect("send on the live channel");
    }

    /// Waits up to [`WAIT`] for a message `pick` accepts.
    pub async fn wait_for<T>(&mut self, what: &str, pick: impl FnMut(&ServerMsg) -> Option<T>) -> T {
        match self.wait_for_within(WAIT, pick).await {
            Some(v) => v,
            None => panic!("timed out waiting for {what}; got meanwhile: {:?}", self.backlog),
        }
    }

    pub async fn wait_for_within<T>(&mut self, within: Duration, mut pick: impl FnMut(&ServerMsg) -> Option<T>) -> Option<T> {
        for i in 0..self.backlog.len() {
            if let Some(v) = pick(&self.backlog[i]) {
                self.backlog.remove(i);
                return Some(v);
            }
        }
        let deadline = tokio::time::Instant::now() + within;
        loop {
            match tokio::time::timeout_at(deadline, self.rx.recv()).await {
                Ok(Some(msg)) => match pick(&msg) {
                    Some(v) => return Some(v),
                    None => self.backlog.push_back(msg),
                },
                Ok(None) | Err(_) => return None,
            }
        }
    }

    /// Asserts that no message `pick` accepts arrives within [`QUIET`].
    pub async fn assert_none(&mut self, what: &str, mut pick: impl FnMut(&ServerMsg) -> bool) {
        if let Some(msg) = self.wait_for_within(QUIET, |m| pick(m).then(|| m.clone())).await {
            panic!("unexpected {what}: {msg:?}");
        }
    }

    /// Waits for an `Invalidate` of `topic`.
    pub async fn invalidated(&mut self, topic: Topic) {
        let what = format!("{topic:?}");
        self.wait_for(&what, |m| matches!(m, ServerMsg::Invalidate(t) if *t == topic).then_some(())).await
    }

    pub async fn not_invalidated(&mut self, topic: Topic) {
        let what = format!("{topic:?}");
        self.assert_none(&what, |m| matches!(m, ServerMsg::Invalidate(t) if *t == topic)).await
    }

    /// Whether the server closed the connection within `within`.
    pub async fn closed_within(&mut self, within: Duration) -> bool {
        let deadline = tokio::time::Instant::now() + within;
        loop {
            match tokio::time::timeout_at(deadline, self.rx.recv()).await {
                Ok(Some(msg)) => self.backlog.push_back(msg),
                Ok(None) => return true,
                Err(_) => return false,
            }
        }
    }

    /// Forgets messages received so far.
    pub fn clear(&mut self) {
        self.backlog.clear();
        while self.rx.try_recv().is_ok() {}
    }

    /// Subscribes with `doc`'s state vector and applies the reply to `doc`. Returns the
    /// access, or the reason the server denied it.
    pub async fn subscribe(&mut self, doc: &mut LiveDoc) -> Result<Access, String> {
        let page = doc.page;
        self.send(&ClientMsg::Subscribe { page, sv: Bytes(doc.sv()) }).await;
        let (update, sv, access) = self
            .wait_for("synced or denied", |m| match m {
                ServerMsg::Synced { page: p, update, sv, access } if *p == page => Some(Ok((update.0.clone(), sv.0.clone(), *access))),
                ServerMsg::Denied { page: p, reason } if *p == page => Some(Err(reason.clone())),
                _ => None,
            })
            .await?;
        doc.apply(&update);
        doc.server_sv = sv;
        doc.access = access;
        Ok(access)
    }

    /// Opens a page as the app does: subscribes with an empty document.
    pub async fn open(&mut self, page: Id) -> Result<LiveDoc, String> {
        let mut doc = LiveDoc::new(page);
        self.subscribe(&mut doc).await?;
        Ok(doc)
    }

    pub async fn unsubscribe(&mut self, page: Id) {
        self.send(&ClientMsg::Unsubscribe { page }).await;
    }

    /// Changes `doc` and sends the change; returns the update.
    pub async fn edit(&mut self, doc: &LiveDoc, f: impl FnOnce(&BlockDoc, &mut TransactionMut)) -> Vec<u8> {
        let update = doc.change(f);
        self.send_update(doc.page, &update).await;
        update
    }

    pub async fn send_update(&mut self, page: Id, update: &[u8]) {
        self.send(&ClientMsg::Update { page, update: Bytes(update.to_vec()) }).await;
    }

    /// Sends what the server was missing at the last `Synced` (the app's catch-up after
    /// working offline).
    pub async fn push_missing(&mut self, doc: &LiveDoc) {
        let update = doc.diff_since(&doc.server_sv);
        self.send_update(doc.page, &update).await;
    }

    /// Applies remote updates to `doc` until `done` holds.
    pub async fn receive_until(&mut self, doc: &LiveDoc, what: &str, done: impl Fn(&LiveDoc) -> bool) {
        let page = doc.page;
        let deadline = tokio::time::Instant::now() + WAIT;
        while !done(doc) {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            let update = self
                .wait_for_within(left, |m| match m {
                    ServerMsg::Update { page: p, update } if *p == page => Some(update.0.clone()),
                    _ => None,
                })
                .await
                .unwrap_or_else(|| panic!("timed out waiting for {what}; the page reads {:?}", doc.texts()));
            doc.apply(&update);
        }
    }

    /// Waits for `Denied` on `page`; returns the reason.
    pub async fn denied(&mut self, page: Id) -> String {
        self.wait_for("denied", |m| match m {
            ServerMsg::Denied { page: p, reason } if *p == page => Some(reason.clone()),
            _ => None,
        })
        .await
    }

    pub async fn close(mut self) {
        let _ = self.sink.send(Message::Close(None)).await;
        let _ = self.sink.close().await;
        self.reader.abort();
    }
}

/// A local copy of a page body.
pub struct LiveDoc {
    pub page: Id,
    pub doc: Doc,
    pub access: Access,
    /// The server's state vector from the last `Synced`.
    pub server_sv: Vec<u8>,
}

impl LiveDoc {
    pub fn new(page: Id) -> LiveDoc {
        LiveDoc { page, doc: Doc::new(), access: Access::View, server_sv: Vec::new() }
    }

    pub fn sv(&self) -> Vec<u8> {
        self.doc.transact().state_vector().encode_v1()
    }

    pub fn apply(&self, update: &[u8]) {
        let update = Update::decode_v1(update).expect("a valid update");
        self.doc.transact_mut().apply_update(update).expect("the update applies");
    }

    /// Changes the document locally; returns the update.
    pub fn change(&self, f: impl FnOnce(&BlockDoc, &mut TransactionMut)) -> Vec<u8> {
        let blocks = BlockDoc::new(&self.doc);
        let mut txn = self.doc.transact_mut();
        f(&blocks, &mut txn);
        txn.encode_update_v1()
    }

    pub fn diff_since(&self, sv: &[u8]) -> Vec<u8> {
        let sv = StateVector::decode_v1(sv).unwrap_or_default();
        self.doc.transact().encode_diff_v1(&sv)
    }

    pub fn full_state(&self) -> Vec<u8> {
        self.diff_since(&[])
    }

    pub fn view(&self) -> DocView {
        let blocks = BlockDoc::new(&self.doc);
        let txn = self.doc.transact();
        blocks.read(&txn)
    }

    /// The text of every block with text, in document order.
    pub fn texts(&self) -> Vec<String> {
        self.view().walk().iter().map(|(b, _)| b.text.as_str().to_owned()).filter(|t| !t.is_empty()).collect()
    }

    /// Target pages of the sub-page blocks, in document order.
    pub fn subpages(&self) -> Vec<Id> {
        extract::subpage_blocks(&self.view()).into_iter().map(|(_, p)| p.parse().expect("page id")).collect()
    }

    pub fn kinds(&self) -> Vec<BlockType> {
        self.view().walk().iter().map(|(b, _)| b.kind).collect()
    }
}

/// An edit appending a paragraph.
pub fn append(text: &str) -> impl FnOnce(&BlockDoc, &mut TransactionMut) + use<> {
    let text = text.to_owned();
    move |blocks, txn| {
        blocks.insert(txn, &NewBlock::paragraph(RichText::plain(&text)), &Placement::End(ROOT.into()));
    }
}

/// An edit appending a paragraph with a `[[link]]` to `target`.
pub fn append_link(label: &str, target: Id) -> impl FnOnce(&BlockDoc, &mut TransactionMut) + use<> {
    let label = label.to_owned();
    move |blocks, txn| {
        let link = Marks { page: Some(target.to_string()), ..Default::default() };
        let text = RichText::from_segments([("see ", Marks::default()), (label.as_str(), link)]);
        blocks.insert(txn, &NewBlock::paragraph(text), &Placement::End(ROOT.into()));
    }
}

/// An edit appending an image block showing an uploaded file.
pub fn append_image(asset: Id, caption: &str) -> impl FnOnce(&BlockDoc, &mut TransactionMut) + use<> {
    let caption = caption.to_owned();
    move |blocks, txn| {
        let mut img = NewBlock::new(BlockType::Image);
        img.props.asset = asset.to_string();
        img.props.caption = caption;
        blocks.insert(txn, &img, &Placement::End(ROOT.into()));
    }
}

/// Appends `paragraphs` to a page's body as `user` and waits until the server has saved them
/// (they show in the page's search text).
pub async fn write_body(server: &Server, user: &User, page: Id, paragraphs: &[&str]) {
    let mut live = server.live(user).await;
    let doc = live.open(page).await.expect("open page");
    for p in paragraphs {
        live.edit(&doc, append(p)).await;
    }
    let last = paragraphs.last().map(|s| s.to_string()).unwrap_or_default();
    eventually("the body to be saved", || {
        let last = last.clone();
        async move {
            let text: String = server.sql_value("SELECT content_text FROM pages WHERE id = ?", [page.to_string()]);
            text.contains(&last).then_some(())
        }
    })
    .await;
    live.close().await;
}
