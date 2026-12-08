//! Moving notes kept in the built-in server's database into a vault: pages and files come
//! along.

use std::time::{Duration, Instant};

use egui_kittest::Harness;
use note_app::NotesApp;
use note_app::prefs::ServerChoice;

mod common;

use common::{local_account, wait};

#[test]
fn move_into_a_vault() {
    let home = tempfile::tempdir().unwrap();
    let target = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
    }
    let mut h = Harness::builder().with_size([1000.0, 700.0]).build_eframe(|cc| NotesApp::new(cc));
    {
        let st = &mut h.state_mut().state;
        st.prefs.server = ServerChoice::Local;
        local_account(st, "ann@example.com", "Ann");
    }
    wait(&mut h, "the tree", |st| st.tree_loaded);
    {
        let st = &mut h.state_mut().state;
        let ws = st.workspace.unwrap();
        let api = st.net.api.clone();
        let _: note_core::api::Page = st
            .net
            .rt
            .block_on(api.post("/api/pages", &note_core::api::CreatePage { workspace_id: ws, title: "Trip".into(), ..Default::default() }))
            .unwrap();
    }
    let vault = target.path().join("Moved");
    h.state_mut().state.move_to_vault(vault.clone());
    wait(&mut h, "the vault with the moved pages", |st| st.is_vault() && st.pages.values().any(|p| p.title == "Trip"));
    let st = &h.state().state;
    let titles: Vec<&str> = st.pages.values().filter(|p| p.deleted_at.is_none()).map(|p| p.title.as_str()).collect();
    assert_eq!(titles.iter().filter(|t| **t == "Getting started").count(), 1, "no second welcome page: {titles:?}");
    let start = Instant::now();
    while !vault.join("Trip.md").exists() {
        h.step();
        std::thread::sleep(Duration::from_millis(30));
        assert!(start.elapsed() < Duration::from_secs(20), "the files: {:?}", std::fs::read_dir(&vault).unwrap().collect::<Vec<_>>());
    }
}
