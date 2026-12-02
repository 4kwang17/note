//! Enter in the title splits it as it would a heading; the space between blocks belongs to
//! their texts (a click puts the caret in the nearer one, a drag selects text), while box
//! selection starts beside the column; a text selection dragged into other blocks stays a
//! text selection across them: `cargo test -p note-app --test title_gaps`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Key, Pos2, PointerButton, pos2};
use egui_kittest::Harness;
use note_app::NotesApp;
use note_app::app::State;
use note_app::editor::Cmd;
use note_core::api::{AuthResponse, Me, SignupRequest};
use note_core::doc::{NewBlock, TextTarget};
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

fn all_texts(h: &Harness<'_, NotesApp>) -> Vec<String> {
    h.state().state.editor.as_ref().unwrap().rows.iter().map(|r| r.block.text.as_str().to_owned()).collect()
}

fn id_of(h: &Harness<'_, NotesApp>, text: &str) -> String {
    h.state().state.editor.as_ref().unwrap().rows.iter().find(|r| r.block.text.as_str() == text).unwrap().block.id.clone()
}

fn rect_of(h: &Harness<'_, NotesApp>, text: &str) -> egui::Rect {
    let id = id_of(h, text);
    h.state().state.editor.as_ref().unwrap().row_rects.iter().find(|(i, _)| *i == id).unwrap().1
}

/// The caret as (block, primary, secondary).
fn caret(h: &Harness<'_, NotesApp>) -> Option<(String, usize, usize)> {
    h.state().state.editor.as_ref().unwrap().caret.as_ref().map(|(t, a, b)| (t.block.clone(), *a, *b))
}

fn title(h: &Harness<'_, NotesApp>) -> String {
    let st = &h.state().state;
    st.page(st.editor.as_ref().unwrap().page_id).unwrap().title.clone()
}

/// Where char `i` of the block showing `text` is drawn.
fn char_pos(h: &Harness<'_, NotesApp>, text: &str, i: usize) -> Pos2 {
    let (galley, origin) = h.state().state.editor.as_ref().unwrap().galleys[&TextTarget::block(&id_of(h, text))].clone();
    galley.pos_from_cursor(egui::text::CCursor::new(i)).translate(origin.to_vec2()).center()
}

/// The text selected across blocks, as (block text, char) at each end.
fn span(h: &Harness<'_, NotesApp>) -> Option<((String, usize), (String, usize))> {
    let ed = h.state().state.editor.as_ref().unwrap();
    let text = |id: &str| ed.rows.iter().find(|r| r.block.id == id).map(|r| r.block.text.as_str().to_owned()).unwrap_or_default();
    ed.text_span.as_ref().map(|s| ((text(&s.anchor.0), s.anchor.1), (text(&s.head.0), s.head.1)))
}

fn shot(h: &mut Harness<'_, NotesApp>, name: &str) {
    let dir = std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("screens"));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.png"));
    h.render().expect("render").save(&path).unwrap();
    println!("screenshot: {}", path.display());
}

fn move_to(h: &mut Harness<'_, NotesApp>, p: Pos2) {
    h.event(egui::Event::PointerMoved(p));
    h.run_steps(2);
}

fn button(h: &mut Harness<'_, NotesApp>, pos: Pos2, pressed: bool) {
    h.event(egui::Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() });
    h.run_steps(2);
}

fn click(h: &mut Harness<'_, NotesApp>, at: Pos2) {
    move_to(h, at);
    button(h, at, true);
    button(h, at, false);
    h.run_steps(3);
}

fn drag(h: &mut Harness<'_, NotesApp>, from: Pos2, to: Pos2) {
    move_to(h, from);
    button(h, from, true);
    for k in 1..=4 {
        move_to(h, from + (to - from) * (k as f32 / 4.0));
    }
    button(h, to, false);
    h.run_steps(3);
}

fn type_text(h: &mut Harness<'_, NotesApp>, text: &str) {
    h.event(egui::Event::Text(text.into()));
    h.run_steps(3);
}

/// The title focused with the caret at its end, then moved `left` characters back.
fn title_caret(h: &mut Harness<'_, NotesApp>, left: usize) {
    let id = h.state().state.editor.as_ref().unwrap().page_id;
    h.state_mut().state.ui.focus_title = Some(id);
    h.run_steps(3);
    for _ in 0..left {
        h.key_press(Key::ArrowLeft);
    }
    h.run_steps(2);
}

#[test]
fn enter_in_the_title_and_the_space_between_blocks() {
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
    let page = h.state().state.editor.as_ref().unwrap().page_id;
    h.state_mut().state.set_title(page, "Hello world".into());
    {
        // The new page's empty line, then three more.
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        let after = ed.rows.first().map(|r| r.block.id.clone());
        let blocks: Vec<NewBlock> = ["one", "two", "three"].iter().map(|t| NewBlock::paragraph(RichText::plain(t))).collect();
        ed.cmds.push(Cmd::InsertAfter { after, blocks, focus: false });
    }
    h.run_steps(5);
    h.state_mut().state.ui.focus_title = None;
    h.ctx.memory_mut(|m| m.stop_text_input());
    h.run_steps(3);
    assert_eq!(all_texts(&h), ["", "one", "two", "three"]);

    // Enter at the end of the title, with an empty first line: the caret goes into it.
    title_caret(&mut h, 0);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(all_texts(&h), ["", "one", "two", "three"], "no second empty line");
    type_text(&mut h, "zero");
    assert_eq!(all_texts(&h), ["zero", "one", "two", "three"]);

    // With text on the first line, Enter at the end of the title starts a new line above it.
    title_caret(&mut h, 0);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(all_texts(&h), ["", "zero", "one", "two", "three"], "a new first line");
    assert_eq!(caret(&h).map(|c| (c.1, c.2)), Some((0, 0)));
    assert_eq!(caret(&h).map(|c| c.0), h.state().state.editor.as_ref().unwrap().rows.first().map(|r| r.block.id.clone()), "the caret on it");
    type_text(&mut h, "new");
    assert_eq!(all_texts(&h), ["new", "zero", "one", "two", "three"]);
    assert_eq!(title(&h), "Hello world", "the title as it was");

    // In the middle of the title, Enter splits it: what follows the caret starts the body.
    title_caret(&mut h, 5);
    h.key_press(Key::Enter);
    h.run_steps(5);
    assert_eq!(title(&h), "Hello ");
    assert_eq!(all_texts(&h), ["world", "new", "zero", "one", "two", "three"]);
    assert_eq!(caret(&h), Some((id_of(&h, "world"), 0, 0)), "the caret before the moved text");
    h.ctx.memory_mut(|m| m.stop_text_input());
    h.run_steps(3);

    // A click in the space between "one" and "two" puts the caret in the nearer text.
    let (one, two, three) = (rect_of(&h, "one"), rect_of(&h, "two"), rect_of(&h, "three"));
    assert!(two.top() - one.bottom() >= 2.0, "there is space between blocks");
    click(&mut h, pos2(one.left() + 300.0, two.top() - 0.5));
    assert_eq!(caret(&h).map(|c| c.0), Some(id_of(&h, "two")));
    assert!(h.state().state.editor.as_ref().unwrap().selected.is_empty());
    h.ctx.memory_mut(|m| m.stop_text_input());
    h.run_steps(3);

    // A drag from there along the row selects text, not the block.
    drag(&mut h, pos2(two.left() + 1.0, two.top() - 0.5), pos2(two.left() + 300.0, two.center().y));
    let ed = h.state().state.editor.as_ref().unwrap();
    assert!(ed.selected.is_empty(), "no block selected: {:?}", ed.selected);
    assert_eq!(caret(&h), Some((id_of(&h, "two"), 3, 0)), "\"two\" selected as text");
    h.ctx.memory_mut(|m| m.stop_text_input());
    h.run_steps(3);

    // Dragged on into the next block, it stays a text selection, now across the two.
    let to = char_pos(&h, "three", 2);
    drag(&mut h, pos2(two.left() + 1.0, two.top() - 0.5), to);
    let ed = h.state().state.editor.as_ref().unwrap();
    assert!(ed.selected.is_empty(), "no block selected: {:?}", ed.selected);
    assert_eq!(span(&h), Some((("two".into(), 0), ("three".into(), 2))));
    // A click beside the column ends it.
    click(&mut h, pos2(two.right() + 20.0, three.bottom() + 100.0));
    assert_eq!(span(&h), None);

    // Box selection starts beside the column: from the right of "two" down to "three".
    drag(&mut h, pos2(two.right() + 20.0, two.top() - 0.5), pos2(two.right() - 40.0, three.center().y));
    let ed = h.state().state.editor.as_ref().unwrap();
    assert_eq!(ed.selected, [id_of(&h, "two"), id_of(&h, "three")]);
    assert!(ed.caret.is_none());
    click(&mut h, pos2(two.right() + 20.0, three.bottom() + 100.0));

    // A text selection dragged on from "o|ne" into "th|ree" (and held there) covers "two"
    // whole, and stays text.
    let (from, to) = (char_pos(&h, "one", 1), char_pos(&h, "three", 2));
    move_to(&mut h, from);
    button(&mut h, from, true);
    for k in 1..=4 {
        move_to(&mut h, from + (to - from) * (k as f32 / 4.0));
    }
    shot(&mut h, "text-across-blocks");
    let ed = h.state().state.editor.as_ref().unwrap();
    assert!(ed.selected.is_empty(), "no block selected");
    assert_eq!(span(&h), Some((("one".into(), 1), ("three".into(), 2))));
    // Back up into the line it started in and let go there: an ordinary text selection.
    let back = char_pos(&h, "one", 3);
    move_to(&mut h, back);
    button(&mut h, back, false);
    h.run_steps(3);
    assert_eq!(span(&h), None);
    assert_eq!(caret(&h), Some((id_of(&h, "one"), 3, 1)), "\"ne\" selected in its own line");
    h.ctx.memory_mut(|m| m.stop_text_input());
    h.run_steps(3);

    // Once more down into "three"; typing replaces it all, joining the two ends.
    let (from, to) = (char_pos(&h, "one", 1), char_pos(&h, "three", 2));
    drag(&mut h, from, to);
    assert_eq!(span(&h), Some((("one".into(), 1), ("three".into(), 2))));
    shot(&mut h, "text-across-blocks-let-go");
    type_text(&mut h, "X");
    assert_eq!(all_texts(&h), ["world", "new", "zero", "oXree"]);
    assert_eq!(caret(&h), Some((id_of(&h, "oXree"), 2, 2)), "the caret after what was typed");
    h.ctx.memory_mut(|m| m.stop_text_input());
    h.run_steps(3);

    // Dragged upwards, ⌫ deletes it: from "ze|ro" up to "n|ew". (After a pause, so that it
    // is an undo step of its own.)
    std::thread::sleep(Duration::from_millis(700));
    let (from, to) = (char_pos(&h, "zero", 2), char_pos(&h, "new", 1));
    drag(&mut h, from, to);
    assert_eq!(span(&h), Some((("zero".into(), 2), ("new".into(), 1))));
    h.key_press(Key::Backspace);
    h.run_steps(3);
    assert_eq!(all_texts(&h), ["world", "nro", "oXree"]);
    assert_eq!(caret(&h), Some((id_of(&h, "nro"), 1, 1)));
    // ⌘Z brings it back.
    h.ctx.memory_mut(|m| m.stop_text_input());
    std::thread::sleep(Duration::from_millis(700));
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::Z);
    h.run_steps(3);
    assert_eq!(all_texts(&h), ["world", "new", "zero", "oXree"]);
}
