//! The gallery after Health: the pictures and videos in the vault's .gallery folder as tiles,
//! filtered by kind, picking up files added to the folder; a picture opens large and ← / →
//! step through them; files renamed from a tile's menu or the large view; another vault has
//! its own gallery, and a server none: `cargo test -p note-app --test gallery -- --nocapture` (screenshots go to
//! target/tmp/screens; NOTES_SCREENS=dir overrides).

use std::io::Cursor;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use egui::Key;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::{Route, State};
use note_app::ui::gallery::Kind;
use note_core::api::{AuthResponse, Me, SignupRequest};
use note_core::vault::GALLERY_DIR;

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

/// Writes a file into the folder, changed `age` seconds ago.
fn put(dir: &std::path::Path, rel: &str, data: &[u8], age: u64) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, data).unwrap();
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(SystemTime::now() - Duration::from_secs(age)).unwrap();
}

fn names(st: &State) -> Vec<String> {
    st.ui.gallery.items().iter().map(|m| m.name.clone()).collect()
}

#[test]
fn the_gallery_shows_the_vaults_gallery_folder() {
    let home = tempfile::tempdir().unwrap();
    let vaults = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    let vault = vaults.path().join("Notes");
    let gallery = vault.join(GALLERY_DIR);
    put(&vault, "Trips.md", b"# Trips\n\nKyoto in spring.\n", 400);
    put(&gallery, "sunset.png", &picture(320, 180, [250, 140, 60], [120, 40, 140]), 300);
    put(&gallery, "Garden/tulips.png", &picture(160, 240, [230, 70, 110], [250, 220, 90]), 200);
    put(&gallery, "clip.mp4", b"\0\0\0\x18ftypmp42", 100);
    put(&gallery, "notes.txt", b"not a picture", 50);
    put(&gallery, "Garden/About.md", b"Not a page either.\n", 50);

    let mut h = Harness::builder().with_size([1200.0, 760.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
    h.state_mut().state.open_vault(vault.clone()).expect("vault");
    wait(&mut h, "the tree", |st| st.tree_loaded && st.pages.values().any(|p| p.title == "Trips"));
    // The gallery's folder holds no pages.
    let titles: Vec<String> = h.state().state.pages.values().map(|p| p.title.clone()).collect();
    assert!(!titles.iter().any(|t| [".gallery", "gallery", "Garden", "About"].contains(&t.as_str())), "{titles:?}");

    // Gallery is in the sidebar's Utility (closed until opened), after Health.
    assert!(h.query_by_label("Gallery").is_none(), "Utility starts closed");
    h.get_by_label("Utility").click();
    h.run_steps(2);
    let (health, entry, settings) = (h.get_by_label("Health").rect(), h.get_by_label("Gallery").rect(), h.get_by_label("Settings").rect());
    assert!(health.top() < entry.top() && entry.top() < settings.top(), "after Health");
    h.get_by_label("Gallery").click();
    wait(&mut h, "the folder read", |st| st.route == Route::Gallery && st.ui.gallery.is_loaded());
    // Newest first; only pictures and videos, from folders inside it too.
    assert_eq!(names(&h.state().state), ["clip.mp4", "Garden/tulips.png", "sunset.png"]);
    assert_eq!(h.state().state.ui.gallery.items()[0].kind, Kind::Video);
    h.run_steps(10);
    for name in ["clip.mp4", "Garden/tulips.png", "sunset.png"] {
        h.get_by_label(name);
    }

    // A picture put in the folder shows up while the gallery is open.
    put(&gallery, "fern.png", &picture(200, 200, [40, 120, 70], [180, 220, 120]), 0);
    wait(&mut h, "the new picture", |st| names(st).first().is_some_and(|n| n == "fern.png"));
    h.run_steps(10);
    shot(&mut h, "gallery");

    // Only videos, then all again.
    h.get_by_label("Videos  1").click();
    h.run_steps(3);
    assert!(h.query_by_label("sunset.png").is_none() && h.query_by_label("clip.mp4").is_some());
    h.get_by_label("All  4").click();
    h.run_steps(3);

    // A picture opens large; ← and → step through the pictures (newest first), Esc closes.
    h.get_by_label("Garden/tulips.png").click();
    h.run_steps(5);
    let path = |name: &str| gallery.join(name);
    assert_eq!(h.state().state.ui.gallery.viewing(), Some(path("Garden/tulips.png").as_path()));
    shot(&mut h, "gallery-viewer");
    h.key_press(Key::ArrowRight);
    h.run_steps(3);
    assert_eq!(h.state().state.ui.gallery.viewing(), Some(path("sunset.png").as_path()));
    h.key_press(Key::ArrowLeft);
    h.key_press(Key::ArrowLeft);
    h.run_steps(3);
    assert_eq!(h.state().state.ui.gallery.viewing(), Some(path("fern.png").as_path()));
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert_eq!(h.state().state.ui.gallery.viewing(), None);

    // Renamed from a tile's menu: the name typed over, the extension kept, the file renamed.
    let renaming = |h: &Harness<'_, NotesApp>| h.state().state.ui.gallery.renaming().map(|(p, e)| (p.to_owned(), e.map(str::to_owned)));
    h.get_by_label("fern.png").click_secondary();
    h.run_steps(3);
    h.get_by_label("Rename").click();
    h.run_steps(4);
    assert_eq!(renaming(&h), Some((path("fern.png"), None)));
    h.event(egui::Event::Text("leaf".into()));
    h.run_steps(2);
    shot(&mut h, "gallery-rename-tile");
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(renaming(&h), None);
    assert!(path("leaf.png").exists() && !path("fern.png").exists());
    assert_eq!(names(&h.state().state), ["leaf.png", "clip.mp4", "Garden/tulips.png", "sunset.png"], "in its place");

    // From the large view (F2): a name it can't have is refused and Esc gives up, then a good one.
    h.get_by_label("Garden/tulips.png").click();
    h.run_steps(3);
    h.key_press(Key::F2);
    h.run_steps(4);
    h.event(egui::Event::Text("tulips?".into()));
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(4);
    assert_eq!(renaming(&h), Some((path("Garden/tulips.png"), Some("A name can't have ? in it".to_owned()))));
    shot(&mut h, "gallery-rename");
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert_eq!(renaming(&h), None);
    assert_eq!(h.state().state.ui.gallery.viewing(), Some(path("Garden/tulips.png").as_path()), "Esc only gave up the name");
    assert!(path("Garden/tulips.png").exists());
    h.key_press(Key::F2);
    h.run_steps(4);
    h.event(egui::Event::Text("tulip field".into()));
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert!(path("Garden/tulip field.png").exists() && !path("Garden/tulips.png").exists());
    assert_eq!(h.state().state.ui.gallery.viewing(), Some(path("Garden/tulip field.png").as_path()), "still open large");
    // The next reading of the folder agrees.
    let until = Instant::now() + Duration::from_millis(2600);
    while Instant::now() < until {
        h.step();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(names(&h.state().state), ["leaf.png", "clip.mp4", "Garden/tulip field.png", "sunset.png"]);
    assert_eq!(h.state().state.ui.gallery.viewing(), Some(path("Garden/tulip field.png").as_path()));
    h.key_press(Key::Escape);
    h.run_steps(3);

    // A picture taken out of the folder goes from the gallery.
    std::fs::remove_file(path("sunset.png")).unwrap();
    wait(&mut h, "the picture gone", |st| !names(st).contains(&"sunset.png".to_owned()));

    // Another vault has a gallery of its own.
    let other = vaults.path().join("Work");
    put(&other.join(GALLERY_DIR), "chart.png", &picture(240, 160, [60, 90, 200], [200, 230, 250]), 10);
    h.state_mut().state.open_vault(other.clone()).expect("the other vault");
    wait(&mut h, "the other tree", |st| st.tree_loaded && st.vault_path().as_deref() == Some(other.as_path()));
    h.get_by_label("Gallery").click();
    wait(&mut h, "the other gallery", |st| st.route == Route::Gallery && st.ui.gallery.is_loaded());
    assert_eq!(names(&h.state().state), ["chart.png"]);
    assert!(path("leaf.png").exists(), "the first vault's gallery is left as it was");

    // A server's notes have no gallery.
    {
        let st = &mut h.state_mut().state;
        st.close_vault();
        st.prefs.local_port = 0;
        st.start_local().unwrap();
        let api = st.net.api.clone();
        let req = SignupRequest { email: "ann@example.com".into(), password: "correct horse".into(), name: "Ann".into() };
        let auth: AuthResponse = st.net.rt.block_on(api.post("/api/auth/signup", &req)).unwrap();
        api.set_token(Some(auth.token));
        let me: Me = st.net.rt.block_on(api.get("/api/me")).unwrap();
        st.signed_in(me);
    }
    wait(&mut h, "the server's tree", |st| st.tree_loaded && !st.is_vault());
    assert!(h.state().state.prefs.utility_open, "Utility stays open once opened");
    h.get_by_label("Health");
    assert!(h.query_by_label("Gallery").is_none(), "no Gallery in the sidebar");
    h.state_mut().state.shutdown();
}
