//! One vault, one Notes: a second Notes (as "Open with Notes" starts while Notes has the vault
//! open) is told the vault is open elsewhere instead of running a second server on its files,
//! keeps it as the vault to open next time, and can open it once the first lets go.

use std::time::{Duration, Instant};

use egui_kittest::Harness;
use note_app::NotesApp;
use note_app::app::{Phase, State, VaultInUse};
use note_app::prefs::ServerChoice;

fn wait(h: &mut Harness<'_, NotesApp>, what: &str, cond: impl Fn(&State) -> bool) {
    let start = Instant::now();
    while !cond(&h.state().state) {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
        assert!(start.elapsed() < Duration::from_secs(30), "timed out waiting for {what}");
    }
    h.run_steps(2);
}

#[test]
fn a_vault_open_in_one_notes_is_refused_by_another() {
    let home = tempfile::tempdir().unwrap();
    let vault = home.path().join("Shared vault");
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    let mut first = Harness::builder().with_size([900.0, 600.0]).build_eframe(|cc| NotesApp::new(cc));
    first.state_mut().state.open_vault(vault.clone()).expect("the first opens it");
    wait(&mut first, "the vault", |st| matches!(st.phase, Phase::Ready) && st.tree_loaded);

    let mut second = Harness::builder().with_size([900.0, 600.0]).build_eframe(|cc| NotesApp::new(cc));
    second.state_mut().state.prefs.server = ServerChoice::Vault { path: vault.to_string_lossy().into_owned() };
    let err = second.state_mut().state.open_vault(vault.clone()).expect_err("the second is refused");
    assert!(err.is::<VaultInUse>());
    assert_eq!(err.to_string(), "it's open in another Notes window. Use that one, or close it first.");
    // Starting up on it: told so, and it's still the vault to open next time.
    second.state_mut().state.boot();
    second.run_steps(2);
    assert!(matches!(second.state().state.phase, Phase::Welcome(_)));
    assert!(second.state().state.toasts.iter().any(|t| t.text == "Couldn't open the vault: it's open in another Notes window. Use that one, or close it first."));
    assert_eq!(second.state().state.prefs.server, ServerChoice::Vault { path: vault.to_string_lossy().into_owned() });

    // Once the first closes it, the second can open it.
    first.state_mut().state.close_vault();
    second.state_mut().state.open_vault(vault.clone()).expect("free now");
    wait(&mut second, "the vault in the second", |st| matches!(st.phase, Phase::Ready) && st.tree_loaded);
    second.state_mut().state.shutdown();
    first.state_mut().state.shutdown();
}
