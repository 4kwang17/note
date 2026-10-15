//! Live connections: each signed-in app keeps one WebSocket, used both for page body sync
//! (see `docs.rs`) and for "this changed, refetch it" notices.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use note_core::api::{Id, ServerMsg, Topic};
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::oneshot;

pub type Outbox = UnboundedSender<ServerMsg>;

struct Conn {
    user: Id,
    /// Hash of the session token the connection was opened with.
    session: String,
    tx: Outbox,
    /// Dropped when the hub drops the connection, which ends it (see `ws.rs`).
    _close: oneshot::Sender<()>,
}

/// Told of every change notice (see [`Hub::watch`]).
pub type Watcher = Box<dyn Fn(&Topic) + Send + Sync>;

#[derive(Default)]
pub struct Hub {
    next: AtomicU64,
    conns: Mutex<HashMap<u64, Conn>>,
    watcher: std::sync::OnceLock<Watcher>,
}

impl Hub {
    /// Registers a connection; returns its id and what completes once the hub drops it
    /// (its session ended).
    pub fn connect(&self, user: Id, session: String, tx: Outbox) -> (u64, oneshot::Receiver<()>) {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let (close, closed) = oneshot::channel();
        self.conns.lock().expect("hub").insert(id, Conn { user, session, tx, _close: close });
        (id, closed)
    }

    pub fn disconnect(&self, conn: u64) {
        self.conns.lock().expect("hub").remove(&conn);
    }

    /// Also tells `watcher` of every change notice, whoever it goes to (a vault writes the
    /// change to its files). Only the first watcher counts.
    pub fn watch(&self, watcher: Watcher) {
        let _ = self.watcher.set(watcher);
    }

    /// Sends `topic` to every connection of the given users.
    pub fn notify<I: IntoIterator<Item = Id>>(&self, users: I, topic: Topic) {
        if let Some(w) = self.watcher.get() {
            w(&topic);
        }
        let users: std::collections::HashSet<Id> = users.into_iter().collect();
        if users.is_empty() {
            return;
        }
        let conns = self.conns.lock().expect("hub");
        for c in conns.values() {
            if users.contains(&c.user) {
                let _ = c.tx.send(ServerMsg::Invalidate(topic.clone()));
            }
        }
    }

    /// Users with at least one live connection.
    pub fn online_users(&self) -> Vec<Id> {
        let conns = self.conns.lock().expect("hub");
        let mut users: Vec<Id> = conns.values().map(|c| c.user).collect();
        users.sort();
        users.dedup();
        users
    }

    /// Closes every connection of a user (e.g. after a password change).
    pub fn drop_user(&self, user: Id) {
        self.conns.lock().expect("hub").retain(|_, c| c.user != user);
    }

    /// Closes every connection (the server is stopping).
    pub fn close_all(&self) {
        self.conns.lock().expect("hub").clear();
    }

    /// Closes the connections opened with a session (token hash) that ended.
    pub fn drop_session(&self, session: &str) {
        self.conns.lock().expect("hub").retain(|_, c| c.session != session);
    }

    /// Closes a user's connections of every session but `keep` (a token hash), after the
    /// other devices were signed out.
    pub fn drop_other_sessions(&self, user: Id, keep: &str) {
        self.conns.lock().expect("hub").retain(|_, c| c.user != user || c.session == keep);
    }
}
