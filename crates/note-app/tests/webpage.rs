//! The Webpage view after Gallery: says when nothing answers at its address, starts the study
//! site's `serve.py` (a stand-in here) when it finds one, and stops it again:
//! `cargo test -p note-app --test webpage -- --nocapture` (screenshots go to target/tmp/screens;
//! NOTES_SCREENS=dir overrides). The test harness has no window, so the web view itself isn't made.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::{Route, State};
use note_core::api::{AuthResponse, Me, SignupRequest};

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

/// Stands in for the study site's server: takes connections on `--port` until stopped.
const SERVE_PY: &str = "import socket, sys
port = int(sys.argv[sys.argv.index('--port') + 1])
s = socket.socket()
s.bind(('127.0.0.1', port))
s.listen()
while True:
    s.accept()[0].close()
";

#[test]
fn the_webpage_view_starts_the_study_site() {
    let home = tempfile::tempdir().unwrap();
    let site = tempfile::tempdir().unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let url = format!("http://127.0.0.1:{port}/");
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_STUDY_SITE", site.path());
        std::env::set_var("NOTES_WEBPAGE", &url);
    }

    let mut h = Harness::builder().with_size([1200.0, 760.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
    {
        let st = &mut h.state_mut().state;
        st.prefs.local_port = 0;
        st.start_local().unwrap();
        let api = st.net.api.clone();
        let req = SignupRequest { email: "webpage@example.com".into(), password: "correct horse".into(), name: "Webpage".into() };
        let auth: AuthResponse = st.net.rt.block_on(api.post("/api/auth/signup", &req)).unwrap();
        api.set_token(Some(auth.token));
        let me: Me = st.net.rt.block_on(api.get("/api/me")).unwrap();
        st.signed_in(me);
    }
    wait(&mut h, "the tree", |st| st.tree_loaded);

    // Webpage is in the sidebar right after Gallery.
    let (gallery, entry, settings) = (h.get_by_label("Gallery").rect(), h.get_by_label("Webpage").rect(), h.get_by_label("Settings").rect());
    assert!(gallery.top() < entry.top() && entry.top() < settings.top(), "after Gallery");
    h.get_by_label("Webpage").click();
    wait(&mut h, "the address tried", |st| st.route == Route::Webpage && st.ui.webpage.is_up().is_some());

    // Nothing answers and there's no site to start: it says so.
    assert_eq!(h.state().state.ui.webpage.is_up(), Some(false));
    assert!(!h.state().state.ui.webpage.runs_server());
    h.get_by_label(&format!("Nothing answers at {url}"));
    shot(&mut h, "webpage-down");

    // With the site's serve.py there, "Try again" starts it and the page answers.
    std::fs::write(site.path().join("serve.py"), SERVE_PY).unwrap();
    h.get_by_label("Try again").click();
    wait(&mut h, "the site's server", |st| st.ui.webpage.is_up() == Some(true));
    assert!(h.state().state.ui.webpage.runs_server());
    // No window here to put a web view in: it offers the browser instead.
    h.run_steps(3);
    h.get_by_label("The page can't be shown inside Notes here");
    shot(&mut h, "webpage-no-view");

    // Leaving the view keeps the server; quitting stops it.
    h.get_by_label("Gallery").click();
    wait(&mut h, "the gallery", |st| st.route == Route::Gallery);
    assert!(h.state().state.ui.webpage.runs_server());
    h.state_mut().state.ui.webpage.stop_server();
    assert!(!h.state().state.ui.webpage.runs_server());
    assert!(std::net::TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(300)).is_err(), "the server stopped");
}
