//! Copying the computer's files into the notes: a file dragged from Files onto the open page
//! lands where it's let go; onto a page in Notes, at that page's end; onto the Notes heading, in
//! a new page. Right-click a file for "Copy to" the open page or a new one; the reader's bar
//! copies the file shown. Notes and folders go through the Import dialog. Saves screenshots:
//! `cargo test -p note-app --test copy_files -- --nocapture`.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{Pos2, pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::{Route, State};
use note_app::reader::samples;
use note_core::api::Id;
use note_core::doc::BlockType;

fn wait(h: &mut Harness<'_, NotesApp>, what: &str, cond: impl Fn(&State) -> bool) {
    let start = Instant::now();
    while !cond(&h.state().state) {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
        assert!(start.elapsed() < Duration::from_secs(30), "timed out waiting for {what}");
    }
    h.run_steps(3);
}

fn shot(h: &mut Harness<'_, NotesApp>, name: &str) {
    let dir = std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("screens"));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.png"));
    h.render().expect("render").save(&path).unwrap();
    println!("screenshot: {}", path.display());
}

/// The row labelled `label` in the sidebar (a page may show the same name).
fn in_sidebar(h: &Harness<'_, NotesApp>, label: &str) -> Pos2 {
    h.get_all_by_label(label).map(|n| n.rect()).find(|r| r.right() < 300.0).unwrap_or_else(|| panic!("{label} in the sidebar")).center()
}

/// Presses at `from`, moves to `to` in steps (calling `during` there), and lets go.
fn drag(h: &mut Harness<'_, NotesApp>, from: Pos2, to: Pos2, during: impl FnOnce(&mut Harness<'_, NotesApp>)) {
    h.hover_at(from);
    h.run_steps(2);
    h.drag_at(from);
    h.run_steps(2);
    for k in 1..=10 {
        h.hover_at(from + (to - from) * (k as f32 / 10.0));
        h.step();
    }
    h.run_steps(2);
    during(h);
    h.drop_at(to);
    h.run_steps(3);
}

fn page_id(st: &State, title: &str) -> Option<Id> {
    st.pages.values().find(|p| p.title == title && p.is_live()).map(|p| p.id)
}

/// The open page's blocks: (kind, file name).
fn blocks(st: &State) -> Vec<(BlockType, String)> {
    st.editor.as_ref().map(|e| e.rows.iter().map(|r| (r.block.kind, r.block.props.name.clone())).collect()).unwrap_or_default()
}

fn put(root: &Path, rel: &str, data: &[u8]) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, data).unwrap();
}

#[test]
fn files_copied_into_the_notes() {
    let home = tempfile::tempdir().unwrap();
    let base = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", base.path());
    }
    let docs = base.path().join("Documents");
    put(&docs, "report.pdf", &samples::pdf(&["Report"]));
    put(&docs, "photo.png", &samples::png(320, 200));
    put(&docs, "list.md", b"# List\n\n- one\n");
    let vault = base.path().join("NOTE");
    put(&vault, "Inbox.md", b"# Inbox\n\nFirst line.\n\nSecond line.\n");
    put(&vault, "Ideas.md", b"# Ideas\n\nAn idea.\n");

    let mut h = Harness::builder().with_size([1200.0, 780.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
    h.state_mut().state.open_vault(vault.clone()).expect("vault");
    wait(&mut h, "the pages", |st| st.tree_loaded && page_id(st, "Inbox").is_some() && page_id(st, "Ideas").is_some());
    let (inbox, ideas) = (page_id(&h.state().state, "Inbox").unwrap(), page_id(&h.state().state, "Ideas").unwrap());
    h.state_mut().state.open_page(inbox);
    wait(&mut h, "Inbox open", move |st| st.editor.as_ref().is_some_and(|e| e.page_id == inbox && e.synced && e.rows.len() >= 2));
    h.get_all_by_label("Home").find(|n| n.rect().right() < 300.0).unwrap().click();
    h.run_steps(3);
    h.get_all_by_label("Documents").find(|n| n.rect().right() < 300.0).unwrap().click();
    h.run_steps(3);

    // Onto the open page: below the block it's let go on.
    let line = h.state().state.editor.as_ref().unwrap().row_rects[0].1;
    let from = in_sidebar(&h, "report.pdf");
    drag(&mut h, from, pos2(line.left() + 80.0, line.center().y), |h| shot(h, "copy-01-dragging"));
    wait(&mut h, "the PDF in Inbox", |st| blocks(st).iter().any(|(k, n)| *k == BlockType::File && n == "report.pdf"));
    let kinds: Vec<(BlockType, String)> = blocks(&h.state().state);
    assert_eq!(kinds[1], (BlockType::File, "report.pdf".into()), "right below the first line: {kinds:?}");
    assert!(h.state().state.files.dragging.is_none());
    shot(&mut h, "copy-02-in-the-page");

    // Onto a page in Notes: it opens, the picture at its end.
    let (from, to) = (in_sidebar(&h, "photo.png"), in_sidebar(&h, "Ideas"));
    drag(&mut h, from, to, |_| {});
    wait(&mut h, "the picture in Ideas", move |st| st.route == Route::Page(ideas) && blocks(st).last().is_some_and(|(k, n)| *k == BlockType::Image && n == "photo.png"));

    // Onto the Notes heading: a new page named after it.
    let (from, to) = (in_sidebar(&h, "report.pdf"), in_sidebar(&h, "Notes"));
    drag(&mut h, from, to, |_| {});
    wait(&mut h, "a page for the PDF", |st| page_id(st, "report").is_some_and(|id| st.route == Route::Page(id)) && blocks(st).iter().any(|(k, n)| *k == BlockType::File && n == "report.pdf"));

    // Right-click: into the open page, or a new one.
    h.state_mut().state.open_page(inbox);
    wait(&mut h, "Inbox again", move |st| st.editor.as_ref().is_some_and(|e| e.page_id == inbox && e.synced));
    h.get_all_by_label("photo.png").find(|n| n.rect().right() < 300.0).unwrap().click_secondary();
    h.run_steps(3);
    shot(&mut h, "copy-03-menu");
    h.get_by_label("Copy to \u{201c}Inbox\u{201d}").click();
    wait(&mut h, "the picture at Inbox's end", |st| blocks(st).last().is_some_and(|(k, n)| *k == BlockType::Image && n == "photo.png"));
    h.get_all_by_label("photo.png").find(|n| n.rect().right() < 300.0).unwrap().click_secondary();
    h.run_steps(3);
    h.get_by_label("Copy to a new page").click();
    wait(&mut h, "a page for the picture", |st| page_id(st, "photo").is_some_and(|id| st.route == Route::Page(id)) && blocks(st).iter().any(|(k, _)| *k == BlockType::Image));

    // From the reader: the file shown, into a new page.
    h.get_all_by_label("report.pdf").find(|n| n.rect().right() < 300.0).unwrap().click();
    wait(&mut h, "the PDF shown", |st| matches!(st.route, Route::File(_)));
    h.get_by_label("Copy to a new page").click();
    wait(&mut h, "another page for the PDF", |st| st.pages.values().filter(|p| p.title == "report" && p.is_live()).count() == 2 && matches!(st.route, Route::Page(_)) && blocks(st).iter().any(|(k, n)| *k == BlockType::File && n == "report.pdf"));

    // A note goes through the Import dialog.
    h.get_all_by_label("list.md").find(|n| n.rect().right() < 300.0).unwrap().click_secondary();
    h.run_steps(3);
    h.get_by_label("Import into Notes…").click();
    wait(&mut h, "the import dialog", |st| st.ui.import.is_some());
    shot(&mut h, "copy-04-import");
    // The files themselves are in the vault now, each in its page's folder.
    fn named(dir: &Path, name: &str) -> Vec<String> {
        std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.')).flat_map(|e| if e.path().is_dir() { named(&e.path(), name) } else if e.file_name().to_string_lossy().ends_with(name) { vec![e.path().display().to_string()] } else { vec![] }).collect()
    }
    wait(&mut h, "the vault's copies", |_| named(&vault, "report.pdf").len() >= 3 && named(&vault.join("assets"), "report.pdf").is_empty());
    h.state_mut().state.shutdown();
}
