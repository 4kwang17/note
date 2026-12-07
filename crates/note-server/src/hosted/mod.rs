//! A page hosted on the local network (**Host on Wi-Fi**): a listener of its own, on a port of
//! its own, behind a secret link (`http://<computer>:<port>/p/<key>`). Each hosted page is a
//! container: what comes in through its link reaches that page and its sub-pages and nothing
//! else, and the guests of one hosted page are unknown to every other.
//!
//! - In a browser ([`web`]): the page and its sub-pages as HTML, read-only, refreshed live (the
//!   page polls), with its pictures and files; with **Read aloud** when the app hands in its
//!   voices ([`Hosted::read_aloud`]): the host's computer makes the audio, the browser plays it.
//! - In Notes: `POST /api/hosted/join` with the link's key and a name makes a guest (a user
//!   `guest-…@hosted.invalid` with a share on the page, as viewer or editor as the host chose)
//!   and a session; the app then uses this listener like any server. A gate stands in front of
//!   the server's router: only this page's guests, only the routes reading and editing pages
//!   need, and only for pages under the hosted one; the share does the rest (the access rules of
//!   any shared page). A guest's own account, tree and workspace list are answered here.
//!
//! Hosting lasts until it's stopped or the app ends; the guests then go, with their sessions and
//! shares (pages they made stay, the host's). Guests left by an app that didn't stop (a crash)
//! are removed when the server next opens its data ([`forget_guests`]).

pub mod web;

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderMap, Method};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use base64::Engine as _;
use futures_util::future::BoxFuture;
use note_core::api::{AuthResponse, HostedInfo, Id, JoinHosted, Me, Member, PageTree, Role, ShareRole, Topic, Workspace};
use rusqlite::{Connection, params};
use tokio::sync::oneshot;
use tower::ServiceExt;

use crate::AppState;
use crate::access;
use crate::auth::{AuthUser, bearer, create_session, load_user, user_for_token};
use crate::db::{self, id_str, optional};
use crate::error::{ApiResult, AppError};

/// The domain of guests' addresses: `.invalid` is reserved, so no real address has it.
pub const GUEST_DOMAIN: &str = "hosted.invalid";
/// Most people who may join one hosted page from Notes.
pub const MAX_GUESTS: usize = 50;
/// How long a browser counts as reading after it last asked (it asks every 2 s).
const READING: Duration = Duration::from_secs(15);
/// How long the listener stays after hosting stops, so guests' apps hear that their session
/// ended (and leave) instead of finding nothing there.
const GRACE: Duration = Duration::from_secs(3);

/// Whether an address is a hosted page's guest's.
pub fn is_guest_email(email: &str) -> bool {
    email.to_ascii_lowercase().ends_with(&format!("@{GUEST_DOMAIN}"))
}

/// Removes every guest (with their sessions and shares): none can be left over when no page is
/// hosted yet, as when the server opens its data.
pub fn forget_guests(conn: &Connection) -> rusqlite::Result<()> {
    let like = format!("%@{GUEST_DOMAIN}");
    conn.execute("DELETE FROM page_shares WHERE email LIKE ?", [&like])?;
    conn.execute("DELETE FROM users WHERE email LIKE ?", [&like])?;
    Ok(())
}

struct Guest {
    name: String,
    email: String,
}

/// A piece of a page read aloud: the block it's in (empty for the title), and its words as the
/// voice says them.
#[derive(Clone, Debug, PartialEq)]
pub struct Spoken {
    pub block: String,
    pub text: String,
    pub lang: String,
}

/// A voice a browser can read with.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct VoiceChoice {
    pub id: String,
    pub label: String,
    pub group: String,
}

/// Why a piece has no audio yet.
#[derive(Debug)]
pub enum Unspoken {
    /// The voices are getting ready: ask again in a moment.
    Starting,
    Failed(String),
}

/// Reads hosted pages aloud in browsers with the host's own voices (Notes hands one in).
pub trait Speech: Send + Sync {
    /// Someone is starting to listen: the voices can get ready meanwhile.
    fn start(&self);
    /// The voices to choose from (none until they've loaded), and the one read with unless
    /// another is chosen.
    fn voices(&self) -> (Vec<VoiceChoice>, String);
    /// What a page says, in order, its title first.
    fn pieces(&self, title: &str, blocks: &[note_core::doc::Block]) -> Vec<Spoken>;
    /// A piece as WAV audio, in `voice` when it's one of [`Speech::voices`] (else the host's).
    fn audio(&self, piece: Spoken, voice: Option<String>) -> BoxFuture<'static, Result<Vec<u8>, Unspoken>>;
}

/// One hosted page, shared by its listener's handlers.
pub struct Host {
    state: AppState,
    /// The server's own router, behind the gate.
    inner: Router,
    page: Id,
    workspace: Id,
    /// Who hosts it: the page's owner, who the guests' shares are from.
    owner: Id,
    owner_name: String,
    key: String,
    role: Mutex<ShareRole>,
    guests: Mutex<HashMap<Id, Guest>>,
    /// Browsers by address, and when each last asked.
    readers: Mutex<HashMap<IpAddr, Instant>>,
    speech: OnceLock<Arc<dyn Speech>>,
    stopped: AtomicBool,
}

/// A page being hosted. Dropping it stops the listener (without removing the guests: see
/// [`Hosted::stop`]).
pub struct Hosted {
    pub page: Id,
    pub addr: SocketAddr,
    host: Arc<Host>,
    shutdown: Option<oneshot::Sender<()>>,
}

fn new_key() -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(rand::random::<[u8; 16]>())
}

/// Compares secrets in time that doesn't depend on where they differ.
fn same_secret(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Hosts `page` (owned by `owner`) on `bind` (port 0 picks a free one): guests from Notes get
/// `role`.
pub async fn start(state: AppState, page: Id, owner: Id, role: ShareRole, bind: SocketAddr) -> anyhow::Result<Hosted> {
    let (workspace, owner_name) = state
        .db
        .run(move |c| {
            let user = load_user(c, owner)?;
            access::require_full(c, owner, &user.email, page)?;
            let (workspace, deleted): (Id, Option<String>) =
                c.query_row("SELECT workspace_id, deleted_at FROM pages WHERE id = ?", [id_str(page)], |r| Ok((db::get_id(r, "workspace_id")?, r.get(1)?)))?;
            if deleted.is_some() {
                return Err(AppError::bad_request("That page is in the trash"));
            }
            Ok((workspace, user.display_name().to_owned()))
        })
        .await?;
    let listener = tokio::net::TcpListener::bind(bind).await?;
    let addr = listener.local_addr()?;
    let host = Arc::new(Host {
        inner: crate::router(state.clone()),
        state,
        page,
        workspace,
        owner,
        owner_name,
        key: new_key(),
        role: Mutex::new(role),
        guests: Mutex::new(HashMap::new()),
        readers: Mutex::new(HashMap::new()),
        speech: OnceLock::new(),
        stopped: AtomicBool::new(false),
    });
    let app = router(host.clone());
    let (tx, rx) = oneshot::channel::<()>();
    tokio::spawn(async move {
        let server = axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).with_graceful_shutdown(async {
            let _ = rx.await;
        });
        if let Err(e) = server.await {
            tracing::error!("hosting stopped: {e}");
        }
    });
    tracing::info!("hosting page {page} on http://{addr}");
    Ok(Hosted { page, addr, host, shutdown: Some(tx) })
}

fn router(host: Arc<Host>) -> Router {
    Router::new()
        .route("/", get(web::home))
        .route("/p/{key}", get(web::root))
        .route("/p/{key}/", get(web::root))
        .route("/p/{key}/{page}", get(web::page))
        .route("/p/{key}/files/{asset}", get(web::file))
        .route("/p/{key}/speech/{page}", get(web::speech))
        .route("/p/{key}/speech/{page}/{n}", get(web::speech_audio))
        .route("/api/hosted", get(info))
        .route("/api/hosted/join", post(join))
        .route("/api/me", get(me))
        .route("/api/workspaces/{id}/pages", get(tree))
        .route("/api/workspaces/{id}/members", get(members))
        .route("/api/assets/{id}", get(asset).put(forward))
        .fallback(forward)
        .with_state(host)
}

impl Hosted {
    /// The secret part of the link.
    pub fn key(&self) -> &str {
        &self.host.key
    }

    /// The link to give people, at this computer's address `ip`.
    pub fn link(&self, ip: IpAddr) -> String {
        format!("http://{}/p/{}", SocketAddr::new(ip, self.addr.port()), self.host.key)
    }

    pub fn role(&self) -> ShareRole {
        *self.host.role.lock().expect("host")
    }

    /// Names of the people who joined from Notes, in no particular order.
    pub fn guests(&self) -> Vec<String> {
        let mut names: Vec<String> = self.host.guests.lock().expect("host").values().map(|g| g.name.clone()).collect();
        names.sort();
        names
    }

    /// Browsers that read the page lately.
    pub fn readers(&self) -> usize {
        let mut readers = self.host.readers.lock().expect("host");
        readers.retain(|_, at| at.elapsed() < READING);
        readers.len()
    }

    /// Gives browsers **Read aloud**, read with `speech`.
    pub fn read_aloud(&self, speech: Arc<dyn Speech>) {
        let _ = self.host.speech.set(speech);
    }

    /// Lets guests from Notes view or edit from now on (their open pages follow at once).
    pub async fn set_role(&self, role: ShareRole) -> ApiResult<()> {
        let host = &self.host;
        *host.role.lock().expect("host") = role;
        let (ids, emails): (Vec<Id>, Vec<String>) = host.guests.lock().expect("host").iter().map(|(id, g)| (*id, g.email.clone())).unzip();
        if ids.is_empty() {
            return Ok(());
        }
        let page = host.page;
        let subtree = host
            .state
            .db
            .write(move |tx| {
                for email in &emails {
                    tx.execute("UPDATE page_shares SET role = ? WHERE page_id = ? AND email = ?", params![role.as_str(), id_str(page), email])?;
                }
                access::subtree_ids(tx, page)
            })
            .await?;
        host.state.docs.recheck_pages(&host.state, &subtree.into_iter().collect()).await;
        host.state.hub.notify(ids.iter().copied(), Topic::Pages { workspace: host.workspace });
        host.state.hub.notify(ids, Topic::Shares);
        Ok(())
    }

    /// Stops hosting: the link opens nothing any more, and the guests are removed (their apps
    /// are told their session ended). The listener goes a moment later.
    pub async fn stop(mut self) {
        self.host.stopped.store(true, Ordering::SeqCst);
        self.host.remove_guests().await;
        if let Some(tx) = self.shutdown.take() {
            tokio::spawn(async move {
                tokio::time::sleep(GRACE).await;
                let _ = tx.send(());
            });
        }
    }
}

impl Host {
    fn live(&self) -> bool {
        !self.stopped.load(Ordering::SeqCst)
    }

    fn key_matches(&self, key: &str) -> bool {
        self.live() && same_secret(key, &self.key)
    }

    /// Notes a browser reading the page.
    fn reading(&self, from: IpAddr) {
        self.readers.lock().expect("host").insert(from, Instant::now());
    }

    async fn remove_guests(&self) {
        let guests: Vec<(Id, Guest)> = self.guests.lock().expect("host").drain().collect();
        if guests.is_empty() {
            return;
        }
        let rows: Vec<(Id, String)> = guests.iter().map(|(id, g)| (*id, g.email.clone())).collect();
        let removed = self
            .state
            .db
            .write(move |tx| {
                for (id, email) in &rows {
                    tx.execute("DELETE FROM page_shares WHERE email = ?", [email])?;
                    tx.execute("DELETE FROM users WHERE id = ?", [id_str(*id)])?;
                }
                Ok(())
            })
            .await;
        if let Err(e) = removed {
            tracing::warn!("couldn't remove a hosted page's guests: {e}");
        }
        for (id, _) in &guests {
            self.state.hub.drop_user(*id);
        }
        // Pages a guest made are the host's now.
        crate::pages::notify_pages(&self.state, self.workspace).await;
    }

    /// The guest a request is from: a session of one of this page's guests, from the
    /// `Authorization` header or (for the live channel) the `token` query.
    async fn guest(&self, headers: &HeaderMap, query: Option<&str>) -> ApiResult<AuthUser> {
        let from_query = query.and_then(|q| q.split('&').find_map(|kv| kv.strip_prefix("token="))).map(str::to_owned);
        let token = bearer(headers).or(from_query).ok_or_else(AppError::unauthorized)?;
        let user = self.state.db.run(move |c| user_for_token(c, &token)).await?.ok_or_else(AppError::unauthorized)?;
        if !self.live() || !self.guests.lock().expect("host").contains_key(&user.id) {
            return Err(AppError::unauthorized());
        }
        Ok(user)
    }

    /// Whether `page` is the hosted page or under it (in the trash or not).
    async fn inside(&self, page: Id) -> ApiResult<bool> {
        let root = self.page;
        self.state.db.run(move |c| Ok(page == root || access::chain(c, page)?.contains_key(&root))).await
    }

    /// The page's title and icon.
    async fn title(&self) -> ApiResult<(String, Option<String>)> {
        let page = self.page;
        self.state.db.run(move |c| Ok(c.query_row("SELECT title, icon FROM pages WHERE id = ?", [id_str(page)], |r| Ok((r.get(0)?, r.get(1)?)))?)).await
    }
}

/// What a request through the gate may do: `Some(page)` to check that page is inside, `None`
/// to let it through as it is; refused (`Err`) when guests have no use for it.
fn allowed(method: &Method, path: &str) -> Result<Option<Id>, ()> {
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    let id = |s: &str| s.parse::<Id>().map_err(|_| ());
    match (method, parts.as_slice()) {
        (&Method::GET, ["api", "ws"]) | (&Method::POST, ["api", "auth", "logout"]) | (&Method::POST, ["api", "pages"]) => Ok(None),
        (&Method::GET | &Method::PATCH, ["api", "pages", page]) => Ok(Some(id(page)?)),
        (&Method::POST, ["api", "pages", page, "move" | "trash" | "restore" | "copy" | "assets"]) => Ok(Some(id(page)?)),
        (&Method::PUT, ["api", "pages", page, "favorite"]) | (&Method::GET, ["api", "pages", page, "backlinks"]) => Ok(Some(id(page)?)),
        _ => Err(()),
    }
}

/// The gate: a guest of this page, a route guests need, a page inside; then the server's own
/// router answers as for anyone.
async fn forward(State(host): State<Arc<Host>>, req: Request) -> Response {
    let (method, uri, headers) = (req.method().clone(), req.uri().clone(), req.headers().clone());
    match admit(&host, &method, &uri, &headers).await {
        Ok(()) => match host.inner.clone().oneshot(req).await {
            Ok(res) => res,
            Err(never) => match never {},
        },
        Err(e) => e.into_response(),
    }
}

async fn admit(host: &Host, method: &Method, uri: &axum::http::Uri, headers: &HeaderMap) -> ApiResult<()> {
    host.guest(headers, uri.query()).await?;
    let not_found = || AppError::not_found("Not found");
    let path = uri.path();
    // A file sent back after it was edited in another program: one of the page's.
    if method == Method::PUT
        && let ["api", "assets", asset] = path.trim_matches('/').split('/').collect::<Vec<_>>().as_slice()
    {
        let asset: Id = asset.parse().map_err(|_| not_found())?;
        let page = host.state.db.run(move |c| Ok(optional(c.query_row("SELECT page_id FROM assets WHERE id = ?", [id_str(asset)], |r| db::get_opt_id(r, "page_id")))?.flatten())).await?;
        return match page {
            Some(page) if host.inside(page).await? => Ok(()),
            _ => Err(not_found()),
        };
    }
    match allowed(method, path) {
        Ok(Some(page)) if !host.inside(page).await? => Err(AppError::not_found("Page not found")),
        Ok(_) => Ok(()),
        Err(()) => Err(not_found()),
    }
}

#[derive(serde::Deserialize)]
struct KeyQuery {
    key: String,
}

/// What the link opens, for Notes to show before joining.
async fn info(State(host): State<Arc<Host>>, Query(q): Query<KeyQuery>) -> ApiResult<Json<HostedInfo>> {
    if !host.key_matches(&q.key) {
        return Err(AppError::not_found("This link doesn't open anything here any more"));
    }
    let (title, icon) = host.title().await?;
    Ok(Json(HostedInfo { title, icon, host: host.owner_name.clone(), can_edit: *host.role.lock().expect("host") == ShareRole::Editor }))
}

/// Joins from Notes: a guest under the name given, with a share on the page and a session.
async fn join(State(host): State<Arc<Host>>, Json(req): Json<JoinHosted>) -> ApiResult<Json<AuthResponse>> {
    if !host.key_matches(&req.key) {
        return Err(AppError::not_found("This link doesn't open anything here any more"));
    }
    let name = req.name.trim();
    let name = if name.is_empty() { "Guest".to_owned() } else { name.to_owned() };
    if name.chars().count() > 60 {
        return Err(AppError::bad_request("That name is too long"));
    }
    if host.guests.lock().expect("host").len() >= MAX_GUESTS {
        return Err(AppError::forbidden(format!("{MAX_GUESTS} people have joined already")));
    }
    let id = Id::new_v4();
    let email = format!("guest-{}@{GUEST_DOMAIN}", id.simple());
    let role = *host.role.lock().expect("host");
    let (page, owner) = (host.page, host.owner);
    let (n, e) = (name.clone(), email.clone());
    let (token, user) = host
        .state
        .db
        .write(move |tx| {
            let now = db::now_ts();
            tx.execute("INSERT INTO users (id, email, name, password_hash, created_at) VALUES (?, ?, ?, '', ?)", params![id_str(id), e, n, now])?;
            tx.execute(
                "INSERT INTO page_shares (page_id, email, role, created_by, created_at) VALUES (?, ?, ?, ?, ?)",
                params![id_str(page), e, role.as_str(), id_str(owner), now],
            )?;
            Ok((create_session(tx, id)?, load_user(tx, id)?))
        })
        .await?;
    host.guests.lock().expect("host").insert(id, Guest { name, email });
    Ok(Json(AuthResponse { token, user }))
}

/// A guest's account: the hosted page stands for the workspace (they aren't a member of it).
async fn me(State(host): State<Arc<Host>>, headers: HeaderMap) -> ApiResult<Json<Me>> {
    let guest = host.guest(&headers, None).await?;
    let (title, icon) = host.title().await?;
    let user = host.state.db.run(move |c| load_user(c, guest.id)).await?;
    let name = if title.trim().is_empty() { "Untitled".to_owned() } else { title };
    Ok(Json(Me { user, workspaces: vec![Workspace { id: host.workspace, name, icon, role: Role::Viewer }] }))
}

/// A guest's sidebar: the hosted page and what's under it, shared with them.
async fn tree(State(host): State<Arc<Host>>, headers: HeaderMap, Path(workspace): Path<Id>) -> ApiResult<Json<PageTree>> {
    let guest = host.guest(&headers, None).await?;
    if workspace != host.workspace {
        return Err(AppError::not_found("Workspace not found"));
    }
    let root = host.page;
    let tree = host
        .state
        .db
        .run(move |c| {
            let mut tree = crate::pages::page_tree(c, &guest, workspace)?;
            // Only the hosted page's own tree, whatever else might be shared.
            let inside: std::collections::HashSet<Id> = access::subtree_ids(c, root)?.into_iter().collect();
            tree.pages.retain(|p| inside.contains(&p.id));
            tree.shares.retain(|s| inside.contains(&s.page_id));
            tree.favorites.retain(|f| inside.contains(f));
            Ok(tree)
        })
        .await?;
    Ok(Json(tree))
}

/// Guests aren't shown the workspace's members.
async fn members(State(host): State<Arc<Host>>, headers: HeaderMap) -> ApiResult<Json<Vec<Member>>> {
    host.guest(&headers, None).await?;
    Ok(Json(Vec::new()))
}

/// A file of the page (or of a page under it) for a guest's Notes.
async fn asset(State(host): State<Arc<Host>>, headers: HeaderMap, Path(id): Path<Id>) -> ApiResult<Response> {
    host.guest(&headers, None).await?;
    web::serve_file(&host, id).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_lets_through_only_what_guests_need() {
        let page = Id::new_v4();
        assert_eq!(allowed(&Method::GET, "/api/ws"), Ok(None));
        assert_eq!(allowed(&Method::POST, "/api/pages"), Ok(None));
        assert_eq!(allowed(&Method::GET, &format!("/api/pages/{page}")), Ok(Some(page)));
        assert_eq!(allowed(&Method::POST, &format!("/api/pages/{page}/trash")), Ok(Some(page)));
        assert_eq!(allowed(&Method::POST, &format!("/api/pages/{page}/assets")), Ok(Some(page)));
        for (method, path) in [
            (Method::DELETE, format!("/api/pages/{page}")),
            (Method::GET, format!("/api/pages/{page}/shares")),
            (Method::PUT, format!("/api/pages/{page}/shares")),
            (Method::GET, "/api/workspaces".into()),
            (Method::GET, "/api/export".into()),
            (Method::POST, "/api/auth/login".into()),
            (Method::POST, "/api/auth/signup".into()),
            (Method::GET, "/api/vault/page".into()),
            (Method::GET, format!("/api/workspaces/{page}/health")),
            (Method::GET, format!("/api/workspaces/{page}/search")),
            (Method::GET, "/api/pages/not-an-id".into()),
        ] {
            assert_eq!(allowed(&method, &path), Err(()), "{method} {path}");
        }
    }
}
