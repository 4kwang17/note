//! Quitting right after typing keeps what was typed (the built-in server saves it first).
//! `cargo test -p note-app --test quit`

use std::time::{Duration, Instant};

use egui_kittest::Harness;
use note_app::NotesApp;
use note_app::app::State;
use note_app::editor::CursorReq;
use note_app::net::LiveStatus;
use note_core::api::{AuthResponse, LoginRequest, Me, SignupRequest};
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
fn last_keystrokes_survive_quitting() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    let mut h = Harness::builder().with_size([1000.0, 700.0]).build_eframe(|cc| NotesApp::new(cc));
    {
        let st = &mut h.state_mut().state;
        st.prefs.local_port = 0;
        st.start_local().unwrap();
        let api = st.net.api.clone();
        let req = SignupRequest { email: "quit@example.com".into(), password: "correct horse".into(), name: "Q".into() };
        let auth: AuthResponse = st.net.rt.block_on(api.post("/api/auth/signup", &req)).unwrap();
        api.set_token(Some(auth.token));
        let me: Me = st.net.rt.block_on(api.get("/api/me")).unwrap();
        st.signed_in(me);
    }
    wait(&mut h, "the page", |st| st.editor.as_ref().is_some_and(|e| e.synced) && st.live == LiveStatus::Connected);
    let page = h.state().state.editor.as_ref().unwrap().page_id;
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        let first = ed.rows[0].block.id.clone();
        ed.pending_focus = Some((TextTarget::block(&first), CursorReq::Start));
    }
    h.run_steps(2);
    for c in "Last words. ".chars() {
        h.event(egui::Event::Text(c.to_string()));
        h.step();
    }
    h.state_mut().state.set_title(page, "Renamed just before quitting".into());
    // Quit at once.
    h.state_mut().state.shutdown();
    drop(h);

    // A new server on the same data: it has both.
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let mut config = note_server::Config::new(note_app::prefs::local_data_dir());
        config.bind = "127.0.0.1:0".parse().unwrap();
        let server = note_server::start(config).await.unwrap();
        let base = format!("http://{}", server.addr);
        let http = reqwest::Client::new();
        let login = LoginRequest { email: "quit@example.com".into(), password: "correct horse".into() };
        let auth: AuthResponse = http.post(format!("{base}/api/auth/login")).json(&login).send().await.unwrap().json().await.unwrap();
        let md = http.get(format!("{base}/api/export?scope=page&page={page}")).bearer_auth(&auth.token).send().await.unwrap().text().await.unwrap();
        assert!(md.contains("Last words."), "the last keystrokes were saved:\n{md}");
        assert!(md.starts_with("# 👋 Renamed just before quitting"), "the title was saved:\n{md}");
        server.stop().await;
    });
}
