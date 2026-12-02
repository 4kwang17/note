//! Callouts are boxes as the study site draws them (a tint of their colour, a border, a bar
//! on the left), one without a colour in the default blue, and the block menu's Color changes
//! it. Saves screenshots in light and dark: `cargo test -p note-app --test callout_screens --
//! --nocapture` (`NOTES_SCREENS` picks the folder).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::State;
use note_app::editor::{Cmd, CursorReq};
use note_app::theme::ThemePref;
use note_core::doc::{BlockProps, BlockType, NewBlock, TextTarget, parse};
use note_core::rich::{Marks, RichText};

const MATHS: &str = r"Groups $\{A,E\}$ and $\{B,C,D\}$ merge last: complete link takes $\max(6,9)=9$, not $\min(6,9)=6$, and $x_i^2 \le \alpha$.";

fn shot(h: &mut Harness<'_, NotesApp>, name: &str) {
    let dir = std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("callout-screens"));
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

/// A study box: its label in its colour, the title in bold, then its text.
fn study_box(label: &str, title: &str, text: &str, color: &str) -> NewBlock {
    let mut t = RichText::styled(label, Marks { bold: true, color: Some(color.into()), ..Default::default() });
    t.push_str("  ", Marks::default());
    t.push_str(title, Marks { bold: true, ..Default::default() });
    t.push_str(&format!("\n{text}"), Marks::default());
    NewBlock::new(BlockType::Callout).with_props(BlockProps { emoji: "📘".into(), color: color.into(), ..Default::default() }).with_text(t)
}

fn colors(h: &Harness<'_, NotesApp>) -> Vec<String> {
    h.state().state.editor.as_ref().unwrap().rows.iter().filter(|r| r.block.kind == BlockType::Callout).map(|r| r.block.props.color.clone()).collect()
}

#[test]
fn callouts_are_coloured_boxes() {
    let home = tempfile::tempdir().unwrap();
    let vault = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    let mut h = Harness::builder().with_size([1100.0, 760.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
    h.state_mut().state.open_vault(vault.path().join("Notes")).expect("vault");
    wait(&mut h, "the page", |st| st.editor.as_ref().is_some_and(|e| e.synced));
    h.state_mut().state.create_page(None, true);
    wait(&mut h, "a new page", |st| st.editor.as_ref().is_some_and(|e| e.synced && e.rows.len() == 1));
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        let after = ed.rows.first().map(|r| r.block.id.clone());
        let pitfall = study_box("COMMON PITFALL", "Common mistakes", "• Using the minimum when updating the matrix: complete link takes the maximum.\n• Forgetting that distances between clusters not merged stay the same.", "red")
            .with_children(vec![study_box("INTUITION", "Inside", "A box inside a box.", "amber")]);
        let blocks = vec![
            NewBlock::new(BlockType::Callout).with_props(BlockProps::callout()).with_text(RichText::plain("A callout made in Notes, with no colour of its own.")),
            study_box("INTUITION", "Why complete link avoids chains", "Complete link requires every pair of items across two clusters to be close, because the farthest pair decides.", "amber"),
            pitfall,
            NewBlock::paragraph(RichText::plain("Text after the boxes.")),
        ];
        // Inline maths, as the study site writes it.
        let blocks: Vec<NewBlock> = blocks.into_iter().chain(parse::markdown_to_blocks(MATHS)).collect();
        ed.cmds.push(Cmd::InsertAfter { after, blocks, focus: false });
    }
    h.run_steps(5);
    h.state_mut().state.ui.focus_title = None;
    h.ctx.memory_mut(|m| m.stop_text_input());
    h.run_steps(3);
    assert_eq!(colors(&h), ["", "amber", "red", "amber"]);
    shot(&mut h, "callout-01-light");

    // The block menu's Color, on the callout without one.
    let id = h.state().state.editor.as_ref().unwrap().rows.iter().find(|r| r.block.kind == BlockType::Callout).unwrap().block.id.clone();
    h.state_mut().state.editor.as_mut().unwrap().menu_for = Some(id);
    h.run_steps(3);
    h.get_by_label_contains("Color").click();
    h.run_steps(3);
    shot(&mut h, "callout-02-color-menu");
    h.get_by_label_contains("Teal").click();
    h.run_steps(5);
    assert_eq!(colors(&h), ["teal", "amber", "red", "amber"]);

    // Maths reads as maths; editing it shows its LaTeX, and typing lands where the caret is.
    let id = h.state().state.editor.as_ref().unwrap().rows.iter().find(|r| r.block.text.as_str().starts_with("Groups")).unwrap().block.id.clone();
    assert!(h.state().state.editor.as_ref().unwrap().rows.iter().any(|r| r.block.text.segments().any(|s| s.marks.math && s.text == r"\max(6,9)=9")));
    // A click on the maths as drawn puts the caret at that place in the LaTeX: just after `=9`.
    let at = MATHS.replace('$', "").find("=9,").unwrap() + 2;
    let (galley, origin) = h.state().state.editor.as_ref().unwrap().galleys[&TextTarget::block(&id)].clone();
    let spot = galley.pos_from_cursor(egui::text::CCursor::new(at)).translate(origin.to_vec2()).center();
    h.event(egui::Event::PointerMoved(spot));
    h.event(egui::Event::PointerButton { pos: spot, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() });
    h.event(egui::Event::PointerButton { pos: spot, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() });
    h.run_steps(4);
    h.event(egui::Event::Text("!".into()));
    h.run_steps(3);
    let text = |h: &Harness<'_, NotesApp>| h.state().state.editor.as_ref().unwrap().rows.iter().find(|r| r.block.id == id).unwrap().block.text.as_str().to_owned();
    assert!(text(&h).contains(r"\max(6,9)=9!,"), "{}", text(&h));
    shot(&mut h, "callout-04-editing-maths");
    h.state_mut().state.editor.as_mut().unwrap().focus(&id, CursorReq::End);
    h.run_steps(4);
    h.event(egui::Event::Text("?".into()));
    h.run_steps(3);
    assert!(text(&h).ends_with(r"\alpha.?"), "{}", text(&h));
    h.ctx.memory_mut(|m| m.stop_text_input());
    h.run_steps(3);

    let st = &mut h.state_mut().state;
    st.prefs.theme = ThemePref::Dark;
    st.apply_theme();
    h.run_steps(4);
    shot(&mut h, "callout-03-dark");
    h.state_mut().state.shutdown();
}
