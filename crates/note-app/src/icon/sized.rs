//! The app icon at any size, from `assets/icon.png` (1024 px, transparent corners). Kept free of
//! egui so `build.rs` can include it to make the Windows `.ico`.

use image::imageops::{self, FilterType};
use image::{DynamicImage, RgbaImage};

const PNG: &[u8] = include_bytes!("../../assets/icon.png");

/// The icon at `size`×`size` pixels.
pub fn render(size: u32) -> RgbaImage {
    let img = image::load_from_memory_with_format(PNG, image::ImageFormat::Png).expect("the bundled icon is a PNG");
    if size == img.width() {
        return img.into_rgba8();
    }
    // Scaled with the colours premultiplied, so the transparent corners don't darken the edge.
    let mut pre = img.into_rgba32f();
    for p in pre.pixels_mut() {
        for c in 0..3 {
            p[c] *= p[3];
        }
    }
    let mut out = imageops::resize(&pre, size, size, FilterType::Lanczos3);
    for p in out.pixels_mut() {
        p[3] = p[3].clamp(0.0, 1.0);
        for c in 0..3 {
            p[c] = if p[3] > 0.0 { (p[c] / p[3]).clamp(0.0, 1.0) } else { 0.0 };
        }
    }
    DynamicImage::ImageRgba32F(out).into_rgba8()
}
