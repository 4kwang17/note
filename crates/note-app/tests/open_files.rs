//! A file attached to a page opens in the computer's app for it (a stand-in here, by
//! `NOTES_OPENER`), and what's saved there goes back to the page; a program attached to a page
//! is only downloaded, never opened: `cargo test -p note-app --test open_files`. Screenshots go
//! to target/tmp/screens (NOTES_SCREENS=dir overrides).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::State;
use note_app::editor::Cmd;
use note_core::api::{Asset, AuthResponse, Me, SignupRequest};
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
    h.run_steps(3);
    let path = dir.join(format!("{name}.png"));
    h.render().expect("render").save(&path).unwrap();
    println!("screenshot: {}", path.display());
}

/// A stand-in for the computer's app for a file: it adds a line to the file it's given, as
/// saving would.
fn fake_opener(dir: &Path) -> PathBuf {
    if cfg!(windows) {
        let path = dir.join("fake opener.bat");
        std::fs::write(&path, "@echo off\r\necho  with notes>>\"%~1\"\r\n").unwrap();
        path
    } else {
        let path = dir.join("fake-opener");
        std::fs::write(&path, "#!/bin/sh\nprintf ' with notes' >> \"$1\"\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }
}

fn click(h: &mut Harness<'_, NotesApp>, label: &str) {
    let at = h.get_by_label(label).rect().center();
    h.drag_at(at);
    h.step();
    h.drop_at(at);
    h.run_steps(3);
}

#[test]
fn a_file_opens_in_its_app_and_saves_come_back() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
        std::env::set_var("NOTES_OPENER", fake_opener(home.path()));
    }
    let mut h = Harness::builder().with_size([1100.0, 700.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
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
    h.state_mut().state.set_title(page, "Reading".into());
    h.state_mut().state.ui.focus_title = None;
    let api = h.state().state.net.api.clone();
    let asset: Asset = h.state().state.net.rt.block_on(api.upload(&format!("/api/pages/{page}/assets"), "paper.pdf", "application/pdf", b"%PDF-1.7 first".to_vec())).expect("upload");
    let program: Asset = h.state().state.net.rt.block_on(api.upload(&format!("/api/pages/{page}/assets"), "tool.py", "text/x-python", b"print('hi')".to_vec())).expect("upload");
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        let file = |a: &Asset, name: &str| NewBlock::new(BlockType::File).with_props(BlockProps { asset: a.id.to_string(), name: name.into(), ..Default::default() });
        ed.cmds.push(Cmd::InsertAfter { after: None, blocks: vec![file(&asset, "paper.pdf"), file(&program, "tool.py")], focus: false });
    }
    wait(&mut h, "the file blocks", |st| st.editor.as_ref().unwrap().rows.iter().filter(|r| r.block.kind == BlockType::File).count() == 2);
    shot(&mut h, "file-block-pdf");
    assert_eq!(h.query_all_by_label("· click to open").count(), 1);
    assert_eq!(h.query_all_by_label("· click to download").count(), 1, "a program is only downloaded");

    // The app edits its copy; the page's file gets the new contents.
    click(&mut h, "paper.pdf");
    let copy = home.path().join("open").join(asset.id.to_string()).join("paper.pdf");
    let start = Instant::now();
    loop {
        h.step();
        std::thread::sleep(Duration::from_millis(20));
        let (bytes, _) = h.state().state.net.rt.block_on(api.download(&format!("/api/assets/{}", asset.id))).unwrap();
        if String::from_utf8_lossy(&bytes).contains("with notes") {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "the save never came back (copy: {:?})", std::fs::read_to_string(&copy).ok());
    }
    wait(&mut h, "the saved toast", |st| st.toasts.iter().any(|t| t.text == "Saved \u{201c}paper.pdf\u{201d} to the page"));
    // A program never reaches the opener, even when asked for directly.
    h.state_mut().state.open_attached(program.id, "tool.py".into(), true);
    h.run_steps(2);
    assert!(h.state().state.toasts.iter().any(|t| t.text.starts_with("Notes doesn't open programs")));
    assert!(!home.path().join("open").join(program.id.to_string()).exists());
    h.state_mut().state.shutdown();
}
