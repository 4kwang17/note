//! Opening the PDFs, spreadsheets and slide decks attached to pages in PdfCraft, GridCraft and
//! DeckCraft: a working copy under `<NOTES_HOME>/open/`, the program started on it, and the
//! copy sent back to the page's file each time it's saved there. The programs live in the
//! Notes folder (`programs/`), where Notes downloads their portable builds.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use futures_util::StreamExt;
use note_core::api::{Asset, Id};
use sha2::{Digest, Sha256};

use crate::app::State;
use crate::net::Poster;

/// How often a working copy is checked for saves.
const TICK: Duration = Duration::from_millis(500);

/// A program that opens some of the files attached to pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Program {
    Pdf,
    Sheet,
    Deck,
}

impl Program {
    pub const ALL: [Program; 3] = [Program::Pdf, Program::Sheet, Program::Deck];

    pub fn name(self) -> &'static str {
        match self {
            Program::Pdf => "PdfCraft",
            Program::Sheet => "GridCraft",
            Program::Deck => "DeckCraft",
        }
    }

    /// Its executable's name (without `.exe`), which also names it in the prefs.
    pub fn key(self) -> &'static str {
        match self {
            Program::Pdf => "pdfcraft",
            Program::Sheet => "gridcraft",
            Program::Deck => "deckcraft",
        }
    }

    pub fn kinds(self) -> &'static str {
        match self {
            Program::Pdf => "PDFs",
            Program::Sheet => "Spreadsheets: xlsx, xls, ods, csv, tsv",
            Program::Deck => "Slide decks: pptx, ppsx, potx",
        }
    }

    /// What it opens, in a sentence.
    fn noun(self) -> &'static str {
        match self {
            Program::Pdf => "PDFs",
            Program::Sheet => "spreadsheets",
            Program::Deck => "slide decks",
        }
    }

    fn extensions(self) -> &'static [&'static str] {
        match self {
            Program::Pdf => &["pdf"],
            Program::Sheet => &["xlsx", "xlsm", "xls", "xlsb", "ods", "csv", "tsv"],
            Program::Deck => &["pptx", "ppsx", "potx"],
        }
    }

    /// Its releases, for computers Notes can't download it for.
    pub fn download_url(self) -> String {
        format!("https://github.com/storytold/{}/releases/latest", self.key())
    }

    /// The program for a file, by its extension.
    pub fn for_file(name: &str) -> Option<Program> {
        let ext = Path::new(name).extension()?.to_str()?.to_lowercase();
        Program::ALL.into_iter().find(|p| p.extensions().contains(&ext.as_str()))
    }

    /// Where Notes downloads it.
    pub fn folder(self) -> PathBuf {
        programs_dir().join(self.name())
    }

    /// The program: the one chosen in Settings, else the one downloaded into the Notes folder.
    pub fn find(self, chosen: Option<&str>) -> Option<PathBuf> {
        if let Some(path) = chosen.filter(|p| !p.is_empty()) {
            return Some(PathBuf::from(path)).filter(|p| p.is_file());
        }
        find_in(&self.folder(), &format!("{}{}", self.key(), std::env::consts::EXE_SUFFIX), 2)
    }
}

/// The programs Notes downloads: `programs/` in the Notes folder, which is the folder of the
/// Notes executable, or the project above `target/` when Notes runs from a build.
/// `NOTES_PROGRAMS` names another folder.
pub fn programs_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("NOTES_PROGRAMS") {
        return PathBuf::from(dir);
    }
    notes_folder(&exe_dir()).join("programs")
}

/// The pictures and videos the Gallery shows: `GALLERY/` in the Notes folder (as for
/// [`programs_dir`]). `NOTES_GALLERY` names another folder.
pub fn gallery_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("NOTES_GALLERY") {
        return PathBuf::from(dir);
    }
    notes_folder(&exe_dir()).join("GALLERY")
}

/// The vault Notes opens on a first run: `NOTE/` in the Notes folder (as for
/// [`programs_dir`]). `NOTES_VAULT` names another folder.
pub fn vault_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("NOTES_VAULT") {
        return PathBuf::from(dir);
    }
    notes_folder(&exe_dir()).join("NOTE")
}

/// Notes' voice server (`server.py`, its Python in `.venv/`, its models): `voice/` in the
/// Notes folder (as for [`programs_dir`]). `NOTES_VOICE_DIR` names another folder.
pub fn voice_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("NOTES_VOICE_DIR") {
        return PathBuf::from(dir);
    }
    notes_folder(&exe_dir()).join("voice")
}

/// Where the study site is kept (its lessons in `content/`, slide pictures in `slides/`):
/// `study/` in the Notes folder (as for [`programs_dir`]). `NOTES_STUDY_SITE` names another
/// folder.
pub fn study_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("NOTES_STUDY_SITE") {
        return PathBuf::from(dir);
    }
    notes_folder(&exe_dir()).join("study")
}

/// The study site the import finds by itself: [`study_dir`], when its lessons are there.
pub fn study_site_dir() -> Option<PathBuf> {
    Some(study_dir()).filter(|d| crate::ui::import::is_study_site(d))
}

fn exe_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)).unwrap_or_else(|| PathBuf::from("."))
}

fn notes_folder(exe_dir: &Path) -> PathBuf {
    exe_dir
        .ancestors()
        .find(|a| a.file_name().is_some_and(|n| n == "target"))
        .and_then(Path::parent)
        .filter(|project| project.join("Cargo.toml").is_file())
        .unwrap_or(exe_dir)
        .to_path_buf()
}

/// `exe` in `dir` or in a folder inside it (a portable zip holds one folder).
fn find_in(dir: &Path, exe: &str, depth: usize) -> Option<PathBuf> {
    let direct = dir.join(exe);
    if direct.is_file() {
        return Some(direct);
    }
    if depth == 0 {
        return None;
    }
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    dirs.sort();
    dirs.iter().find_map(|d| find_in(d, exe, depth - 1))
}

/// The end of the name of the portable build for this computer, where there is one.
fn portable_suffix() -> Option<String> {
    if !cfg!(windows) {
        return None;
    }
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        "x86" => "x86",
        _ => return None,
    };
    Some(format!("-windows-{arch}-portable.zip"))
}

/// The SHA-256 a `SHA256SUMS.txt` lists for `name`.
fn listed_sum(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let sum = parts.next()?;
        (parts.next()?.trim_start_matches('*') == name).then(|| sum.to_lowercase())
    })
}

/// Unpacks a zip into `dir`; entries that would land outside it are skipped.
fn unpack(data: &[u8], dir: &Path) -> Result<(), String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(data)).map_err(|e| e.to_string())?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = entry.enclosed_name() else { continue };
        let path = dir.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut out = std::fs::File::create(&path).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// A download under way: bytes so far, of how many (0 until known).
#[derive(Clone, Default)]
pub struct Progress {
    pub done: Arc<AtomicU64>,
    pub total: Arc<AtomicU64>,
}

impl Progress {
    pub fn line(&self) -> String {
        let mb = |n: u64| (n as f64 / 1_000_000.0).round() as u64;
        match self.total.load(Ordering::Relaxed) {
            0 => "Downloading…".to_owned(),
            total => format!("Downloading… {} of {} MB", mb(self.done.load(Ordering::Relaxed)), mb(total)),
        }
    }
}

/// Where release information comes from (`NOTES_RELEASES_URL` points elsewhere, for tests).
fn releases_base() -> String {
    std::env::var("NOTES_RELEASES_URL").unwrap_or_else(|_| "https://api.github.com".to_owned())
}

/// Downloads the program's latest portable build, checks it against the release's
/// `SHA256SUMS.txt`, and unpacks it into its folder (replacing an older one).
async fn download(program: Program, suffix: String, progress: Progress) -> Result<PathBuf, String> {
    let client = reqwest::Client::builder().user_agent("Notes").connect_timeout(Duration::from_secs(20)).build().map_err(|e| e.to_string())?;
    let get = |url: String| {
        let client = client.clone();
        async move { client.get(&url).send().await.and_then(|r| r.error_for_status()).map_err(|e| format!("{url}: {e}")) }
    };
    let release: serde_json::Value = get(format!("{}/repos/storytold/{}/releases/latest", releases_base(), program.key())).await?.json().await.map_err(|e| e.to_string())?;
    let assets: Vec<(String, String)> = release["assets"]
        .as_array()
        .map(|a| a.iter().filter_map(|a| Some((a["name"].as_str()?.to_owned(), a["browser_download_url"].as_str()?.to_owned()))).collect())
        .unwrap_or_default();
    let (name, url) = assets.iter().find(|(name, _)| name.starts_with(program.key()) && name.ends_with(&suffix)).ok_or("The latest release has no build for this computer")?;
    let (_, sums_url) = assets.iter().find(|(name, _)| name == "SHA256SUMS.txt").ok_or("The latest release has no checksums")?;
    let sums = get(sums_url.clone()).await?.text().await.map_err(|e| e.to_string())?;
    let expected = listed_sum(&sums, name).ok_or("The release's checksums don't list its build")?;
    let res = get(url.clone()).await?;
    progress.total.store(res.content_length().unwrap_or(0), Ordering::Relaxed);
    let mut data = Vec::new();
    let mut body = res.bytes_stream();
    while let Some(chunk) = body.next().await {
        data.extend_from_slice(&chunk.map_err(|e| e.to_string())?);
        progress.done.store(data.len() as u64, Ordering::Relaxed);
    }
    let got: String = Sha256::digest(&data).iter().map(|b| format!("{b:02x}")).collect();
    if got != expected {
        return Err("The download doesn't match the release's checksum".to_owned());
    }
    let folder = program.folder();
    tokio::task::spawn_blocking(move || {
        // Unpacked beside the old one first: a failed download leaves the old one working.
        let partial = folder.with_extension("partial");
        let _ = std::fs::remove_dir_all(&partial);
        unpack(&data, &partial)?;
        if folder.exists() {
            std::fs::remove_dir_all(&folder).map_err(|e| format!("{} is in use: {e}", folder.display()))?;
        }
        std::fs::rename(&partial, &folder).map_err(|e| e.to_string())?;
        program.find(None).ok_or_else(|| format!("The download has no {}", program.key()))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Where a file's working copy goes: its own folder, so the program shows the file's name.
fn working_copy(asset: Id, name: &str) -> PathBuf {
    let name = note_core::export::safe_name(name);
    crate::prefs::home().join("open").join(asset.to_string()).join(if name.is_empty() { "file".to_owned() } else { name })
}

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// Sends the working copy back each time it's saved: after it changed and then stayed the same
/// for a moment (programs may write a file in parts). Ends with the app, or when the copy goes.
fn watch(path: PathBuf, asset: Id, name: String, poster: Poster) {
    std::thread::spawn(move || {
        let mut sent = stamp(&path);
        let mut last = sent;
        loop {
            std::thread::sleep(TICK);
            let now = stamp(&path);
            if now.is_none() {
                return;
            }
            if now == last && now != sent {
                sent = now;
                if let Ok(data) = std::fs::read(&path) {
                    let name = name.clone();
                    poster.post(move |st| st.send_back(asset, name, data));
                }
            }
            last = now;
        }
    });
}

impl State {
    /// Opens a page's file in the program for it. A file the page lets you edit goes back to
    /// the page whenever it's saved there.
    pub fn open_in_program(&mut self, asset: Id, name: String, editable: bool) {
        let Some(program) = Program::for_file(&name) else { return };
        let Some(exe) = program.find(self.prefs.programs.get(program.key()).map(String::as_str)) else {
            if !self.installing.contains_key(&program) {
                self.toast_with_action(format!("{} opens {} here. Download it into the Notes folder?", program.name(), program.noun()), "Download", move |st| {
                    st.install_program(program, Some((asset, name, editable)));
                });
            }
            return;
        };
        let path = working_copy(asset, &name);
        if self.watched_files.contains(&asset) && path.is_file() {
            self.launch(program, &exe, &path);
            return;
        }
        let api = self.net.api.clone();
        self.net.spawn(async move { api.download(&format!("/api/assets/{asset}")).await }, move |st, res| {
            let data = match res {
                Ok((data, _)) => data,
                Err(e) => return st.fail(e),
            };
            let written = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&path, data));
            if let Err(e) = written {
                return st.error(format!("Couldn't open \u{201c}{name}\u{201d}: {e}"));
            }
            if editable && st.watched_files.insert(asset) {
                watch(path.clone(), asset, name, st.net.poster());
            }
            st.launch(program, &exe, &path);
        });
    }

    /// Downloads a program into the Notes folder (its release page opens instead where there's
    /// no build Notes can unpack); then opens `then`, the file that asked for it.
    pub fn install_program(&mut self, program: Program, then: Option<(Id, String, bool)>) {
        let Some(suffix) = portable_suffix() else {
            if let Err(e) = webbrowser::open(&program.download_url()) {
                self.error(format!("Couldn't open the link: {e}"));
            }
            return;
        };
        if self.installing.contains_key(&program) {
            return;
        }
        let progress = Progress::default();
        self.installing.insert(program, progress.clone());
        self.net.spawn(download(program, suffix, progress), move |st, res| {
            st.installing.remove(&program);
            match res {
                Ok(_) => {
                    st.toast(format!("{} is ready", program.name()));
                    if let Some((asset, name, editable)) = then {
                        st.open_in_program(asset, name, editable);
                    }
                }
                Err(e) => st.error(format!("Couldn't download {}: {e}", program.name())),
            }
        });
    }

    fn launch(&mut self, program: Program, exe: &Path, file: &Path) {
        if let Err(e) = std::process::Command::new(exe).arg(file).spawn() {
            self.error(format!("Couldn't start {}: {e}", program.name()));
        }
    }

    /// A working copy was saved: its contents become the page's file.
    fn send_back(&mut self, asset: Id, name: String, data: Vec<u8>) {
        let api = self.net.api.clone();
        self.net.spawn(async move { api.replace::<Asset>(&format!("/api/assets/{asset}"), &name, "application/octet-stream", data).await.map(|_| name) }, |st, res| match res {
            Ok(name) => st.toast(format!("Saved \u{201c}{name}\u{201d} to the page")),
            Err(e) => st.fail(e),
        });
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn programs_by_file_name() {
        assert_eq!(Program::for_file("Lecture 3.PDF"), Some(Program::Pdf));
        assert_eq!(Program::for_file("budget.xlsx"), Some(Program::Sheet));
        assert_eq!(Program::for_file("export.csv"), Some(Program::Sheet));
        assert_eq!(Program::for_file("talk.pptx"), Some(Program::Deck));
        assert_eq!(Program::for_file("notes.txt"), None);
        assert_eq!(Program::for_file("pdf"), None);
    }

    #[test]
    fn a_chosen_program_wins_and_must_exist() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("my-pdf-app");
        std::fs::write(&exe, b"").unwrap();
        assert_eq!(Program::Pdf.find(Some(exe.to_str().unwrap())), Some(exe.clone()));
        assert_eq!(Program::Pdf.find(Some(dir.path().join("gone").to_str().unwrap())), None);
    }

    #[test]
    fn the_notes_folder_is_above_a_build() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("NOTE");
        std::fs::create_dir_all(project.join("target/release")).unwrap();
        std::fs::write(project.join("Cargo.toml"), "").unwrap();
        assert_eq!(notes_folder(&project.join("target/release")), project);
        // Installed elsewhere: beside the executable.
        let installed = dir.path().join("Apps/Notes");
        std::fs::create_dir_all(&installed).unwrap();
        assert_eq!(notes_folder(&installed), installed);
    }

    #[test]
    fn checksums_and_unpacking() {
        let sums = "abc123  pdfcraft-0.9.0-windows-x64.msi\nDEF456 *pdfcraft-0.9.0-windows-x64-portable.zip\n";
        assert_eq!(listed_sum(sums, "pdfcraft-0.9.0-windows-x64-portable.zip").as_deref(), Some("def456"));
        assert_eq!(listed_sum(sums, "other.zip"), None);

        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("pdfcraft-0.9.0-windows-x64-portable/pdfcraft.exe", opts).unwrap();
        zip.write_all(b"MZ").unwrap();
        zip.start_file("../escaped.txt", opts).unwrap();
        zip.write_all(b"no").unwrap();
        let data = zip.finish().unwrap().into_inner();
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("programs/PdfCraft");
        unpack(&data, &folder).unwrap();
        assert!(folder.join("pdfcraft-0.9.0-windows-x64-portable/pdfcraft.exe").is_file());
        assert!(!dir.path().join("programs/escaped.txt").exists(), "nothing lands outside the folder");
        assert_eq!(find_in(&folder, "pdfcraft.exe", 2), Some(folder.join("pdfcraft-0.9.0-windows-x64-portable/pdfcraft.exe")));
    }
}
