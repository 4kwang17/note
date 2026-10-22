//! Starting with a vault: the window draws "Opening…" while the server reads the vault,
//! instead of waiting for it. Saves a screenshot:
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
    unsafe { std::env::set_var("NOTES_HOME", home.path()) };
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
    assert!(st.local.is_none(), "the server starts in the background");
    let start = Instant::now();
    while !(st.tree_loaded && st.pages.len() == 50) {
        for job in st.net.drain() {
            job(&mut st);
        }
        std::thread::sleep(Duration::from_millis(15));
        assert!(start.elapsed() < Duration::from_secs(30), "timed out waiting for the vault");
    }
    assert!(matches!(st.phase, Phase::Ready));
    assert!(st.is_vault() && st.local.is_some());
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
