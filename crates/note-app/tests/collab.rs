//! Two app instances editing one page live: sharing, typing on both sides, convergence and
//! each other's cursor. `cargo test -p note-app --test collab -- --nocapture`

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use note_app::NotesApp;
use note_app::app::State;
use note_app::editor::CursorReq;
use note_app::prefs::ServerChoice;
use note_core::api::{AuthResponse, Me, ShareList, SharePage, ShareRole, SignupRequest};
use note_core::doc::TextTarget;

fn shot(h: &mut Harness<'_, NotesApp>, name: &str) {
    let dir = std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("screens"));
    std::fs::create_dir_all(&dir).unwrap();
    h.run_steps(2);
    let path = dir.join(format!("{name}.png"));
    h.render().expect("render").save(&path).unwrap();
    println!("screenshot: {}", path.display());
}

/// Steps both apps until `cond` holds for the given one.
fn wait_both(a: &mut Harness<'_, NotesApp>, b: &mut Harness<'_, NotesApp>, what: &str, cond: impl Fn(&State, &State) -> bool) {
    let start = Instant::now();
    while !cond(&a.state().state, &b.state().state) {
        a.step();
        b.step();
        std::thread::sleep(Duration::from_millis(10));
        assert!(start.elapsed() < Duration::from_secs(30), "timed out waiting for {what}");
    }
    a.run_steps(3);
    b.run_steps(3);
}

fn sign_up(st: &mut State, email: &str, name: &str) {
    let api = st.net.api.clone();
    let req = SignupRequest { email: email.into(), password: "correct horse".into(), name: name.into() };
    let auth: AuthResponse = st.net.rt.block_on(api.post("/api/auth/signup", &req)).expect("signup");
    api.set_token(Some(auth.token));
    let me: Me = st.net.rt.block_on(api.get("/api/me")).expect("me");
    st.signed_in(me);
}

fn type_text(h: &mut Harness<'_, NotesApp>, other: &mut Harness<'_, NotesApp>, text: &str) {
    for c in text.chars() {
        h.event(egui::Event::Text(c.to_string()));
        h.step();
        other.step();
    }
}

fn body(st: &State) -> Vec<String> {
    st.editor.as_ref().map(|e| e.rows.iter().map(|r| r.block.text.as_str().to_owned()).collect()).unwrap_or_default()
}

#[test]
fn two_people_one_page() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    let build = || Harness::builder().with_size([1100.0, 700.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
    let mut a = build();
    let mut b = build();

    // Kim runs the built-in server; Lee connects to it.
    let url = {
        let st = &mut a.state_mut().state;
        st.prefs.local_port = 0;
        st.start_local().expect("local server");
        st.prefs.server = ServerChoice::Local;
        sign_up(st, "kim@example.com", "Kim");
        st.net.api.base()
    };
    {
        let st = &mut b.state_mut().state;
        st.net.api.set_base(&url);
        st.prefs.server = ServerChoice::Remote { url: url.clone() };
        sign_up(st, "lee@example.com", "Lee");
    }
    wait_both(&mut a, &mut b, "both signed in", |a, b| a.editor.as_ref().is_some_and(|e| e.synced) && b.editor.as_ref().is_some_and(|e| e.synced));

    // Kim shares "Getting started" with Lee as an editor.
    let page = a.state().state.editor.as_ref().unwrap().page_id;
    {
        let st = &mut a.state_mut().state;
        let api = st.net.api.clone();
        let _: ShareList = st.net.rt.block_on(api.put(&format!("/api/pages/{page}/shares"), &SharePage { email: "lee@example.com".into(), role: ShareRole::Editor })).expect("share");
    }
    wait_both(&mut a, &mut b, "the page in Lee's sidebar", |_, b| b.pages.contains_key(&page));
    b.state_mut().state.open_page(page);
    wait_both(&mut a, &mut b, "Lee has the page open", |_, b| b.editor.as_ref().is_some_and(|e| e.page_id == page && e.synced && !e.rows.is_empty()));
    assert_eq!(body(&a.state().state), body(&b.state().state), "both start from the same body");

    // Both type into the first paragraph at the same time.
    let first = a.state().state.editor.as_ref().unwrap().rows[0].block.id.clone();
    a.state_mut().state.editor.as_mut().unwrap().pending_focus = Some((TextTarget::block(&first), CursorReq::End));
    b.state_mut().state.editor.as_mut().unwrap().pending_focus = Some((TextTarget::block(&first), CursorReq::Start));
    a.run_steps(3);
    b.run_steps(3);
    type_text(&mut a, &mut b, " (Kim was here)");
    type_text(&mut b, &mut a, "Lee: ");
    wait_both(&mut a, &mut b, "both bodies to converge", |a, b| body(a) == body(b) && body(a)[0].contains("Kim was here") && body(a)[0].starts_with("Lee: "));
    println!("converged: {:?}", body(&a.state().state)[0]);
    let len = body(&a.state().state)[0].chars().count();
    wait_both(&mut a, &mut b, "carets to settle", |a, b| {
        let kim = a.editor.as_ref().and_then(|e| e.caret.clone()).map(|(_, h, _)| h);
        let kim_at_lee = b.editor.as_ref().and_then(|e| e.remotes.values().find(|r| r.presence.name == "Kim").and_then(|r| r.presence.cursor.clone())).map(|c| c.head);
        kim == Some(len) && kim_at_lee == Some(len)
    });

    // Kim sees Lee's cursor (and Lee's avatar in the header).
    wait_both(&mut a, &mut b, "Lee's presence at Kim", |a, _| a.editor.as_ref().is_some_and(|e| e.remotes.values().any(|r| r.presence.name == "Lee" && r.presence.cursor.is_some())));
    shot(&mut a, "20-collab-kim");
    shot(&mut b, "21-collab-lee");

    // A viewer can read but not type.
    {
        let st = &mut a.state_mut().state;
        let api = st.net.api.clone();
        let _: ShareList = st.net.rt.block_on(api.put(&format!("/api/pages/{page}/shares"), &SharePage { email: "lee@example.com".into(), role: ShareRole::Viewer })).expect("downgrade");
    }
    wait_both(&mut a, &mut b, "Lee becomes a viewer", |_, b| b.editor.as_ref().is_some_and(|e| !e.can_edit()));
    let before = body(&a.state().state);
    type_text(&mut b, &mut a, "nope");
    for _ in 0..30 {
        a.step();
        b.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(body(&a.state().state), before, "a viewer's typing doesn't reach the page");

    // Unsharing takes the page away.
    {
        let st = &mut a.state_mut().state;
        let api = st.net.api.clone();
        let _: ShareList = st.net.rt.block_on(api.delete(&format!("/api/pages/{page}/shares/lee%40example.com"))).expect("unshare");
    }
    wait_both(&mut a, &mut b, "Lee loses access", |_, b| b.editor.as_ref().is_none_or(|e| e.denied) && !b.pages.contains_key(&page));
    b.state_mut().state.shutdown();
    a.state_mut().state.shutdown();
}
