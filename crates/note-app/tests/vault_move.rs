//! Moving notes kept in the built-in server's database into a vault: pages, files, events
//! and the caller's health logs come along.

use std::time::{Duration, Instant};

use egui_kittest::Harness;
use note_app::NotesApp;
use note_app::app::State;
use note_app::prefs::ServerChoice;
use note_core::api::{AuthResponse, CalendarEvent, EventColor, EventInput, Me, SignupRequest};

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
fn move_into_a_vault() {
    let home = tempfile::tempdir().unwrap();
    let target = tempfile::tempdir().unwrap();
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
        let req = SignupRequest { email: "ann@example.com".into(), password: "correct horse".into(), name: "Ann".into() };
        let auth: AuthResponse = st.net.rt.block_on(api.post("/api/auth/signup", &req)).unwrap();
        api.set_token(Some(auth.token));
        st.prefs.server = ServerChoice::Local;
        let me: Me = st.net.rt.block_on(api.get("/api/me")).unwrap();
        st.signed_in(me);
    }
    wait(&mut h, "the tree", |st| st.tree_loaded);
    {
        let st = &mut h.state_mut().state;
        let ws = st.workspace.unwrap();
        let api = st.net.api.clone();
        let page: note_core::api::Page = st
            .net
            .rt
            .block_on(api.post("/api/pages", &note_core::api::CreatePage { workspace_id: ws, title: "Trip".into(), ..Default::default() }))
            .unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 10, 20).unwrap();
        let input = EventInput { title: "Holiday".into(), all_day: true, starts_at: None, ends_at: None, start_date: Some(day), end_date: Some(day), page_id: Some(page.id), color: EventColor::Green };
        let _: CalendarEvent = st.net.rt.block_on(api.post(&format!("/api/workspaces/{ws}/events"), &input)).unwrap();
    }
    let vault = target.path().join("Moved");
    h.state_mut().state.move_to_vault(vault.clone());
    wait(&mut h, "the vault with the moved pages", |st| st.is_vault() && st.pages.values().any(|p| p.title == "Trip"));
    let st = &h.state().state;
    let titles: Vec<&str> = st.pages.values().filter(|p| p.deleted_at.is_none()).map(|p| p.title.as_str()).collect();
    assert_eq!(titles.iter().filter(|t| **t == "Getting started").count(), 1, "no second welcome page: {titles:?}");
    let start = Instant::now();
    while !(vault.join("Trip.md").exists() && vault.join("Calendar.md").exists()) {
        h.step();
        std::thread::sleep(Duration::from_millis(30));
        assert!(start.elapsed() < Duration::from_secs(20), "the files: {:?}", std::fs::read_dir(&vault).unwrap().collect::<Vec<_>>());
    }
    let calendar = std::fs::read_to_string(vault.join("Calendar.md")).unwrap();
    assert!(calendar.contains("**Holiday**") && calendar.contains("(Trip.md)"), "{calendar}");
}
