//! Drives the whole app (with its built-in server) headlessly and saves screenshots:
//! `cargo test -p note-app --test screens -- --nocapture`. Set `NOTES_SCREENS` to choose
//! where the PNGs go.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use note_app::NotesApp;
use note_app::app::State;
use note_app::prefs::ServerChoice;
use note_core::api::{AuthResponse, Me, SignupRequest};

fn screens_dir() -> PathBuf {
    std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("screens"))
}

fn shot(h: &mut Harness<'_, NotesApp>, name: &str) {
    let dir = screens_dir();
    std::fs::create_dir_all(&dir).unwrap();
    h.run_steps(2);
    let img = h.render().expect("render");
    let path = dir.join(format!("{name}.png"));
    img.save(&path).unwrap();
    println!("screenshot: {}", path.display());
}

fn wait(h: &mut Harness<'_, NotesApp>, what: &str, cond: impl Fn(&State) -> bool) {
    let start = Instant::now();
    while !cond(&h.state().state) {
        h.step();
        std::thread::sleep(Duration::from_millis(15));
        assert!(start.elapsed() < Duration::from_secs(30), "timed out waiting for {what}");
    }
    h.run_steps(4);
}

#[test]
fn walkthrough() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary; nothing else reads the environment concurrently.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    let mut h = Harness::builder().with_size([1280.0, 820.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
    shot(&mut h, "01-welcome");

    // Hosting a server here starts the built-in one and asks for an account.
    h.state_mut().state.prefs.local_port = 0;
    {
        use egui_kittest::kittest::Queryable;
        h.get_by_label("Host a server on this computer for others…").click();
    }
    wait(&mut h, "the account form", |st| matches!(&st.phase, note_app::app::Phase::Welcome(_)) && st.local.is_some());
    std::thread::sleep(Duration::from_millis(200));
    h.run_steps(10);
    shot(&mut h, "01b-create-account");

    // Create the account (through the API, as the form would).
    {
        let st = &mut h.state_mut().state;
        st.start_local().expect("local server");
        let api = st.net.api.clone();
        let req = SignupRequest { email: "choi@example.com".into(), password: "correct horse".into(), name: "Choi".into() };
        let auth: AuthResponse = st.net.rt.block_on(api.post("/api/auth/signup", &req)).expect("signup");
        api.set_token(Some(auth.token));
        st.prefs.server = ServerChoice::Local;
        let me: Me = st.net.rt.block_on(api.get("/api/me")).expect("me");
        st.signed_in(me);
    }
    wait(&mut h, "the getting-started page", |st| st.editor.as_ref().is_some_and(|e| e.synced && !e.rows.is_empty()));
    shot(&mut h, "02-getting-started");

    // A new page: title and a few blocks typed through the keyboard.
    let first_page = h.state().state.editor.as_ref().map(|e| e.page_id);
    h.state_mut().state.create_page(None, true);
    wait(&mut h, "a new page", |st| {
        st.editor.as_ref().is_some_and(|e| e.synced && Some(e.page_id) != first_page) && st.ui.focus_title.is_none() && st.ui.autofocused == st.editor.as_ref().map(|e| e.page_id)
    });
    for c in "Weekly plan".chars() {
        h.event(egui::Event::Text(c.to_string()));
        h.step();
    }
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    for text in ["# Goals", "- Run 5 km on Saturday", "[] Write the design doc", "한글도 잘 써져요"] {
        for c in text.chars() {
            h.event(egui::Event::Text(c.to_string()));
            h.step();
        }
        h.key_press(egui::Key::Enter);
        h.run_steps(3);
    }
    h.run_steps(10);
    shot(&mut h, "03-typed-page");
    let rows: Vec<(String, String)> = h
        .state()
        .state
        .editor
        .as_ref()
        .unwrap()
        .rows
        .iter()
        .map(|r| (format!("{:?}", r.block.kind), r.block.text.as_str().to_owned()))
        .collect();
    println!("rows: {rows:?}");
    assert!(rows.iter().any(|(k, t)| k == "Heading" && t == "Goals"), "markdown shortcut made a heading: {rows:?}");
    assert!(rows.iter().any(|(k, t)| k == "Bullet" && t == "Run 5 km on Saturday"));
    assert!(rows.iter().any(|(k, t)| k == "Todo" && t == "Write the design doc"), "[] in a list item makes a to-do");
    assert_eq!(h.state().state.page_title(h.state().state.editor.as_ref().unwrap().page_id), "Weekly plan");
    assert!(rows.iter().any(|(_, t)| t == "한글도 잘 써져요"));

    // Slash menu.
    h.event(egui::Event::Text("/".into()));
    h.run_steps(4);
    shot(&mut h, "04-slash-menu");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(h.state().state.editor.as_ref().unwrap().slash.is_none(), "Esc closes the slash menu");
    assert!(h.state().state.editor.as_ref().unwrap().caret.is_some(), "…and keeps the text focused");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(!h.state().state.editor.as_ref().unwrap().selected.is_empty(), "a second Esc selects the block");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);

    // Search.
    h.state_mut().state.ui.search = Some(note_app::ui::search::Search::new(&h.state().state));
    wait(&mut h, "search results", |st| st.ui.search.is_some());
    std::thread::sleep(Duration::from_millis(300));
    h.run_steps(20);
    shot(&mut h, "05-search");
    // Recent pages show the title just typed, though it's saved a moment later.
    let titles: Vec<String> = h.state().state.ui.search.as_ref().unwrap().titles().into_iter().map(str::to_owned).collect();
    assert_eq!(titles.first().map(String::as_str), Some("Weekly plan"), "recent pages: {titles:?}");
    h.state_mut().state.ui.search = None;

    // Dark theme.
    {
        let st = &mut h.state_mut().state;
        st.prefs.theme = note_app::theme::ThemePref::Dark;
        st.apply_theme();
    }
    h.run_steps(4);
    shot(&mut h, "06-dark");
    h.state_mut().state.shutdown();
}
