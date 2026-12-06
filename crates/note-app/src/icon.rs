//! The app icon: a page and a pencil on an orange rounded square (`assets/icon.png`).

mod sized;

pub use sized::render;

/// The window icon.
pub fn icon_data() -> egui::IconData {
    let img = render(256);
    egui::IconData { width: img.width(), height: img.height(), rgba: img.into_raw() }
}
