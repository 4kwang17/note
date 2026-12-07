//! A vault's sidebar: no name on top, Health, Notes with the favourites
//! on top, the trash last and the vault's menu on its heading, and Search and Settings pinned
//! at the bottom. It shrinks to a rail of icons and hides altogether (a button in either, or
//! dragging its edge in past the rail), and comes back as it was. `cargo test -p note-app --test vault_sidebar -- --nocapture` (screenshots go
//! to target/tmp/screens; NOTES_SCREENS=dir overrides).

use std::path::Path;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::{Route, State};

mod common;

use common::{shot_hovering, wait};

fn put(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The rows labelled `label` in the sidebar (the open page may show the same title).
fn in_sidebar(h: &Harness<'_, NotesApp>, label: &str) -> Vec<egui::Rect> {
    let mut rows: Vec<egui::Rect> = h.get_all_by_label(label).map(|n| n.rect()).filter(|r| r.right() < 300.0).collect();
    rows.sort_by(|a, b| a.top().total_cmp(&b.top()));
    rows
}

fn id_of(st: &State, title: &str) -> note_core::api::Id {
    st.pages.values().find(|p| p.title == title).map(|p| p.id).unwrap_or_else(|| panic!("no page {title}"))
}

#[test]
fn the_vaults_sidebar() {
    let home = tempfile::tempdir().unwrap();
    let vaults = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
    }
    let vault = vaults.path().join("NOTE");
    put(&vault, "PROMPT.md", "# PROMPT\n\nWrite clearly.\n");
    put(&vault, "Study.md", "# Study\n\nWeek 10.\n");
    put(&vault, "Study/Operating systems.md", "# Operating systems\n\nScheduling.\n");
    put(&vault, "Old.md", "# Old\n\nGone soon.\n");

    let mut h = Harness::builder().with_size([1100.0, 720.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
    h.state_mut().state.open_vault(vault.clone()).expect("vault");
    wait(&mut h, "the tree", |st| st.tree_loaded && ["PROMPT", "Study", "Old"].iter().all(|t| st.pages.values().any(|p| p.title == *t)));
    {
        let st = &mut h.state_mut().state;
        let (study, old) = (id_of(st, "Study"), id_of(st, "Old"));
        st.set_favorite(study, true);
        st.trash_page(old);
    }
    wait(&mut h, "the favourite and the trash", |st| st.is_favorite(id_of(st, "Study")) && st.groups.trash.len() == 1);

    // No vault name on top (a vault has no workspaces to switch between); Health above Notes.
    assert!(h.query_by_label("NOTE").is_none(), "no vault name on top");
    assert!(h.query_by_label("Files").is_none() && h.query_by_label("Home").is_none(), "no tree of the computer's files");
    let (health, notes) = (h.get_by_label("Health").rect(), h.get_by_label("Notes").rect());
    assert!(health.top() < notes.top(), "Health above Notes");
    assert!(h.query_by_label("Private").is_none() && h.query_by_label("Favorites").is_some(), "one Notes section, the favourites in it");

    // Notes: the favourites first, then the pages, New page, and the trash last.
    let favorites = h.get_by_label("Favorites").rect();
    let study_rows: Vec<f32> = in_sidebar(&h, "Study").iter().map(egui::Rect::top).collect();
    let (prompt, new_page, trash) = (in_sidebar(&h, "PROMPT")[0], h.get_by_label("New page").rect(), h.get_by_label("Trash (1)").rect());
    assert_eq!(study_rows.len(), 2, "Study as a favourite and in the tree");
    assert!(notes.top() < favorites.top() && favorites.top() < study_rows[0] && study_rows[0] < prompt.top(), "favourites on top");
    assert!(prompt.top() < new_page.top() && new_page.top() < trash.top(), "the trash last");

    // Search and Settings at the bottom, under everything else.
    let (search, settings) = (h.get_by_label("Search").rect(), h.get_by_label("Settings").rect());
    assert!(search.top() > trash.bottom() && (search.top() - settings.top()).abs() < 1.0, "pinned together");
    assert!(search.bottom() > 680.0, "at the bottom of the window: {search:?}");
    shot_hovering(&mut h, "vault-sidebar-01");

    h.get_by_label("Health").click();
    h.run_steps(3);
    assert_eq!(h.state().state.route, Route::Health);

    // The vault's menu is on the Notes heading; Settings isn't in it any more.
    h.get_by_label("Vault menu").click();
    h.run_steps(3);
    assert!(h.query_by_label("Close vault").is_some() && h.query_by_label("Open another vault…").is_some());
    assert!(h.query_by_label(&format!("Show in {}", note_app::ui::sidebar::file_manager())).is_some());
    assert_eq!(h.get_all_by_label("Settings").count(), 1, "Settings only at the bottom");
    assert!(h.query_by_label("Open a file…  ⌘O").is_some());
    shot_hovering(&mut h, "vault-sidebar-03-menu");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(h.query_by_label("Close vault").is_none(), "the menu closed");
    assert_eq!(in_sidebar(&h, "PROMPT").len(), 1, "the Notes section stayed open behind the menu");

    // The bottom bar's Search and Settings.
    h.get_by_label("Search").click();
    h.run_steps(3);
    assert!(h.state().state.ui.search.is_some(), "Search opened");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    h.get_by_label("Settings").click();
    h.run_steps(3);
    assert_eq!(h.state().state.route, Route::Settings);

    // Icons only: the rail keeps Health; Notes pops its tree out, which goes once a page is
    // picked.
    h.get_by_label("Icons only").click();
    h.run_steps(10);
    assert!(h.state().state.prefs.sidebar_icons);
    assert!(h.query_by_label("Favorites").is_none() && h.query_by_label("New page").is_none(), "no sections in the rail");
    for name in ["Health", "Notes", "Search", "Full sidebar", "Settings"] {
        assert!(h.get_all_by_label(name).any(|n| n.rect().right() < 60.0), "{name} in the rail");
    }
    shot_hovering(&mut h, "vault-sidebar-04-icons");
    h.get_by_label("Notes").click();
    h.run_steps(3);
    shot_hovering(&mut h, "vault-sidebar-05-icons-notes");
    let new_page = h.get_by_label("New page").rect();
    assert!(new_page.left() > 40.0 && new_page.width() > 200.0, "the tree pops out beside the rail: {new_page:?}");
    let prompt = id_of(&h.state().state, "PROMPT");
    h.get_by_label("PROMPT").click();
    wait(&mut h, "PROMPT open", |st| st.route == Route::Page(prompt));
    assert!(h.query_by_label("New page").is_none(), "the tree went once the page was picked");
    h.get_by_label("Health").click();
    h.run_steps(3);
    assert_eq!(h.state().state.route, Route::Health);

    // ⌘\ hides it, and brings back the rail (not the full sidebar).
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Backslash);
    h.run_steps(10);
    assert!(!h.state().state.prefs.sidebar_open && !h.get_all_by_label("Health").any(|n| n.rect().right() < 60.0), "hidden");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Backslash);
    h.run_steps(10);
    assert!(h.state().state.prefs.sidebar_open && h.state().state.prefs.sidebar_icons, "the rail again");
    assert!(h.get_all_by_label("Health").map(|n| n.rect().right()).fold(f32::MAX, f32::min) < 60.0);

    // The full sidebar again, from the rail's button; then dragging its edge onto the rail's
    // width makes it the rail.
    h.get_by_label("Full sidebar").click();
    h.run_steps(10);
    assert!(!h.state().state.prefs.sidebar_icons && h.query_by_label("Favorites").is_some(), "full again");
    let edge = egui::pos2(h.get_by_label("Notes").rect().right() + 8.5, 360.0);
    h.hover_at(edge);
    h.run_steps(2);
    h.drag_at(edge);
    h.run_steps(2);
    for x in [220.0, 160.0, 100.0, 40.0, 30.0] {
        h.hover_at(egui::pos2(x, 360.0));
        h.step();
    }
    h.drop_at(egui::pos2(30.0, 360.0));
    h.run_steps(10);
    assert!(h.state().state.prefs.sidebar_icons, "dragged onto the rail");
    assert!(h.state().state.prefs.sidebar_width >= 200.0, "the full width is kept: {}", h.state().state.prefs.sidebar_width);

    // Hidden altogether: the rail's edge dragged in past half the rail...
    let shown = |h: &Harness<'_, NotesApp>| h.state().state.prefs.sidebar_open;
    let toggle = |h: &mut Harness<'_, NotesApp>| {
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Backslash);
        h.run_steps(10);
    };
    let drag_edge = |h: &mut Harness<'_, NotesApp>, from: f32, path: &[f32]| {
        let edge = egui::pos2(from, 360.0);
        h.hover_at(edge);
        h.run_steps(2);
        h.drag_at(edge);
        h.run_steps(2);
        for x in path {
            h.hover_at(egui::pos2(*x, 360.0));
            h.step();
        }
        h.drop_at(egui::pos2(*path.last().unwrap(), 360.0));
        h.run_steps(10);
    };
    let rail_edge = h.get_all_by_label("Health").map(|n| n.rect().right()).fold(f32::MAX, f32::min) + 8.5;
    drag_edge(&mut h, rail_edge, &[40.0, 30.0, 10.0, 4.0]);
    assert!(!shown(&h) && !h.get_all_by_label("Health").any(|n| n.rect().right() < 60.0), "the rail dragged in: hidden");
    shot_hovering(&mut h, "vault-sidebar-07-hidden");
    toggle(&mut h);
    assert!(shown(&h) && h.state().state.prefs.sidebar_icons, "⌘\\ brings back the rail it was");
    // ...or its button.
    h.get_by_label("Hide sidebar").click();
    h.run_steps(10);
    assert!(!shown(&h), "Hide sidebar in the rail");
    toggle(&mut h);
    // The full sidebar's button, beside Icons only.
    h.get_by_label("Full sidebar").click();
    h.run_steps(10);
    shot_hovering(&mut h, "vault-sidebar-08-full-buttons");
    let (fold, close) = (h.get_by_label("Icons only").rect(), h.get_by_label("Hide sidebar").rect());
    assert!(fold.right() < close.left() && (fold.center().y - close.center().y).abs() < 1.0, "Hide sidebar beside Icons only");
    h.get_by_label("Hide sidebar").click();
    h.run_steps(10);
    assert!(!shown(&h) && h.query_by_label("Favorites").is_none(), "Hide sidebar in the full sidebar");
    toggle(&mut h);
    assert!(shown(&h) && !h.state().state.prefs.sidebar_icons, "the full sidebar it was");
    // One drag from the full sidebar's edge past the rail: hidden, and back full.
    let edge = h.get_by_label("Notes").rect().right() + 8.5;
    drag_edge(&mut h, edge, &[220.0, 160.0, 100.0, 40.0, 20.0, 6.0]);
    assert!(!shown(&h), "dragged past the rail: hidden");
    toggle(&mut h);
    assert!(shown(&h) && !h.state().state.prefs.sidebar_icons, "back full, as when the drag started");
    h.state_mut().state.shutdown();
}
