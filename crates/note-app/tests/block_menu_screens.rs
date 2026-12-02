//! The ⋮⋮ block menu: a search over its actions (Enter runs the first match), turning a
//! block into another, colouring all its text, and its word count; and the formatting
//! toolbar over a selection. Saves screenshots: `cargo test -p note-app --test
//! block_menu_screens -- --nocapture` (`NOTES_SCREENS` picks the folder).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::Key;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::State;
use note_app::editor::{Cmd, CursorReq};
use note_core::doc::{BlockType, NewBlock, TextTarget};
use note_core::rich::RichText;

fn shot(h: &mut Harness<'_, NotesApp>, name: &str) {
    let dir = std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("block-menu-screens"));
    std::fs::create_dir_all(&dir).unwrap();
    h.state_mut().state.toasts.clear();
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

fn block(h: &Harness<'_, NotesApp>, text: &str) -> note_core::doc::Block {
    h.state().state.editor.as_ref().unwrap().rows.iter().find(|r| r.block.text.as_str() == text).unwrap().block.clone()
}

fn open_menu(h: &mut Harness<'_, NotesApp>, id: &str) {
    let ed = h.state_mut().state.editor.as_mut().unwrap();
    ed.selected = vec![id.to_owned()];
    ed.menu_for = Some(id.to_owned());
    h.run_steps(4);
}

#[test]
fn block_menu_and_toolbar() {
    let home = tempfile::tempdir().unwrap();
    let vault = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    let mut h = Harness::builder().with_size([1100.0, 720.0]).with_theme(egui::Theme::Dark).build_eframe(|cc| NotesApp::new(cc));
    h.state_mut().state.open_vault(vault.path().join("Notes")).expect("vault");
    wait(&mut h, "the page", |st| st.editor.as_ref().is_some_and(|e| e.synced));
    h.state_mut().state.create_page(None, true);
    wait(&mut h, "a new page", |st| st.editor.as_ref().is_some_and(|e| e.synced && e.rows.len() == 1));
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        let after = ed.rows.first().map(|r| r.block.id.clone());
        let blocks = ["Pack the bags tonight", "Book a table for Saturday"].map(|t| NewBlock::paragraph(RichText::plain(t))).to_vec();
        ed.cmds.push(Cmd::InsertAfter { after, blocks, focus: false });
    }
    h.run_steps(5);
    h.state_mut().state.ui.focus_title = None;
    h.ctx.memory_mut(|m| m.stop_text_input());
    h.run_steps(3);

    // The menu: its search has the focus, and it counts the words.
    let id = block(&h, "Pack the bags tonight").id;
    open_menu(&mut h, &id);
    assert!(h.query_by_label_contains("4 words, 21 characters").is_some(), "the word count");
    h.get_by_label_contains("Duplicate");
    shot(&mut h, "block-menu-1");

    // Typing searches every action, sub-menus too; Enter runs the first.
    type_text(&mut h, "head");
    shot(&mut h, "block-menu-2-search");
    assert!(h.query_by_label_contains("Turn into Heading 2").is_some());
    assert!(h.query_by_label_contains("Duplicate").is_none(), "only what matches");
    h.key_press(Key::Enter);
    h.run_steps(4);
    let b = block(&h, "Pack the bags tonight");
    assert_eq!((b.kind, b.props.level), (BlockType::Heading, 1));
    assert!(h.state().state.editor.as_ref().unwrap().menu_for.is_none(), "the menu closes");

    // ↓ picks the next match; Esc clears the search, then closes the menu.
    open_menu(&mut h, &id);
    type_text(&mut h, "red");
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(4);
    let b = block(&h, "Pack the bags tonight");
    assert_eq!(b.text.common_marks(0..b.text.char_len()).highlight.as_deref(), Some("red"), "Red background, the second match: {:?}", b.text.common_marks(0..3));
    open_menu(&mut h, &id);
    type_text(&mut h, "x");
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(h.state().state.editor.as_ref().unwrap().menu_for.is_some(), "Esc first clears the search");
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(h.state().state.editor.as_ref().unwrap().menu_for.is_none(), "then closes the menu");

    // Color, from the menu itself: all the text of the block.
    let other = block(&h, "Book a table for Saturday").id;
    open_menu(&mut h, &other);
    h.get_by_label_contains("Color").click();
    h.run_steps(3);
    shot(&mut h, "block-menu-3-color");
    h.get_all_by_label("Blue").next().unwrap().click();
    h.run_steps(4);
    let b = block(&h, "Book a table for Saturday");
    assert_eq!(b.text.common_marks(0..b.text.char_len()).color.as_deref(), Some("blue"));

    // The toolbar over a selection: its kind, the formatting, clearing it.
    h.state_mut().state.editor.as_mut().unwrap().pending_focus = Some((TextTarget::block(&other), CursorReq::Range(0, 4)));
    h.run_steps(6);
    shot(&mut h, "block-menu-4-toolbar");
    h.get_by_label(egui_material_icons::icons::ICON_FORMAT_CLEAR.codepoint).click();
    h.run_steps(4);
    let b = block(&h, "Book a table for Saturday");
    assert_eq!(b.text.common_marks(0..4).color, None, "cleared");
    assert_eq!(b.text.common_marks(5..9).color.as_deref(), Some("blue"), "only the selection");
    h.state_mut().state.shutdown();
}
