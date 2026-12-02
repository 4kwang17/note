//! A vault opens on its start page once its tree has come. Going somewhere else before that
//! stays there, and the tree of the vault before doesn't count as this one's.

use std::time::{Duration, Instant};

use egui_kittest::Harness;
use note_app::NotesApp;
use note_app::app::{Route, State};

/// No frames after the condition holds: what comes next happens before any later answer.
fn until(h: &mut Harness<'_, NotesApp>, what: &str, cond: impl Fn(&State) -> bool) {
    let start = Instant::now();
    while !cond(&h.state().state) {
        h.step();
        std::thread::sleep(Duration::from_millis(1));
        assert!(start.elapsed() < Duration::from_secs(30), "timed out waiting for {what}");
    }
}

#[test]
fn going_elsewhere_while_a_vault_opens_stays_there() {
    let home = tempfile::tempdir().unwrap();
    let vaults = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    let mut h = Harness::builder().with_size([1100.0, 720.0]).build_eframe(|cc| NotesApp::new(cc));

    // Left alone, a vault opens on its start page.
    h.state_mut().state.open_vault(vaults.path().join("One")).expect("the first vault");
    until(&mut h, "its tree", |st| st.tree_loaded);
    h.run_steps(5);
    assert!(matches!(h.state().state.route, Route::Page(_)), "the start page opens");

    // Another vault: nothing of its tree is known yet.
    h.state_mut().state.open_vault(vaults.path().join("Two")).expect("the second vault");
    assert!(!h.state().state.tree_loaded, "the first vault's tree isn't this one's");

    // Going to the Gallery while the tree is on its way.
    until(&mut h, "its workspace", |st| st.workspace.is_some());
    h.state_mut().state.navigate(Route::Gallery);
    until(&mut h, "its tree", |st| st.tree_loaded);
    h.run_steps(5);
    assert!(!h.state().state.pages.is_empty(), "the tree came");
    assert_eq!(h.state().state.route, Route::Gallery, "the start page doesn't take over");
    h.state_mut().state.shutdown();
}
