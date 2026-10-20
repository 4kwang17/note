//! The app icon, drawn in code: a light page with a cut corner and lines of text, and a round
//! badge at its bottom left, on a transparent background like a file icon.

mod draw;

pub use draw::render;

/// The window icon.
pub fn icon_data() -> egui::IconData {
    let img = render(256);
    egui::IconData { width: img.width(), height: img.height(), rgba: img.into_raw() }
}

#[cfg(test)]
mod tests {
    #[test]
    fn renders_opaque_centre_and_transparent_corners() {
        let img = super::render(64);
        assert_eq!(img.get_pixel(0, 0)[3], 0);
        assert_eq!(img.get_pixel(32, 32)[3], 255);
    }
}
