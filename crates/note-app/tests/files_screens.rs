//! The computer's files: Notes started on a file shows it in the main view, beside the notes, with
//! the sidebar's Files unfolded to it. Every kind the reader shows (PDF, Word, OpenDocument, RTF,
//! slides, a spreadsheet, CSV, Markdown, text, a picture), what it can't show, a program, hidden
//! files, a file that isn't there or changes on disk, opening one in its app (a stand-in for the
//! computer's), a vault's Markdown file opening as its page, and going back. Saves screenshots:
//! `cargo test -p note-app --test files_screens -- --nocapture` (`NOTES_SCREENS` picks the folder).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::{Phase, Route, State};
use note_app::reader::samples;
use note_app::ui::files::{Shown, View};

fn screens_dir() -> PathBuf {
    std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("files-screens"))
}

fn shot(h: &mut Harness<'_, NotesApp>, name: &str) {
    let dir = screens_dir();
    std::fs::create_dir_all(&dir).unwrap();
    h.remove_cursor();
    h.run_steps(3);
    let path = dir.join(format!("{name}.png"));
    h.render().expect("render").save(&path).unwrap();
    println!("screenshot: {}", path.display());
}

fn wait(h: &mut Harness<'_, NotesApp>, what: &str, cond: impl Fn(&State) -> bool) {
    let start = Instant::now();
    while !cond(&h.state().state) {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
        if start.elapsed() > Duration::from_secs(30) {
            let st = &h.state().state;
            panic!("timed out waiting for {what}: route {:?}, ready {}, tree {}, open {:?}, view {}", st.route, matches!(st.phase, Phase::Ready), st.tree_loaded, st.files.open, match &st.files.view { View::Nothing => "nothing", View::Loading => "loading", View::Shown(_) => "shown" });
        }
    }
    h.run_steps(3);
}

fn shown(st: &State) -> Option<&Shown> {
    match &st.files.view {
        View::Shown(s) => Some(s),
        _ => None,
    }
}

/// The file shown.
fn open(st: &State) -> Option<String> {
    st.files.open.as_ref().filter(|_| matches!(st.route, Route::File(_))).and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned())
}

/// Picks a file in the tree, and waits for it to be read.
fn pick(h: &mut Harness<'_, NotesApp>, name: &str) {
    h.get_by_role_and_label(Role::Button, name).click();
    let want = name.to_owned();
    wait(h, name, move |st| open(st).as_deref() == Some(want.as_str()) && shown(st).is_some());
}

/// A stand-in for the computer's "open this file": it writes down what it was given.
fn fake_opener(dir: &Path, log: &Path) -> PathBuf {
    if cfg!(windows) {
        let path = dir.join("opener.bat");
        std::fs::write(&path, format!("@echo off\r\necho %~1>>\"{}\"\r\n", log.display())).unwrap();
        path
    } else {
        let path = dir.join("opener");
        std::fs::write(&path, format!("#!/bin/sh\nprintf '%s\\n' \"$1\" >> '{}'\n", log.display())).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }
}

#[test]
fn files() {
    let home = tempfile::tempdir().unwrap();
    let base = tempfile::tempdir().unwrap();
    let docs = &base.path().join("Documents");
    let vault = base.path().join("NOTE");
    let log = home.path().join("opened.log");
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", base.path());
        std::env::set_var("NOTES_OPENER", fake_opener(home.path(), &log));
    }
    std::fs::create_dir_all(docs.join("Reports")).unwrap();
    std::fs::write(docs.join("Reports/Q3 summary.pdf"), samples::pdf(&["Q3 summary", "Revenue", "Costs"])).unwrap();
    std::fs::write(docs.join("Field trip.docx"), samples::docx()).unwrap();
    std::fs::write(docs.join("Minutes.odt"), samples::odt()).unwrap();
    std::fs::write(docs.join("Letter.rtf"), br"{\rtf1\ansi{\fonttbl{\f0 Arial;}}\pard Dear Kim,\par\pard {\b Thank you} for the {\i lovely} visit.\par}").unwrap();
    std::fs::write(docs.join("Quarterly review.pptx"), samples::pptx()).unwrap();
    std::fs::write(docs.join("Shopping.xlsx"), samples::xlsx()).unwrap();
    std::fs::write(docs.join("people.csv"), "name,city\nKim,Seoul\nLee,Busan\n").unwrap();
    std::fs::write(docs.join("photo.png"), samples::png(640, 400)).unwrap();
    std::fs::write(docs.join("README.md"), "# Read me\n\nA **folder** of things.\n\n- one\n- two\n\n![](photo.png)\n").unwrap();
    std::fs::write(docs.join("notes.txt"), "first line\nsecond line\n").unwrap();
    std::fs::write(docs.join("setup.exe"), b"MZ not really a program").unwrap();
    std::fs::write(docs.join("clip.mp4"), b"....ftyp").unwrap();
    std::fs::write(docs.join("data.bin"), [0u8, 1, 2, 3, 255]).unwrap();
    std::fs::write(docs.join(".hidden"), "secret").unwrap();
    // The vault used last time, with slides beside its notes.
    std::fs::create_dir_all(vault.join("os")).unwrap();
    std::fs::write(vault.join("os/Week 10 slides.pptx"), samples::pptx()).unwrap();
    note_app::prefs::Prefs { server: note_app::prefs::ServerChoice::Vault { path: vault.to_string_lossy().into_owned() }, ..Default::default() }.save();

    // Started on a PDF (as "Open with" does): the notes start as usual, and the PDF is shown
    // beside them, Files unfolded to it (only to it: Home starts folded otherwise).
    let pdf = docs.join("Reports/Q3 summary.pdf");
    let started = pdf.clone();
    let mut h = Harness::builder().with_size([1200.0, 780.0]).with_theme(egui::Theme::Light).build_eframe(move |cc| NotesApp::open(cc, Some(started)));
    wait(&mut h, "the PDF's pages beside the notes", |st| matches!(st.phase, Phase::Ready) && st.tree_loaded && matches!(shown(st), Some(Shown::Pdf(v)) if v.pages_drawn() >= 2));
    {
        let st = &h.state().state;
        assert_eq!(st.route, Route::File(pdf.clone()), "the file stays shown once the vault is open");
        assert!(st.vault_path().is_some() && vault.join("Getting started.md").exists(), "the vault opened");
        assert!(st.files.expanded.contains(&docs.join("Reports")) && !st.files.expanded.contains(&vault), "Files unfolded to the file, not the vault");
    }
    for name in ["Notes", "Files", "Home", "Documents", "Reports", "Q3 summary.pdf", "NOTE"] {
        assert!(h.query_by_role_and_label(Role::Button, name).is_some(), "{name} in the sidebar");
    }
    assert!(h.query_by_label("Page 1 of 3").is_some());
    shot(&mut h, "files-01-pdf");

    // Every file of the folder, folders first; hidden files only after ⌃H.
    for name in ["Reports", "Field trip.docx", "Shopping.xlsx", "setup.exe", "README.md"] {
        assert!(h.query_by_role_and_label(Role::Button, name).is_some(), "{name} in the tree");
    }
    assert!(h.query_by_role_and_label(Role::Button, ".hidden").is_none());
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::H);
    h.run_steps(2);
    assert!(h.query_by_role_and_label(Role::Button, ".hidden").is_some());
    assert!(h.state().state.prefs.files_hidden, "remembered");
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::H);
    h.run_steps(2);
    assert!(h.query_by_role_and_label(Role::Button, ".hidden").is_none());

    pick(&mut h, "Field trip.docx");
    assert!(h.query_by_label("Field trip").is_some());
    assert!(h.query_by_label_contains("We leave at").is_some());
    assert!(h.query_by_label("Gimbap").is_some(), "the table");
    shot(&mut h, "files-02-word");

    pick(&mut h, "Minutes.odt");
    assert!(h.query_by_label("Minutes").is_some() && h.query_by_label_contains("ship it").is_some());

    pick(&mut h, "Letter.rtf");
    assert!(h.query_by_label_contains("Thank you for the lovely visit.").is_some());

    pick(&mut h, "Quarterly review.pptx");
    assert!(h.query_by_label("Slide 2").is_some() && h.query_by_label("Numbers").is_some());
    assert!(h.query_by_label("Say the numbers slowly.").is_some(), "the speaker's notes");
    shot(&mut h, "files-03-slides");

    pick(&mut h, "Shopping.xlsx");
    assert!(h.query_by_label("Apples").is_some() && h.query_by_label("0.75").is_some());
    shot(&mut h, "files-04-sheet");

    pick(&mut h, "people.csv");
    assert!(h.query_by_label("Busan").is_some());

    // Markdown outside the vault shows as a page until edited (edit_files.rs edits it).
    pick(&mut h, "README.md");
    assert!(h.query_by_label("Read me").is_some(), "as a page until edited");
    assert!(matches!(shown(&h.state().state), Some(Shown::Text(t)) if !t.editing));
    shot(&mut h, "files-05-markdown");

    pick(&mut h, "photo.png");
    assert!(h.query_by_label_contains("640 × 400").is_some());
    shot(&mut h, "files-06-picture");

    pick(&mut h, "notes.txt");
    assert!(matches!(shown(&h.state().state), Some(Shown::Text(t)) if t.text == "first line\nsecond line\n" && t.read_only.is_none()));
    // Changed by another app: read again.
    std::fs::write(docs.join("notes.txt"), "first line\nchanged elsewhere\n").unwrap();
    wait(&mut h, "the changed text", |st| matches!(shown(st), Some(Shown::Text(t)) if t.text.contains("changed elsewhere")));

    // ↓ steps to the next file in the tree (names in order, case aside), ↑ back.
    h.key_press(egui::Key::ArrowDown);
    wait(&mut h, "the next file", |st| open(st).as_deref() == Some("people.csv"));
    h.key_press(egui::Key::ArrowUp);
    wait(&mut h, "the file before", |st| open(st).as_deref() == Some("notes.txt"));

    pick(&mut h, "data.bin");
    assert!(h.query_by_label("Notes can't show this kind of file.").is_some());

    pick(&mut h, "clip.mp4");
    assert!(h.query_by_label_contains("doesn't play video").is_some());

    // A program: shown as one, never opened.
    pick(&mut h, "setup.exe");
    assert!(h.query_by_label("This is a program. Notes doesn't open programs.").is_some());
    assert!(h.query_all_by_label("Open in its app").next().is_none(), "no way to start it");
    shot(&mut h, "files-07-program");
    h.state_mut().state.open_externally(docs.join("setup.exe"));
    wait(&mut h, "the refusal", |st| st.toasts.iter().any(|t| t.text.starts_with("Notes doesn't open programs")));
    h.state_mut().state.toasts.clear();

    // Opened in its app: the computer's opener gets the file.
    pick(&mut h, "Quarterly review.pptx");
    h.get_by_role_and_label(Role::Button, "Open in its app").click();
    let start = Instant::now();
    while !std::fs::read_to_string(&log).is_ok_and(|l| l.contains("Quarterly review.pptx")) {
        h.step();
        std::thread::sleep(Duration::from_millis(20));
        assert!(start.elapsed() < Duration::from_secs(20), "the opener was never asked");
    }

    // Back and forward go through files and pages alike.
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::OpenBracket);
    wait(&mut h, "the file before", |st| open(st).as_deref() == Some("setup.exe"));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::CloseBracket);
    wait(&mut h, "the slides again", |st| open(st).as_deref() == Some("Quarterly review.pptx"));

    // A file that isn't there: a word about it, its folder unfolded.
    h.state_mut().state.open_path(docs.join("gone.pdf"));
    h.run_steps(2);
    assert!(h.state().state.toasts.iter().any(|t| t.text.contains("gone.pdf") && t.text.contains("it isn't there")));
    h.state_mut().state.toasts.clear();

    // Search finds the vault's files by name (after its pages), and opens them in the reader.
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run_steps(3);
    assert!(h.state().state.ui.search.is_some(), "Search opened");
    for c in "week slides".chars() {
        h.event(egui::Event::Text(c.to_string()));
        h.step();
    }
    let slides = vault.join("os/Week 10 slides.pptx");
    let start = Instant::now();
    while h.query_by_role_and_label(Role::Button, "Week 10 slides.pptx").is_none() {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
        assert!(start.elapsed() < Duration::from_secs(20), "the vault's slides never showed in Search");
    }
    shot(&mut h, "files-08-search");
    // The folder's page shows the slides too, and comes first: the file's own row opens it.
    h.get_by_role_and_label(Role::Button, "Week 10 slides.pptx").click();
    wait(&mut h, "the slides from Search", move |st| st.route == Route::File(slides.clone()) && shown(st).is_some());
    assert!(h.state().state.ui.search.is_none());

    // The vault's Markdown files are its pages: one picked in Files opens as the page.
    let page = h.state().state.pages.values().find(|p| p.title == "Getting started").map(|p| p.id).expect("the welcome page");
    // Below the fold now (the vault's folders have notes of their own): scrolled to first.
    h.get_by_role_and_label(Role::Button, "Getting started.md").scroll_to_me();
    h.run_steps(3);
    h.get_by_role_and_label(Role::Button, "Getting started.md").click();
    wait(&mut h, "the page", move |st| st.route == Route::Page(page));
    assert!(matches!(h.state().state.files.view, View::Nothing), "the reader let the file go");
    shot(&mut h, "files-09-vault-page");
    // A vault's folder opens as the vault (this one: nothing happens).
    h.state_mut().state.open_path(vault.clone());
    h.run_steps(3);
    assert_eq!(h.state().state.route, Route::Page(page));
    h.state_mut().state.shutdown();
}
