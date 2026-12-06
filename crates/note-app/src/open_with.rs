//! Opening files in the computer's own apps: a page's attached file (as a working copy under
//! `<NOTES_HOME>/open/`, sent back to the page each time it's saved there) and files from the
//! file browser (`ui/files.rs`). Programs, scripts and shortcuts are never opened
//! (`reader::is_runnable`). Also where the parts of the Notes folder are: the first vault, the
//! voice server, the study site.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use note_core::api::{Asset, Id};

use crate::app::State;
use crate::net::Poster;

/// How often a working copy is checked for saves.
const TICK: Duration = Duration::from_millis(500);

/// Asks the computer to open a file in its app for that kind of file: `open` on a Mac, Explorer
/// on Windows, `xdg-open` elsewhere (`NOTES_OPENER` names a program to use instead, for tests).
/// Waits for that to start the app; an error says what went wrong, in words.
pub fn open_in_default_app(path: &Path) -> Result<(), String> {
    let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
    if crate::reader::is_runnable(path) {
        return Err(format!("Notes doesn't open programs or scripts (\u{201c}{name}\u{201d})."));
    }
    #[cfg(target_os = "linux")]
    if std::env::var_os("NOTES_OPENER").is_none() && crate::file_types::default_is_notes(path) {
        return Err(format!("Notes is this computer's app for files like \u{201c}{name}\u{201d}. Choose another one in your system's settings."));
    }
    let program = std::env::var_os("NOTES_OPENER").map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(if cfg!(target_os = "macos") {
            "open"
        } else if cfg!(windows) {
            "explorer"
        } else {
            "xdg-open"
        })
    });
    let status = std::process::Command::new(&program).arg(path).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
    match status {
        Err(e) => Err(format!("Couldn't open \u{201c}{name}\u{201d}: {} isn't working ({e}).", program.display())),
        // Explorer says it failed even when it opened the file.
        Ok(s) if s.success() || cfg!(windows) => Ok(()),
        Ok(_) => Err(format!("There's no app on this computer that opens \u{201c}{name}\u{201d}.")),
    }
}

/// The vault Notes opens on a first run: `NOTE/` in the Notes folder. `NOTES_VAULT` names another
/// folder.
pub fn vault_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("NOTES_VAULT") {
        return PathBuf::from(dir);
    }
    notes_dir().join("NOTE")
}

/// Notes' voice server (`server.py`, its Python in `.venv/`, its models): `voice/` in the
/// Notes folder. `NOTES_VOICE_DIR` names another folder.
pub fn voice_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("NOTES_VOICE_DIR") {
        return PathBuf::from(dir);
    }
    notes_dir().join("voice")
}

/// Where the study site is kept (its lessons in `content/`, slide pictures in `slides/`):
/// `study/` in the Notes folder. `NOTES_STUDY_SITE` names another folder.
pub fn study_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("NOTES_STUDY_SITE") {
        return PathBuf::from(dir);
    }
    notes_dir().join("study")
}

/// The study site the import finds by itself: [`study_dir`], when its lessons are there.
pub fn study_site_dir() -> Option<PathBuf> {
    Some(study_dir()).filter(|d| crate::ui::import::is_study_site(d))
}

/// The Notes folder of this Notes (see [`notes_folder`]).
pub fn notes_dir() -> PathBuf {
    notes_folder(&exe_dir())
}

fn exe_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)).unwrap_or_else(|| PathBuf::from("."))
}

/// The Notes folder: the folder of the Notes executable, the folder holding `Notes.app` on a
/// Mac, or the project above `target/` when Notes runs from a build.
fn notes_folder(exe_dir: &Path) -> PathBuf {
    let build = exe_dir.ancestors().find(|a| a.file_name().is_some_and(|n| n == "target")).and_then(Path::parent).filter(|project| project.join("Cargo.toml").is_file());
    // A Mac app (`Notes.app/Contents/MacOS`): the folder holding it, never inside the app.
    let app = || exe_dir.ends_with("Contents/MacOS").then(|| exe_dir.ancestors().nth(3)).flatten();
    build.or_else(app).unwrap_or(exe_dir).to_path_buf()
}

/// Where a file's working copy goes: its own folder, so the app shows the file's name.
fn working_copy(asset: Id, name: &str) -> PathBuf {
    let name = note_core::export::safe_name(name);
    crate::prefs::home().join("open").join(asset.to_string()).join(if name.is_empty() { "file".to_owned() } else { name })
}

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// Sends the working copy back each time it's saved: after it changed and then stayed the same
/// for a moment (apps may write a file in parts). Ends with the app, or when the copy goes.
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
    /// Opens a file of this computer in its app (in the background), saying so when it can't.
    pub fn open_externally(&mut self, path: PathBuf) {
        let poster = self.net.poster();
        std::thread::spawn(move || {
            if let Err(e) = open_in_default_app(&path) {
                poster.post(move |st| st.error(e));
            }
        });
    }

    /// Opens a page's file in the computer's app for it. A file the page lets you edit goes back
    /// to the page whenever it's saved there.
    pub fn open_attached(&mut self, asset: Id, name: String, editable: bool) {
        let path = working_copy(asset, &name);
        if crate::reader::is_runnable(Path::new(&name)) {
            return self.error(format!("Notes doesn't open programs or scripts (\u{201c}{name}\u{201d}). Download it instead."));
        }
        if self.watched_files.contains(&asset) && path.is_file() {
            return self.open_externally(path);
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
            st.open_externally(path);
        });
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
    use super::*;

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
        // A Mac app: beside it, not inside it.
        let app = dir.path().join("Applications/Notes.app/Contents/MacOS");
        assert_eq!(notes_folder(&app), dir.path().join("Applications"));
        // A Mac app built in the project: the project.
        assert_eq!(notes_folder(&project.join("target/release/bundle/Notes.app/Contents/MacOS")), project);
    }

    #[test]
    fn programs_are_never_opened() {
        let err = open_in_default_app(Path::new("/tmp/setup.exe")).unwrap_err();
        assert!(err.starts_with("Notes doesn't open programs"), "{err}");
        assert!(open_in_default_app(Path::new("install.sh")).is_err());
    }
}
