//! A PDF attached to a page opens in its program (selected or not), and what's saved there goes back to the
//! page; with no program, Notes offers to download it into the Notes folder, from a stand-in
//! for GitHub's releases (nothing leaves the computer; the portable zip on Windows, the tarball
//! on Linux, the app out of a disk image on a Mac): `cargo test -p note-app --test open_files`.
//! Screenshots go to target/tmp/screens (NOTES_SCREENS=dir overrides).

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::{Route, State};
use note_app::editor::Cmd;
use note_app::open_with::Program;
use note_core::api::{Asset, AuthResponse, Me, SignupRequest};
use note_core::doc::{BlockProps, BlockType, NewBlock};
use serde_json::json;
use sha2::{Digest, Sha256};

/// A portable build as the releases have it: one folder holding the program.
fn portable_zip(key: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    zip.start_file(format!("{key}-0.9.0-windows-x64-portable/{key}.exe"), zip::write::SimpleFileOptions::default()).unwrap();
    zip.write_all(b"MZ not really a program").unwrap();
    zip.finish().unwrap().into_inner()
}

/// A Linux build as the releases have it: one folder with the program in `bin/`, and with `cli`
/// the command-line tool's own release, which holds no program of that name.
fn tarball(key: &str, cli: bool) -> Vec<u8> {
    let mut data = Vec::new();
    {
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(&mut data, flate2::Compression::fast()));
        let mut header = tar::Header::new_gnu();
        header.set_size(20);
        header.set_mode(0o755);
        let path = if cli { format!("{key}-cli-0.9.0/bin/{key}-cli") } else { format!("{key}-0.9.0-linux/bin/{key}") };
        tar.append_data(&mut header, path, &b"not really a program"[..]).unwrap();
        tar.into_inner().unwrap().finish().unwrap();
    }
    data
}

/// A Mac build as the releases have it: a disk image holding `PdfCraft.app` (made once per
/// program with `hdiutil`, so only on a Mac).
fn disk_image(key: &str) -> Vec<u8> {
    static MADE: std::sync::Mutex<Vec<(String, Vec<u8>)>> = std::sync::Mutex::new(Vec::new());
    let mut made = MADE.lock().unwrap();
    if let Some((_, data)) = made.iter().find(|(k, _)| k == key) {
        return data.clone();
    }
    let name = Program::ALL.into_iter().find(|p| p.key() == key).unwrap().name();
    let dir = tempfile::tempdir().unwrap();
    let macos = dir.path().join(format!("stage/{name}.app/Contents/MacOS"));
    std::fs::create_dir_all(&macos).unwrap();
    std::fs::write(macos.join(name), b"not really a program").unwrap();
    let image = dir.path().join("image.dmg");
    let status = std::process::Command::new("hdiutil").args(["create", "-quiet", "-fs", "HFS+", "-format", "UDZO", "-volname", name, "-srcfolder"]).arg(dir.path().join("stage")).arg(&image).status().unwrap();
    assert!(status.success(), "hdiutil create");
    let data = std::fs::read(&image).unwrap();
    made.push((key.to_owned(), data.clone()));
    data
}

fn sha256(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

/// Answers like GitHub's latest-release API and its downloads. GridCraft's checksum is wrong.
fn releases_stand_in() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let base = url.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let path = line.split_whitespace().nth(1).unwrap_or_default().to_owned();
            loop {
                let mut h = String::new();
                reader.read_line(&mut h).unwrap();
                if h.trim_end().is_empty() {
                    break;
                }
            }
            let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
            let body: Option<Vec<u8>> = match parts.as_slice() {
                ["repos", "storytold", key, "releases", "latest"] => {
                    let arch = std::env::consts::ARCH;
                    let mut assets: Vec<_> = ["x64", "arm64", "x86"]
                        .iter()
                        .map(|arch| format!("{key}-0.9.0-windows-{arch}-portable.zip"))
                        // The command-line tool comes first: it must not be taken for the program.
                        .chain([format!("{key}-cli-0.9.0-linux-{arch}.tar.gz"), format!("{key}-0.9.0-linux-{arch}.tar.gz")])
                        .chain([format!("{key}-cli-0.9.0-macos-universal.zip"), format!("{key}-0.9.0-macos-universal.dmg"), "SHA256SUMS.txt".to_owned()])
                        .map(|name| json!({"name": name, "browser_download_url": format!("{base}/files/{key}/{name}")}))
                        .collect();
                    assets.insert(0, json!({"name": format!("{key}-0.9.0-windows-x64.msi"), "browser_download_url": format!("{base}/files/{key}/setup.msi")}));
                    Some(json!({"tag_name": "v0.9.0", "assets": assets}).to_string().into_bytes())
                }
                ["files", key, "SHA256SUMS.txt"] => {
                    let sum = |data: Vec<u8>| if *key == "gridcraft" { "0".repeat(64) } else { sha256(&data) };
                    let mut sums: String = ["x64", "arm64", "x86"].iter().map(|arch| format!("{}  {key}-0.9.0-windows-{arch}-portable.zip\n", sum(portable_zip(key)))).collect();
                    let arch = std::env::consts::ARCH;
                    sums.push_str(&format!("{}  {key}-cli-0.9.0-linux-{arch}.tar.gz\n", sum(tarball(key, true))));
                    sums.push_str(&format!("{}  {key}-0.9.0-linux-{arch}.tar.gz\n", sum(tarball(key, false))));
                    if cfg!(target_os = "macos") {
                        sums.push_str(&format!("{}  {key}-0.9.0-macos-universal.dmg\n", sum(disk_image(key))));
                    }
                    Some(sums.into_bytes())
                }
                ["files", key, name] if name.ends_with("-portable.zip") => Some(portable_zip(key)),
                ["files", key, name] if name.ends_with(".tar.gz") => Some(tarball(key, name.contains("-cli-"))),
                ["files", key, name] if name.ends_with(".dmg") => Some(disk_image(key)),
                _ => None,
            };
            let _ = match body {
                Some(body) => write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).and_then(|()| stream.write_all(&body)),
                None => write!(stream, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
            };
        }
    });
    url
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
    h.run_steps(3);
    let path = dir.join(format!("{name}.png"));
    h.render().expect("render").save(&path).unwrap();
    println!("screenshot: {}", path.display());
}

/// A stand-in for PdfCraft: it adds a line to the file it's given, as saving would.
fn fake_program(dir: &Path) -> PathBuf {
    if cfg!(windows) {
        let path = dir.join("fake pdf app.bat");
        std::fs::write(&path, "@echo off\r\necho  with notes>>\"%~1\"\r\n").unwrap();
        path
    } else {
        let path = dir.join("fake-pdf-app");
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
fn a_pdf_opens_in_its_program_and_saves_come_back() {
    let home = tempfile::tempdir().unwrap();
    let programs = home.path().join("NOTE").join("programs");
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_PROGRAMS", &programs);
        std::env::set_var("NOTES_RELEASES_URL", releases_stand_in());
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
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        let block = NewBlock::new(BlockType::File).with_props(BlockProps { asset: asset.id.to_string(), name: "paper.pdf".into(), ..Default::default() });
        ed.cmds.push(Cmd::InsertAfter { after: None, blocks: vec![block], focus: false });
    }
    wait(&mut h, "the file block", |st| st.editor.as_ref().unwrap().rows.iter().any(|r| r.block.kind == BlockType::File));
    shot(&mut h, "file-block-pdf");
    assert!(h.query_by_label("· click to open in PdfCraft").is_some());

    // No PdfCraft yet: Notes offers to download it.
    click(&mut h, "paper.pdf");
    let toast = h.state_mut().state.toasts.pop().expect("a toast");
    assert_eq!(toast.text, "PdfCraft opens PDFs here. Download it into the Notes folder?");
    assert_eq!(toast.action.expect("an action").0, "Download");
    // The same when the block is selected.
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        ed.selected = ed.rows.iter().filter(|r| r.block.kind == BlockType::File).map(|r| r.block.id.clone()).collect();
    }
    h.run_steps(2);
    click(&mut h, "paper.pdf");
    let toast = h.state_mut().state.toasts.pop().expect("a toast for the selected block");
    assert_eq!(toast.text, "PdfCraft opens PDFs here. Download it into the Notes folder?");
    h.state_mut().state.editor.as_mut().unwrap().selected.clear();

    // Settings → Files downloads it into the Notes folder (never Program Files); a download that
    // doesn't match the release's checksum is refused.
    h.state_mut().state.ui.settings.section = note_app::ui::settings::Section::Files;
    h.state_mut().state.navigate(Route::Settings);
    h.run_steps(3);
    assert_eq!(h.query_all_by_label("Choose…").count(), 3, "the Files section shows the three programs");
    shot(&mut h, "settings-files");
    if cfg!(any(windows, target_os = "macos", target_os = "linux")) {
        h.query_all_by_label("Download").next().expect("PdfCraft's Download").click();
        h.run_steps(2);
        assert!(h.state().state.installing.contains_key(&Program::Pdf));
        wait(&mut h, "PdfCraft downloaded", |st| st.installing.is_empty());
        let exe = Program::Pdf.find(None).expect("PdfCraft in the Notes folder");
        assert!(exe.starts_with(&programs), "{}", exe.display());
        if cfg!(windows) {
            assert!(exe.ends_with("pdfcraft-0.9.0-windows-x64-portable/pdfcraft.exe") || exe.ends_with("pdfcraft-0.9.0-windows-arm64-portable/pdfcraft.exe") || exe.ends_with("pdfcraft.exe"));
        } else if cfg!(target_os = "linux") {
            assert_eq!(exe, programs.join("PdfCraft/pdfcraft-0.9.0-linux/bin/pdfcraft"));
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_ne!(std::fs::metadata(&exe).unwrap().permissions().mode() & 0o111, 0, "it can be run");
            }
        } else {
            // The app copied out of the disk image, which is unmounted and gone.
            assert_eq!(exe, programs.join("PdfCraft/PdfCraft.app/Contents/MacOS/PdfCraft"));
            assert_eq!(std::fs::read(&exe).unwrap(), b"not really a program");
            assert!(!programs.join("PdfCraft/download.dmg").exists() && !programs.join("PdfCraft/mount").exists());
        }
        assert!(h.state().state.toasts.iter().any(|t| t.text == "PdfCraft is ready"));
        assert!(h.query_by_label("Update").is_some(), "PdfCraft can be updated now");
        shot(&mut h, "settings-files-downloaded");
        h.query_all_by_label("Download").next().expect("GridCraft's Download").click();
        wait(&mut h, "GridCraft refused", |st| st.installing.is_empty() && st.toasts.iter().any(|t| t.text.starts_with("Couldn't download GridCraft: The download doesn't match")));
        assert_eq!(Program::Sheet.find(None), None);
        assert!(!programs.join("GridCraft").exists() && !programs.join("GridCraft.partial").exists(), "nothing of it is kept");
    }
    h.state_mut().state.open_page(page);
    wait(&mut h, "the page again", |st| st.editor.as_ref().is_some_and(|e| e.page_id == page && e.synced));

    // The program edits its copy; the page's file gets the new contents.
    let program = fake_program(home.path());
    h.state_mut().state.prefs.programs.insert("pdfcraft".into(), program.display().to_string());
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
    h.state_mut().state.shutdown();
}
