//! A page body on this side: the Yjs document, what to send to the server, and undo.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use note_core::doc::BlockDoc;
use yrs::undo::{Options as UndoOptions, UndoManager};
use yrs::updates::decoder::Decode;
use yrs::updates::encoder::Encode;
use yrs::{Doc, Origin, ReadTxn, StateVector, Transact, TransactionMut, Update};

/// Origin of edits made here (tracked by undo, sent to the server).
pub const LOCAL: &str = "local";
/// Origin of updates from the server (neither undone nor sent back).
pub const REMOTE: &str = "remote";
/// Edits after a pause this long start a new undo step.
const PAUSE: Duration = Duration::from_millis(600);

pub struct DocSession {
    pub doc: Doc,
    pub blocks: BlockDoc,
    pub undo: UndoManager<()>,
    outbox: Arc<Mutex<Vec<Vec<u8>>>>,
    last_edit: Option<Instant>,
    /// An input method is composing a character: its in-between forms (ㅎ → 하 → 한) are
    /// written as they come, and must not end up in undo steps of their own.
    pub composing: bool,
}

impl DocSession {
    pub fn new() -> DocSession {
        let doc = Doc::new();
        let blocks = BlockDoc::new(&doc);
        let outbox: Arc<Mutex<Vec<Vec<u8>>>> = Arc::new(Mutex::new(Vec::new()));
        let queue = outbox.clone();
        let remote = Origin::from(REMOTE);
        let _ = doc.observe_update_v1("outbox", move |txn, e| {
            if txn.origin() != Some(&remote) {
                queue.lock().expect("outbox").push(e.update.clone());
            }
        });
        // Steps end where `txn` says, not after yrs's own time window.
        let mut undo = UndoManager::with_options(UndoOptions { capture_timeout_millis: u64::MAX, ..Default::default() });
        undo.expand_scope(&doc, blocks.map());
        undo.include_origin(LOCAL);
        DocSession { doc, blocks, undo, outbox, last_edit: None, composing: false }
    }

    /// A transaction for a local edit. After a pause in editing it starts a new undo step,
    /// except in the middle of an input method's composition.
    pub fn txn(&mut self) -> TransactionMut<'_> {
        let now = Instant::now();
        if !self.composing && self.last_edit.is_some_and(|t| now - t > PAUSE) {
            self.undo.reset();
        }
        self.last_edit = Some(now);
        self.doc.transact_mut_with(LOCAL)
    }

    pub fn apply_remote(&self, update: &[u8]) -> Result<(), String> {
        let update = Update::decode_v1(update).map_err(|e| e.to_string())?;
        self.doc.transact_mut_with(REMOTE).apply_update(update).map_err(|e| e.to_string())
    }

    /// Local changes not sent yet, merged into one update.
    pub fn take_outbox(&self) -> Option<Vec<u8>> {
        let updates = std::mem::take(&mut *self.outbox.lock().expect("outbox"));
        match updates.len() {
            0 => None,
            1 => updates.into_iter().next(),
            _ => yrs::merge_updates_v1(&updates).ok(),
        }
    }

    /// Drops queued changes (they will reach the server through the next resync).
    pub fn clear_outbox(&self) {
        self.outbox.lock().expect("outbox").clear();
    }

    pub fn state_vector(&self) -> Vec<u8> {
        self.doc.transact().state_vector().encode_v1()
    }

    /// What a peer with state vector `sv` is missing.
    pub fn diff_for(&self, sv: &[u8]) -> Vec<u8> {
        let sv = StateVector::decode_v1(sv).unwrap_or_default();
        self.doc.transact().encode_diff_v1(&sv)
    }

    /// Ends the current undo step, so the next edit starts a new one.
    pub fn undo_boundary(&mut self) {
        self.undo.reset();
    }
}

impl Default for DocSession {
    fn default() -> Self {
        DocSession::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use note_core::doc::{NewBlock, Placement, ROOT};
    use note_core::rich::RichText;

    #[test]
    fn local_edits_are_queued_and_undone_remote_ones_are_not() {
        let mut a = DocSession::new();
        let mut b = DocSession::new();
        {
            let blocks = a.blocks.clone();
            let mut txn = a.txn();
            blocks.insert(&mut txn, &NewBlock::paragraph(RichText::plain("mine")), &Placement::End(ROOT.into()));
        }
        let update = a.take_outbox().expect("queued");
        b.apply_remote(&update).unwrap();
        assert!(b.take_outbox().is_none(), "remote updates are not echoed");
        assert_eq!(b.blocks.read(&b.doc.transact()).blocks.len(), 1);

        // A remote block survives a local undo.
        {
            let blocks = b.blocks.clone();
            let mut txn = b.txn();
            blocks.insert(&mut txn, &NewBlock::paragraph(RichText::plain("theirs")), &Placement::End(ROOT.into()));
        }
        a.apply_remote(&b.take_outbox().unwrap()).unwrap();
        assert!(a.undo.undo_blocking());
        let view = a.blocks.read(&a.doc.transact());
        assert_eq!(view.blocks.len(), 1);
        assert_eq!(view.blocks[0].text.as_str(), "theirs");
        assert!(a.take_outbox().is_some(), "the undo itself is sent");
    }

    #[test]
    fn a_pause_ends_an_undo_step_but_not_inside_a_composition() {
        let mut s = DocSession::new();
        let add = |s: &mut DocSession, text: &str| {
            let blocks = s.blocks.clone();
            let mut txn = s.txn();
            blocks.insert(&mut txn, &NewBlock::paragraph(RichText::plain(text)), &Placement::End(ROOT.into()));
        };
        let count = |s: &DocSession| s.blocks.read(&s.doc.transact()).walk().len();
        add(&mut s, "a");
        add(&mut s, "b");
        std::thread::sleep(PAUSE + Duration::from_millis(50));
        // Composing (known once its first form is in, as the editor learns it): the pause
        // inside doesn't split it.
        add(&mut s, "ㅎ");
        s.composing = true;
        std::thread::sleep(PAUSE + Duration::from_millis(50));
        add(&mut s, "한");
        s.composing = false;
        assert!(s.undo.undo_blocking());
        assert_eq!(count(&s), 2, "the composition went in one step");
        assert!(s.undo.undo_blocking());
        assert_eq!(count(&s), 0, "the quick edits before the pause were one step");
    }
}
