//! Dragging blocks by their handle, one or a box selection of several, with the pointer
//! leaving the row before the drag starts; selected blocks dragged by their text too, and a
//! click on that text putting the caret there; clicking a divider selects it:
//! `cargo test -p note-app --test drag`.

use std::time::{Duration, Instant};

use egui::{Key, Pos2, PointerButton, pos2};
use egui_kittest::Harness;
use note_app::NotesApp;
use note_app::app::State;
use note_app::editor::Cmd;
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

fn texts(h: &Harness<'_, NotesApp>) -> Vec<String> {
    h.state().state.editor.as_ref().unwrap().rows.iter().map(|r| r.block.text.as_str().to_owned()).filter(|t| !t.is_empty()).collect()
}

fn rect_of(h: &Harness<'_, NotesApp>, text: &str) -> egui::Rect {
    let ed = h.state().state.editor.as_ref().unwrap();
    let id = ed.rows.iter().find(|r| r.block.text.as_str() == text).unwrap().block.id.clone();
    ed.row_rects.iter().find(|(i, _)| *i == id).unwrap().1
}

fn move_to(h: &mut Harness<'_, NotesApp>, p: Pos2) {
    h.event(egui::Event::PointerMoved(p));
    h.run_steps(2);
}

fn button(h: &mut Harness<'_, NotesApp>, pos: Pos2, pressed: bool) {
    h.event(egui::Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() });
    h.run_steps(2);
}

/// Presses at `from` and moves to `to` in a few big steps (a quick drag), then lets go.
fn drag(h: &mut Harness<'_, NotesApp>, from: Pos2, to: Pos2) {
    move_to(h, from);
    button(h, from, true);
    for k in 1..=4 {
        move_to(h, from + (to - from) * (k as f32 / 4.0));
    }
    button(h, to, false);
    h.run_steps(3);
}

/// Grabs the handle of the block showing `text` and drops below the block showing `below`.
fn drag_by_handle(h: &mut Harness<'_, NotesApp>, text: &str, below: &str) {
    let row = rect_of(h, text);
    move_to(h, row.center());
    let target = rect_of(h, below);
    drag(h, pos2(row.left() - 18.0, row.top() + 12.0), pos2(target.left() + 10.0, target.bottom() - 3.0));
}

#[test]
fn blocks_move_by_their_handle_and_a_click_selects_a_divider() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    let mut h = Harness::builder().with_size([1100.0, 800.0]).build_eframe(|cc| NotesApp::new(cc));
    {
        let st = &mut h.state_mut().state;
        st.prefs.local_port = 0;
        st.start_local().expect("local server");
        let api = st.net.api.clone();
        let req = SignupRequest { email: "kim@example.com".into(), password: "correct horse".into(), name: "Kim".into() };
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
        let mut blocks: Vec<NewBlock> = ["one", "two", "three", "four"].iter().map(|t| NewBlock::paragraph(RichText::plain(t))).collect();
        blocks.push(NewBlock::new(BlockType::Divider));
        ed.cmds.push(Cmd::InsertAfter { after, blocks, focus: false });
    }
    h.run_steps(5);
    h.state_mut().state.ui.focus_title = None;
    h.ctx.memory_mut(|m| m.stop_text_input());
    h.run_steps(3);

    // One block, dragged quickly: the pointer is past its row before the drag starts.
    drag_by_handle(&mut h, "one", "four");
    assert_eq!(texts(&h), ["two", "three", "four", "one"]);

    // Box-select "two" and "three" from the space to the right of the column, then drag them together.
    let (two, three) = (rect_of(&h, "two"), rect_of(&h, "three"));
    drag(&mut h, pos2(two.right() + 20.0, two.top() - 4.0), pos2(two.right() - 40.0, three.center().y));
    assert_eq!(h.state().state.editor.as_ref().unwrap().selected.len(), 2);
    drag_by_handle(&mut h, "two", "one");
    assert_eq!(texts(&h), ["four", "one", "two", "three"]);
    assert_eq!(h.state().state.editor.as_ref().unwrap().selected.len(), 2, "the moved blocks stay selected");

    // Selected blocks also move when dragged by their text, not only by the handle.
    let (three, four) = (rect_of(&h, "three"), rect_of(&h, "four"));
    drag(&mut h, pos2(three.left() + 12.0, three.center().y), pos2(four.left() + 10.0, four.top() + 3.0));
    assert_eq!(texts(&h), ["two", "three", "four", "one"]);
    let ed = h.state().state.editor.as_ref().unwrap();
    assert_eq!((ed.selected.len(), ed.caret.is_none()), (2, true), "still selected, no text selection");
    // Only by what they show: a drag from the empty space beside a selected block selects
    // (text, from it down to "four") instead of moving it.
    let (two, four) = (rect_of(&h, "two"), rect_of(&h, "four"));
    drag(&mut h, pos2(two.left() + 200.0, two.center().y), pos2(four.left() + 200.0, four.center().y));
    assert_eq!(texts(&h), ["two", "three", "four", "one"], "nothing moved");
    let ed = h.state().state.editor.as_ref().unwrap();
    let ids: Vec<String> = ["two", "three", "four"].iter().map(|t| ed.rows.iter().find(|r| r.block.text.as_str() == *t).unwrap().block.id.clone()).collect();
    assert_eq!(ed.text_span.as_ref().map(|s| (s.anchor.clone(), s.head.clone())), Some(((ids[0].clone(), 3), (ids[2].clone(), 4))), "text from the end of two to the end of four");
    h.state_mut().state.editor.as_mut().unwrap().selected = ids;
    h.run_steps(2);
    // A click on the text of a selected block ends the block selection and puts the caret there.
    let id = h.state().state.editor.as_ref().unwrap().rows.iter().find(|r| r.block.text.as_str() == "three").unwrap().block.id.clone();
    let (galley, origin) = h.state().state.editor.as_ref().unwrap().galleys[&TextTarget::block(&id)].clone();
    let spot = galley.pos_from_cursor(egui::text::CCursor::new(2)).translate(origin.to_vec2()).center();
    move_to(&mut h, spot);
    button(&mut h, spot, true);
    button(&mut h, spot, false);
    h.run_steps(3);
    let ed = h.state().state.editor.as_ref().unwrap();
    assert!(ed.selected.is_empty(), "no blocks selected");
    assert_eq!(ed.caret.as_ref().map(|(t, a, b)| (t.block.clone(), *a, *b)), Some((id, 2, 2)), "the caret where it was clicked");
    h.event(egui::Event::Text("x".into()));
    h.run_steps(3);
    assert_eq!(texts(&h), ["two", "thxree", "four", "one"]);
    h.key_press(Key::Backspace);
    h.run_steps(3);
    assert_eq!(texts(&h), ["two", "three", "four", "one"]);
    // Once they are not selected, a drag over text selects text again.
    h.state_mut().state.editor.as_mut().unwrap().selected.clear();
    h.run_steps(2);
    let one = rect_of(&h, "one");
    drag(&mut h, pos2(one.left() + 1.0, one.center().y), pos2(one.left() + 30.0, one.center().y));
    assert_eq!(texts(&h), ["two", "three", "four", "one"]);
    assert!(h.state().state.editor.as_ref().unwrap().caret.as_ref().is_some_and(|(_, a, b)| a != b), "a text selection");
    h.ctx.memory_mut(|m| m.stop_text_input());
    h.run_steps(2);

    // A click on a divider selects it; ⌫ deletes it.
    let (divider, rect) = {
        let ed = h.state().state.editor.as_ref().unwrap();
        let id = ed.rows.iter().find(|r| r.block.kind == BlockType::Divider).unwrap().block.id.clone();
        let rect = ed.row_rects.iter().find(|(i, _)| *i == id).unwrap().1;
        (id, rect)
    };
    move_to(&mut h, rect.center());
    button(&mut h, rect.center(), true);
    button(&mut h, rect.center(), false);
    h.run_steps(2);
    assert_eq!(h.state().state.editor.as_ref().unwrap().selected, vec![divider]);
    h.key_press(Key::Backspace);
    h.run_steps(3);
    assert!(h.state().state.editor.as_ref().unwrap().rows.iter().all(|r| r.block.kind != BlockType::Divider));
    h.state_mut().state.shutdown();
}
