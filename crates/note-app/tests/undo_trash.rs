//! Deleting selected sub-page blocks sends their pages to the trash; ⌘Z brings them back,
//! and ⌘⇧Z sends them again: `cargo test -p note-app --test undo_trash`.

use std::time::{Duration, Instant};

use egui::{Key, Modifiers};
use egui_kittest::Harness;
use note_app::NotesApp;
use note_app::app::State;
use note_core::api::Id;
use note_core::doc::BlockType;

mod common;

use common::{local_account, wait};

fn trashed(st: &State, id: Id) -> bool {
    st.pages.get(&id).is_some_and(|p| p.deleted_at.is_some())
}

/// The pages the open body's sub-page blocks show, in order.
fn blocks(st: &State) -> Vec<Id> {
    st.editor.as_ref().unwrap().rows.iter().filter(|r| r.block.kind == BlockType::Subpage).filter_map(|r| r.block.props.page.parse().ok()).collect()
}

#[test]
fn undo_brings_trashed_sub_pages_back() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
    }
    let mut h = Harness::builder().with_size([1100.0, 800.0]).build_eframe(|cc| NotesApp::new(cc));
    {
        let st = &mut h.state_mut().state;
        local_account(st, "kim@example.com", "Kim");
    }
    wait(&mut h, "the first page", |st| st.editor.as_ref().is_some_and(|e| e.synced));
    let first = h.state().state.editor.as_ref().unwrap().page_id;
    h.state_mut().state.create_page(None, true);
    wait(&mut h, "a new page", |st| st.editor.as_ref().is_some_and(|e| e.synced && e.page_id != first));
    let parent = h.state().state.editor.as_ref().unwrap().page_id;
    for _ in 0..2 {
        h.state_mut().state.create_page(Some(parent), false);
    }
    wait(&mut h, "two sub-page blocks", |st| blocks(st).len() == 2);
    let kids = blocks(&h.state().state);

    // Select both blocks and delete them: the pages go to the trash.
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        ed.session.undo_boundary();
        ed.selected = ed.rows.iter().filter(|r| r.block.kind == BlockType::Subpage).map(|r| r.block.id.clone()).collect();
    }
    h.ctx.memory_mut(egui::Memory::stop_text_input);
    h.run_steps(2);
    h.key_press(Key::Delete);
    wait(&mut h, "the pages in the trash", |st| blocks(st).is_empty() && kids.iter().all(|k| trashed(st, *k)));

    // ⌘Z: the blocks come back, and their pages with them (once).
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    wait(&mut h, "the pages back", |st| blocks(st).len() == 2 && kids.iter().all(|k| !trashed(st, *k)));
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(1) {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    h.state_mut().state.load_tree(false);
    h.run_steps(20);
    assert_eq!(blocks(&h.state().state), kids, "no second block from the restore");
    assert!(kids.iter().all(|k| !trashed(&h.state().state, *k)));

    // ⌘⇧Z: gone again.
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    wait(&mut h, "the pages in the trash again", |st| blocks(st).is_empty() && kids.iter().all(|k| trashed(st, *k)));
    h.state_mut().state.shutdown();
}
