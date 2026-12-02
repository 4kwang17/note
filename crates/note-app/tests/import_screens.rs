//! Drives the Import dialog on the built-in server: the sources, a dropped workspace export
//! (preview with its calendar and two people's health logs, then the import), a folder,
//! and the drop hint. Saves screenshots in light and dark:
//! `cargo test -p note-app --test import_screens -- --nocapture`. Set `NOTES_SCREENS` to
//! choose where the PNGs go.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::accesskit::Role as A11yRole;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::{Route, State};
use note_app::theme::ThemePref;
use note_app::ui::import::{self, Stage};
use note_core::api::{AuthResponse, CalendarEvent, HealthEntry, Me, SignupRequest};

fn screens_dir() -> PathBuf {
    std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("import-screens"))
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
        assert!(start.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
    }
    h.run_steps(4);
}

fn stage(st: &State) -> Option<&Stage> {
    st.ui.import.as_ref().map(|d| &d.stage)
}

fn click_button(h: &mut Harness<'_, NotesApp>, label: &str) {
    h.get_by_role_and_label(A11yRole::Button, label).click();
    h.run_steps(2);
}

#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

/// A workspace export: pages, a picture, the calendar and two people's workouts.
fn export_zip(dir: &Path) -> PathBuf {
    let files: Vec<(&str, Vec<u8>)> = vec![
        ("Trip plan/Trip plan.md", "# ✈️ Trip plan\n\nFlights on Friday.\n\n[🧳 Packing list](Packing%20list.md)\n".into()),
        ("Trip plan/Packing list.md", "# 🧳 Packing list\n\n- [x] Passport\n- [ ] Charger\n".into()),
        ("Reading.md", "# 📚 Reading\n\n> 💡 One chapter a day\n".into()),
        ("Calendar.md", "# Calendar\n\n## October 2026\n\n- 2026-10-16T09:00Z – 2026-10-16T11:00Z · **Flight** — [✈️ Trip plan](Trip%20plan/Trip%20plan.md)\n- 2026-10-20 (all day) · **Holiday**\n".into()),
        ("Health/Sleep.md", "# Sleep\n\nNo entries.\n".into()),
        ("Health/Diet.md", "# Diet\n\nNo entries.\n".into()),
        (
            "Health/Workouts.md",
            "# Workouts\n\n| Date | Member | Activity | Duration | Distance (km) | Pace (min/km) | Intensity | Calories | Note |\n| --- | --- | --- | --- | --- | --- | --- | --- | --- |\n| 2026-10-10 | Ann | Run | 40:00 | 8 | 5:00 | high | 350 |  |\n| 2026-10-11 | Ann | Yoga | 30:00 |  |  | low |  |  |\n| 2026-10-11 | Bob | Swim | 45:00 |  |  | medium |  |  |\n"
                .into(),
        ),
    ];
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in files {
        w.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(&data).unwrap();
    }
    let path = dir.join("Choi's Workspace.zip");
    std::fs::write(&path, w.finish().unwrap().into_inner()).unwrap();
    path
}

#[test]
fn import_dialog() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    let mut h = Harness::builder().with_size([1100.0, 760.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
    {
        let st = &mut h.state_mut().state;
        st.prefs.local_port = 0;
        st.start_local().unwrap();
        let api = st.net.api.clone();
        let req = SignupRequest { email: "ann@example.com".into(), password: "correct horse".into(), name: "Ann".into() };
        let auth: AuthResponse = st.net.rt.block_on(api.post("/api/auth/signup", &req)).unwrap();
        api.set_token(Some(auth.token));
        let me: Me = st.net.rt.block_on(api.get("/api/me")).unwrap();
        st.signed_in(me);
    }
    wait(&mut h, "the tree", |st| st.tree_loaded);

    // The sources.
    import::open(&mut h.state_mut().state, None);
    h.run_steps(4);
    for title in ["Notion", "Obsidian vault or a folder", "Calendar (.ics)"] {
        assert!(h.query_by_label(title).is_some(), "the {title} source");
    }
    shot(&mut h, "import-01-sources");

    // Files dragged over the window, then dropped.
    let files = tempfile::tempdir().unwrap();
    let zip = export_zip(files.path());
    h.input_mut().hovered_files.push(egui::HoveredFile { path: Some(zip.clone()), mime: String::new() });
    h.run_steps(2);
    shot(&mut h, "import-02-drop-hint");
    h.input_mut().hovered_files.clear();
    h.input_mut().dropped_files.push(Arc::new(Dropped(zip)));
    h.step();
    wait(&mut h, "the preview", |st| matches!(stage(st), Some(Stage::Preview(_))));
    {
        let Some(Stage::Preview(pv)) = stage(&h.state().state) else { unreachable!() };
        assert_eq!((pv.summary.pages, pv.summary.events), (3, 2));
        assert_eq!(pv.summary.health, vec![("Ann".to_owned(), 2), ("Bob".to_owned(), 1)]);
        assert_eq!(pv.health_member.as_deref(), Some("Ann"), "named like me");
    }
    shot(&mut h, "import-03-preview");
    {
        let st = &mut h.state_mut().state;
        st.prefs.theme = ThemePref::Dark;
        st.apply_theme();
    }
    h.run_steps(3);
    shot(&mut h, "import-04-preview-dark");
    {
        let st = &mut h.state_mut().state;
        st.prefs.theme = ThemePref::Light;
        st.apply_theme();
    }
    h.run_steps(3);

    click_button(&mut h, "Import");
    wait(&mut h, "the import", |st| matches!(stage(st), Some(Stage::Done(_) | Stage::Failed(_))));
    if let Some(Stage::Failed(e)) = stage(&h.state().state) {
        panic!("import failed: {e}");
    }
    wait(&mut h, "the pages", |st| st.pages.values().any(|p| p.title == "Packing list"));
    shot(&mut h, "import-05-done");
    {
        let st = &h.state().state;
        let trip = st.pages.values().find(|p| p.title == "Trip plan").unwrap();
        let packing = st.pages.values().find(|p| p.title == "Packing list").unwrap();
        assert_eq!(packing.parent_id, Some(trip.id));
        let Some(Stage::Done(r)) = stage(st) else { unreachable!() };
        assert_eq!((r.pages, r.events, r.health), (3, 2, 2));
        assert_eq!(r.warnings, vec!["Health logs of Bob weren't imported: logs can only be imported as your own"]);
        let ws = st.workspace.unwrap();
        let api = st.net.api.clone();
        let query = format!("/api/workspaces/{ws}/events?first_day=2026-10-01&last_day=2026-10-31&from=2026-10-01T00:00:00Z&to=2026-11-01T00:00:00Z");
        let events: Vec<CalendarEvent> = st.net.rt.block_on(api.get(&query)).unwrap();
        assert_eq!(events.iter().find(|e| e.title == "Flight").and_then(|e| e.page_id), Some(trip.id));
        let logs: Vec<HealthEntry> = st.net.rt.block_on(api.get(&format!("/api/workspaces/{ws}/health?from=2026-10-01&to=2026-10-31"))).unwrap();
        assert_eq!(logs.len(), 2);
    }
    click_button(&mut h, "Open");
    wait(&mut h, "the first page", |st| matches!(st.route, Route::Page(_)) && st.ui.import.is_none());

    // A folder, into a page, from its menu.
    let vault = files.path().join("Garden");
    std::fs::create_dir_all(vault.join("Plants")).unwrap();
    std::fs::write(vault.join("Plan.md"), "Water the [[Basil]] daily.\n").unwrap();
    std::fs::write(vault.join("Plants/Basil.md"), "Sunny window.\n").unwrap();
    let reading = h.state().state.pages.values().find(|p| p.title == "Reading").unwrap().id;
    import::open_with(&mut h.state_mut().state, Some(reading), vec![vault]);
    wait(&mut h, "the folder preview", |st| matches!(stage(st), Some(Stage::Preview(_))));
    shot(&mut h, "import-06-folder-into-page");
    click_button(&mut h, "Import");
    wait(&mut h, "the folder import", |st| matches!(stage(st), Some(Stage::Done(_))));
    wait(&mut h, "the folder's pages", |st| st.pages.values().any(|p| p.title == "Basil"));
    let st = &h.state().state;
    let garden = st.pages.values().find(|p| p.title == "Garden").unwrap();
    assert_eq!(garden.parent_id, Some(reading));
    click_button(&mut h, "Done");
    assert!(h.state().state.ui.import.is_none());

    // Something that can't be imported.
    let bad = files.path().join("photo.bin");
    std::fs::write(&bad, b"\x00\x01").unwrap();
    import::open_with(&mut h.state_mut().state, None, vec![bad]);
    wait(&mut h, "the failure", |st| matches!(stage(st), Some(Stage::Failed(_))));
    shot(&mut h, "import-07-nothing");
}
