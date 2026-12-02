//! Copying an image block's picture: ⌘C on a selected image, the right-click menu and the
//! block menu's Copy image ask egui to put it on the clipboard (no real clipboard here: the test reads what egui was
//! told), other selections stay Markdown, and pasting the same picture in Notes brings the
//! block back rather than uploading it again. Saves a screenshot of the menu.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Color32, ColorImage, OutputCommand};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::State;
use note_app::editor::{Cmd, CursorReq};
use note_core::api::Access;
use note_core::doc::{Block, BlockProps, BlockType, NewBlock, TextTarget};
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

/// What the app asked of the clipboard over a few frames.
fn commands(h: &mut Harness<'_, NotesApp>) -> Vec<OutputCommand> {
    let mut all = Vec::new();
    for _ in 0..5 {
        h.step();
        all.extend(h.output().platform_output.commands.iter().cloned());
    }
    all
}

fn copied_image(commands: &[OutputCommand]) -> Option<&ColorImage> {
    commands.iter().find_map(|c| if let OutputCommand::CopyImage(image) = c { Some(image) } else { None })
}

fn copied_text(commands: &[OutputCommand]) -> Option<&str> {
    commands.iter().find_map(|c| if let OutputCommand::CopyText(text) = c { Some(text.as_str()) } else { None })
}

/// ⌘C with these blocks selected.
fn copy(h: &mut Harness<'_, NotesApp>, ids: &[&str]) -> Vec<OutputCommand> {
    h.state_mut().state.editor.as_mut().unwrap().selected = ids.iter().map(|s| s.to_string()).collect();
    h.event(egui::Event::Copy);
    commands(h)
}

fn open_menu(h: &mut Harness<'_, NotesApp>, id: &str) {
    let ed = h.state_mut().state.editor.as_mut().unwrap();
    ed.selected = vec![id.to_owned()];
    ed.menu_for = Some(id.to_owned());
    h.run_steps(4);
}

fn close_menu(h: &mut Harness<'_, NotesApp>) {
    h.state_mut().state.editor.as_mut().unwrap().menu_for = None;
    h.run_steps(3);
}

/// A real click on the block's picture, as the pointer does it.
fn click_picture(h: &mut Harness<'_, NotesApp>, id: &str, button: egui::PointerButton) {
    let rect = h.state().state.editor.as_ref().unwrap().row_rects.iter().find(|(i, _)| i == id).expect("the block's row").1;
    let pos = rect.left_top() + egui::vec2(60.0, 60.0);
    h.event(egui::Event::PointerMoved(pos));
    h.run_steps(2);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton { pos, button, pressed, modifiers: Default::default() });
        h.run_steps(2);
    }
    h.run_steps(2);
}

fn images(st: &State) -> Vec<Block> {
    st.editor.as_ref().unwrap().rows.iter().filter(|r| r.block.kind == BlockType::Image).map(|r| r.block.clone()).collect()
}

fn insert(h: &mut Harness<'_, NotesApp>, block: NewBlock) -> String {
    let before: Vec<String> = h.state().state.editor.as_ref().unwrap().rows.iter().map(|r| r.block.id.clone()).collect();
    let ed = h.state_mut().state.editor.as_mut().unwrap();
    let after = ed.rows.last().map(|r| r.block.id.clone());
    ed.cmds.push(Cmd::InsertAfter { after, blocks: vec![block], focus: false });
    h.run_steps(4);
    h.state().state.editor.as_ref().unwrap().rows.iter().map(|r| r.block.id.clone()).find(|id| !before.contains(id)).expect("the new block")
}

#[test]
fn copying_an_image_block() {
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
    let page = h.state().state.editor.as_ref().unwrap().page_id;

    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(300, 200, image::Rgba([200, 60, 60, 255])).write_to(&mut png, image::ImageFormat::Png).unwrap();
    let api = h.state().state.net.api.clone();
    let asset: note_core::api::Asset = h.state().state.net.rt.block_on(api.upload(&format!("/api/pages/{page}/assets"), "red.png", "image/png", png.into_inner())).expect("upload");
    let asset = asset.id.to_string();
    let props = BlockProps { asset: asset.clone(), caption: "A red one".into(), width: 0.5, ..Default::default() };
    let image = insert(&mut h, NewBlock::new(BlockType::Image).with_props(props));
    let text = insert(&mut h, NewBlock::paragraph(RichText::plain("Some words")));
    let empty = insert(&mut h, NewBlock::new(BlockType::Image));
    let loading = insert(&mut h, NewBlock::new(BlockType::Image).with_props(BlockProps { asset: "still-loading".into(), ..Default::default() }));
    h.state_mut().state.ui.focus_title = None;
    h.ctx.memory_mut(|m| m.stop_text_input());
    let drawn = image.clone();
    wait(&mut h, "the picture drawn", move |st| st.editor.as_ref().unwrap().row_rects.iter().any(|(id, r)| *id == drawn && r.height() > 80.0));
    h.run_steps(10);

    // ⌘C on the selected image: the picture itself, at full size.
    let out = copy(&mut h, &[&image]);
    let picture = copied_image(&out).expect("the picture on the clipboard").clone();
    assert_eq!(picture.size, [300, 200]);
    assert_eq!(picture.pixels[0], Color32::from_rgb(200, 60, 60));
    assert!(copied_text(&out).is_none(), "not its Markdown as well");

    // The way it's really done: the caret in some text, a click on the picture, then ⌘C.
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        ed.selected.clear();
        ed.cmds.push(Cmd::Focus { target: TextTarget::block(&text), at: CursorReq::End });
    }
    h.run_steps(4);
    assert!(h.ctx.memory(|m| m.focused().is_some()), "the caret is in the text");
    click_picture(&mut h, &image, egui::PointerButton::Primary);
    assert_eq!(h.state().state.editor.as_ref().unwrap().selected, vec![image.clone()], "the click selects it");
    h.event(egui::Event::Copy);
    let out = commands(&mut h);
    assert_eq!(copied_image(&out).expect("copied after a click").size, [300, 200]);

    // A right click on the picture offers it, whatever else is selected.
    h.state_mut().state.editor.as_mut().unwrap().selected = vec![text.clone()];
    h.run_steps(2);
    click_picture(&mut h, &image, egui::PointerButton::Secondary);
    let dir = std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("copy-image"));
    std::fs::create_dir_all(&dir).unwrap();
    let shot = dir.join("copy-image-right-click.png");
    h.render().expect("render").save(&shot).unwrap();
    println!("screenshot: {}", shot.display());
    h.get_by_label_contains("Copy image").click();
    let out = commands(&mut h);
    assert_eq!(copied_image(&out).expect("copied from the right-click menu").size, [300, 200]);
    assert!(h.query_by_label_contains("Copy image").is_none(), "the menu closes");

    // Anything else stays Markdown: several blocks, or a block without a picture.
    let out = copy(&mut h, &[&image, &text]);
    assert!(copied_image(&out).is_none());
    assert!(copied_text(&out).is_some_and(|t| t.contains("/api/assets/") && t.contains("Some words")), "{out:?}");
    assert!(copied_text(&copy(&mut h, &[&text])).is_some_and(|t| t.contains("Some words")));
    // A picture not there yet: its Markdown, as there's nothing to copy.
    let out = copy(&mut h, &[&loading]);
    assert!(copied_image(&out).is_none());
    assert!(copied_text(&out).is_some_and(|t| t.contains("still-loading")), "{out:?}");

    // The block menu offers it for an image with a picture, not for others.
    open_menu(&mut h, &text);
    assert!(h.query_by_label_contains("Copy image").is_none(), "not on text");
    close_menu(&mut h);
    open_menu(&mut h, &empty);
    assert!(h.query_by_label_contains("Copy image").is_none(), "not on an empty image block");
    close_menu(&mut h);
    open_menu(&mut h, &image);
    let shot = dir.join("copy-image-menu.png");
    h.render().expect("render").save(&shot).unwrap();
    println!("screenshot: {}", shot.display());
    h.get_by_label_contains("Copy image").click();
    let out = commands(&mut h);
    assert_eq!(copied_image(&out).expect("copied from the menu").size, [300, 200]);
    assert!(h.state().state.editor.as_ref().unwrap().menu_for.is_none(), "the menu closes");

    // From the menu a picture that hasn't loaded says so.
    open_menu(&mut h, &loading);
    h.get_by_label_contains("Copy image").click();
    let out = commands(&mut h);
    assert!(copied_image(&out).is_none());
    assert!(h.state().state.toasts.iter().any(|t| t.text.contains("hasn't loaded")), "the toast");

    // Pasted back in Notes it's the same block again, not a new upload.
    h.state_mut().state.editor.as_mut().unwrap().selected = vec![text.clone()];
    h.event(egui::Event::PasteImage(Arc::new(picture.clone())));
    wait(&mut h, "the pasted block", |st| images(st).iter().filter(|b| b.props.caption == "A red one").count() == 2);
    let again: Vec<Block> = images(&h.state().state).into_iter().filter(|b| b.props.caption == "A red one").collect();
    assert_eq!(again[1].props.asset, asset, "the same file");
    assert_eq!(again[1].props.width, 0.5);

    // Another picture is uploaded, its colours intact.
    h.event(egui::Event::PasteImage(Arc::new(ColorImage::filled([4, 3], Color32::from_rgb(10, 20, 200)))));
    wait(&mut h, "the uploaded picture", |st| images(st).iter().any(|b| b.props.name == "Pasted image.png"));
    let pasted = images(&h.state().state).into_iter().find(|b| b.props.name == "Pasted image.png").unwrap();
    assert_ne!(pasted.props.asset, asset);
    let (bytes, _) = h.state().state.net.rt.block_on(api.download(&format!("/api/assets/{}", pasted.props.asset))).expect("download");
    let got = image::load_from_memory(&bytes).unwrap().to_rgba8();
    assert_eq!((got.width(), got.height(), got.get_pixel(0, 0).0), (4, 3, [10, 20, 200, 255]));

    // Cut still moves the block as Markdown.
    let id = again[1].id.clone();
    h.state_mut().state.editor.as_mut().unwrap().selected = vec![id.clone()];
    h.event(egui::Event::Cut);
    let out = commands(&mut h);
    assert!(copied_image(&out).is_none());
    assert!(copied_text(&out).is_some_and(|t| t.contains(&asset)), "{out:?}");
    assert!(!h.state().state.editor.as_ref().unwrap().rows.iter().any(|r| r.block.id == id), "cut");

    // Someone who can only read the page can copy the picture too.
    h.state_mut().state.editor.as_mut().unwrap().set_access(Access::View);
    h.run_steps(3);
    let out = copy(&mut h, &[&image]);
    assert_eq!(copied_image(&out).expect("a reader's copy").size, [300, 200]);
    let out = copy(&mut h, &[&text]);
    assert!(copied_image(&out).is_none() && copied_text(&out).is_none(), "the rest of a reader's selection is as before");
    click_picture(&mut h, &image, egui::PointerButton::Secondary);
    h.get_by_label_contains("Copy image").click();
    let out = commands(&mut h);
    assert_eq!(copied_image(&out).expect("a reader's right click").size, [300, 200]);

    h.state_mut().state.shutdown();
}
