//! What the app remembers between runs: which server, the session, and UI preferences.
//! Stored as JSON in the platform's config directory (or `$NOTES_HOME`).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use note_core::api::Id;
use serde::{Deserialize, Serialize};

use crate::theme::{Accent, ThemePref};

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
    pub sidebar_width: f32,
    pub sidebar_open: bool,
    /// Expanded pages in the sidebar tree.
    pub expanded: HashSet<Id>,
    /// Collapsed sidebar sections by name.
    pub collapsed_sections: HashSet<String>,
    pub calendar_mode: CalendarMode,
    /// Let other devices on the network use the built-in server.
    pub local_network: bool,
    pub local_port: u16,
    pub zoom: f32,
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
            sidebar_width: 260.0,
            sidebar_open: true,
            expanded: HashSet::new(),
            collapsed_sections: HashSet::new(),
            calendar_mode: CalendarMode::Month,
            local_network: false,
            local_port: 7878,
            zoom: 1.0,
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

fn path() -> PathBuf {
    home().join("prefs.json")
}

impl Prefs {
    pub fn load() -> Prefs {
        std::fs::read_to_string(path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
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
