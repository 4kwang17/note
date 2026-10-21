//! The gallery after Health: the pictures and videos on one's pages as tiles, filtered by
//! kind; a picture opens large, steps to the next with →, and leads to its page:
//! `cargo test -p note-app --test gallery -- --nocapture` (screenshots go to
//! target/tmp/screens; NOTES_SCREENS=dir overrides).

use std::io::Cursor;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::Key;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::{Route, State};
use note_app::editor::Cmd;
use note_core::api::{Asset, AuthResponse, CreatePage, Id, Me, MediaKind, Page, SignupRequest};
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

fn shot(h: &mut Harness<'_, NotesApp>, name: &str) {
    let dir = std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("screens"));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.png"));
    h.render().expect("render").save(&path).unwrap();
    println!("screenshot: {}", path.display());
}

/// A `w`×`h` picture shading from one colour to another.
fn picture(w: u32, h: u32, from: [u8; 3], to: [u8; 3]) -> Vec<u8> {
    let img = image::RgbImage::from_fn(w, h, |x, y| {
        let t = (x + y) as f32 / (w + h) as f32;
        image::Rgb(std::array::from_fn(|i| (from[i] as f32 + (to[i] as f32 - from[i] as f32) * t) as u8))
    });
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).expect("png");
    out.into_inner()
}

/// Uploads files to `page` and shows each at the end of its body (the page open meanwhile).
fn add_files(h: &mut Harness<'_, NotesApp>, page: Id, files: Vec<(&str, Vec<u8>)>) {
    h.state_mut().state.open_page(page);
    wait(h, "the page open", |st| st.editor.as_ref().is_some_and(|e| e.page_id == page && e.synced));
    let st = &mut h.state_mut().state;
    let api = st.net.api.clone();
    let mut blocks = Vec::new();
    for (name, data) in files {
        let mime = if name.ends_with(".png") { "image/png" } else { "application/octet-stream" };
        let asset: Asset = st.net.rt.block_on(api.upload(&format!("/api/pages/{page}/assets"), name, mime, data)).unwrap();
        let kind = if mime == "image/png" { BlockType::Image } else { BlockType::File };
        blocks.push(NewBlock::new(kind).with_props(BlockProps { asset: asset.id.to_string(), name: name.into(), ..Default::default() }));
    }
    let ed = st.editor.as_mut().unwrap();
    let after = ed.rows.last().map(|r| r.block.id.clone());
    ed.cmds.push(Cmd::InsertAfter { after, blocks, focus: false });
    h.run_steps(5);
}

#[test]
fn the_gallery_shows_pictures_and_videos_from_pages() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe { std::env::set_var("NOTES_HOME", home.path()) };
    let mut h = Harness::builder().with_size([1200.0, 760.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
    let (trip, garden) = {
        let st = &mut h.state_mut().state;
        st.prefs.local_port = 0;
        st.start_local().unwrap();
        let api = st.net.api.clone();
        let req = SignupRequest { email: "gallery@example.com".into(), password: "correct horse".into(), name: "Gallery".into() };
        let auth: AuthResponse = st.net.rt.block_on(api.post("/api/auth/signup", &req)).unwrap();
        api.set_token(Some(auth.token));
        let me: Me = st.net.rt.block_on(api.get("/api/me")).unwrap();
        let ws = me.workspaces[0].id;
        let mut ids = Vec::new();
        for title in ["Trip", "Garden"] {
            let page: Page = st.net.rt.block_on(api.post("/api/pages", &CreatePage { workspace_id: ws, title: title.into(), add_block: true, ..Default::default() })).unwrap();
            ids.push(page.id);
        }
        st.signed_in(me);
        (ids[0], ids[1])
    };
    wait(&mut h, "the tree", |st| st.tree_loaded && st.pages.contains_key(&garden));
    add_files(&mut h, trip, vec![("sunset.png", picture(320, 180, [250, 140, 60], [120, 40, 140])), ("clip.mp4", b"\0\0\0\x18ftypmp42".to_vec()), ("notes.txt", b"just text".to_vec())]);
    add_files(&mut h, garden, vec![("tulips.png", picture(160, 240, [230, 70, 110], [250, 220, 90])), ("fern.png", picture(200, 200, [40, 120, 70], [180, 220, 120]))]);

    // Gallery is in the sidebar after Health.
    let (health, gallery, settings) = (h.get_by_label("Health").rect(), h.get_by_label("Gallery").rect(), h.get_by_label("Settings").rect());
    assert!(health.top() < gallery.top() && gallery.top() < settings.top(), "after Health");
    h.get_by_label("Gallery").click();
    h.run_steps(2);
    assert_eq!(h.state().state.route, Route::Gallery);
    // The bodies reach the server a moment after they change: look again until all are there.
    let start = Instant::now();
    while h.state().state.ui.gallery.items().len() < 4 {
        if h.state().state.ui.gallery.is_loaded() {
            h.state_mut().state.ui.gallery.invalidate();
        }
        h.step();
        std::thread::sleep(Duration::from_millis(20));
        assert!(start.elapsed() < Duration::from_secs(30), "the gallery's files");
    }
    wait(&mut h, "the pictures", |st| st.ui.gallery.is_loaded());
    h.run_steps(10);
    let items = h.state().state.ui.gallery.items().to_vec();
    let mut names: Vec<&str> = items.iter().map(|m| m.file_name.as_str()).collect();
    names.sort();
    assert_eq!(names, ["clip.mp4", "fern.png", "sunset.png", "tulips.png"], "pictures and videos, not other files");
    assert_eq!(items.iter().find(|m| m.file_name == "clip.mp4").map(|m| (m.kind, m.page_id)), Some((MediaKind::Video, trip)));
    for name in names {
        h.get_by_label(name);
    }
    shot(&mut h, "gallery");

    // Only videos, then all again.
    h.get_by_label("Videos  1").click();
    h.run_steps(3);
    assert!(h.query_by_label("sunset.png").is_none() && h.query_by_label("clip.mp4").is_some());
    h.get_by_label("All  4").click();
    h.run_steps(3);

    // A picture opens large; ← and → step through the pictures.
    h.get_by_label("sunset.png").click();
    h.run_steps(5);
    let sunset = items.iter().find(|m| m.file_name == "sunset.png").unwrap().clone();
    assert_eq!(h.state().state.ui.gallery.viewing(), Some(sunset.asset));
    shot(&mut h, "gallery-viewer");
    // Newest first: the sunset came first, so it is last.
    let pictures: Vec<Id> = items.iter().filter(|m| m.kind == MediaKind::Image).map(|m| m.asset).collect();
    assert_eq!(pictures.last(), Some(&sunset.asset));
    h.key_press(Key::ArrowLeft);
    h.run_steps(3);
    assert_eq!(h.state().state.ui.gallery.viewing(), Some(pictures[pictures.len() - 2]));
    h.key_press(Key::ArrowRight);
    h.run_steps(3);
    assert_eq!(h.state().state.ui.gallery.viewing(), Some(sunset.asset));

    // "Open page" goes to the page, at the picture.
    h.get_by_label_contains("Open page").click();
    h.run_steps(3);
    assert_eq!(h.state().state.route, Route::Page(trip));
    assert_eq!(h.state().state.ui.gallery.viewing(), None);
    wait(&mut h, "Trip's body", |st| st.editor.as_ref().is_some_and(|e| e.synced && e.page_id == trip));
    assert_eq!(h.state().state.editor.as_ref().unwrap().selected, vec![sunset.block_id.clone()], "the picture is picked out");

    // Esc closes the viewer.
    h.state_mut().state.navigate(Route::Gallery);
    wait(&mut h, "the gallery again", |st| st.ui.gallery.is_loaded());
    h.get_by_label("fern.png").click();
    h.run_steps(3);
    assert!(h.state().state.ui.gallery.viewing().is_some());
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert_eq!(h.state().state.ui.gallery.viewing(), None);
    h.state_mut().state.shutdown();
}
