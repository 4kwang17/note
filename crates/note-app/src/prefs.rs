//! What the app remembers between runs: which server, the session, and UI preferences.
//! Stored as JSON in [`home`].

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use note_core::api::Id;
use serde::{Deserialize, Serialize};

use crate::theme::{Accent, Style, ThemePref};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ServerChoice {
    /// First run: nothing chosen yet.
    #[default]
    Unset,
    /// The server built into the app, storing data on this computer.
    Local,
    /// A server elsewhere.
    Remote { url: String },
    /// A folder of Markdown files (a vault), kept by a server built into the app.
    Vault { path: String },
    /// A page someone hosts on their Wi-Fi, joined as a guest: `url` is their computer's
    /// address, `title` the page's, `host` who hosts it, `back` the vault to return to on
    /// leaving.
    Guest {
        url: String,
        title: String,
        #[serde(default)]
        host: String,
        back: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CalendarMode {
    #[default]
    Month,
    Week,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub server: ServerChoice,
    pub token: Option<String>,
    pub email: Option<String>,
    pub last_workspace: Option<Id>,
    /// Last page opened per workspace.
    pub last_page: HashMap<Id, Id>,
    pub theme: ThemePref,
    pub accent: Accent,
    pub style: Style,
    pub sidebar_width: f32,
    pub sidebar_open: bool,
    /// The sidebar shown as a rail of icons rather than in full (when it's shown).
    pub sidebar_icons: bool,
    /// Expanded pages in the sidebar tree.
    pub expanded: HashSet<Id>,
    /// Collapsed sidebar sections by name.
    pub collapsed_sections: HashSet<String>,
    /// The sidebar's Utility (Calendar, Graph, Health, Gallery) is open: closed until opened.
    pub utility_open: bool,
    /// Open folders in the sidebar's Files.
    pub files_expanded: HashSet<PathBuf>,
    /// Files shows hidden files (names starting with a dot).
    pub files_hidden: bool,
    pub calendar_mode: CalendarMode,
    /// Let other devices on the network use the built-in server.
    pub local_network: bool,
    pub local_port: u16,
    pub zoom: f32,
    /// Vaults opened before, the latest first.
    pub recent_vaults: Vec<String>,
    /// Asking AI and writing suggestions (the API keys stay in `.env`).
    pub ai: crate::ai::AiPrefs,
    /// Reading aloud and dictation.
    pub voice: crate::voice::VoicePrefs,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            server: ServerChoice::Unset,
            token: None,
            email: None,
            last_workspace: None,
            last_page: HashMap::new(),
            theme: ThemePref::System,
            accent: Accent::Neutral,
            style: Style::Notes,
            sidebar_width: 260.0,
            sidebar_open: true,
            sidebar_icons: false,
            expanded: HashSet::new(),
            collapsed_sections: HashSet::new(),
            utility_open: false,
            files_expanded: HashSet::new(),
            files_hidden: false,
            calendar_mode: CalendarMode::Month,
            local_network: false,
            local_port: 7878,
            zoom: 1.0,
            recent_vaults: Vec::new(),
            ai: crate::ai::AiPrefs::default(),
            voice: crate::voice::VoicePrefs::default(),
        }
    }
}

/// Where the app keeps its own files (prefs, vault caches, saved audio, working copies):
/// `home/` in the Notes folder, beside `NOTE/` and `voice/`, so every copy of Notes keeps them in
/// the same place. `NOTES_HOME` names another folder. Until [`move_old_home`] has moved them
/// there, the platform's data directory where they used to be; a Notes folder that can't be
/// written to keeps that.
pub fn home() -> PathBuf {
    if let Ok(dir) = std::env::var("NOTES_HOME") {
        return PathBuf::from(dir);
    }
    static HOME: OnceLock<PathBuf> = OnceLock::new();
    HOME.get_or_init(|| choose_home(&local_home(), &platform_home())).clone()
}

/// `home/` in the Notes folder.
fn local_home() -> PathBuf {
    crate::open_with::notes_dir().join("home")
}

/// Where Notes kept its files before (`~/.local/share/notes` on Linux).
fn platform_home() -> PathBuf {
    directories::ProjectDirs::from("app", "Notes", "Notes").map(|d| d.data_dir().to_path_buf()).unwrap_or_else(|| PathBuf::from(".notes"))
}

/// `local` once the files are there, or when there are none to move and it can be made.
fn choose_home(local: &Path, platform: &Path) -> PathBuf {
    if local.is_dir() || (!platform.is_dir() && std::fs::create_dir_all(local).is_ok()) { local.to_path_buf() } else { platform.to_path_buf() }
}

/// Moves the app's files from where Notes kept them before into `home/` in the Notes folder,
/// once (when that isn't there yet): a rename, so nothing is copied and nothing is lost if it
/// can't be done (they're used where they are). Called at start, before [`home`].
pub fn move_old_home() {
    if std::env::var_os("NOTES_HOME").is_some() {
        return;
    }
    let (local, platform) = (local_home(), platform_home());
    if let Err(e) = move_home(&platform, &local) {
        eprintln!("Notes couldn't move {} to {}: {e}", platform.display(), local.display());
    }
}

fn move_home(platform: &Path, local: &Path) -> std::io::Result<()> {
    if local.exists() || !platform.is_dir() {
        return Ok(());
    }
    if let Some(parent) = local.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::rename(platform, local)
}

/// Data of the built-in server.
pub fn local_data_dir() -> PathBuf {
    home().join("server")
}

/// The cache of a vault: its pages indexed for search, links and live editing. It can be
/// deleted at any time; the vault is read in again.
pub fn vault_cache_dir(vault: &std::path::Path) -> PathBuf {
    let key = vault.canonicalize().unwrap_or_else(|_| vault.to_path_buf());
    home().join("vaults").join(note_core::vault::hash(key.to_string_lossy().as_bytes()))
}

/// Remembers a vault as the latest opened.
pub fn remember_vault(prefs: &mut Prefs, path: &str) {
    prefs.recent_vaults.retain(|p| p != path);
    prefs.recent_vaults.insert(0, path.to_owned());
    prefs.recent_vaults.truncate(8);
}

fn path() -> PathBuf {
    home().join("prefs.json")
}

impl Prefs {
    pub fn load() -> Prefs {
        let mut prefs: Prefs = std::fs::read_to_string(path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        // The computer's own voice was a choice once: the default voice reads instead.
        if prefs.voice.voice == "system" {
            prefs.voice.voice = crate::voice::DEFAULT_VOICE.into();
        }
        prefs
    }

    pub fn save(&self) {
        let path = path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let Ok(json) = serde_json::to_string_pretty(self) else { return };
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                // It holds the session token.
                let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
            }
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_home_moves_into_the_notes_folder_once() {
        let dir = tempfile::tempdir().unwrap();
        let (platform, local) = (dir.path().join("share/notes"), dir.path().join("note/home"));
        // Nothing anywhere yet: the Notes folder's, made.
        assert_eq!(choose_home(&local, &platform), local);
        std::fs::remove_dir(&local).unwrap();
        // Files where Notes kept them before: used there until moved, then moved whole.
        std::fs::create_dir_all(platform.join("vaults")).unwrap();
        std::fs::write(platform.join("prefs.json"), "{}").unwrap();
        assert_eq!(choose_home(&local, &platform), platform);
        move_home(&platform, &local).unwrap();
        assert!(local.join("prefs.json").is_file() && local.join("vaults").is_dir() && !platform.exists());
        assert_eq!(choose_home(&local, &platform), local);
        // Never over files already there.
        std::fs::create_dir_all(&platform).unwrap();
        std::fs::write(platform.join("prefs.json"), "old").unwrap();
        move_home(&platform, &local).unwrap();
        assert_eq!(std::fs::read_to_string(local.join("prefs.json")).unwrap(), "{}");
    }
}
