//! A vault from the start screen: created, written to as pages change, changed by another
//! app, closed and opened again from the recent list. Saves screenshots:
//! `cargo test -p note-app --test vault_screens -- --nocapture` (`NOTES_SCREENS` picks the
//! folder).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::{Phase, Route, State};
use note_app::prefs::ServerChoice;
use note_app::ui::welcome::Welcome;

fn screens_dir() -> PathBuf {
    std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("vault-screens"))
}

fn shot(h: &mut Harness<'_, NotesApp>, name: &str) {
    let dir = screens_dir();
    std::fs::create_dir_all(&dir).unwrap();
    h.state_mut().state.toasts.clear();
    h.remove_cursor();
    h.run_steps(3);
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

fn wait_for_file(h: &mut Harness<'_, NotesApp>, path: &Path, check: impl Fn(&str) -> bool) {
    let start = Instant::now();
    loop {
        if std::fs::read_to_string(path).is_ok_and(|t| check(&t)) {
            return;
        }
        h.step();
        std::thread::sleep(Duration::from_millis(30));
        assert!(start.elapsed() < Duration::from_secs(30), "timed out waiting for {}: {:?}", path.display(), std::fs::read_to_string(path));
    }
}

fn has_page(st: &State, title: &str) -> bool {
    st.pages.values().any(|p| p.title == title && p.deleted_at.is_none())
}

#[test]
fn vault() {
    let home = tempfile::tempdir().unwrap();
    let docs = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        // The vault is made in `docs`: Files shows it under Home.
        std::env::set_var("NOTES_FILES_HOME", docs.path());
    }
    let mut h = Harness::builder().with_size([1100.0, 760.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
    h.run_steps(4);
    for choice in ["Open a folder as a vault", "Create a new vault", "Connect to a server"] {
        assert!(h.query_by_role_and_label(egui::accesskit::Role::Button, choice).is_some(), "the {choice} choice");
    }
    shot(&mut h, "vault-01-start");

    // A new vault, named on the form.
    h.state_mut().state.phase = Phase::Welcome(Box::new(Welcome::new_vault_in(docs.path().to_owned())));
    h.run_steps(3);
    shot(&mut h, "vault-02-new");
    h.get_by_label("Create vault").click();
    wait(&mut h, "the vault to open", |st| st.tree_loaded && has_page(st, "Getting started"));
    let vault = docs.path().join("Notes");
    assert_eq!(h.state().state.prefs.server, ServerChoice::Vault { path: vault.to_string_lossy().into_owned() });
    assert!(vault.join("Getting started.md").exists());
    shot(&mut h, "vault-03-open");

    // A page made here becomes a file.
    let welcome = h.state().state.route.clone();
    h.state_mut().state.create_page(None, true);
    wait(&mut h, "the new page", |st| matches!(st.route, Route::Page(_)) && st.route != welcome && st.editor.as_ref().is_some_and(|e| e.synced));
    let Route::Page(id) = h.state().state.route.clone() else { unreachable!() };
    h.state_mut().state.set_title(id, "Groceries".into());
    wait_for_file(&mut h, &vault.join("Groceries.md"), |_| true);

    // Another app adds a note: it shows up.
    std::fs::write(vault.join("Ideas.md"), "Write about [[Groceries]].\n").unwrap();
    wait(&mut h, "the note from another app", |st| has_page(st, "Ideas"));
    assert!(has_page(&h.state().state, "Getting started"));
    shot(&mut h, "vault-04-from-another-app");

    // The vault's menu and settings, without sharing or sign-in.
    h.state_mut().state.navigate(Route::Settings);
    h.state_mut().state.ui.settings.section = note_app::ui::settings::Section::Server;
    h.run_steps(4);
    assert!(h.query_by_label(&format!("\u{e2c8}  Show in {}", note_app::ui::sidebar::file_manager())).is_some());
    assert!(h.query_by_label("Members").is_none() && h.query_by_label("Invites").is_none(), "nobody else to manage");
    shot(&mut h, "vault-05-settings");

    // Closed, then opened again from the recent list.
    h.state_mut().state.close_vault();
    h.run_steps(4);
    assert!(matches!(h.state().state.phase, Phase::Welcome(_)));
    shot(&mut h, "vault-06-recent");
    h.get_by_label("\u{e2c7}  Notes").click();
    wait(&mut h, "the vault to open again", |st| st.tree_loaded && has_page(st, "Ideas") && has_page(st, "Groceries"));
}
