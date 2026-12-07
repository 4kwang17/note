//! Notes desktop app: an egui client for the Notes server (or the one built in).
#![cfg_attr(not(test), warn(clippy::unwrap_used))]

pub mod ai;
pub mod app;
pub mod editor;
pub mod file_types;
pub mod instance;
pub mod icon;
pub mod math_speech;
pub mod net;
pub mod open_with;
pub mod prefs;
pub mod reader;
pub mod theme;
pub mod ui;
pub mod voice;
#[cfg(target_os = "linux")]
pub mod wayland_drop;

pub use app::NotesApp;
