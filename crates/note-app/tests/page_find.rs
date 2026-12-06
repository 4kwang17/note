//! ⌘F finds in the page: the bar opens with what's selected, every match is shaded and the one
//! looked at more, Enter / ⇧Enter, ⌘G / ⇧⌘G and F3 step through them (scrolling to them), ⌘Z
//! in the bar (or in the title) leaves the page alone, and Esc closes it with the match
//! selected. Screenshots go to `NOTES_SCREENS`:
//! `cargo test -p note-app --test page_find -- --nocapture`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Key, Modifiers};
use egui_kittest::Harness;
use note_app::NotesApp;
use note_app::app::State;
use note_app::editor::{Cmd, CursorReq};
use note_core::doc::{BlockType, NewBlock, TextTarget};
use note_core::rich::RichText;

fn screens_dir() -> PathBuf {
    std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("page-find"))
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

/// A page of `n` paragraphs (the three above over and over), then one far down saying "Los Alamos".
fn page(n: usize, size: [f32; 2]) -> (Harness<'static, NotesApp>, tempfile::TempDir, tempfile::TempDir) {
    let home = tempfile::tempdir().unwrap();
    let vault = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    let mut h = Harness::builder().with_size(size).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
    h.state_mut().state.open_vault(vault.path().join("Notes")).expect("vault");
    wait(&mut h, "the page", |st| st.editor.as_ref().is_some_and(|e| e.synced));
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        let after = ed.rows.first().map(|r| r.block.id.clone());
        let mut blocks: Vec<NewBlock> = (0..n).map(|k| NewBlock::new(BlockType::Paragraph).with_text(RichText::plain(PARAGRAPHS[k % 3]))).collect();
        blocks.push(NewBlock::new(BlockType::Paragraph).with_text(RichText::plain("The bomb was built at Los Alamos.")));
        ed.cmds.push(Cmd::InsertAfter { after, blocks, focus: false });
    }
    h.run_steps(6);
    h.state_mut().state.ui.focus_title = None;
    h.run_steps(2);
    (h, home, vault)
}

fn row_id(h: &Harness<'_, NotesApp>, text: &str) -> String {
    h.state().state.editor.as_ref().unwrap().rows.iter().find(|r| r.block.text.as_str().starts_with(text)).expect(text).block.id.clone()
}

/// The query, the match looked at, how many there are, and where the one looked at is.
type Found = (String, usize, usize, Option<(TextTarget, std::ops::Range<usize>)>);

fn found(h: &Harness<'_, NotesApp>) -> Option<Found> {
    let f = h.state().state.editor.as_ref()?.find.as_ref()?;
    Some((f.query.clone(), f.active, f.matches.len(), f.active().cloned()))
}

#[test]
fn ctrl_f_finds_in_the_page() {
    let (mut h, _home, _vault) = page(24, [1100.0, 720.0]);

    // The caret in the third paragraph: a new query starts from there.
    let third = row_id(&h, PARAGRAPHS[2]);
    h.state_mut().state.editor.as_mut().unwrap().focus(&third, CursorReq::Start);
    h.run_steps(4);
    h.key_press_modifiers(Modifiers::COMMAND, Key::F);
    h.run_steps(3);
    assert!(found(&h).is_some(), "⌘F opens find");
    type_text(&mut h, "feynman");
    let (query, active, n, at) = found(&h).unwrap();
    assert_eq!((query.as_str(), n), ("feynman", 16), "two in every three paragraphs, without case");
    assert_eq!(active, 2, "the first match after the caret");
    let firsts: Vec<String> = h.state().state.editor.as_ref().unwrap().rows.iter().filter(|r| r.block.text.as_str() == PARAGRAPHS[0]).map(|r| r.block.id.clone()).collect();
    assert_eq!(at.unwrap().0, TextTarget::block(&firsts[1]), "in the fourth paragraph");
    shot(&mut h, "page-find-light");

    // Enter and ⇧Enter in the field, ⌘G, ⇧⌘G and F3 step, round the ends.
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(found(&h).unwrap().1, 3, "Enter: the next");
    h.key_press_modifiers(Modifiers::SHIFT, Key::Enter);
    h.run_steps(3);
    assert_eq!(found(&h).unwrap().1, 2, "⇧Enter: the previous");
    h.key_press_modifiers(Modifiers::COMMAND, Key::G);
    h.run_steps(1);
    h.key_press(Key::F3);
    h.run_steps(3);
    assert_eq!(found(&h).unwrap().1, 4, "⌘G and F3");
    for _ in 0..5 {
        h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::G);
        h.run_steps(1);
    }
    h.run_steps(3);
    assert_eq!(found(&h).unwrap().1, 15, "⇧⌘G goes round to the last");

    // The last is far down: it was scrolled into sight.
    h.run_steps(4);
    let (_, _, _, at) = found(&h).unwrap();
    let (target, _) = at.unwrap();
    let pos = h.state().state.editor.as_ref().unwrap().galleys.get(&target).map(|(_, p)| p.y).unwrap();
    assert!((0.0..720.0).contains(&pos), "the match is on screen (y {pos})");

    // ⌘Z while typing in the bar undoes there, not on the page.
    let rows = h.state().state.editor.as_ref().unwrap().rows.len();
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(4);
    assert_eq!(h.state().state.editor.as_ref().unwrap().rows.len(), rows, "the paragraphs added are still there");

    // A query that's nowhere, then one far down.
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    type_text(&mut h, "zzz");
    assert_eq!(found(&h).unwrap().2, 0);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    type_text(&mut h, "los alamos");
    assert_eq!(found(&h).unwrap().2, 1);
    shot(&mut h, "page-find-far");

    // Esc closes it, leaving the match selected.
    h.key_press(Key::Escape);
    h.run_steps(5);
    assert!(found(&h).is_none(), "Esc closes find");
    let last = row_id(&h, "The bomb");
    let caret = h.state().state.editor.as_ref().unwrap().caret.clone().map(|(t, a, b)| (t, a.min(b), a.max(b)));
    assert_eq!(caret, Some((TextTarget::block(&last), 22, 32)), "the match is selected");

    // ⌘F with text selected looks for it.
    h.key_press_modifiers(Modifiers::COMMAND, Key::F);
    h.run_steps(3);
    let (query, _, n, _) = found(&h).unwrap();
    assert_eq!((query.as_str(), n), ("Los Alamos", 1), "the selection is the query");
    // Typing replaces it (it's all selected).
    type_text(&mut h, "physic");
    assert_eq!(found(&h).unwrap().0, "physic");
    assert_eq!(found(&h).unwrap().2, 16, "physicist and Physics");

    // ⌘Z in the title undoes the title, not the page either.
    h.key_press(Key::Escape);
    h.run_steps(3);
    let rows = h.state().state.editor.as_ref().unwrap().rows.len();
    let page = h.state().state.editor.as_ref().unwrap().page_id;
    h.state_mut().state.ui.focus_title = Some(page);
    h.run_steps(3);
    type_text(&mut h, "!");
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(4);
    assert_eq!(h.state().state.editor.as_ref().unwrap().rows.len(), rows, "⌘Z in the title leaves the blocks");
    h.key_press_modifiers(Modifiers::COMMAND, Key::F);
    h.run_steps(3);

    h.state_mut().state.prefs.theme = note_app::theme::ThemePref::Dark;
    h.state_mut().state.apply_theme();
    h.run_steps(3);
    shot(&mut h, "page-find-dark");
    h.state_mut().state.shutdown();
}
