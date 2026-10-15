//! Server settings (from the command line or environment, or set by the app when it runs
//! the server itself).

use std::net::SocketAddr;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct Config {
    /// Address to listen on.
    pub bind: SocketAddr,
    /// Holds `notes.sqlite3` and `assets/`.
    pub data_dir: PathBuf,
    /// Whether anyone may sign up. When false, only emails in the allowlist (managed with
    /// `note-server allow`) may — except the very first account, so a fresh server can
    /// always be set up.
    pub open_signup: bool,
    /// Shown in the app's sign-in screen.
    pub name: String,
}

impl Config {
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Config { bind: SocketAddr::from(([127, 0, 0, 1], 7878)), data_dir: data_dir.into(), open_signup: true, name: "Notes".into() }
    }

    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("notes.sqlite3")
    }

    pub fn assets_dir(&self) -> PathBuf {
        self.data_dir.join("assets")
    }
}
