//! Starting with a vault: the window draws "Opening…" while the server reads the vault,
//! instead of waiting for it, and keeps it without a port (it works with no network). Saves a
//! screenshot:
//! `cargo test -p note-app --test vault_open -- --nocapture` (`NOTES_SCREENS` picks the folder).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::{Phase, State};
use note_app::prefs::{Prefs, ServerChoice};

fn screens_dir() -> PathBuf {
    std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("vault-open-screens"))
}

#[test]
fn opens_the_vault_in_the_background() {
    let home = tempfile::tempdir().unwrap();
    let docs = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    let vault = docs.path().join("Garden");
    std::fs::create_dir_all(&vault).unwrap();
    for i in 0..50 {
        std::fs::write(vault.join(format!("Note {i}.md")), format!("Plant number {i}.\n")).unwrap();
    }
    let prefs = Prefs { server: ServerChoice::Vault { path: vault.to_string_lossy().into_owned() }, ..Default::default() };

    // Starting up returns before the vault is read: its server comes as a job for the UI thread.
    let mut st = State::new(egui::Context::default(), prefs);
    st.boot();
    assert!(matches!(&st.phase, Phase::Opening(name) if name == "Garden"));
    assert!(st.embedded.is_none(), "the server starts in the background");
    let start = Instant::now();
    while !(st.tree_loaded && st.pages.len() == 50) {
        for job in st.net.drain() {
            job(&mut st);
        }
        std::thread::sleep(Duration::from_millis(15));
        assert!(start.elapsed() < Duration::from_secs(30), "timed out waiting for the vault");
    }
    assert!(matches!(st.phase, Phase::Ready));
    assert!(st.is_vault() && st.embedded.is_some());
    assert!(st.local.is_none() && st.net.api.base().is_empty(), "a vault is kept without a port");
    assert_eq!(st.live, note_app::net::LiveStatus::Connected, "the live channel runs inside the app");
    // Files go in and out without HTTP too (multipart bodies, downloads).
    let page = *st.pages.keys().next().expect("a page");
    let api = st.net.api.clone();
    let asset: note_core::api::Asset = st.net.rt.block_on(api.upload(&format!("/api/pages/{page}/assets"), "seed.txt", "text/plain", b"sunflower".to_vec())).expect("upload");
    let (bytes, _) = st.net.rt.block_on(api.download(&format!("/api/assets/{}", asset.id))).expect("download");
    assert_eq!(bytes, b"sunflower");
    st.shutdown();
    assert!(st.embedded.is_none());

    // A first run opens the default vault (NOTE/ in the Notes folder; NOTES_VAULT here),
    // making it, instead of showing the start screen; after a vault was used, it doesn't.
    let default = docs.path().join("NOTE");
    // SAFETY: as above.
    unsafe { std::env::set_var("NOTES_VAULT", &default) };
    let mut st = State::new(egui::Context::default(), Prefs::default());
    st.boot();
    assert!(matches!(st.phase, Phase::Welcome(_)));
    st.open_default_vault();
    assert!(matches!(&st.phase, Phase::Opening(name) if name == "NOTE"));
    assert!(default.is_dir());
    let start = Instant::now();
    while !st.tree_loaded {
        for job in st.net.drain() {
            job(&mut st);
        }
        std::thread::sleep(Duration::from_millis(15));
        assert!(start.elapsed() < Duration::from_secs(30), "timed out waiting for the default vault");
    }
    assert_eq!(st.vault_path(), Some(default.clone()));
    st.shutdown();
    let mut st = State::new(egui::Context::default(), Prefs { recent_vaults: vec![vault.to_string_lossy().into_owned()], ..Default::default() });
    st.boot();
    st.open_default_vault();
    assert!(matches!(st.phase, Phase::Welcome(_)), "not after a vault was used");
    st.shutdown();

    // What the window shows meanwhile (started on the start screen, so nothing replaces it).
    Prefs::default().save();
    let mut h = Harness::builder().with_size([1000.0, 640.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
    h.state_mut().state.phase = Phase::Opening("Garden".into());
    h.run_steps(3);
    assert!(h.query_by_label("Opening Garden…").is_some());
    let dir = screens_dir();
    std::fs::create_dir_all(&dir).unwrap();
    h.remove_cursor();
    let path = dir.join("vault-opening.png");
    h.render().expect("render").save(&path).unwrap();
    println!("screenshot: {}", path.display());
    h.state_mut().state.shutdown();
}
