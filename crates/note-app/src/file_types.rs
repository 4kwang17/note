//! Linux: Notes in the user's applications, so a file manager's "Open with" offers it for the
//! documents it reads (opened that way, Notes shows the file in its file browser). Notes is never
//! made the default app for any kind of file: it opens files in the default app, which would then
//! be itself. Written at each start (the program may have moved), by `main.rs`, so not in tests;
//! `notes --register-file-types` does it alone.

use std::path::Path;

/// Notes' entry, named like the window's app id so the desktop shows its icon.
pub const DESKTOP_FILE: &str = "app.notes.Notes.desktop";
const ICON_NAME: &str = "app.notes.Notes";

/// The kinds of file Notes offers to open.
const MIME_TYPES: &[&str] = &[
    "application/pdf",
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    "application/vnd.oasis.opendocument.text",
    "application/rtf",
    "text/rtf",
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    "application/vnd.ms-excel",
    "application/vnd.oasis.opendocument.spreadsheet",
    "text/csv",
    "text/tab-separated-values",
    "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    "application/vnd.oasis.opendocument.presentation",
    "text/markdown",
    "text/plain",
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/webp",
    "image/bmp",
    "image/svg+xml",
];

/// Writes Notes' entry (and its icon) into the user's applications.
pub fn register() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let (Ok(exe), Some(dirs)) = (std::env::current_exe(), directories::BaseDirs::new()) else { return };
    let Some(exe) = exe.to_str().filter(|e| !e.contains('\n')).map(str::to_owned) else { return };
    let applications = dirs.data_dir().join("applications");
    let icon = dirs.data_dir().join("icons/hicolor/256x256/apps").join(format!("{ICON_NAME}.png"));
    let written = (|| -> std::io::Result<()> {
        if !icon.is_file() {
            std::fs::create_dir_all(icon.parent().unwrap_or(&applications))?;
            crate::icon::render(256).save(&icon).map_err(std::io::Error::other)?;
        }
        write_atomically(&applications.join(DESKTOP_FILE), &desktop_entry(&exe))
    })();
    match written {
        // For "Open with" lists, which read the database (it may be missing: then they read the files).
        Ok(()) => drop(std::process::Command::new("update-desktop-database").arg(&applications).output()),
        Err(e) => tracing::warn!("couldn't add Notes to the applications: {e}"),
    }
}

/// Whether the computer's app for this file is Notes itself (asked of `xdg-mime`).
pub fn default_is_notes(path: &Path) -> bool {
    let query = |args: &[&std::ffi::OsStr]| -> Option<String> {
        let out = std::process::Command::new("xdg-mime").args(args).output().ok().filter(|o| o.status.success())?;
        Some(String::from_utf8_lossy(&out.stdout).trim().to_owned()).filter(|s| !s.is_empty())
    };
    let Some(mime) = query(&["query".as_ref(), "filetype".as_ref(), path.as_os_str()]) else { return false };
    query(&["query".as_ref(), "default".as_ref(), mime.as_ref()]).is_some_and(|app| app == DESKTOP_FILE)
}

/// Notes' `.desktop` entry, starting the program at `exe` with the files it's given.
fn desktop_entry(exe: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=Notes\nComment=Notes, and a reader for documents\nExec={} %F\nTryExec={}\nIcon={ICON_NAME}\nTerminal=false\nCategories=Office;Viewer;\nStartupWMClass={ICON_NAME}\nMimeType={};\n",
        exec_value(exe),
        string_value(exe),
        MIME_TYPES.join(";")
    )
}

/// `path` as a `.desktop` string value.
fn string_value(path: &str) -> String {
    path.replace('\\', "\\\\")
}

/// `path` as the quoted program of an `Exec` line: escaped once for the quotes and again as a
/// string value, and `%` isn't a field code.
fn exec_value(path: &str) -> String {
    let mut out = String::from("\"");
    for c in path.chars() {
        match c {
            '"' | '`' | '$' => {
                out.push_str("\\\\");
                out.push(c);
            }
            '\\' => out.push_str("\\\\\\\\"),
            '%' => out.push_str("%%"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Written beside the file and moved over it: a failed write leaves the old one whole.
fn write_atomically(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let partial = path.with_extension("partial");
    std::fs::write(&partial, text)?;
    std::fs::rename(&partial, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entry_starts_notes_where_it_is_with_the_files() {
        let entry = desktop_entry("/opt/notes/notes");
        assert!(entry.contains("\nExec=\"/opt/notes/notes\" %F\n"), "{entry}");
        assert!(entry.contains("\nTryExec=/opt/notes/notes\n"), "{entry}");
        assert!(entry.contains("\nIcon=app.notes.Notes\n") && entry.contains("\nStartupWMClass=app.notes.Notes\n"), "{entry}");
        assert!(entry.contains("application/pdf;") && entry.contains("text/csv;"), "{entry}");
        assert!(!entry.contains("inode/directory"), "never the app for folders: {entry}");
    }

    #[test]
    fn a_path_is_escaped_for_the_entry() {
        let entry = desktop_entry("/my apps/100% $x\\bin/notes");
        assert!(entry.contains("\nExec=\"/my apps/100%% \\\\$x\\\\\\\\bin/notes\" %F\n"), "{entry}");
        assert!(entry.contains("\nTryExec=/my apps/100% $x\\\\bin/notes\n"), "{entry}");
    }

    #[test]
    fn written_whole() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("share/applications").join(DESKTOP_FILE);
        write_atomically(&path, "one").unwrap();
        write_atomically(&path, "two").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "two");
        assert!(!path.with_extension("partial").exists());
    }
}
