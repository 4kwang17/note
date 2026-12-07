//! Shared model for Notes: page bodies (Yjs documents of blocks), formatted text,
//! fractional ordering, and the pure rules both the server and the app rely on.
#![cfg_attr(not(test), warn(clippy::unwrap_used))]

pub mod api;
pub mod dates;
pub mod doc;
pub mod export;
pub mod health;
pub mod icons;
pub mod import;
pub mod math;
pub mod quiz;
pub mod position;
pub mod rich;
pub mod tree;
pub mod vault;
