//! Clicking a parent in the breadcrumbs at the top opens it (the click comes in the middle of
//! drawing the child page); ↑ and ⌫ at the start of the body go up to the title:
//! `cargo test -p note-app --test breadcrumbs`.

use std::time::{Duration, Instant};

use egui::Key;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::{Route, State};
use note_app::editor::CursorReq;
use note_core::api::{AuthResponse, Me, SignupRequest};

fn wait(h: &mut Harness<'_, NotesApp>, what: &str, cond: impl Fn(&State) -> bool) {
    let start = Instant::now();
    while !cond(&h.state().state) {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
        assert!(start.elapsed() < Duration::from_secs(20), "timed out waiting for {what}");
    }
    h.run_steps(3);
}

#[test]
fn a_breadcrumb_opens_the_parent() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    let mut h = Harness::builder().with_size([1100.0, 800.0]).build_eframe(|cc| NotesApp::new(cc));
    {
        let st = &mut h.state_mut().state;
        st.prefs.local_port = 0;
        st.start_local().expect("local server");
        let api = st.net.api.clone();
        let req = SignupRequest { email: "kim@example.com".into(), password: "correct horse".into(), name: "Kim".into() };
        let auth: AuthResponse = st.net.rt.block_on(api.post("/api/auth/signup", &req)).expect("signup");
        api.set_token(Some(auth.token));
        let me: Me = st.net.rt.block_on(api.get("/api/me")).expect("me");
        st.signed_in(me);
    }
    wait(&mut h, "the first page", |st| st.editor.as_ref().is_some_and(|e| e.synced));
    let first = h.state().state.editor.as_ref().unwrap().page_id;
    h.state_mut().state.create_page(None, true);
    wait(&mut h, "a new page", |st| st.editor.as_ref().is_some_and(|e| e.synced && e.page_id != first));
    let parent = h.state().state.editor.as_ref().unwrap().page_id;
    h.state_mut().state.set_title(parent, "Parent page".into());
    h.state_mut().state.create_page(Some(parent), true);
    wait(&mut h, "the child", |st| st.editor.as_ref().is_some_and(|e| e.synced && e.page_id != parent));
    let child = h.state().state.editor.as_ref().unwrap().page_id;
    h.state_mut().state.set_title(child, "Child page".into());
    h.state_mut().state.ui.focus_title = None;
    // The crumbs show the parent's new title even when its details came before it was saved.
    wait(&mut h, "the breadcrumbs", |st| st.detail.as_ref().is_some_and(|d| d.page.id == child && !d.ancestors.is_empty()));

    for round in 0..2 {
        // The crumb in the top bar (the sidebar has a row with the same title).
        let crumb = h.query_all_by_label("Parent page").find(|n| n.rect().top() < 40.0 && n.rect().left() > 300.0).expect("the parent's crumb");
        crumb.click();
        wait(&mut h, "the parent open", |st| st.route == Route::Page(parent) && st.editor.as_ref().is_some_and(|e| e.page_id == parent && e.synced));
        assert!(h.state().state.editor.as_ref().unwrap().rows.iter().any(|r| r.block.props.page == child.to_string()), "round {round}: the parent's body shows");
        h.state_mut().state.open_page(child);
        wait(&mut h, "the child again", |st| st.editor.as_ref().is_some_and(|e| e.page_id == child && e.synced) && st.detail.as_ref().is_some_and(|d| d.page.id == child));
    }

    // A page with a line of text: ↑ from it goes to the end of the title, ↓ comes back, and
    // ⌫ at its start goes up too.
    h.state_mut().state.create_page(None, true);
    wait(&mut h, "a third page", |st| st.editor.as_ref().is_some_and(|e| e.synced && e.page_id != parent && e.page_id != child && e.page_id != first));
    let page = h.state().state.editor.as_ref().unwrap().page_id;
    h.state_mut().state.set_title(page, "Keys".into());
    let title = egui::Id::unique(("page-title", page));
    let line = h.state().state.editor.as_ref().unwrap().rows[0].block.id.clone();
    h.state_mut().state.editor.as_mut().unwrap().focus(&line, CursorReq::Start);
    h.run_steps(3);
    for c in "hello".chars() {
        h.event(egui::Event::Text(c.to_string()));
        h.step();
    }
    h.state_mut().state.editor.as_mut().unwrap().focus(&line, CursorReq::Start);
    h.run_steps(3);
    h.key_press(Key::ArrowUp);
    h.run_steps(3);
    assert!(h.ctx.memory(|m| m.has_focus(title)), "↑ goes to the title");
    h.event(egui::Event::Text("!".into()));
    h.run_steps(3);
    assert_eq!(h.state().state.pages[&page].title, "Keys!", "typing goes on at the title's end");
    h.key_press(Key::ArrowDown);
    h.run_steps(3);
    assert!(!h.ctx.memory(|m| m.has_focus(title)), "↓ goes back to the body");
    h.state_mut().state.editor.as_mut().unwrap().focus(&line, CursorReq::Start);
    h.run_steps(3);
    h.key_press(Key::Backspace);
    h.run_steps(3);
    assert!(h.ctx.memory(|m| m.has_focus(title)), "⌫ at the start goes to the title");
    assert_eq!(h.state().state.editor.as_ref().unwrap().rows[0].block.text.as_str(), "hello", "the text stays");
    h.state_mut().state.shutdown();
}
