//! The page tree: drag a page into another, rename it, trash and restore it, empty the trash.
//! `cargo test -p note-app --test sidebar -- --nocapture` (a screenshot goes to
//! target/tmp/screens; NOTES_SCREENS=dir overrides).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::State;
use note_core::api::{AuthResponse, CreatePage, Me, Page, SignupRequest};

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
    h.run_steps(3);
    let path = dir.join(format!("{name}.png"));
    h.render().expect("render").save(&path).unwrap();
    println!("screenshot: {}", path.display());
}

fn page_by_title(st: &State, title: &str) -> Option<Page> {
    st.pages.values().find(|p| p.title == title).cloned()
}

#[test]
fn drag_rename_trash_restore() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    let mut h = Harness::builder().with_size([1100.0, 700.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
    {
        let st = &mut h.state_mut().state;
        st.prefs.local_port = 0;
        st.start_local().unwrap();
        let api = st.net.api.clone();
        let req = SignupRequest { email: "tree@example.com".into(), password: "correct horse".into(), name: "Tree".into() };
        let auth: AuthResponse = st.net.rt.block_on(api.post("/api/auth/signup", &req)).unwrap();
        api.set_token(Some(auth.token));
        let me: Me = st.net.rt.block_on(api.get("/api/me")).unwrap();
        let ws = me.workspaces[0].id;
        for title in ["Alpha page", "Beta page", "Gamma page"] {
            let _: Page = st.net.rt.block_on(api.post("/api/pages", &CreatePage { workspace_id: ws, title: title.into(), ..Default::default() })).unwrap();
        }
        st.signed_in(me);
    }
    wait(&mut h, "the tree", |st| st.tree_loaded && page_by_title(st, "Beta page").is_some());
    h.run_steps(5);

    // A row's ⋯ (shown on hover) opens its menu, and the menu stays open.
    let row = h.get_by_label("Gamma page").rect();
    let more = egui::pos2(row.right() - 36.0, row.center().y);
    h.hover_at(row.center());
    h.run_steps(2);
    h.hover_at(more);
    h.run_steps(2);
    h.event(egui::Event::PointerButton { pos: more, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() });
    h.step();
    h.event(egui::Event::PointerButton { pos: more, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() });
    h.run_steps(3);
    let item = h.query_by_label("Move to trash").map(|n| n.rect().center());
    assert!(item.is_some(), "the menu is open");
    shot(&mut h, "sidebar-more-menu");
    // The pointer can go over to the menu without it closing.
    h.hover_at(item.unwrap());
    h.run_steps(4);
    assert!(h.query_by_label("Move to trash").is_some(), "the menu stays open on the way to it");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    h.remove_cursor();
    h.run_steps(2);

    // Drag "Beta page" onto the middle of "Alpha page": it becomes its sub-page.
    let from = h.get_by_label("Beta page").rect().center();
    let to = h.get_by_label("Alpha page").rect().center();
    h.drag_at(from);
    h.run_steps(2);
    for k in 1..=8 {
        h.hover_at(from + (to - from) * (k as f32 / 8.0));
        h.step();
    }
    h.drop_at(to);
    h.run_steps(3);
    let alpha = page_by_title(&h.state().state, "Alpha page").unwrap().id;
    wait(&mut h, "Beta under Alpha", |st| page_by_title(st, "Beta page").is_some_and(|p| p.parent_id == Some(alpha)));

    // Rename in place (what double-clicking a row starts), then Enter.
    h.state_mut().state.ui.sidebar.renaming = Some((alpha, "Alpha".into()));
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    h.remove_cursor();
    h.ctx.memory_mut(|m| m.stop_text_input());
    h.run_steps(3);
    wait(&mut h, "renamed", |st| st.pages.get(&alpha).is_some_and(|p| p.title == "Alpha"));

    // Trash (with the sub-page) and restore.
    h.state_mut().state.trash_page(alpha);
    wait(&mut h, "in the trash", |st| st.groups.trash.iter().any(|p| p.id == alpha));
    let beta = page_by_title(&h.state().state, "Beta page").unwrap();
    assert!(beta.deleted_at.is_some(), "sub-pages go to the trash too");
    h.state_mut().state.restore_page(alpha);
    wait(&mut h, "restored", |st| st.pages.get(&alpha).is_some_and(|p| p.is_live()) && page_by_title(st, "Beta page").is_some_and(|p| p.is_live()));

    // Empty the trash: Alpha (with Beta) and Gamma are gone for good, after confirming.
    let gamma = page_by_title(&h.state().state, "Gamma page").unwrap().id;
    h.state_mut().state.trash_page(alpha);
    h.state_mut().state.trash_page(gamma);
    wait(&mut h, "two pages in the trash", |st| st.groups.trash.len() == 2);
    h.state_mut().state.toasts.clear();
    shot(&mut h, "sidebar-trash");
    h.get_by_label("Empty trash").click();
    h.run_steps(3);
    let confirm = h.state_mut().state.ui.confirm.take().expect("a confirmation");
    assert_eq!(confirm.body, "All 2 pages in the trash, with their sub-pages and files, will be gone for good.");
    (confirm.action)(&mut h.state_mut().state);
    wait(&mut h, "the trash empty", |st| st.groups.trash.is_empty() && !st.pages.contains_key(&alpha) && !st.pages.contains_key(&gamma) && page_by_title(st, "Beta page").is_none());
    assert!(h.query_by_label("Empty trash").is_none(), "nothing left to empty");
    h.state_mut().state.shutdown();
}
