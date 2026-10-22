//! Enter and ⇧Enter in a code block work as in any block: ⇧Enter is a new line in it, Enter
//! leaves it for a new paragraph after it: `cargo test -p note-app --test code_keys`.

use std::time::{Duration, Instant};

use egui::{Key, Modifiers};
use egui_kittest::Harness;
use note_app::NotesApp;
use note_app::app::State;
use note_app::editor::{Cmd, CursorReq};
use note_core::doc::{BlockType, NewBlock};
use note_core::rich::RichText;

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

/// The code block and the block after it: kind and text.
fn blocks(h: &Harness<'_, NotesApp>) -> Vec<(BlockType, String)> {
    let rows = &h.state().state.editor.as_ref().unwrap().rows;
    let at = rows.iter().position(|r| r.block.kind == BlockType::Code).expect("the code block");
    rows[at..(at + 2).min(rows.len())].iter().map(|r| (r.block.kind, r.block.text.as_str().to_owned())).collect()
}

#[test]
fn shift_enter_stays_in_a_code_block_and_enter_leaves_it() {
    let home = tempfile::tempdir().unwrap();
    let vault = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe { std::env::set_var("NOTES_HOME", home.path()) };
    let mut h = Harness::builder().with_size([1000.0, 640.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
    h.state_mut().state.open_vault(vault.path().join("Notes")).expect("vault");
    wait(&mut h, "the page", |st| st.editor.as_ref().is_some_and(|e| e.synced));
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        let after = ed.rows.first().map(|r| r.block.id.clone());
        ed.cmds.push(Cmd::InsertAfter { after, blocks: vec![NewBlock::new(BlockType::Code).with_text(RichText::plain("let a = 1;"))], focus: false });
    }
    h.run_steps(5);
    h.state_mut().state.ui.focus_title = None;
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        let id = ed.rows.iter().find(|r| r.block.kind == BlockType::Code).unwrap().block.id.clone();
        ed.focus(&id, CursorReq::End);
    }
    h.run_steps(4);

    h.key_press_modifiers(Modifiers::SHIFT, Key::Enter);
    h.run_steps(3);
    type_text(&mut h, "let b = 2;");
    assert_eq!(blocks(&h)[0], (BlockType::Code, "let a = 1;\nlet b = 2;".to_owned()), "⇧Enter: a new line in the block");
    assert_eq!(blocks(&h)[1].0, BlockType::Heading, "no new block");

    h.key_press(Key::Enter);
    h.run_steps(4);
    type_text(&mut h, "after");
    assert_eq!(blocks(&h), [(BlockType::Code, "let a = 1;\nlet b = 2;".to_owned()), (BlockType::Paragraph, "after".to_owned())], "Enter: a paragraph after it");
    h.state_mut().state.shutdown();
}
