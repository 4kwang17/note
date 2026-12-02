//! ⌘Z after deleting and writing something new: each step comes back as it was, without the
//! new text and the restored text mixed up (Korean input included), on a server and in a
//! vault, and the page reads back the same: `cargo test -p note-app --test undo -- --nocapture` (screenshots
//! go to target/tmp/screens; NOTES_SCREENS=dir overrides).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::{Route, State};
use note_app::editor::{Cmd, CursorReq};
use note_core::api::{AuthResponse, Me, SignupRequest};
use note_core::doc::NewBlock;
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

/// The texts of the page's blocks, empty ones left out.
fn texts(h: &Harness<'_, NotesApp>) -> Vec<String> {
    h.state().state.editor.as_ref().unwrap().rows.iter().map(|r| r.block.text.as_str().to_owned()).filter(|t| !t.is_empty()).collect()
}

/// The rows' drawn rectangles overlap nowhere.
fn assert_apart(h: &Harness<'_, NotesApp>, when: &str) {
    let rects = &h.state().state.editor.as_ref().unwrap().row_rects;
    for w in rects.windows(2) {
        assert!(w[1].1.top() >= w[0].1.bottom() - 0.5, "{when}: rows drawn over each other: {rects:?}");
    }
}

fn type_text(h: &mut Harness<'_, NotesApp>, text: &str) {
    for c in text.chars() {
        h.event(egui::Event::Text(c.to_string()));
        h.step();
    }
    h.run_steps(2);
}

/// A pause long enough to end an undo step.
fn pause(h: &mut Harness<'_, NotesApp>) {
    std::thread::sleep(Duration::from_millis(700));
    h.run_steps(2);
}

fn undo(h: &mut Harness<'_, NotesApp>) {
    pause(h);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(4);
}

fn focus_end(h: &mut Harness<'_, NotesApp>, text: &str) {
    let ed = h.state_mut().state.editor.as_mut().unwrap();
    let id = ed.rows.iter().find(|r| r.block.text.as_str() == text).unwrap().block.id.clone();
    ed.focus(&id, CursorReq::End);
    h.run_steps(4);
}

/// A new page holding `lines`, open, with nothing focused.
fn new_page(h: &mut Harness<'_, NotesApp>, lines: &[&str]) {
    let before = h.state().state.editor.as_ref().map(|e| e.page_id);
    h.state_mut().state.create_page(None, true);
    wait(h, "a new page", |st| st.editor.as_ref().is_some_and(|e| e.synced && Some(e.page_id) != before));
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        let after = ed.rows.first().map(|r| r.block.id.clone());
        let blocks = lines.iter().map(|t| NewBlock::paragraph(RichText::plain(t))).collect();
        ed.cmds.push(Cmd::InsertAfter { after, blocks, focus: false });
    }
    h.run_steps(5);
    h.state_mut().state.ui.focus_title = None;
    h.ctx.memory_mut(|m| m.stop_text_input());
    pause(h);
}

/// Opens the page again from what the server has, and compares.
fn reopen(h: &mut Harness<'_, NotesApp>, expected: &[&str], when: &str) {
    pause(h);
    let page = h.state().state.editor.as_ref().unwrap().page_id;
    h.state_mut().state.navigate(Route::Calendar);
    h.run_steps(3);
    h.state_mut().state.open_page(page);
    wait(h, "the page again", |st| st.editor.as_ref().is_some_and(|e| e.synced && e.page_id == page));
    assert_eq!(texts(h), expected, "{when}: what the server kept");
}

fn scenario(h: &mut Harness<'_, NotesApp>, label: &str) {
    // A block deleted, then a new line written where it was.
    new_page(h, &["first paragraph", "second paragraph that goes away", "third paragraph"]);
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        let id = ed.rows.iter().find(|r| r.block.text.as_str().starts_with("second")).unwrap().block.id.clone();
        ed.selected = vec![id];
    }
    h.run_steps(2);
    h.key_press(Key::Backspace);
    h.run_steps(4);
    assert_eq!(texts(h), ["first paragraph", "third paragraph"]);
    pause(h);
    focus_end(h, "first paragraph");
    h.key_press(Key::Enter);
    h.run_steps(3);
    type_text(h, "added after the delete");
    assert_eq!(texts(h), ["first paragraph", "added after the delete", "third paragraph"]);
    shot(h, &format!("undo-{label}-0"));

    undo(h);
    assert_eq!(texts(h), ["first paragraph", "third paragraph"], "{label}: the new line goes first");
    assert_apart(h, label);
    undo(h);
    assert_eq!(texts(h), ["first paragraph", "second paragraph that goes away", "third paragraph"], "{label}: then the deleted block comes back");
    assert_apart(h, label);
    shot(h, &format!("undo-{label}-2"));
    reopen(h, &["first paragraph", "second paragraph that goes away", "third paragraph"], label);

    // Text deleted inside a block, new text typed in its place.
    new_page(h, &["hello wonderful world"]);
    focus_end(h, "hello wonderful world");
    for _ in 0.." world".len() {
        h.key_press(Key::Backspace);
        h.step();
    }
    h.run_steps(2);
    pause(h);
    type_text(h, " day");
    assert_eq!(texts(h), ["hello wonderful day"]);
    undo(h);
    assert_eq!(texts(h), ["hello wonderful"], "{label}: the new text goes first");
    undo(h);
    assert_eq!(texts(h), ["hello wonderful world"], "{label}: then the deleted text comes back");
    reopen(h, &["hello wonderful world"], label);

    // Korean through the input method: a syllable is one step however slowly it is typed, and
    // typing after an undo goes after what came back, not into it.
    new_page(h, &["안녕하세요 세계"]);
    focus_end(h, "안녕하세요 세계");
    for _ in 0..3 {
        h.key_press(Key::Backspace);
        h.step();
    }
    h.run_steps(2);
    pause(h);
    type_text(h, " ");
    compose(h, &["ㅊ", "치", "친"], true);
    compose(h, &["ㄱ", "구"], true);
    assert_eq!(texts(h), ["안녕하세요 친구"]);
    undo(h);
    assert_eq!(texts(h), ["안녕하세요"], "{label}: the new word goes at once, no pieces of it left");
    undo(h);
    assert_eq!(texts(h), ["안녕하세요 세계"], "{label}: the deleted word comes back");
    compose(h, &["ㄴ", "나"], true);
    assert_eq!(texts(h), ["안녕하세요 세계나"], "{label}: typing goes on after it");
    // ⌘Z while a syllable is still being put together.
    pause(h);
    compose(h, &["ㄷ", "다"], false);
    // The syllable is underlined, not drawn as a selection with the formatting toolbar over it.
    shot(h, &format!("undo-{label}-composing"));
    assert!(h.query_by_label(egui_material_icons::icons::ICON_FORMAT_BOLD.codepoint).is_none(), "{label}: no formatting toolbar while composing");
    assert!(!h.ctx.style_of(egui::Theme::Light).visuals.ime_composition.legacy_visuals, "{label}: composition drawn as a selection");
    undo(h);
    assert_eq!(texts(h), ["안녕하세요 세계나"]);
    compose(h, &["람"], true);
    assert_eq!(texts(h), ["안녕하세요 세계나람"], "{label}: the next syllable goes where the last one was");
    reopen(h, &["안녕하세요 세계나람"], label);
}

/// Composes a syllable through its forms, with a pause between them, and (if `done`) commits
/// the last.
fn compose(h: &mut Harness<'_, NotesApp>, forms: &[&str], done: bool) {
    for form in forms {
        h.event(egui::Event::Ime(egui::ImeEvent::Preedit { text: (*form).into(), active_range_chars: None }));
        h.step();
        pause(h);
    }
    if done {
        h.event(egui::Event::Ime(egui::ImeEvent::Commit(forms[forms.len() - 1].into())));
        h.step();
    }
    h.run_steps(2);
}

#[test]
fn undo_brings_back_what_was_deleted_without_overlap() {
    let home = tempfile::tempdir().unwrap();
    let vault = tempfile::tempdir().unwrap();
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
        let req = SignupRequest { email: "undo@example.com".into(), password: "correct horse".into(), name: "Undo".into() };
        let auth: AuthResponse = st.net.rt.block_on(api.post("/api/auth/signup", &req)).expect("signup");
        api.set_token(Some(auth.token));
        let me: Me = st.net.rt.block_on(api.get("/api/me")).expect("me");
        st.signed_in(me);
    }
    wait(&mut h, "the first page", |st| st.editor.as_ref().is_some_and(|e| e.synced));
    scenario(&mut h, "server");

    h.state_mut().state.open_vault(vault.path().join("Notes")).expect("vault");
    wait(&mut h, "the vault", |st| st.tree_loaded && st.editor.as_ref().is_some_and(|e| e.synced));
    scenario(&mut h, "vault");
    h.state_mut().state.shutdown();
}
