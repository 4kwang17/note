//! A window half a screen wide (GNOME tiles one only when its smallest size fits) still fits
//! the page and its header, the calendar's title, the graph's switches and a Markdown file's
//! bar and text. Screenshots go to `NOTES_SCREENS`:
//! `cargo test -p note-app --test half_screen -- --nocapture`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Key, Modifiers};
use egui_kittest::Harness;
use note_app::NotesApp;
use note_app::app::{Route, State};
use note_app::editor::Cmd;
use note_core::doc::{BlockType, NewBlock};
use note_core::rich::RichText;

fn screens_dir() -> PathBuf {
    std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("half-screen"))
}

fn shot(h: &mut Harness<'_, NotesApp>, name: &str) {
    let dir = screens_dir();
    std::fs::create_dir_all(&dir).unwrap();
    h.state_mut().state.toasts.clear();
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
        assert!(start.elapsed() < Duration::from_secs(30), "timed out waiting for {what}");
    }
    h.run_steps(3);
}

fn type_text(h: &mut Harness<'_, NotesApp>, text: &str) {
    for c in text.chars() {
        h.event(egui::Event::Text(c.to_string()));
        h.step();
    }
    h.run_steps(2);
}

const PARAGRAPHS: [&str; 3] = [
    "Richard Phillips Feynman was an American theoretical physicist, known for his work in the path integral formulation of quantum mechanics.",
    "For contributions to the development of quantum electrodynamics, Feynman received the Nobel Prize in Physics in 1965 jointly with Julian Schwinger and Shin'ichirō Tomonaga.",
    "He assisted in the development of the atomic bomb during World War II and became known to the wider public in the 1980s.",
];

#[test]
fn a_window_half_a_screen_wide_fits_the_page_and_the_rest() {
    let home = tempfile::tempdir().unwrap();
    let vault = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    // 768 of a 1536-wide screen at 130%: 590 wide.
    let mut h = Harness::builder().with_size([590.0, 760.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
    h.state_mut().state.open_vault(vault.path().join("Notes")).expect("vault");
    wait(&mut h, "the page", |st| st.editor.as_ref().is_some_and(|e| e.synced));
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        let after = ed.rows.first().map(|r| r.block.id.clone());
        let blocks = PARAGRAPHS.iter().map(|t| NewBlock::new(BlockType::Paragraph).with_text(RichText::plain(t))).collect();
        ed.cmds.push(Cmd::InsertAfter { after, blocks, focus: false });
    }
    h.run_steps(6);
    h.state_mut().state.ui.focus_title = None;
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::F);
    type_text(&mut h, "quantum");
    h.run_steps(3);
    shot(&mut h, "page-half-screen");
    let ed = h.state().state.editor.as_ref().unwrap();
    for (id, rect) in &ed.row_rects {
        assert!(rect.right() <= 590.0, "block {id} ends at {} in a 590-wide window", rect.right());
    }
    // The calendar's title, the graph's switches and a Markdown file's bar and text don't run
    // into each other or off the window (look at the pictures).
    let readme = home.path().join("Home").join("readme.md");
    std::fs::create_dir_all(readme.parent().unwrap()).unwrap();
    std::fs::write(&readme, "# Hello\n\nA paragraph long enough to wrap in a window half a screen wide, as this one is.\n").unwrap();
    for (name, route) in [("calendar", Route::Calendar), ("graph", Route::Graph), ("markdown", Route::File(readme))] {
        h.state_mut().state.navigate(route);
        for _ in 0..20 {
            h.step();
            std::thread::sleep(Duration::from_millis(10));
        }
        shot(&mut h, &format!("half-screen-{name}"));
    }
    h.state_mut().state.shutdown();
}
