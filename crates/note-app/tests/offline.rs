//! Editing while the server is down: the edits reach the server once it is back.
//! `cargo test -p note-app --test offline -- --nocapture`

use std::time::{Duration, Instant};

use egui_kittest::Harness;
use note_app::NotesApp;
use note_app::app::State;
use note_app::editor::CursorReq;
use note_app::net::LiveStatus;
use note_core::api::{AuthResponse, Me, SignupRequest};
use note_core::doc::TextTarget;

fn wait(h: &mut Harness<'_, NotesApp>, what: &str, cond: impl Fn(&State) -> bool) {
    let start = Instant::now();
    while !cond(&h.state().state) {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
        assert!(start.elapsed() < Duration::from_secs(30), "timed out waiting for {what}");
    }
    h.run_steps(3);
}

#[test]
fn offline_edits_sync_after_reconnect() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    // A fixed free port, so the restarted server is found at the same address.
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut h = Harness::builder().with_size([1000.0, 700.0]).build_eframe(|cc| NotesApp::new(cc));
    {
        let st = &mut h.state_mut().state;
        st.prefs.local_port = port;
        st.start_local().expect("local server");
        let api = st.net.api.clone();
        let req = SignupRequest { email: "off@example.com".into(), password: "correct horse".into(), name: "Off".into() };
        let auth: AuthResponse = st.net.rt.block_on(api.post("/api/auth/signup", &req)).unwrap();
        api.set_token(Some(auth.token));
        let me: Me = st.net.rt.block_on(api.get("/api/me")).unwrap();
        st.signed_in(me);
    }
    wait(&mut h, "the page", |st| st.editor.as_ref().is_some_and(|e| e.synced) && st.live == LiveStatus::Connected);
    let page = h.state().state.editor.as_ref().unwrap().page_id;

    // The server goes away.
    {
        let st = &mut h.state_mut().state;
        let running = st.local.as_mut().and_then(|l| l.running.take()).expect("running");
        st.net.rt.block_on(running.stop());
        st.local = None;
    }
    wait(&mut h, "offline", |st| st.live != LiveStatus::Connected);

    // Type while offline.
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        let first = ed.rows[0].block.id.clone();
        ed.pending_focus = Some((TextTarget::block(&first), CursorReq::Start));
    }
    h.run_steps(3);
    for c in "Written offline. ".chars() {
        h.event(egui::Event::Text(c.to_string()));
        h.step();
    }

    // The server comes back at the same address; the app reconnects and resyncs.
    h.state_mut().state.start_local().expect("restart");
    wait(&mut h, "reconnected", |st| st.live == LiveStatus::Connected && st.editor.as_ref().is_some_and(|e| e.synced));
    let api = h.state().state.net.api.clone();
    let start = Instant::now();
    loop {
        h.step();
        let (bytes, _) = h.state().state.net.rt.block_on(api.download(&format!("/api/export?scope=page&page={page}"))).expect("export");
        let md = String::from_utf8_lossy(&bytes).into_owned();
        if md.contains("Written offline.") {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "offline edits never reached the server:\n{md}");
        std::thread::sleep(Duration::from_millis(50));
    }
    h.state_mut().state.shutdown();
}
