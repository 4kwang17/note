//! Pages dragged between the sidebar and the open page: a sidebar page dropped in the body
//! becomes a sub-page where it was let go; a sub-page block dragged onto the Private heading
//! goes to the top level, onto a sidebar page into that page:
//! `cargo test -p note-app --test page_drag -- --nocapture` (screenshots go to
//! target/tmp/screens; NOTES_SCREENS=dir overrides).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Pos2, pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::State;
use note_app::editor::Cmd;
use note_core::api::{AuthResponse, CreatePage, Id, Me, Page, SignupRequest};
use note_core::doc::{BlockType, NewBlock};
use note_core::rich::RichText;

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

/// Presses at `from`, moves to `to` in steps (calling `during` at the end), and lets go.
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

/// The pages the open body's sub-page blocks show, with the texts of the other blocks.
fn body(st: &State) -> Vec<String> {
    st.editor.as_ref().unwrap().rows.iter().filter(|r| r.depth == 0).map(|r| if r.block.kind == BlockType::Subpage { format!("page {}", r.block.props.page) } else { r.block.text.as_str().to_owned() }).collect()
}

fn parent(st: &State, id: Id) -> Option<Id> {
    st.pages[&id].parent_id
}

/// The row of the open body showing `text` (or the sub-page block of `page`).
fn row_rect(h: &Harness<'_, NotesApp>, find: impl Fn(&note_app::editor::Row) -> bool) -> egui::Rect {
    let ed = h.state().state.editor.as_ref().unwrap();
    let id = ed.rows.iter().find(|r| find(r)).expect("the row").block.id.clone();
    ed.row_rects.iter().find(|(i, _)| *i == id).expect("drawn").1
}

#[test]
fn pages_move_between_the_sidebar_and_the_page() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    let mut h = Harness::builder().with_size([1100.0, 700.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
    let (target, mover, other) = {
        let st = &mut h.state_mut().state;
        st.prefs.local_port = 0;
        st.start_local().unwrap();
        let api = st.net.api.clone();
        let req = SignupRequest { email: "drag@example.com".into(), password: "correct horse".into(), name: "Drag".into() };
        let auth: AuthResponse = st.net.rt.block_on(api.post("/api/auth/signup", &req)).unwrap();
        api.set_token(Some(auth.token));
        let me: Me = st.net.rt.block_on(api.get("/api/me")).unwrap();
        let ws = me.workspaces[0].id;
        let mut ids = Vec::new();
        for title in ["Target page", "Mover page", "Other page"] {
            let page: Page = st.net.rt.block_on(api.post("/api/pages", &CreatePage { workspace_id: ws, title: title.into(), add_block: true, ..Default::default() })).unwrap();
            ids.push(page.id);
        }
        st.signed_in(me);
        (ids[0], ids[1], ids[2])
    };
    wait(&mut h, "the tree", |st| st.tree_loaded && st.pages.contains_key(&other));
    h.state_mut().state.open_page(target);
    wait(&mut h, "the target open", |st| st.editor.as_ref().is_some_and(|e| e.page_id == target && e.synced));
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        let first = ed.rows[0].block.id.clone();
        ed.cmds.push(Cmd::InsertAfter { after: Some(first), blocks: vec![NewBlock::paragraph(RichText::plain("first line")), NewBlock::paragraph(RichText::plain("second line"))], focus: false });
    }
    h.run_steps(3);
    h.ctx.memory_mut(|m| m.stop_text_input());
    h.state_mut().state.ui.focus_title = None;
    h.run_steps(3);
    let mover_block = format!("page {mover}");

    // Sidebar → page: let go on the upper half of "second line": the block goes before it.
    let from = h.get_by_label("Mover page").rect().center();
    let line = row_rect(&h, |r| r.block.text.as_str() == "second line");
    drag(&mut h, from, pos2(line.left() + 60.0, line.top() + 3.0), |h| shot(h, "drag-page-into-body"));
    wait(&mut h, "Mover inside Target, where it was dropped", |st| parent(st, mover) == Some(target) && body(st).ends_with(&["first line".into(), mover_block.clone(), "second line".into()]));
    shot(&mut h, "drag-page-into-body-done");

    // Page → the Private heading: back to the top level, out of the body.
    let block = row_rect(&h, |r| r.block.props.page == mover.to_string());
    let handle = pos2(block.left() - 18.0, block.top() + 12.0);
    let heading = h.get_by_label("Private").rect().center();
    h.hover_at(pos2(block.left() + 40.0, block.center().y));
    h.run_steps(3);
    drag(&mut h, handle, heading, |h| shot(h, "drag-block-to-private"));
    wait(&mut h, "Mover at the top level", |st| parent(st, mover).is_none() && !body(st).contains(&mover_block));
    let roots: Vec<Id> = h.state().state.groups.private_roots.iter().map(|n| n.page.id).collect();
    assert_eq!(roots.last(), Some(&mover), "the last top-level page: {roots:?}");
    assert_eq!(body(&h.state().state).iter().filter(|t| t.ends_with("line")).count(), 2, "the text stays");

    // Sidebar → page again, then the block onto another page in the sidebar: it goes in there.
    let from = h.get_by_label("Mover page").rect().center();
    let line = row_rect(&h, |r| r.block.text.as_str() == "first line");
    drag(&mut h, from, pos2(line.left() + 60.0, line.bottom() - 3.0), |_| {});
    wait(&mut h, "Mover inside Target again", |st| parent(st, mover) == Some(target) && body(st).contains(&mover_block));
    let block = row_rect(&h, |r| r.block.props.page == mover.to_string());
    let handle = pos2(block.left() - 18.0, block.top() + 12.0);
    let onto = h.get_by_label("Other page").rect().center();
    h.hover_at(pos2(block.left() + 40.0, block.center().y));
    h.run_steps(3);
    drag(&mut h, handle, onto, |_| {});
    wait(&mut h, "Mover inside Other", |st| parent(st, mover) == Some(other) && !body(st).contains(&mover_block));

    // A page can't go into itself: Target dropped on its own body changes nothing.
    let from = h.query_all_by_label("Target page").find(|n| n.rect().left() < 260.0).expect("Target's row").rect().center();
    let line = row_rect(&h, |r| r.block.text.as_str() == "first line");
    drag(&mut h, from, pos2(line.left() + 60.0, line.top() + 3.0), |_| {});
    h.run_steps(5);
    assert_eq!(parent(&h.state().state, target), None);
    assert!(h.state().state.toasts.iter().any(|t| t.text == "A page can't go inside itself"));
    h.state_mut().state.shutdown();
}
