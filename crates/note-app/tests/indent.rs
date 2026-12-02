//! Tab indents the block being typed in (or the selected blocks) under the one above it, ⇧Tab
//! takes it back out, with the caret kept where it was: `cargo test -p note-app --test indent -- --nocapture`
//! (screenshots go to target/tmp/screens; NOTES_SCREENS=dir overrides).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Key, Modifiers};
use egui_kittest::Harness;
use note_app::NotesApp;
use note_app::app::State;
use note_app::editor::{Cmd, CursorReq};
use note_core::api::{AuthResponse, Me, SignupRequest};
use note_core::doc::{BlockType, NewBlock, TextTarget};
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

fn shot(h: &mut Harness<'_, NotesApp>, name: &str) {
    let dir = std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("screens"));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.png"));
    h.render().expect("render").save(&path).unwrap();
    println!("screenshot: {}", path.display());
}

/// Each block's text and depth, empty ones left out.
fn outline(h: &Harness<'_, NotesApp>) -> Vec<(String, usize)> {
    h.state().state.editor.as_ref().unwrap().rows.iter().filter(|r| !r.block.text.is_empty()).map(|r| (r.block.text.as_str().to_owned(), r.depth)).collect()
}

/// Puts the caret in the block showing `text`, at `at`.
fn caret_in(h: &mut Harness<'_, NotesApp>, text: &str, at: usize) {
    let ed = h.state_mut().state.editor.as_mut().unwrap();
    let id = ed.rows.iter().find(|r| r.block.text.as_str() == text).unwrap().block.id.clone();
    ed.focus(&id, CursorReq::At(at));
    h.run_steps(4);
}

/// Where the text of the block showing `text` starts, left to right.
fn text_x(h: &Harness<'_, NotesApp>, text: &str) -> f32 {
    let ed = h.state().state.editor.as_ref().unwrap();
    let id = &ed.rows.iter().find(|r| r.block.text.as_str() == text).unwrap().block.id;
    ed.galleys[&TextTarget::block(id)].1.x
}

fn caret(h: &Harness<'_, NotesApp>) -> Option<(String, usize)> {
    let ed = h.state().state.editor.as_ref().unwrap();
    ed.caret.as_ref().map(|(t, a, _)| (ed.rows.iter().find(|r| r.block.id == t.block).unwrap().block.text.as_str().to_owned(), *a))
}

#[test]
fn tab_indents_the_block_being_typed_in() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    let mut h = Harness::builder().with_size([1000.0, 640.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
    {
        let st = &mut h.state_mut().state;
        st.prefs.local_port = 0;
        st.start_local().expect("local server");
        let api = st.net.api.clone();
        let req = SignupRequest { email: "tab@example.com".into(), password: "correct horse".into(), name: "Tab".into() };
        let auth: AuthResponse = st.net.rt.block_on(api.post("/api/auth/signup", &req)).expect("signup");
        api.set_token(Some(auth.token));
        let me: Me = st.net.rt.block_on(api.get("/api/me")).expect("me");
        st.signed_in(me);
    }
    wait(&mut h, "the first page", |st| st.editor.as_ref().is_some_and(|e| e.synced));
    let first = h.state().state.editor.as_ref().unwrap().page_id;
    h.state_mut().state.create_page(None, true);
    wait(&mut h, "a new page", |st| st.editor.as_ref().is_some_and(|e| e.synced && e.page_id != first));
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        let after = ed.rows.first().map(|r| r.block.id.clone());
        let blocks = ["Groceries", "milk", "eggs"].iter().map(|t| NewBlock::paragraph(RichText::plain(t))).collect();
        ed.cmds.push(Cmd::InsertAfter { after, blocks, focus: false });
    }
    h.run_steps(5);
    h.state_mut().state.ui.focus_title = None;

    // Tab in "milk": it goes under "Groceries", the caret stays in it.
    caret_in(&mut h, "milk", 2);
    h.key_press(Key::Tab);
    h.run_steps(4);
    assert_eq!(outline(&h), [("Groceries".into(), 0), ("milk".into(), 1), ("eggs".into(), 0)]);
    assert_eq!(caret(&h), Some(("milk".into(), 2)), "still typing in it");
    // Typing goes on in the indented block.
    h.event(egui::Event::Text("k".into()));
    h.run_steps(3);
    assert_eq!(outline(&h)[1], ("miklk".into(), 1));

    // Tab in "eggs" puts it beside "miklk", under "Groceries".
    caret_in(&mut h, "eggs", 4);
    h.key_press(Key::Tab);
    h.run_steps(4);
    assert_eq!(outline(&h), [("Groceries".into(), 0), ("miklk".into(), 1), ("eggs".into(), 1)]);
    shot(&mut h, "indent-tab");

    // ⇧Tab takes it back out.
    h.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
    h.run_steps(4);
    assert_eq!(outline(&h), [("Groceries".into(), 0), ("miklk".into(), 1), ("eggs".into(), 0)]);
    assert_eq!(caret(&h), Some(("eggs".into(), 4)));

    // The same with the block selected rather than typed in.
    h.ctx.memory_mut(|m| m.stop_text_input());
    h.run_steps(2);
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        ed.caret = None;
        ed.selected = vec![ed.rows.iter().find(|r| r.block.text.as_str() == "eggs").unwrap().block.id.clone()];
    }
    h.run_steps(2);
    h.key_press(Key::Tab);
    h.run_steps(4);
    assert_eq!(outline(&h)[2], ("eggs".into(), 1));
    h.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
    h.run_steps(4);
    assert_eq!(outline(&h)[2], ("eggs".into(), 0), "⇧Tab takes it out, not further in");

    // Blocks inside a list item start where its text does, a level further in each time.
    h.state_mut().state.editor.as_mut().unwrap().selected.clear();
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        let after = ed.rows.last().map(|r| r.block.id.clone());
        let item = |kind, text: &str, inside: &str| NewBlock::new(kind).with_text(RichText::plain(text)).with_children(vec![NewBlock::paragraph(RichText::plain(inside))]);
        let blocks = vec![
            NewBlock::new(BlockType::Bullet).with_text(RichText::plain("Fruit")).with_children(vec![
                NewBlock::paragraph(RichText::plain("in season")),
                NewBlock::new(BlockType::Bullet).with_text(RichText::plain("apples")).with_children(vec![NewBlock::paragraph(RichText::plain("crisp"))]),
            ]),
            item(BlockType::Numbered, "Wash", "under cold water"),
            item(BlockType::Todo, "Buy", "from the market"),
        ];
        ed.cmds.push(Cmd::InsertAfter { after, blocks, focus: false });
    }
    h.run_steps(5);
    shot(&mut h, "indent-lists");
    for (item, inside) in [("Fruit", "in season"), ("apples", "crisp"), ("Wash", "under cold water"), ("Buy", "from the market")] {
        assert!((text_x(&h, inside) - text_x(&h, item)).abs() < 0.5, "{inside:?} lines up with {item:?}: {} vs {}", text_x(&h, inside), text_x(&h, item));
    }
    let step = text_x(&h, "Fruit") - text_x(&h, "Groceries");
    assert!((text_x(&h, "apples") - text_x(&h, "Fruit") - step).abs() < 0.5, "the same step each level");
    assert!((text_x(&h, "miklk") - text_x(&h, "Groceries") - step).abs() < 0.5, "under a paragraph too");

    // Tab as often as wanted: each press one step further in, ⇧Tab one step back.
    caret_in(&mut h, "eggs", 0);
    let depth = |h: &Harness<'_, NotesApp>| outline(h).iter().find(|(t, _)| t == "eggs").unwrap().1;
    for want in 1..=4 {
        h.key_press(Key::Tab);
        h.run_steps(4);
        assert_eq!(depth(&h), want);
        assert!((text_x(&h, "eggs") - text_x(&h, "Groceries") - step * want as f32).abs() < 0.5, "{want} steps in");
    }
    assert_eq!(caret(&h), Some(("eggs".into(), 0)), "still typing in it");
    shot(&mut h, "indent-many");
    for want in (0..4).rev() {
        h.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
        h.run_steps(4);
        assert_eq!(depth(&h), want);
    }
    h.state_mut().state.shutdown();
}
