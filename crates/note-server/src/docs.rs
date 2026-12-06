//! Live page bodies.
//!
//! A page being edited has a room: its Yjs document in memory plus the connections
//! subscribed to it. Updates from editors are applied, relayed to the other subscribers
//! and saved shortly after (with the search text and `[[links]]` derived from them).
//! Rooms nobody uses are dropped after a while.

use std::collections::{HashMap, HashSet};
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use note_core::api::{Access, Bytes, Cursor, Id, Presence, ServerMsg, Topic};
use note_core::doc::{BlockDoc, BlockProps, BlockType, NewBlock, Placement, ROOT, extract};
use rusqlite::{Connection, params};
use yrs::updates::decoder::Decode;
use yrs::updates::encoder::Encode;
use yrs::{Doc, ReadTxn, StateVector, Transact, TransactionMut, Update};

use crate::AppState;
use crate::access;
use crate::db::{self, id_str, optional};
use crate::error::ApiResult;
use crate::hub::Outbox;

/// How long an unused, saved room stays in memory.
const IDLE_UNLOAD: Duration = Duration::from_secs(120);
/// Largest accepted body (encoded Yjs state).
const MAX_DOC_BYTES: usize = 32 * 1024 * 1024;

struct Sub {
    user: Id,
    email: String,
    name: String,
    access: Access,
    tx: Outbox,
    presence: Option<Presence>,
}

pub struct Room {
    page: Id,
    doc: Doc,
    subs: Mutex<HashMap<u64, Sub>>,
    dirty: AtomicBool,
    touched: Mutex<Instant>,
}

impl Room {
    fn touch(&self) {
        *self.touched.lock().expect("room") = Instant::now();
    }

    fn broadcast(&self, except: Option<u64>, msg: &ServerMsg) {
        let subs = self.subs.lock().expect("room");
        for (conn, sub) in subs.iter() {
            if Some(*conn) != except {
                let _ = sub.tx.send(msg.clone());
            }
        }
    }

    fn state(&self) -> Vec<u8> {
        self.doc.transact().encode_state_as_update_v1(&StateVector::default())
    }
}

#[derive(Default)]
pub struct Docs {
    rooms: Mutex<HashMap<Id, Arc<Room>>>,
    /// Held while saving, so a flush (such as the last one when stopping) waits for a save
    /// already under way instead of passing over the body it took.
    saving: tokio::sync::Mutex<()>,
    /// Bodies being loaded into a room or changed without one ([`Docs::edit_many`]); taken
    /// after `rooms` when both are.
    busy: Mutex<Busy>,
    /// Told when bodies changed without a room are saved.
    offline_done: tokio::sync::Notify,
}

#[derive(Default)]
struct Busy {
    /// Pages whose room is loading, and how many loads are under way.
    loading: HashMap<Id, usize>,
    /// Pages changed without a room: no room loads them until they are saved.
    offline: HashSet<Id>,
}

/// A change to a page's body, for [`Docs::edit_many`].
pub type Edit = Box<dyn FnOnce(&BlockDoc, &mut TransactionMut) + Send>;

/// A room load under way (counted in `Busy::loading` until dropped).
struct Loading<'a>(&'a Docs, Id);

impl Drop for Loading<'_> {
    fn drop(&mut self) {
        let mut busy = self.0.busy.lock().expect("docs");
        if let Some(n) = busy.loading.get_mut(&self.1) {
            *n -= 1;
            if *n == 0 {
                busy.loading.remove(&self.1);
            }
        }
    }
}

/// Pages changed without a room (released, and their room loads let through, when dropped,
/// even if the change was abandoned).
struct Offline<'a>(&'a Docs, Vec<Id>);

impl Drop for Offline<'_> {
    fn drop(&mut self) {
        let mut busy = self.0.busy.lock().expect("docs");
        for page in &self.1 {
            busy.offline.remove(page);
        }
        drop(busy);
        self.0.offline_done.notify_waiters();
    }
}

/// A fresh body: one empty paragraph.
pub fn initial_state() -> Vec<u8> {
    let doc = Doc::new();
    note_core::doc::seed_empty_doc(&doc);
    doc.transact().encode_state_as_update_v1(&StateVector::default())
}

/// The stored body of a page, if any.
pub fn load_state(conn: &Connection, page: Id) -> ApiResult<Option<Vec<u8>>> {
    optional(conn.query_row("SELECT state FROM page_docs WHERE page_id = ?", [id_str(page)], |r| r.get(0)))
}

/// The stored bodies of `pages`.
fn load_states(conn: &Connection, pages: &[Id]) -> ApiResult<HashMap<Id, Option<Vec<u8>>>> {
    let mut stmt = conn.prepare_cached("SELECT state FROM page_docs WHERE page_id = ?")?;
    pages.iter().map(|page| Ok((*page, optional(stmt.query_row([id_str(*page)], |r| r.get(0)))?))).collect()
}

pub fn store_state(conn: &Connection, page: Id, state: &[u8]) -> ApiResult<()> {
    conn.prepare_cached(
        "INSERT INTO page_docs (page_id, state, updated_at) VALUES (?, ?, ?)
         ON CONFLICT (page_id) DO UPDATE SET state = excluded.state, updated_at = excluded.updated_at",
    )?
    .execute(params![id_str(page), state, db::now_ts()])?;
    Ok(())
}

/// A document holding `state` (a fresh one if the state can't be read).
pub fn doc_from_state(state: Option<&[u8]>) -> Doc {
    let doc = Doc::new();
    if let Some(state) = state
        && let Ok(update) = Update::decode_v1(state)
    {
        let _ = doc.transact_mut().apply_update(update);
    }
    doc
}

/// Decodes and applies an update, never panicking on hostile input.
fn apply(doc: &Doc, update: &[u8]) -> Result<(), String> {
    let update = Update::decode_v1(update).map_err(|e| e.to_string())?;
    std::panic::catch_unwind(AssertUnwindSafe(|| doc.transact_mut().apply_update(update).map_err(|e| e.to_string())))
        .map_err(|_| "update could not be applied".to_owned())?
}

/// What saving a body derives from it.
struct Derived {
    text: String,
    links: Vec<String>,
}

fn derive(doc: &Doc) -> Derived {
    let view = BlockDoc::new(doc).read(&doc.transact());
    Derived { text: extract::plain_text(&view), links: extract::page_links(&view) }
}

/// Writes a body and what it derives; returns the workspace when its links changed.
fn save_body(conn: &mut Connection, page: Id, state: &[u8], derived: &Derived) -> ApiResult<Option<Id>> {
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let changed = write_body(&tx, page, state, derived)?;
    tx.commit()?;
    Ok(changed)
}

/// [`save_body`] inside a transaction.
fn write_body(tx: &rusqlite::Transaction, page: Id, state: &[u8], derived: &Derived) -> ApiResult<Option<Id>> {
    let Some(ws): Option<String> = optional(tx.query_row("SELECT workspace_id FROM pages WHERE id = ?", [id_str(page)], |r| r.get(0)))? else {
        // Deleted meanwhile.
        return Ok(None);
    };
    store_state(tx, page, state)?;
    tx.execute(
        "UPDATE pages SET content_text = ?, updated_at = ? WHERE id = ? AND content_text <> ?",
        params![derived.text, db::now_ts(), id_str(page), derived.text],
    )?;
    crate::search::index_body(tx, page, &derived.text)?;

    // `[[links]]`: only to other pages of the same workspace.
    let mut stmt = tx.prepare_cached("SELECT target_id FROM page_links WHERE source_id = ?")?;
    let before: HashSet<String> = stmt.query_map([id_str(page)], |r| r.get(0))?.collect::<Result<_, _>>()?;
    drop(stmt);
    let mut after: HashSet<String> = HashSet::new();
    for target in &derived.links {
        if *target == id_str(page) {
            continue;
        }
        let same: i64 = tx.prepare_cached("SELECT count(*) FROM pages WHERE id = ? AND workspace_id = ?")?.query_row(params![target, ws], |r| r.get(0))?;
        if same > 0 {
            after.insert(target.clone());
        }
    }
    let changed = before != after;
    if changed {
        tx.execute("DELETE FROM page_links WHERE source_id = ?", [id_str(page)])?;
        for target in &after {
            tx.execute("INSERT INTO page_links (workspace_id, source_id, target_id) VALUES (?, ?, ?)", params![ws, id_str(page), target])?;
        }
    }
    Ok(changed.then(|| db::parse_id(&ws)))
}

impl Docs {
    /// The room of a page, loading the body if needed.
    async fn room(&self, st: &AppState, page: Id) -> ApiResult<Arc<Room>> {
        let _loading = loop {
            let saved = {
                // Touched under the map's lock, which the unloader holds while it decides: a room
                // handed out here can't be dropped from memory under its new user.
                let rooms = self.rooms.lock().expect("docs");
                if let Some(room) = rooms.get(&page) {
                    room.touch();
                    return Ok(room.clone());
                }
                // A body being changed without a room is loaded once it is saved.
                let mut busy = self.busy.lock().expect("docs");
                if busy.offline.contains(&page) {
                    self.offline_done.notified()
                } else {
                    *busy.loading.entry(page).or_default() += 1;
                    break Loading(self, page);
                }
            };
            saved.await;
        };
        let state = st.db.run(move |c| load_state(c, page)).await?;
        let doc = doc_from_state(state.as_deref());
        let fresh = state.is_none();
        if fresh {
            note_core::doc::seed_empty_doc(&doc);
        }
        let room = Arc::new(Room { page, doc, subs: Mutex::new(HashMap::new()), dirty: AtomicBool::new(fresh), touched: Mutex::new(Instant::now()) });
        let mut rooms = self.rooms.lock().expect("docs");
        let room = rooms.entry(page).or_insert(room).clone();
        room.touch();
        Ok(room)
    }

    /// Starts syncing a page for a connection; replies with `Synced` and others' presence.
    #[allow(clippy::too_many_arguments)]
    pub async fn subscribe(&self, st: &AppState, conn: u64, user: Id, email: &str, name: &str, tx: Outbox, page: Id, sv: &[u8]) {
        let deny = |reason: &str| {
            let _ = tx.send(ServerMsg::Denied { page, reason: reason.into() });
        };
        let email_owned = email.to_owned();
        let access = match st.db.run(move |c| access::page_access(c, user, &email_owned, page)).await {
            Ok(Some(a)) => a,
            Ok(None) => return deny("You don't have access to this page"),
            Err(e) => return deny(&e.message),
        };
        let room = match self.room(st, page).await {
            Ok(r) => r,
            Err(e) => return deny(&e.message),
        };
        let sv = StateVector::decode_v1(sv).unwrap_or_default();
        let others: Vec<(u64, Presence)> = {
            // Under the subscribers' lock: an edit applied after this diff is relayed to the
            // new subscriber, and only after its `Synced`.
            let mut subs = room.subs.lock().expect("room");
            let (update, server_sv) = {
                let txn = room.doc.transact();
                (txn.encode_diff_v1(&sv), txn.state_vector().encode_v1())
            };
            subs.insert(conn, Sub { user, email: email.to_owned(), name: name.to_owned(), access, tx: tx.clone(), presence: None });
            let _ = tx.send(ServerMsg::Synced { page, update: Bytes(update), sv: Bytes(server_sv), access });
            subs.iter().filter(|(c, _)| **c != conn).filter_map(|(c, s)| s.presence.clone().map(|p| (*c, p))).collect()
        };
        room.touch();
        for (connection, presence) in others {
            let _ = tx.send(ServerMsg::Presence { page, connection, presence: Some(presence) });
        }
    }

    pub fn unsubscribe(&self, conn: u64, page: Id) {
        let room = self.rooms.lock().expect("docs").get(&page).cloned();
        if let Some(room) = room {
            let had = room.subs.lock().expect("room").remove(&conn).is_some_and(|s| s.presence.is_some());
            if had {
                room.broadcast(None, &ServerMsg::Presence { page, connection: conn, presence: None });
            }
            room.touch();
        }
    }

    /// Ends every subscription of a connection.
    pub fn disconnect(&self, conn: u64) {
        let rooms: Vec<Arc<Room>> = self.rooms.lock().expect("docs").values().cloned().collect();
        for room in rooms {
            if room.subs.lock().expect("room").contains_key(&conn) {
                self.unsubscribe(conn, room.page);
            }
        }
    }

    /// Applies an editor's update and relays it.
    pub fn update(&self, conn: u64, page: Id, update: &[u8]) -> Result<(), String> {
        let room = self.rooms.lock().expect("docs").get(&page).cloned().ok_or("not subscribed")?;
        let can_edit = room.subs.lock().expect("room").get(&conn).map(|s| s.access.can_edit());
        match can_edit {
            None => return Err("not subscribed".into()),
            Some(false) => return Err("read-only".into()),
            Some(true) => {}
        }
        if update.len() > MAX_DOC_BYTES {
            return Err("update too large".into());
        }
        apply(&room.doc, update)?;
        room.dirty.store(true, Ordering::Release);
        room.touch();
        room.broadcast(Some(conn), &ServerMsg::Update { page, update: Bytes(update.to_vec()) });
        Ok(())
    }

    pub fn presence(&self, conn: u64, page: Id, cursor: Option<Cursor>) {
        let Some(room) = self.rooms.lock().expect("docs").get(&page).cloned() else { return };
        let presence = {
            let mut subs = room.subs.lock().expect("room");
            let Some(sub) = subs.get_mut(&conn) else { return };
            let p = Presence { user: sub.user, name: sub.name.clone(), color: user_color(sub.user), cursor };
            sub.presence = Some(p.clone());
            p
        };
        room.broadcast(Some(conn), &ServerMsg::Presence { page, connection: conn, presence: Some(presence) });
    }

    /// Changes a body on the server's behalf (e.g. sub-page blocks) and relays the change.
    pub async fn edit<F>(&self, st: &AppState, page: Id, f: F) -> ApiResult<()>
    where
        F: FnOnce(&BlockDoc, &mut TransactionMut),
    {
        let room = self.room(st, page).await?;
        let update = {
            let blocks = BlockDoc::new(&room.doc);
            let mut txn = room.doc.transact_mut();
            f(&blocks, &mut txn);
            txn.encode_update_v1()
        };
        if update.len() > 2 {
            room.dirty.store(true, Ordering::Release);
            room.broadcast(None, &ServerMsg::Update { page, update: Bytes(update) });
        }
        room.touch();
        Ok(())
    }

    /// Changes many bodies at once (reading a vault): those open in a room as [`Docs::edit`]
    /// does, the others built, changed and encoded on every core and saved in one
    /// transaction, without loading rooms they would stay in. Returns whether any page's
    /// links changed. Pages saved here aren't reported to the vault as edited.
    pub async fn edit_many(&self, st: &AppState, edits: Vec<(Id, Edit)>) -> ApiResult<bool> {
        let mut live: Vec<(Id, Edit)> = Vec::new();
        let mut offline: Vec<(Id, Edit)> = Vec::new();
        {
            let rooms = self.rooms.lock().expect("docs");
            let mut busy = self.busy.lock().expect("docs");
            for (page, edit) in edits {
                if rooms.contains_key(&page) || busy.loading.contains_key(&page) || !busy.offline.insert(page) {
                    live.push((page, edit));
                } else {
                    offline.push((page, edit));
                }
            }
        }
        let mut links = false;
        if !offline.is_empty() {
            let _offline = Offline(self, offline.iter().map(|(page, _)| *page).collect());
            let pages: Vec<Id> = offline.iter().map(|(page, _)| *page).collect();
            let mut states = st.db.run(move |c| load_states(c, &pages)).await?;
            let saved: Vec<(Id, Vec<u8>, Derived)> = tokio::task::spawn_blocking(move || {
                use rayon::prelude::*;
                let jobs: Vec<(Id, Edit, Option<Vec<u8>>)> = offline.into_iter().map(|(page, edit)| { let state = states.remove(&page).flatten(); (page, edit, state) }).collect();
                jobs.into_par_iter()
                    .map(|(page, edit, state)| {
                        let doc = doc_from_state(state.as_deref());
                        if state.is_none() {
                            note_core::doc::seed_empty_doc(&doc);
                        }
                        {
                            let blocks = BlockDoc::new(&doc);
                            let mut txn = doc.transact_mut();
                            edit(&blocks, &mut txn);
                        }
                        let state = doc.transact().encode_state_as_update_v1(&StateVector::default());
                        (page, state, derive(&doc))
                    })
                    .collect()
            })
            .await
            .map_err(|e| crate::error::AppError::internal(e.to_string()))?;
            links = st
                .db
                .write(move |tx| {
                    let mut links = false;
                    for (page, state, derived) in &saved {
                        links |= write_body(tx, *page, state, derived)?.is_some();
                    }
                    Ok(links)
                })
                .await?;
        }
        for (page, edit) in live {
            self.edit(st, page, edit).await?;
        }
        Ok(links)
    }

    /// The current bodies of `pages`, as [`Docs::read_state`] reads one (one query for those
    /// not in memory).
    pub async fn read_states(&self, st: &AppState, pages: Vec<Id>) -> ApiResult<HashMap<Id, Option<Vec<u8>>>> {
        let mut open: Vec<(Id, Arc<Room>)> = Vec::new();
        let mut rest: Vec<Id> = Vec::new();
        {
            let rooms = self.rooms.lock().expect("docs");
            for p in pages {
                match rooms.get(&p) {
                    Some(room) => open.push((p, room.clone())),
                    None => rest.push(p),
                }
            }
        }
        let mut out = if rest.is_empty() { HashMap::new() } else { st.db.run(move |c| load_states(c, &rest)).await? };
        out.extend(open.into_iter().map(|(p, room)| (p, Some(room.state()))));
        Ok(out)
    }

    /// The current body, from memory when the page is open, else from the database.
    pub async fn read_state(&self, st: &AppState, page: Id) -> ApiResult<Option<Vec<u8>>> {
        let room = self.rooms.lock().expect("docs").get(&page).cloned();
        match room {
            Some(room) => Ok(Some(room.state())),
            None => st.db.run(move |c| load_state(c, page)).await,
        }
    }

    /// Ends a page's room without saving (the page was deleted).
    pub fn close(&self, page: Id, reason: &str) {
        let room = self.rooms.lock().expect("docs").remove(&page);
        if let Some(room) = room {
            room.broadcast(None, &ServerMsg::Denied { page, reason: reason.into() });
            room.subs.lock().expect("room").clear();
        }
    }

    /// Re-checks every subscriber of the given pages (after sharing changed).
    pub async fn recheck_pages(&self, st: &AppState, pages: &HashSet<Id>) {
        let rooms: Vec<Arc<Room>> = self.rooms.lock().expect("docs").iter().filter(|(p, _)| pages.contains(p)).map(|(_, r)| r.clone()).collect();
        for room in rooms {
            self.recheck_room(st, &room, None).await;
        }
    }

    /// Re-checks a user's subscriptions everywhere (after a membership change).
    pub async fn recheck_user(&self, st: &AppState, user: Id) {
        let rooms: Vec<Arc<Room>> = self.rooms.lock().expect("docs").values().cloned().collect();
        for room in rooms {
            self.recheck_room(st, &room, Some(user)).await;
        }
    }

    async fn recheck_room(&self, st: &AppState, room: &Arc<Room>, only: Option<Id>) {
        let subs: Vec<(u64, Id, String, Access)> = room
            .subs
            .lock()
            .expect("room")
            .iter()
            .filter(|(_, s)| only.is_none_or(|u| u == s.user))
            .map(|(c, s)| (*c, s.user, s.email.clone(), s.access))
            .collect();
        let page = room.page;
        for (conn, user, email, old) in subs {
            let new = st.db.run(move |c| access::page_access(c, user, &email, page)).await.ok().flatten();
            let mut map = room.subs.lock().expect("room");
            match new {
                None => {
                    if let Some(sub) = map.remove(&conn) {
                        let _ = sub.tx.send(ServerMsg::Denied { page, reason: "You no longer have access to this page".into() });
                        // As on unsubscribing, the others stop showing the cursor.
                        if sub.presence.is_some() {
                            drop(map);
                            room.broadcast(None, &ServerMsg::Presence { page, connection: conn, presence: None });
                        }
                    }
                }
                Some(a) if a != old => {
                    if let Some(sub) = map.get_mut(&conn) {
                        sub.access = a;
                        let _ = sub.tx.send(ServerMsg::AccessChanged { page, access: a });
                    }
                }
                _ => {}
            }
        }
    }

    /// Saves changed bodies; drops rooms idle for a while. Runs every second.
    pub async fn flush(&self, st: &AppState, unload: bool) {
        let _saving = self.saving.lock().await;
        let rooms: Vec<Arc<Room>> = self.rooms.lock().expect("docs").values().cloned().collect();
        for room in rooms {
            if room.dirty.swap(false, Ordering::AcqRel) {
                let state = room.state();
                let derived = derive(&room.doc);
                let page = room.page;
                let saved = st.db.run(move |c| save_body(c, page, &state, &derived)).await;
                if saved.is_ok()
                    && let Some(vault) = &st.vault
                {
                    vault.page_saved(page);
                }
                match saved {
                    Ok(Some(ws)) => {
                        if let Ok(users) = st.db.run(move |c| access::audience(c, ws)).await {
                            st.hub.notify(users, Topic::Links { workspace: ws });
                        }
                    }
                    Ok(None) => {}
                    Err(e) => {
                        tracing::warn!("saving page {page} failed: {}", e.message);
                        room.dirty.store(true, Ordering::Release);
                    }
                }
            }
            if unload {
                // Decided under the map's lock (see `room`), so nobody picks the room up meanwhile.
                let mut rooms = self.rooms.lock().expect("docs");
                let idle = room.subs.lock().expect("room").is_empty() && room.touched.lock().expect("room").elapsed() > IDLE_UNLOAD;
                // Only this very room (not a newer one for the same page).
                let current = rooms.get(&room.page).is_some_and(|r| Arc::ptr_eq(r, &room));
                if idle && current && !room.dirty.load(Ordering::Acquire) {
                    rooms.remove(&room.page);
                }
            }
        }
    }

    /// Number of loaded rooms (for tests and logs).
    pub fn loaded(&self) -> usize {
        self.rooms.lock().expect("docs").len()
    }
}

/// A stable colour per user for cursors and avatars.
pub fn user_color(user: Id) -> [u8; 3] {
    const COLORS: [[u8; 3]; 10] = [
        [229, 72, 77],
        [247, 107, 21],
        [214, 160, 0],
        [70, 167, 88],
        [18, 165, 148],
        [0, 144, 255],
        [62, 99, 221],
        [142, 78, 198],
        [214, 64, 159],
        [120, 113, 108],
    ];
    let hash = user.as_bytes().iter().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(*b as u32));
    COLORS[(hash % COLORS.len() as u32) as usize]
}

// ---------------------------------------------------------------------------
// Sub-page blocks: a page's body lists its child pages (spec: sub-pages), kept in step
// with the tree by the server on create, move, trash and restore.
// ---------------------------------------------------------------------------

/// Appends a sub-page block for `child` to `parent`'s body unless it has one.
pub async fn add_subpage_block(st: &AppState, parent: Id, child: Id) -> ApiResult<()> {
    insert_subpage_block(st, parent, child, false).await
}

/// Like [`add_subpage_block`], at the top of the body (daily notes: newest first).
pub async fn add_subpage_block_first(st: &AppState, parent: Id, child: Id) -> ApiResult<()> {
    insert_subpage_block(st, parent, child, true).await
}

async fn insert_subpage_block(st: &AppState, parent: Id, child: Id, first: bool) -> ApiResult<()> {
    st.docs.edit(st, parent, move |blocks, txn| insert_subpage(blocks, txn, child, first)).await
}

/// Puts a sub-page block for `child` in a body (at the end, or at the top when `first`) unless
/// it has one.
pub(crate) fn insert_subpage(blocks: &BlockDoc, txn: &mut TransactionMut, child: Id, first: bool) {
    insert_subpages(blocks, txn, &[child], first);
}

/// [`insert_subpage`] for several children, in order, reading the body once (a folder of a
/// thousand notes read it a thousand times).
pub(crate) fn insert_subpages(blocks: &BlockDoc, txn: &mut TransactionMut, children: &[Id], first: bool) {
    let view = blocks.read(txn);
    let mut shown: HashSet<String> = extract::subpage_blocks(&view).into_iter().map(|(_, p)| p).collect();
    let new: Vec<String> = children.iter().map(|c| id_str(*c)).filter(|c| shown.insert(c.clone())).collect();
    if new.is_empty() {
        return;
    }
    // A page that is just one empty paragraph gets the blocks in its place.
    if let [only] = view.blocks.as_slice()
        && only.kind == BlockType::Paragraph
        && only.text.is_empty()
        && only.children.is_empty()
    {
        blocks.remove(txn, &only.id);
    }
    let made: Vec<NewBlock> = new.iter().map(|c| NewBlock::new(BlockType::Subpage).with_props(BlockProps::subpage(c))).collect();
    let at = if first { Placement::Start(ROOT.into()) } else { Placement::End(ROOT.into()) };
    blocks.insert_many(txn, &made, &at);
}

/// Removes `child`'s sub-page blocks from `parent`'s body.
pub async fn remove_subpage_block(st: &AppState, parent: Id, child: Id) -> ApiResult<()> {
    st.docs.edit(st, parent, move |blocks, txn| remove_subpage(blocks, txn, child)).await
}

/// Takes `child`'s sub-page blocks out of a body.
pub(crate) fn remove_subpage(blocks: &BlockDoc, txn: &mut TransactionMut, child: Id) {
    let child_s = id_str(child);
    let view = blocks.read(txn);
    for (block, page) in extract::subpage_blocks(&view) {
        if page == child_s {
            blocks.remove(txn, &block);
        }
    }
}

/// Saves changed bodies every second until `stop` fires (or its sender is dropped), then
/// once more. A flush under way always finishes.
pub fn spawn_saver(st: AppState, mut stop: tokio::sync::oneshot::Receiver<()>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        let mut n: u64 = 0;
        loop {
            tokio::select! {
                _ = tick.tick() => {}
                _ = &mut stop => break,
            }
            n += 1;
            st.docs.flush(&st, n.is_multiple_of(10)).await;
        }
        st.docs.flush(&st, false).await;
    })
}

