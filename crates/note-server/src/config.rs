//! Server settings (from the command line or environment, or set by the app when it runs
//! the server itself).

use std::net::SocketAddr;
use std::path::PathBuf;

use note_core::api::Id;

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
    /// Keep the one workspace in this folder of Markdown files (see `vault`); the database
    /// in `data_dir` is then only a cache of it, and nobody signs up or in.
    pub vault: Option<PathBuf>,
    /// The vault owner's name (on health logs and cursors).
    pub user_name: String,
    /// IANA name of the local time zone, for times written without one (sleep logs).
    pub time_zone: Option<String>,
}

impl Config {
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Config {
            bind: SocketAddr::from(([127, 0, 0, 1], 7878)),
            data_dir: data_dir.into(),
            open_signup: true,
            name: "Notes".into(),
            vault: None,
            user_name: String::new(),
            time_zone: None,
        }
    }

    /// Settings for keeping `vault`, with its cache in `cache_dir`.
    pub fn for_vault(vault: impl Into<PathBuf>, cache_dir: impl Into<PathBuf>) -> Self {
        Config { open_signup: false, vault: Some(vault.into()), ..Config::new(cache_dir) }
    }

    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("notes.sqlite3")
    }

    /// Where uploads are stored; their rows hold paths relative to it. In a vault, the vault
    /// itself, so uploads are files of it (`assets/…`) and its files can be uploads.
    pub fn assets_dir(&self) -> PathBuf {
        match &self.vault {
            Some(vault) => vault.clone(),
            None => self.data_dir.join("assets"),
        }
    }

    /// The folder (relative to [`Config::assets_dir`]) for a page's uploads.
    pub fn upload_folder(&self, workspace: Id, page: Id) -> String {
        if self.vault.is_some() { note_core::vault::ASSETS_DIR.to_owned() } else { format!("{workspace}/{page}") }
    }

    /// The folder for a user's profile pictures.
    pub fn avatar_folder(&self, user: Id) -> String {
        if self.vault.is_some() { format!("{}/avatars", note_core::vault::META_DIR) } else { format!("users/{user}") }
    }

    /// Whether the server may delete a stored file: in a vault only the ones it wrote
    /// itself, never notes' own attachments.
    pub fn owns_file(&self, rel: &str) -> bool {
        self.vault.is_none() || rel.starts_with(&format!("{}/", note_core::vault::ASSETS_DIR)) || rel.starts_with(&format!("{}/", note_core::vault::META_DIR))
    }
}
