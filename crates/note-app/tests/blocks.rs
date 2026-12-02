//! Backspace deletes blocks, pasted sub-page blocks show copies that outlive the original, a
//! page opened again shows at once, a page block opens its page from anywhere on its row
//! (selected or not), and a picture shows at its size:
//! `cargo test -p note-app --test blocks`.

use std::time::{Duration, Instant};

use egui::Key;
use egui_kittest::Harness;
use note_app::NotesApp;
use note_app::app::State;
use note_app::editor::{Cmd, CursorReq};
use note_core::api::{AuthResponse, Id, Me, SignupRequest};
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

/// The pages the open body's sub-page blocks show, in order.
fn subpages(st: &State) -> Vec<Id> {
    st.editor.as_ref().unwrap().rows.iter().filter(|r| r.block.kind == BlockType::Subpage).filter_map(|r| r.block.props.page.parse().ok()).collect()
}

fn block_id(st: &State, text: &str) -> String {
    st.editor.as_ref().unwrap().rows.iter().find(|r| r.block.kind == BlockType::Paragraph && r.block.text.as_str() == text).unwrap().block.id.clone()
}

fn trashed(st: &State, id: Id) -> bool {
    st.pages.get(&id).is_some_and(|p| p.deleted_at.is_some())
}

fn focus(h: &mut Harness<'_, NotesApp>, block: &str) {
    h.state_mut().state.editor.as_mut().unwrap().focus(block, CursorReq::Start);
    h.run_steps(3);
}

#[test]
fn backspace_copy_paste_and_reopening() {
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
    let parent = h.state().state.editor.as_ref().unwrap().page_id;
    for _ in 0..2 {
        h.state_mut().state.create_page(Some(parent), false);
    }
    wait(&mut h, "two sub-page blocks", |st| subpages(st).len() == 2);
    let kids = subpages(&h.state().state);
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        let after = ed.rows.iter().find(|r| r.block.kind == BlockType::Subpage).map(|r| r.block.id.clone());
        ed.cmds.push(Cmd::InsertAfter { after, blocks: vec![NewBlock::paragraph(RichText::plain("below")), NewBlock::new(BlockType::Divider), NewBlock::paragraph(RichText::plain("end"))], focus: false });
    }
    h.run_steps(3);

    // Backspace at the start of the text below a sub-page block selects the block; again
    // deletes it, and its page goes to the trash.
    let below = block_id(&h.state().state, "below");
    focus(&mut h, &below);
    h.key_press(Key::Backspace);
    h.run_steps(3);
    let ed = h.state().state.editor.as_ref().unwrap();
    assert_eq!(ed.selected.len(), 1, "the block above is selected");
    assert!(h.ctx.memory(|m| m.focused().is_none()), "the text gave up the keyboard");
    h.key_press(Key::Backspace);
    wait(&mut h, "the first sub-page in the trash", |st| subpages(st) == kids[1..] && trashed(st, kids[0]));
    // The same for a divider.
    let end = block_id(&h.state().state, "end");
    focus(&mut h, &end);
    h.key_press(Key::Backspace);
    h.run_steps(3);
    h.key_press(Key::Backspace);
    h.run_steps(3);
    assert!(h.state().state.editor.as_ref().unwrap().rows.iter().all(|r| r.block.kind != BlockType::Divider), "the divider is gone");

    // Copy the other sub-page block and paste it: the pasted block shows a copy of the page.
    let original = kids[1];
    let md = {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        ed.selected = ed.rows.iter().filter(|r| r.block.kind == BlockType::Subpage).map(|r| r.block.id.clone()).collect();
        ed.selection_markdown()
    };
    let end = block_id(&h.state().state, "end");
    focus(&mut h, &end);
    h.event(egui::Event::Paste(format!("{md}\nafter the paste")));
    let pasted = |st: &State| subpages(st).into_iter().find(|p| *p != original);
    wait(&mut h, "the copy", |st| subpages(st).len() == 2 && pasted(st).is_some_and(|p| st.pages.contains_key(&p)));
    let copy = pasted(&h.state().state).unwrap();
    assert_eq!(h.state().state.pages[&copy].parent_id, Some(parent));
    // Deleting the original leaves the copy.
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        ed.selected = ed.rows.iter().filter(|r| r.block.props.page == original.to_string()).map(|r| r.block.id.clone()).collect();
    }
    h.ctx.memory_mut(|m| m.stop_text_input());
    h.run_steps(2);
    h.key_press(Key::Backspace);
    wait(&mut h, "the original in the trash", |st| trashed(st, original) && subpages(st) == vec![copy]);
    h.state_mut().state.load_tree(false);
    h.run_steps(20);
    assert!(!trashed(&h.state().state, copy), "the copy stays");

    // Back on the parent from the copy: the page shows at once, before the server answers.
    h.state_mut().state.open_page(copy);
    wait(&mut h, "the copy open", |st| st.editor.as_ref().is_some_and(|e| e.page_id == copy && e.synced));
    h.state_mut().state.open_page(parent);
    h.step();
    let st = &h.state().state;
    let ed = st.editor.as_ref().unwrap();
    assert!(ed.synced || ed.preview, "the parent shows from the copy kept when it closed");
    assert_eq!(subpages(st), vec![copy]);
    assert_eq!(st.ancestors(copy).iter().map(|c| c.id).collect::<Vec<_>>(), vec![parent], "breadcrumbs come from the tree");
    wait(&mut h, "the parent synced", |st| st.editor.as_ref().is_some_and(|e| e.synced && !e.preview));
    assert_eq!(subpages(&h.state().state), vec![copy]);

    // A selected page block still opens its page when clicked.
    let rect = {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        let id = ed.rows.iter().find(|r| r.block.kind == BlockType::Subpage).unwrap().block.id.clone();
        ed.selected = vec![id.clone()];
        ed.row_rects.iter().find(|(i, _)| *i == id).unwrap().1
    };
    h.run_steps(2);
    let spot = egui::pos2(rect.left() + 40.0, rect.center().y);
    h.event(egui::Event::PointerMoved(spot));
    h.run_steps(2);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton { pos: spot, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() });
        h.run_steps(2);
    }
    wait(&mut h, "the copy opened by its selected block", |st| st.editor.as_ref().is_some_and(|e| e.page_id == copy));
    h.state_mut().state.open_page(parent);
    wait(&mut h, "the parent again", |st| st.editor.as_ref().is_some_and(|e| e.page_id == parent && e.synced && !e.preview));

    // Not selected: anywhere on its row opens it, far right of its title too.
    let rect = {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        ed.selected.clear();
        let id = ed.rows.iter().find(|r| r.block.kind == BlockType::Subpage).unwrap().block.id.clone();
        ed.row_rects.iter().find(|(i, _)| *i == id).unwrap().1
    };
    h.run_steps(2);
    let spot = egui::pos2(rect.right() - 30.0, rect.center().y);
    h.event(egui::Event::PointerMoved(spot));
    h.run_steps(2);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton { pos: spot, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() });
        h.run_steps(2);
    }
    wait(&mut h, "the copy opened from the end of its row", |st| st.editor.as_ref().is_some_and(|e| e.page_id == copy));
    h.state_mut().state.open_page(parent);
    wait(&mut h, "the parent once more", |st| st.editor.as_ref().is_some_and(|e| e.page_id == parent && e.synced && !e.preview));

    // A picture 400 × 240 pixels: as big as it is (a row is only a line high, and the
    // picture used to be fitted into that).
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(400, 240, image::Rgba([200, 60, 60, 255])).write_to(&mut png, image::ImageFormat::Png).unwrap();
    let api = h.state().state.net.api.clone();
    let asset: note_core::api::Asset = h.state().state.net.rt.block_on(api.upload(&format!("/api/pages/{parent}/assets"), "red.png", "image/png", png.into_inner())).expect("upload");
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        let block = NewBlock::new(BlockType::Image).with_props(note_core::doc::BlockProps { asset: asset.id.to_string(), ..Default::default() });
        ed.cmds.push(Cmd::InsertAfter { after: None, blocks: vec![block], focus: false });
    }
    let image_height = |st: &State| {
        let ed = st.editor.as_ref().unwrap();
        let id = ed.rows.iter().find(|r| r.block.kind == BlockType::Image).map(|r| r.block.id.clone());
        ed.row_rects.iter().find(|(i, _)| Some(i) == id.as_ref()).map_or(0.0, |(_, r)| r.height())
    };
    wait(&mut h, "the picture drawn", |st| image_height(st) > 200.0);
    h.state_mut().state.shutdown();
}
