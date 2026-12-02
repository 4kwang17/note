//! What the app remembers between runs: which server, the session, and UI preferences.
//! Stored as JSON in the platform's config directory (or `$NOTES_HOME`).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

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

/// Where the app keeps its files.
pub fn home() -> PathBuf {
    if let Ok(dir) = std::env::var("NOTES_HOME") {
        return PathBuf::from(dir);
    }
    directories::ProjectDirs::from("app", "Notes", "Notes").map(|d| d.data_dir().to_path_buf()).unwrap_or_else(|| PathBuf::from(".notes"))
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
