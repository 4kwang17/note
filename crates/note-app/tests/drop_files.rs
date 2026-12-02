//! Files dragged from another program onto a page: they're uploaded and become blocks there, with
//! a hint while they hover; notes go to the Import dialog instead:
//! `cargo test -p note-app --test drop_files`.
//! Screenshots go to target/tmp/screens (NOTES_SCREENS=dir overrides).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use note_app::NotesApp;
use note_app::app::State;
use note_core::doc::BlockType;

#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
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

fn shot(h: &mut Harness<'_, NotesApp>, name: &str) {
    let dir = std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("screens"));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.png"));
    h.render().expect("render").save(&path).unwrap();
    println!("screenshot: {}", path.display());
}

fn png() -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(40, 30, image::Rgb([200, 80, 40])).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

fn kinds(st: &State) -> Vec<BlockType> {
    st.editor.as_ref().unwrap().rows.iter().map(|r| r.block.kind).collect()
}

#[test]
fn files_dropped_on_a_page_become_its_blocks() {
    let home = tempfile::tempdir().unwrap();
    let files = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    let vault = home.path().join("Vault");
    std::fs::create_dir_all(&vault).unwrap();
    let mut h = Harness::builder().with_size([1000.0, 640.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
    h.state_mut().state.open_vault(vault.clone()).expect("the vault");
    wait(&mut h, "the first page", |st| st.editor.as_ref().is_some_and(|e| e.synced));
    let before = kinds(&h.state().state).len();

    // While it hovers (Wayland doesn't tell which file yet), the window says what will happen.
    h.input_mut().hovered_files.push(egui::HoveredFile { path: None, mime: String::new() });
    h.run_steps(2);
    shot(&mut h, "drop-file-hover");
    h.input_mut().hovered_files.clear();

    let (pdf, picture, md) = (files.path().join("paper.pdf"), files.path().join("사진 1.png"), files.path().join("notes.md"));
    std::fs::write(&pdf, b"%PDF-1.7 hello").unwrap();
    std::fs::write(&picture, png()).unwrap();
    std::fs::write(&md, "# Notes\n").unwrap();
    for path in [&pdf, &picture] {
        h.input_mut().dropped_files.push(Arc::new(Dropped(path.clone())));
    }
    h.step();
    wait(&mut h, "both blocks", move |st| kinds(st).len() >= before + 2);
    let got = kinds(&h.state().state);
    assert!(got.contains(&BlockType::File) && got.contains(&BlockType::Image), "{got:?}");
    let names: Vec<String> = h.state().state.editor.as_ref().unwrap().rows.iter().map(|r| r.block.props.name.clone()).collect();
    assert!(names.iter().any(|n| n == "paper.pdf") && names.iter().any(|n| n == "사진 1.png"), "{names:?}");
    shot(&mut h, "drop-file-added");

    // They're the vault's own files.
    let stored: Vec<String> = std::fs::read_dir(vault.join("assets")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert!(stored.iter().any(|n| n.ends_with("paper.pdf")), "{stored:?}");

    // A note isn't attached: it opens the Import dialog.
    let count = kinds(&h.state().state).len();
    h.input_mut().dropped_files.push(Arc::new(Dropped(md)));
    h.step();
    wait(&mut h, "the Import dialog", |st| st.ui.import.is_some());
    assert_eq!(kinds(&h.state().state).len(), count);
    h.state_mut().state.shutdown();
}
