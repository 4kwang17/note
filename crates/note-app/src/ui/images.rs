//! Uploaded images, fetched once with the session and kept in memory.

use std::collections::HashMap;
use std::sync::Arc;

use note_core::doc::BlockProps;

#[derive(Clone)]
pub enum ImageState {
    Loading,
    Ready(Arc<[u8]>),
    Failed,
}

#[derive(Default)]
pub struct ImageCache {
    map: HashMap<String, ImageState>,
    /// Asked for but not requested from the server yet.
    wanted: Vec<String>,
    /// The picture last copied from an image block, and that block: a paste of the same
    /// pixels brings the block back instead of uploading them as a new file.
    pub copied: Option<(Arc<egui::ColorImage>, BlockProps)>,
}

impl ImageCache {
    /// The image's state; unknown ones are queued for download.
    pub fn get(&mut self, asset: &str) -> ImageState {
        match self.map.get(asset) {
            Some(s) => s.clone(),
            None => {
                self.map.insert(asset.to_owned(), ImageState::Loading);
                self.wanted.push(asset.to_owned());
                ImageState::Loading
            }
        }
    }

    pub fn take_wanted(&mut self) -> Vec<String> {
        std::mem::take(&mut self.wanted)
    }

    pub fn set(&mut self, asset: &str, state: ImageState) {
        self.map.insert(asset.to_owned(), state);
    }

    pub fn clear(&mut self) {
        self.map.clear();
        self.wanted.clear();
        self.copied = None;
    }
}
