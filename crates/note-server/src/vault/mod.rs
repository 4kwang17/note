//! Keeping the workspace in a vault: a folder of Markdown files that other apps may change
//! too (see `note_core::vault` for what goes where).
//!
//! The database is a cache of the vault. The vault is read into it when the server starts
//! (behind its answers, from the cache, when the cache knows the vault) and whenever its
//! files change ([`ingest`]); what changes in the app is written back to
//! the files shortly after ([`write`]). A page's file is rewritten only once the page
//! renders to different Markdown, so text written in another app keeps its form until the
//! page is edited here. There is one user and one workspace, made on first use; the app
//! signs in with [`local_token`].

pub(crate) mod files;
mod ingest;
mod write;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use note_core::api::{Id, Topic};
use note_core::vault::{CalendarMeta, FoodsMeta, HealthMeta, PageMeta, VaultMeta};
use rusqlite::params;

use crate::AppState;
use crate::db::{self, id_str, optional};
use crate::error::ApiResult;
pub use files::Seen;

/// How long to wait for more changes before writing or reading files.
const SETTLE: Duration = Duration::from_millis(300);
/// How often the vault is checked even without a notice of changes.
const POLL: Duration = Duration::from_secs(30);

/// What changed in the app since the vault was last written.
#[derive(Debug, Default)]
pub(crate) struct Dirty {
    pages: HashSet<Id>,
    tree: bool,
    calendar: bool,
    health: bool,
    foods: bool,
    meta: bool,
}

impl Dirty {
    fn any(&self) -> bool {
        !self.pages.is_empty() || self.tree || self.calendar || self.health || self.foods || self.meta
    }

    fn everything() -> Dirty {
        Dirty { pages: HashSet::new(), tree: true, calendar: true, health: true, foods: true, meta: true }
    }
}

/// The vault as last read or written.
#[derive(Default)]
pub(crate) struct Synced {
    pages: HashMap<Id, PageMeta>,
    calendar: CalendarMeta,
    health: HealthMeta,
    foods: FoodsMeta,
    meta: VaultMeta,
    /// Files by path, as last read or written.
    seen: HashMap<String, Seen>,
    /// The whole vault has been read once (before that, nothing may be written: every page
    /// would look new).
    read: bool,
}

pub struct Vault {
    pub root: PathBuf,
    /// The owner and the workspace.
    ids: OnceLock<(Id, Id)>,
    dirty: Mutex<Dirty>,
    wake: tokio::sync::Notify,
    synced: tokio::sync::Mutex<Synced>,
}

impl Vault {
    pub fn new(root: PathBuf) -> Vault {
        Vault { root, ids: OnceLock::new(), dirty: Mutex::new(Dirty::default()), wake: tokio::sync::Notify::new(), synced: tokio::sync::Mutex::new(Synced::default()) }
    }

    pub fn user(&self) -> Id {
        self.ids.get().map(|(u, _)| *u).unwrap_or_default()
    }

    pub fn workspace(&self) -> Id {
        self.ids.get().map(|(_, w)| *w).unwrap_or_default()
    }

    /// A page's body was saved.
    pub fn page_saved(&self, page: Id) {
        self.dirty.lock().expect("vault").pages.insert(page);
        self.wake.notify_one();
    }

    fn changed(&self, topic: &Topic) {
        {
            let mut d = self.dirty.lock().expect("vault");
            match topic {
                Topic::Pages { .. } | Topic::Shares => d.tree = true,
                Topic::Calendar { .. } => d.calendar = true,
                Topic::Health { .. } | Topic::Profile => d.health = true,
                Topic::Foods { .. } => d.foods = true,
                Topic::Workspaces | Topic::Favorites => d.meta = true,
                Topic::Members { .. } | Topic::Invites { .. } | Topic::Links { .. } => return,
            }
        }
        self.wake.notify_one();
    }

    fn take_dirty(&self) -> Dirty {
        std::mem::take(&mut *self.dirty.lock().expect("vault"))
    }
}

/// A page's row, as the vault needs it.
#[derive(Clone, Debug)]
pub(crate) struct PageRow {
    pub id: Id,
    pub parent: Option<Id>,
    pub title: String,
    pub icon: Option<String>,
    pub position: String,
    pub deleted: bool,
    pub daily_root: bool,
    pub daily_date: Option<chrono::NaiveDate>,
}

pub(crate) fn load_rows(conn: &rusqlite::Connection, workspace: Id) -> ApiResult<Vec<PageRow>> {
    let mut stmt = conn.prepare("SELECT id, parent_id, title, icon, position, deleted_at, daily_root, daily_date FROM pages WHERE workspace_id = ?")?;
    let rows = stmt
        .query_map([id_str(workspace)], |r| {
            Ok(PageRow {
                id: db::get_id(r, "id")?,
                parent: db::get_opt_id(r, "parent_id")?,
                title: r.get("title")?,
                icon: r.get("icon")?,
                position: r.get("position")?,
                deleted: r.get::<_, Option<String>>("deleted_at")?.is_some(),
                daily_root: r.get::<_, i64>("daily_root")? != 0,
                daily_date: db::get_opt_date(r, "daily_date")?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

/// A page's blocks as they are now (from memory while it is open).
pub(crate) async fn page_blocks(st: &AppState, page: Id) -> Vec<note_core::doc::Block> {
    use yrs::Transact;
    let state = st.docs.read_state(st, page).await.ok().flatten();
    let doc = crate::docs::doc_from_state(state.as_deref());
    note_core::doc::BlockDoc::new(&doc).read(&doc.transact()).blocks
}

/// `GET /api/vault/page?path=Trips/Japan.md`: the page whose file that is, or `null` (not a page's
/// file, or not read yet). For the app's file tree, which opens a vault's Markdown files as their
/// pages.
pub fn routes() -> axum::Router<AppState> {
    axum::Router::new().route("/api/vault/page", axum::routing::get(page_at))
}

#[derive(serde::Deserialize)]
struct PathQuery {
    path: String,
}

async fn page_at(axum::extract::State(st): axum::extract::State<AppState>, user: crate::auth::AuthUser, axum::extract::Query(q): axum::extract::Query<PathQuery>) -> ApiResult<axum::Json<Option<Id>>> {
    let Some(vault) = st.vault.clone() else { return Err(crate::error::AppError::not_found("This server keeps no vault.")) };
    if vault.ids.get().map(|(owner, _)| *owner) != Some(user.id) {
        return Err(crate::error::AppError::forbidden("Only the vault's owner can ask."));
    }
    let (base, inside) = note_core::vault::base_of_file(&q.path);
    let synced = vault.synced.lock().await;
    Ok(axum::Json(synced.pages.values().find(|m| m.has_file && !m.trashed && m.inside == inside && m.base == base).map(|m| m.id)))
}

/// Writes a sidecar or other file of `.notes/` as JSON.
pub(crate) fn save_json<T: serde::Serialize>(root: &std::path::Path, rel: &str, value: &T) -> anyhow::Result<Seen> {
    let mut data = serde_json::to_vec_pretty(value)?;
    data.push(b'\n');
    Ok(files::write(root, rel, &data)?)
}

/// The vault owner's email: never used to sign in.
const OWNER_EMAIL: &str = "you@vault.local";

/// Makes the owner and workspace on first use and, for a cache made afresh, reads the vault
/// into it ([`first_read`]; otherwise the background task does that). Called once when the
/// server starts.
pub async fn open(st: &AppState) -> anyhow::Result<()> {
    let Some(vault) = st.vault.clone() else { return Ok(()) };
    std::fs::create_dir_all(&vault.root)?;
    let name = vault.root.file_name().and_then(|n| n.to_str()).unwrap_or("Notes").to_owned();
    let user_name = st.config.user_name.clone();
    // A new, empty vault starts with the "Getting started" page.
    let empty = files::walk(&vault.root)?.keys().all(|p| !p.ends_with(".md"));
    let has_meta = vault.root.join(note_core::vault::META_DIR).exists();
    let (ids, known) = st
        .db
        .write(move |tx| {
            let found: Option<(Id, Id)> = optional(tx.query_row(
                "SELECT m.user_id, m.workspace_id FROM workspace_members m JOIN users u ON u.id = m.user_id WHERE u.email = ? ORDER BY m.created_at LIMIT 1",
                [OWNER_EMAIL],
                |r| Ok((db::get_id(r, "user_id")?, db::get_id(r, "workspace_id")?)),
            ))?;
            if let Some(ids) = found {
                if !user_name.is_empty() {
                    tx.execute("UPDATE users SET name = ? WHERE id = ? AND name = ''", params![user_name, id_str(ids.0)])?;
                }
                return Ok((ids, true));
            }
            let user = Id::new_v4();
            tx.execute(
                "INSERT INTO users (id, email, name, password_hash, created_at) VALUES (?, ?, ?, '', ?)",
                params![id_str(user), OWNER_EMAIL, user_name, db::now_ts()],
            )?;
            let ws = crate::workspaces::create_workspace(tx, user, &name, None, false)?;
            if empty && !has_meta {
                crate::seed::welcome_page(tx, ws, user, true)?;
            }
            Ok(((user, ws), false))
        })
        .await?;
    let _ = vault.ids.set(ids);
    let watched = vault.clone();
    st.hub.watch(Box::new(move |topic| watched.changed(topic)));

    // A vault this cache knows is answered from it at once (every page, all the way down)
    // and read in the background; a new cache is filled first, so the app doesn't open empty.
    if !known {
        first_read(st, &vault, &mut *vault.synced.lock().await).await?;
    }
    Ok(())
}

/// The first read: the whole vault into the cache, and back to the files what the cache
/// holds that the vault doesn't. Nothing is read or written before it (every page would look
/// new); done once, and true when it was done now.
async fn first_read(st: &AppState, vault: &Vault, s: &mut Synced) -> anyhow::Result<bool> {
    if s.read {
        return Ok(false);
    }
    ingest::ingest(st, vault, s, true).await?;
    write::write(st, vault, s, Dirty::everything(), true).await?;
    s.read = true;
    Ok(true)
}

/// A session for the vault's owner, for the app that runs this server.
pub fn local_token(st: &AppState) -> ApiResult<String> {
    let user = st.vault.as_ref().map(|v| v.user()).ok_or_else(|| crate::error::AppError::bad_request("This server doesn't keep a vault"))?;
    let conn = st.db.conn()?;
    crate::auth::create_session(&conn, user)
}

/// Keeps the vault and the cache in step until `stop` fires (or its sender is dropped),
/// then writes what is left.
pub fn spawn(st: AppState, mut stop: tokio::sync::oneshot::Receiver<()>) -> Option<tokio::task::JoinHandle<()>> {
    let vault = st.vault.clone()?;
    Some(tokio::spawn(async move {
        let (tx, mut changes) = tokio::sync::mpsc::unbounded_channel::<()>();
        let root = vault.root.clone();
        // Changes in the gallery's folder aren't the workspace's.
        let in_gallery = move |path: &std::path::Path| path.strip_prefix(&root).ok().and_then(|rel| rel.components().next()).is_some_and(|c| c.as_os_str().to_string_lossy().eq_ignore_ascii_case(note_core::vault::GALLERY_DIR));
        let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if let Ok(event) = res
                && !event.kind.is_access()
                && !(!event.paths.is_empty() && event.paths.iter().all(|p| in_gallery(p)))
            {
                let _ = tx.send(());
            }
        });
        let _watcher = match watcher {
            Ok(mut w) => {
                use notify::Watcher;
                if let Err(e) = w.watch(&vault.root, notify::RecursiveMode::Recursive) {
                    tracing::warn!("can't watch the vault for changes: {e}");
                }
                Some(w)
            }
            Err(e) => {
                tracing::warn!("can't watch the vault for changes: {e}");
                None
            }
        };
        let mut poll = tokio::time::interval(POLL);
        poll.tick().await;
        if let Err(e) = first_read(&st, &vault, &mut *vault.synced.lock().await).await {
            tracing::warn!("reading the vault failed: {e}");
        }
        loop {
            let read = tokio::select! {
                _ = vault.wake.notified() => false,
                Some(()) = changes.recv() => true,
                _ = poll.tick() => true,
                _ = &mut stop => break,
            };
            tokio::time::sleep(SETTLE).await;
            // Our own writes are noticed too; reading finds them unchanged.
            let read = read || changes.try_recv().is_ok();
            while changes.try_recv().is_ok() {}
            let mut synced = vault.synced.lock().await;
            match first_read(&st, &vault, &mut synced).await {
                Ok(true) => {}
                Ok(false) => {
                    if read && let Err(e) = ingest::ingest(&st, &vault, &mut synced, false).await {
                        tracing::warn!("reading the vault failed: {e}");
                    }
                }
                Err(e) => {
                    tracing::warn!("reading the vault failed: {e}");
                    continue;
                }
            }
            let dirty = vault.take_dirty();
            if dirty.any()
                && let Err(e) = write::write(&st, &vault, &mut synced, dirty, false).await
            {
                tracing::warn!("writing the vault failed: {e}");
            }
        }
        let mut synced = vault.synced.lock().await;
        // Closed before the first read was done: read it now only if there is something to write.
        if !synced.read && !vault.dirty.lock().expect("vault").any() {
            return;
        }
        if let Err(e) = first_read(&st, &vault, &mut synced).await {
            tracing::warn!("reading the vault failed: {e}");
            return;
        }
        let dirty = vault.take_dirty();
        if let Err(e) = write::write(&st, &vault, &mut synced, dirty, false).await {
            tracing::warn!("writing the vault failed: {e}");
        }
    }))
}

/// Reads the vault and writes back what changed, now (for tests: the background task does
/// this on its own).
pub async fn sync_now(st: &AppState) -> anyhow::Result<()> {
    let Some(vault) = st.vault.clone() else { return Ok(()) };
    st.docs.flush(st, false).await;
    let mut synced = vault.synced.lock().await;
    if !first_read(st, &vault, &mut synced).await? {
        ingest::ingest(st, &vault, &mut synced, false).await?;
    }
    let dirty = vault.take_dirty();
    write::write(st, &vault, &mut synced, dirty, false).await?;
    Ok(())
}
