//! Resizing an image block: the handle on the picture's right edge follows the pointer as it's
//! dragged (the picture with it, larger than its own size if need be), the width is kept when it's
//! let go, and a double-click on the handle gives the picture its own size again. What's drawn is
//! measured on the rendered window. Saves a screenshot of a drag.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Pos2, pos2};
use egui_kittest::Harness;
use note_app::NotesApp;
use note_app::app::State;
use note_app::editor::Cmd;
use note_core::doc::{BlockProps, BlockType, NewBlock};

fn wait(h: &mut Harness<'_, NotesApp>, what: &str, cond: impl Fn(&State) -> bool) {
    let start = Instant::now();
    while !cond(&h.state().state) {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
        assert!(start.elapsed() < Duration::from_secs(30), "timed out waiting for {what}");
    }
    h.run_steps(3);
}

fn width_of(st: &State, id: &str) -> f32 {
    st.editor.as_ref().unwrap().rows.iter().find(|r| r.block.id == id).expect("the image").block.props.width
}

fn row_top_left(h: &Harness<'_, NotesApp>, id: &str) -> Pos2 {
    h.state().state.editor.as_ref().unwrap().row_rects.iter().find(|(i, _)| i == id).expect("the image's row").1.left_top()
}

/// The red picture as drawn, a few points below the top of its row: its left and right edges.
fn drawn(h: &mut Harness<'_, NotesApp>, id: &str) -> (f32, f32) {
    red_span(h, id).expect("the picture is drawn")
}

/// Where the red picture is drawn across its row, if it is yet (it's decoded in the background).
fn red_span(h: &mut Harness<'_, NotesApp>, id: &str) -> Option<(f32, f32)> {
    let top = row_top_left(h, id);
    let ppp = h.ctx.pixels_per_point();
    let shot = h.render().expect("render");
    let y = ((top.y + 12.0) * ppp) as u32;
    let red: Vec<u32> = (0..shot.width()).filter(|&x| {
        let [r, g, b, _] = shot.get_pixel(x, y).0;
        r > 150 && g < 110 && b < 110
    }).collect();
    let (first, last) = (*red.first()?, *red.last()?);
    Some((first as f32 / ppp, (last + 1) as f32 / ppp))
}

fn pointer(h: &mut Harness<'_, NotesApp>, pos: Pos2, pressed: Option<bool>) {
    h.event(egui::Event::PointerMoved(pos));
    if let Some(pressed) = pressed {
        h.event(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() });
    }
    h.run_steps(2);
}

/// The handle: the pointer over the picture brings it out, at the middle of its right edge.
fn handle(h: &mut Harness<'_, NotesApp>, id: &str) -> Pos2 {
    let (left, right) = drawn(h, id);
    let top = row_top_left(h, id);
    let height = h.state().state.editor.as_ref().unwrap().row_rects.iter().find(|(i, _)| i == id).unwrap().1.height();
    let mid = top.y + height.min((right - left) * 2.0 / 3.0) / 2.0;
    pointer(h, pos2((left + right) / 2.0, mid), None);
    pos2(right - 7.0, mid)
}

/// Presses on the handle and moves to `to_x` in steps, still held.
fn drag_to(h: &mut Harness<'_, NotesApp>, id: &str, to_x: f32) -> Pos2 {
    let from = handle(h, id);
    pointer(h, from, Some(true));
    let steps = 8;
    for s in 1..=steps {
        pointer(h, pos2(from.x + (to_x - from.x) * s as f32 / steps as f32, from.y), None);
    }
    pos2(to_x, from.y)
}

#[test]
fn resizing_an_image_block() {
    let home = tempfile::tempdir().unwrap();
    let vault = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    // Frames a 60th of a second apart (not kittest's quarter of a second), so two clicks make a double-click.
    let mut h = Harness::builder().with_size([1100.0, 720.0]).with_step_dt(1.0 / 60.0).with_theme(egui::Theme::Dark).build_eframe(|cc| NotesApp::new(cc));
    h.state_mut().state.open_vault(vault.path().join("Notes")).expect("vault");
    wait(&mut h, "the page", |st| st.editor.as_ref().is_some_and(|e| e.synced));
    h.state_mut().state.create_page(None, true);
    wait(&mut h, "a new page", |st| st.editor.as_ref().is_some_and(|e| e.synced && e.rows.len() == 1));
    let page = h.state().state.editor.as_ref().unwrap().page_id;

    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(300, 200, image::Rgba([200, 60, 60, 255])).write_to(&mut png, image::ImageFormat::Png).unwrap();
    let api = h.state().state.net.api.clone();
    let asset: note_core::api::Asset = h.state().state.net.rt.block_on(api.upload(&format!("/api/pages/{page}/assets"), "red.png", "image/png", png.into_inner())).expect("upload");
    let ed = h.state_mut().state.editor.as_mut().unwrap();
    let after = ed.rows.last().map(|r| r.block.id.clone());
    ed.cmds.push(Cmd::InsertAfter { after, blocks: vec![NewBlock::new(BlockType::Image).with_props(BlockProps { asset: asset.id.to_string(), ..Default::default() })], focus: false });
    h.run_steps(4);
    let image = h.state().state.editor.as_ref().unwrap().rows.iter().find(|r| r.block.kind == BlockType::Image).expect("the image").block.id.clone();
    h.state_mut().state.ui.focus_title = None;
    h.ctx.memory_mut(|m| m.stop_text_input());
    let drawn_id = image.clone();
    wait(&mut h, "the picture drawn", move |st| st.editor.as_ref().unwrap().row_rects.iter().any(|(id, r)| *id == drawn_id && r.height() > 80.0));
    // Its pixels too: the picture is decoded off the UI thread, later when the computer is busy.
    let start = std::time::Instant::now();
    while red_span(&mut h, &image).is_none() {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(start.elapsed() < std::time::Duration::from_secs(30), "the picture is never painted");
    }
    h.run_steps(10);

    // Its own size to begin with.
    let (left, right) = drawn(&mut h, &image);
    assert!((right - left - 300.0).abs() <= 2.0, "drawn {} wide", right - left);
    assert_eq!(width_of(&h.state().state, &image), 0.0);

    // Dragged wider than the picture itself: it follows the pointer before it's let go.
    let at = drag_to(&mut h, &image, left + 460.0);
    let (l, r) = drawn(&mut h, &image);
    assert!((r - l - 460.0).abs() <= 3.0, "while dragging, drawn {} wide", r - l);
    assert_eq!(width_of(&h.state().state, &image), 0.0, "not saved until it's let go");
    let dir = std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("resize-image"));
    std::fs::create_dir_all(&dir).unwrap();
    let shot = dir.join("resize-image-drag.png");
    h.render().expect("render").save(&shot).unwrap();
    println!("screenshot: {}", shot.display());
    pointer(&mut h, at, Some(false));
    h.run_steps(4);
    let wide = width_of(&h.state().state, &image);
    assert!(wide > 0.0 && wide < 1.0, "a fraction of the column: {wide}");
    let column = 460.0 / wide;
    let (l, r) = drawn(&mut h, &image);
    assert!((r - l - 460.0).abs() <= 3.0, "kept at {} wide after letting go", r - l);

    // Narrower; past the column's edge it stops at the column.
    let at = drag_to(&mut h, &image, left + 150.0);
    pointer(&mut h, at, Some(false));
    h.run_steps(4);
    let (l, r) = drawn(&mut h, &image);
    assert!((r - l - 150.0).abs() <= 3.0, "drawn {} wide", r - l);
    assert!((width_of(&h.state().state, &image) * column - 150.0).abs() <= 3.0);
    let at = drag_to(&mut h, &image, left + column + 200.0);
    pointer(&mut h, at, Some(false));
    h.run_steps(4);
    assert_eq!(width_of(&h.state().state, &image), 1.0);
    let (l, r) = drawn(&mut h, &image);
    assert!((r - l - column).abs() <= 3.0, "the column's width, {column}: drawn {}", r - l);

    // A double-click on the handle: its own size again.
    let at = handle(&mut h, &image);
    for pressed in [true, false, true, false] {
        pointer(&mut h, at, Some(pressed));
    }
    h.run_steps(4);
    assert_eq!(width_of(&h.state().state, &image), 0.0);
    let (l, r) = drawn(&mut h, &image);
    assert!((r - l - 300.0).abs() <= 2.0, "its own size again: drawn {} wide", r - l);
}
